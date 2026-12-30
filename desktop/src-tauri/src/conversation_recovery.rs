//! Read only enough local metadata to identify candidates. Never resume a
//! thread, change a title or update Burim history as a side effect of listing.
use crate::{
    Text,
    agent_launch::{Agent, ClaudeSession, Conversation, record_path},
    codex_history::{self, Source},
    codex_resume::{Candidate, session_id},
    codex_title,
    i18n::Message,
    skills::Repository,
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Missing {
    agent: Agent,
    id: String,
    cwd: PathBuf,
    name: Option<String>,
    source: Source,
    file_key: String,
    modified_at: Option<u64>,
}

#[derive(Default, Serialize)]
pub(super) struct Results {
    entries: Vec<Missing>,
    partial: bool,
    // CLI titles may be present only in the local DB. A saved conversation
    // keeps its original launch path and never becomes a missing candidate.
    #[serde(
        rename = "savedTitles",
        skip_serializing_if = "std::collections::HashMap::is_empty"
    )]
    saved_titles: std::collections::HashMap<String, (PathBuf, String)>,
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
fn has_record(reader: &mut BufReader<io::Take<impl Read>>) -> io::Result<bool> {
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

fn plain_name(path: &Path, agent: Agent) -> PathBuf {
    if agent == Agent::Codex && path.extension().is_some_and(|ext| ext == "zst") {
        return path.with_extension("");
    }
    path.to_owned()
}

fn metadata(source: &Path, agent: Agent) -> io::Result<Option<Meta>> {
    let path = plain_name(source, agent);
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
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(source)?;
    let stream: Box<dyn Read> = if path != source {
        let mut decoder = zstd::Decoder::new(file.take(2 * 1024 * 1024))?;
        decoder.window_log_max(27)?;
        Box::new(decoder)
    } else {
        Box::new(file)
    };
    let mut reader = BufReader::new(stream.take(1024 * 1024));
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
fn rollout(cwd: &Path, id: &str) -> Option<PathBuf> {
    let mut found: Option<PathBuf> = None;
    let mut duplicate = false;
    let base = store(Agent::Codex).ok()?;
    let suffix = format!("-{id}.jsonl");
    let _ = walk(&base, 3, &mut |path| {
        let plain = plain_name(path, Agent::Codex);
        if plain
            .file_name()
            .is_some_and(|n| n.as_encoded_bytes().ends_with(suffix.as_bytes()))
        {
            if !matches_source(path, Agent::Codex, cwd, id)
                || found
                    .as_ref()
                    .is_some_and(|old| plain_name(old, Agent::Codex) != plain)
            {
                duplicate = true;
            } else if found.is_none() || path == plain {
                found = Some(path.to_owned());
            }
        }
        Ok(())
    });
    found.filter(|_| !duplicate)
}

pub(super) fn codex_source(cwd: &Path, id: &str) -> Option<Source> {
    if !session_id(id) {
        return None;
    }
    if let Some(path) = rollout(cwd, id) {
        return Some(Source::File(path));
    }
    let home = codex_title::codex_home().ok()?;
    let index = codex_history::load(&home, cwd, &[id]).ok()?;
    if index.partial || index.rows.get(id)?.cwd != cwd {
        return None;
    }
    index.source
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

pub(super) fn find(root: &Path, projects: &[PathBuf], codex_only: bool) -> Results {
    scan(root, projects, codex_only, false)
}

// Even a previously saved row needs the current rollout identity when the
// user wants to attach it to an unreported foreground process.
pub(super) fn assignment_candidates(root: &Path, projects: &[PathBuf]) -> Results {
    scan(root, projects, true, true)
}

fn scan(root: &Path, projects: &[PathBuf], codex_only: bool, assignment: bool) -> Results {
    let titles = codex_title::titles();
    let saved = Conversation::recent(root, &titles);
    let mut seen: std::collections::HashSet<_> =
        saved.entries.into_iter().map(|e| (e.agent, e.id)).collect();
    let mut result = Results {
        partial: saved.partial,
        ..Default::default()
    };
    for agent in [Agent::Codex, Agent::Claude] {
        if codex_only && agent != Agent::Codex {
            continue;
        }
        let store = match store(agent) {
            Ok(dir) => dir,
            Err(err) => {
                result.partial |= err.kind() != io::ErrorKind::NotFound;
                continue;
            }
        };
        let depth = if agent == Agent::Codex { 3 } else { 1 };
        let scan = walk(&store, depth, &mut |path| {
            // A compressed sibling can survive a CLI rehydration. Only collapse
            // the pair if both headers identify the same project and thread.
            let plain = plain_name(path, agent);
            if plain != path && plain.try_exists()? {
                return Ok(());
            }
            let Some(meta) = metadata(path, agent)? else {
                return Ok(());
            };
            if agent == Agent::Codex && path == plain {
                let sibling = path.with_extension("jsonl.zst");
                if sibling.try_exists()? && !matches_source(&sibling, agent, &meta.cwd, &meta.id) {
                    result.partial = true;
                    return Ok(());
                }
            }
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
                source: Source::File(path.to_owned()),
                file_key: file_key(path)?,
                modified_at,
            });
            Ok(())
        });
        result.partial |= scan.is_err();
    }
    // Two independent rollout files claiming one ID are not a unique local source.
    let mut files = std::collections::HashSet::new();
    let duplicates = result
        .entries
        .iter()
        .filter(|e| e.agent == Agent::Codex)
        .filter(|e| !files.insert(e.id.as_str()))
        .map(|e| e.id.clone())
        .collect::<std::collections::HashSet<_>>();
    result.partial |= !duplicates.is_empty();
    if let Ok(home) = codex_title::codex_home() {
        let ids = result
            .entries
            .iter()
            .filter(|e| e.agent == Agent::Codex)
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>();
        match codex_history::load(&home, root, &ids) {
            Err(_) => result.partial = true,
            Ok(mut index) => {
                result.partial |= index.partial;
                result.entries.retain_mut(|e| {
                    if e.agent != Agent::Codex {
                        return true;
                    }
                    if index.excluded.contains(&e.id) {
                        return false;
                    }
                    if let Some(row) = index.rows.remove(&e.id) {
                        if row.cwd != e.cwd {
                            result.partial = true;
                            return false;
                        }
                        e.modified_at = row.updated_at_ms.or(e.modified_at);
                        e.name = e.name.take().or(row.name);
                    }
                    true
                });
                if let Some(source) = index.source {
                    if let Ok(file_key) = source.stamp() {
                        for (_, row) in index.rows {
                            if !belongs(root, &row.cwd, projects) {
                                continue;
                            }
                            result.entries.push(Missing {
                                agent: Agent::Codex,
                                name: titles.get(&row.id).cloned().or(row.name),
                                id: row.id,
                                cwd: row.cwd,
                                source: source.clone(),
                                file_key: file_key.clone(),
                                modified_at: row.updated_at_ms,
                            });
                        }
                    } else {
                        result.partial = true;
                    }
                }
            }
        }
    }
    result
        .entries
        .sort_by_key(|e| std::cmp::Reverse(e.modified_at));
    result.entries.retain_mut(|e| {
        if e.agent == Agent::Codex && duplicates.contains(&e.id) {
            return false;
        }
        if assignment {
            return matches!(e.source, Source::File(_));
        }
        if seen.insert((e.agent, e.id.clone())) {
            return true;
        }
        if codex_only
            && !titles.contains_key(&e.id)
            && let Some(name) = e.name.take()
        {
            result
                .saved_titles
                .insert(e.id.clone(), (e.cwd.clone(), name));
        }
        false
    });
    result
}

pub(super) fn selected(
    root: &Path,
    projects: &[PathBuf],
    agent: Agent,
    cwd: &Path,
    id: &str,
    source: &Source,
    stamp: Option<&str>,
    automatic: bool,
) -> Result<Conversation, Text> {
    let missing = || Message::new("agent_menu.conversation_missing");
    if !belongs(root, cwd, projects) || !session_id(id) {
        return Err(missing().into());
    }
    match agent {
        Agent::Claude => {
            let Source::File(path) = source else {
                return Err(missing().into());
            };
            let base = store(agent).map_err(|_| missing())?;
            if automatic
                || path
                    .strip_prefix(base)
                    .map_or(true, |rel| rel.components().count() != 2)
                || !matches_source(path, agent, cwd, id)
            {
                return Err(missing().into());
            }
            Ok(Conversation::Claude(ClaudeSession {
                install: None,
                session_id: id.to_owned(),
                cwd: cwd.to_owned(),
                transcript_path: path.clone(),
            }))
        }
        Agent::Codex => {
            // The webview's cached row is only a request. Rebuild the eligible
            // set before focusing a terminal and again before launching one.
            let results = find(root, projects, true);
            if automatic
                && (results.partial
                    || results.entries.len() != 1
                    || !matches!(source, Source::File(_)))
            {
                return Err(Message::new("agent_menu.conversation_changed").into());
            }
            if !results.entries.iter().any(|e| {
                e.id == id && e.cwd == cwd && &e.source == source && stamp == Some(&e.file_key)
            }) {
                return Err(missing().into());
            }
            Ok(Conversation::Codex(
                Candidate::find(projects)
                    .ok_or_else(|| {
                        Message::new("agent_menu.executable_missing").with("agent", agent.label())
                    })?
                    .conversation(cwd.to_owned(), id.to_owned()),
            ))
        }
    }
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

#[cfg(test)]
#[test]
fn discovery_unifies_local_history_without_writes() {
    use std::process::Command;
    if std::env::var_os("BURIM_DISCOVERY_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "discovery_unifies_local_history_without_writes",
                "--nocapture",
            ])
            .env("BURIM_DISCOVERY_CHILD", home.path())
            .env("BURIM_SKILLS_HOME", home.path())
            .env("HOME", home.path())
            .env("CODEX_HOME", home.path().join(".codex"))
            .env("CLAUDE_CONFIG_DIR", home.path().join(".claude"))
            .status()
            .unwrap();
        assert!(result.success());
        return;
    }
    assert_eq!(
        std::env::var_os("BURIM_DISCOVERY_CHILD"),
        std::env::var_os("HOME")
    );
    let home = PathBuf::from(std::env::var_os("HOME").unwrap())
        .canonicalize()
        .unwrap();
    let root = home.join("a/api");
    let other = home.join("b/api");
    let profile = home.join(".codex");
    let folder = profile.join("sessions/2026/12/16");
    for p in [&root, &other, &folder] {
        fs::create_dir_all(p).unwrap();
    }
    let x = "019b1c60-8fb6-7520-8f49-5a970cebce51";
    let y = "019b1c60-8fb6-7520-8f49-5a970cebce52";
    let z = "019b1c60-8fb6-7520-8f49-5a970cebce53";
    let file = folder.join(format!("rollout-stamp-{x}.jsonl"));
    fs::write(
        &file,
        format!(
            "{}\n{{}}\n",
            serde_json::json!({"type":"session_meta","payload":{"id":x,"cwd":root}})
        ),
    )
    .unwrap();
    let ids = || {
        find(&root, &[], true)
            .entries
            .into_iter()
            .map(|e| e.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(), [x]);
    let compressed = file.with_extension("jsonl.zst");
    let original = fs::read(&file).unwrap();
    let encoded = zstd::encode_all(&original[..], 1).unwrap();
    fs::write(&compressed, &encoded).unwrap();
    assert_eq!(ids(), [x]);
    assert_eq!(rollout(&root, x).as_ref(), Some(&file));
    fs::remove_file(&file).unwrap();
    assert_eq!(ids(), [x]);
    assert_eq!(rollout(&root, x).as_ref(), Some(&compressed));
    assert!(rollout(&other, x).is_none());
    assert_eq!(fs::read(&compressed).unwrap(), encoded);
    fs::write(&compressed, &encoded[..encoded.len() / 2]).unwrap();
    assert!(rollout(&root, x).is_none());
    fs::write(&file, &original).unwrap();
    let wrong = String::from_utf8(original)
        .unwrap()
        .replace(root.to_str().unwrap(), other.to_str().unwrap());
    fs::write(&compressed, zstd::encode_all(wrong.as_bytes(), 1).unwrap()).unwrap();
    assert!(rollout(&root, x).is_none());
    assert!(ids().is_empty());
    fs::remove_file(compressed).unwrap();
    let duplicate = folder.join(format!("rollout-duplicate-{x}.jsonl"));
    fs::copy(&file, &duplicate).unwrap();
    let ambiguous = find(&root, &[], true);
    assert!(ambiguous.partial && ambiguous.entries.is_empty());
    fs::remove_file(duplicate).unwrap();
    let state = profile.join("state_5.sqlite");
    let history = profile.join("thread_history_1.sqlite");
    let sql = |db: &Path, stmt: &str| {
        assert!(
            Command::new("/usr/bin/sqlite3")
                .arg(db)
                .arg(stmt)
                .status()
                .unwrap()
                .success()
        )
    };
    sql(&state,&format!("create table threads(id text primary key,cwd text,source text,archived integer,history_mode text,updated_at_ms integer, name text, extra text);
    insert into threads values ('{x}','{}','cli',0,'paginated',100,null,null),('{y}','{}','vscode',0,'paginated',200,'Y',null),('{z}','{}','vscode',0,'paginated',300,null,null);",root.display(),root.display(),other.display()));
    sql(&history,&format!("create table thread_turns(thread_id text,first_user_item_id text,primary key(thread_id,first_user_item_id));
    insert into thread_turns values ('{x}','a'),('{y}','b'),('{z}','c');"));
    let snapshot = || {
        let mut files = std::collections::BTreeMap::new();
        walk(&profile, 0, &mut |p| {
            files.insert(p.to_owned(), (fs::metadata(p)?.modified()?, fs::read(p)?));
            Ok(())
        })
        .unwrap();
        files
    };
    let before = snapshot();
    assert_eq!(ids(), [y, x]);
    let found = find(&root, &[], true);
    let first = &found.entries[0];
    let second = &found.entries[1];
    let choose = |entry: &Missing, auto: bool| {
        selected(
            &root,
            &[],
            Agent::Codex,
            &entry.cwd,
            &entry.id,
            &entry.source,
            Some(&entry.file_key),
            auto,
        )
    };
    assert!(choose(first, true).is_err());
    assert!(choose(second, true).is_err());
    assert!(matches!(
        codex_source(&root, y),
        Some(Source::Database { .. })
    ));
    assert_eq!(before, snapshot());
    let journal = profile.join("state_5.sqlite-journal");
    fs::write(&journal, b"pending").unwrap();
    assert!(find(&root, &[], true).partial);
    fs::remove_file(journal).unwrap();
    let damaged = profile.join("turns.good");
    fs::rename(&history, &damaged).unwrap();
    fs::write(&history, b"invalid").unwrap();
    assert!(find(&root, &[], true).partial);
    fs::rename(&damaged, &history).unwrap();
    assert!(!record_path(&root, Agent::Codex).unwrap().exists());
    sql(
        &state,
        &format!("update threads set archived=1 where id='{x}';"),
    );
    assert_eq!(ids(), [y]);
    assert!(choose(second, false).is_err());
    // Keep a writer open so the newest committed state exists only in WAL.
    {
        use std::io::{BufRead, Write};
        use std::process::Stdio;
        let mut writer = Command::new("/usr/bin/sqlite3")
            .arg(&state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = writer.stdin.take().unwrap();
        writeln!(
            input,
            "pragma journal_mode=wal;update threads set archived=1 where id='{y}';select 42;"
        )
        .unwrap();
        let mut lines = BufReader::new(writer.stdout.take().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "wal");
        assert_eq!(lines.next().unwrap().unwrap(), "42");
        let before = snapshot();
        let results = find(&root, &[], true);
        assert!(!results.partial && results.entries.is_empty());
        assert_eq!(before, snapshot());
        drop(input);
        assert!(writer.wait().unwrap().success());
    }
    sql(
        &state,
        &format!("update threads set archived=0,source='subagent' where id='{y}'"),
    );
    assert!(ids().is_empty());
    sql(
        &state,
        &format!("update threads set source='cli' where id='{y}'"),
    );
    let future = profile.join("state_6.sqlite");
    fs::write(&future, b"unknown").unwrap();
    assert!(find(&root, &[], true).partial);
    fs::remove_file(future).unwrap();
    assert!(!find(&root, &[], true).partial);
    sql(
        &state,
        &format!("update threads set history_mode='future' where id='{y}'"),
    );
    let unknown = find(&root, &[], true);
    assert!(unknown.partial && unknown.entries.is_empty());
    sql(
        &state,
        &format!("update threads set history_mode='paginated' where id='{y}'"),
    );
    let child = root.join("child");
    fs::create_dir(&child).unwrap();
    sql(
        &state,
        &format!(
            "update threads set cwd='{}' where id='{y}'",
            child.display()
        ),
    );
    assert!(find(&root, &[child], true).entries.is_empty());
    assert_eq!(ids(), [y]);
    sql(&history, "delete from thread_turns;");
    assert!(ids().is_empty());
    sql(&state, "alter table threads drop column source;");
    assert!(find(&root, &[], true).partial);
}
