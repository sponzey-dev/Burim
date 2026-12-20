//! Read only enough local metadata to identify candidates. Never resume a
//! thread, change a title or update Burim history as a side effect of listing.
use crate::{
    Text,
    agent_launch::{Agent, ClaudeSession, Conversation, record_path},
    codex_resume::{Candidate, session_id},
    codex_title,
    i18n::Message,
    skills::Repository,
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Missing {
    agent: Agent,
    id: String,
    cwd: PathBuf,
    name: Option<String>,
    source: PathBuf,
    file_key: String,
    modified_at: Option<u64>,
}

#[derive(Default, Serialize)]
pub(super) struct Results {
    entries: Vec<Missing>,
    partial: bool,
}

fn store(agent: Agent) -> io::Result<PathBuf> {
    let dir = match agent {
        Agent::Codex => codex_title::codex_home()?.join("sessions"),
        Agent::Claude => env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| Repository::skills_home().ok().map(|h| h.join(".claude")))
            .ok_or(io::ErrorKind::NotFound)?
            .join("projects"),
    };
    if !dir.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    dir.canonicalize()
}

#[derive(Deserialize)]
struct Meta {
    #[serde(alias = "sessionId")]
    id: String,
    cwd: PathBuf,
    #[serde(default, rename = "isSidechain")]
    sidechain: bool,
}

#[derive(Deserialize)]
struct Header {
    #[serde(rename = "type")]
    kind: String,
    payload: Meta,
}

// A new prompt can leave just session_meta. Check at most one buffer
// beyond it, without deserializing message contents or scanning the rollout.
fn has_record(reader: &mut BufReader<io::Take<fs::File>>) -> io::Result<bool> {
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return if reader.get_ref().limit() == 0 {
                Err(io::ErrorKind::InvalidData.into())
            } else {
                Ok(false)
            };
        }
        let spaces = bytes.iter().take_while(|b| b.is_ascii_whitespace()).count();
        reader.consume(spaces);
        if spaces == 0 {
            break;
        }
    }
    let mut prefix = Vec::new();
    reader.take(8192).read_until(b'\n', &mut prefix)?;
    if !prefix.starts_with(b"{") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if prefix.len() < 8192 || prefix.ends_with(b"\n") {
        serde_json::from_slice::<serde::de::IgnoredAny>(&prefix)?;
    }
    Ok(true)
}

fn metadata(path: &Path, agent: Agent) -> io::Result<Option<Meta>> {
    if path.extension().and_then(|v| v.to_str()) != Some("jsonl") {
        return Ok(None);
    }
    let Some(stem) = path.file_stem().and_then(|v| v.to_str()) else {
        return Ok(None);
    };
    let id = match agent {
        Agent::Codex if stem.starts_with("rollout-") => {
            stem.get(stem.len().saturating_sub(36)..).unwrap_or("")
        }
        Agent::Claude => stem,
        _ => return Ok(None),
    };
    if !session_id(id) {
        return Ok(None);
    }
    // A Claude transcript may start with queue events. Skip unneeded JSON
    // fields (especially messages) and stop at the first session identity.
    let mut reader = BufReader::new(fs::File::open(path)?.take(1024 * 1024));
    for line in reader.by_ref().split(b'\n') {
        let line = line?;
        let meta = match agent {
            Agent::Codex => {
                let header: Header = serde_json::from_slice(&line)?;
                if header.kind != "session_meta" {
                    return Ok(None);
                }
                if !has_record(&mut reader)? {
                    return Ok(None);
                }
                header.payload
            }
            Agent::Claude => match serde_json::from_slice::<Meta>(&line) {
                Ok(entry) => entry,
                Err(_) => continue,
            },
        };
        if !meta.sidechain && meta.id == id && meta.cwd.is_absolute() {
            return Ok(Some(meta));
        }
        return Ok(None);
    }
    Ok(None)
}

// An independently opened descendant, or one with its own root history,
// is not a source of missing conversations for its parent.
pub(super) fn belongs(root: &Path, cwd: &Path, projects: &[PathBuf]) -> bool {
    cwd.starts_with(root)
        && cwd.is_dir()
        && cwd.canonicalize().as_deref().ok() == Some(cwd)
        && !cwd.ancestors().take_while(|p| *p != root).any(|p| {
            projects.iter().any(|other| other == p)
                || [Agent::Claude, Agent::Codex]
                    .into_iter()
                    .any(|a| record_path(p, a).is_some_and(|file| file.exists()))
        })
}

fn walk(
    dir: &Path,
    depth: usize,
    visit: &mut impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut failure = None;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        let result = if depth > 0 && kind.is_dir() {
            walk(&path, depth - 1, visit)
        } else if depth == 0 && kind.is_file() {
            visit(&path)
        } else {
            continue;
        };
        if let Err(e) = result {
            failure = Some(e)
        }
    }
    failure.map_or(Ok(()), Err)
}

pub(super) fn file_key(path: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(format!("{}-{}", meta.dev(), meta.ino()))
}

// Look up only an authenticated ID on a switch or explicit retry.
pub(super) fn codex_source(cwd: &Path, id: &str) -> Option<PathBuf> {
    let mut found = None;
    let mut duplicate = false;
    let base = store(Agent::Codex).ok()?;
    let suffix = format!("-{id}.jsonl");
    let _ = walk(&base, 3, &mut |path| {
        if path
            .file_name()
            .is_some_and(|n| n.as_encoded_bytes().ends_with(suffix.as_bytes()))
            && matches_source(path, Agent::Codex, cwd, id)
        {
            duplicate |= found.replace(path.to_path_buf()).is_some();
        }
        Ok(())
    });
    found.filter(|_| !duplicate)
}

pub(super) fn matches_source(path: &Path, agent: Agent, cwd: &Path, id: &str) -> bool {
    path.canonicalize().as_deref().ok() == Some(path)
        && store(agent).is_ok_and(|base| path.starts_with(base))
        && path.is_file()
        && metadata(path, agent)
            .ok()
            .flatten()
            .is_some_and(|m| m.id == id && m.cwd == cwd)
}

pub(super) fn find(root: &Path, projects: &[PathBuf]) -> Results {
    let titles = codex_title::titles();
    let saved = Conversation::recent(root, &titles);
    let mut seen: std::collections::HashSet<_> =
        saved.entries.into_iter().map(|e| (e.agent, e.id)).collect();
    let mut result = Results {
        partial: saved.partial,
        ..Default::default()
    };
    for agent in [Agent::Codex, Agent::Claude] {
        let store = match store(agent) {
            Ok(dir) => dir,
            Err(err) => {
                result.partial |= err.kind() != io::ErrorKind::NotFound;
                continue;
            }
        };
        let depth = if agent == Agent::Codex { 3 } else { 1 };
        let scan = walk(&store, depth, &mut |path| {
            let Some(meta) = metadata(path, agent)? else {
                return Ok(());
            };
            if !belongs(root, &meta.cwd, projects) {
                return Ok(());
            }
            let modified_at = fs::metadata(path)?
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|t| t.as_millis() as u64);
            result.entries.push(Missing {
                agent,
                name: if agent == Agent::Codex {
                    titles.get(&meta.id).cloned()
                } else {
                    None
                },
                cwd: meta.cwd,
                id: meta.id,
                source: path.to_owned(),
                file_key: file_key(path)?,
                modified_at,
            });
            Ok(())
        });
        result.partial |= scan.is_err();
    }
    result
        .entries
        .sort_by_key(|e| std::cmp::Reverse(e.modified_at));
    result
        .entries
        .retain(|e| seen.insert((e.agent, e.id.clone())));
    result
}

pub(super) fn selected(
    root: &Path,
    projects: &[PathBuf],
    agent: Agent,
    cwd: &Path,
    id: &str,
    source: &Path,
) -> Result<Conversation, Text> {
    let missing = || Message::new("agent_menu.conversation_missing");
    let base = store(agent).map_err(|_| missing())?;
    let depth = if agent == Agent::Codex { 4 } else { 2 };
    if !belongs(root, cwd, projects)
        || !session_id(id)
        || source
            .strip_prefix(&base)
            .map_or(true, |rel| rel.components().count() != depth)
        || source.canonicalize().as_deref().ok() != Some(source)
        || !source.is_file()
        || !metadata(source, agent)
            .ok()
            .flatten()
            .is_some_and(|m| m.id == id && m.cwd == cwd)
    {
        return Err(missing().into());
    }
    Ok(match agent {
        Agent::Claude => Conversation::Claude(ClaudeSession {
            session_id: id.to_owned(),
            cwd: cwd.to_owned(),
            transcript_path: source.to_owned(),
        }),
        Agent::Codex => Conversation::Codex(
            Candidate::find(projects)
                .ok_or_else(|| {
                    Message::new("agent_menu.executable_missing").with("agent", agent.label())
                })?
                .conversation(cwd.to_owned(), id.to_owned()),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_identity_requires_the_filename_full_id_and_exact_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let child = root.join("sub");
        fs::create_dir(&child).unwrap();
        let id = "019b1c60-8fb6-7520-8f49-5a970cebce51";
        let claude = root.join(format!("{id}.jsonl"));
        let codex = root.join(format!("rollout-stamp-{id}.jsonl"));
        fs::write(
            &claude,
            format!(
                "{{}}\n{}\n",
                serde_json::json!({"sessionId":id,"cwd":child})
            ),
        )
        .unwrap();
        fs::write(
            &codex,
            serde_json::json!({"type":"session_meta","payload":{"cwd":child,"id":id}}).to_string(),
        )
        .unwrap();
        assert!(metadata(&codex, Agent::Codex).unwrap().is_none());
        let header = fs::read_to_string(&codex).unwrap();
        fs::write(&codex, format!("{header}\n  \n")).unwrap();
        assert!(metadata(&codex, Agent::Codex).unwrap().is_none());
        fs::write(
            &codex,
            format!("{header}\n{{\"type\":\"response_item\"}}\n"),
        )
        .unwrap();
        let partial = root.join(format!("rollout-partial-{id}.jsonl"));
        fs::write(&partial, format!("{header}\n{{")).unwrap();
        assert!(metadata(&partial, Agent::Codex).is_err());
        for (file, agent) in [(&claude, Agent::Claude), (&codex, Agent::Codex)] {
            let m = metadata(file, agent).unwrap().unwrap();
            assert_eq!(m.id, id);
            assert!(belongs(&root, &m.cwd, &[]));
            assert!(!belongs(&root, &m.cwd, std::slice::from_ref(&child)));
            assert!(!belongs(&child, &root, &[]));
            let changed = fs::read_to_string(file)
                .unwrap()
                .replace(id, "019b1c60-8fb6-7520-8f49-5a970cebce52");
            fs::write(file, changed).unwrap();
            assert!(metadata(file, agent).unwrap().is_none());
        }
    }
}
