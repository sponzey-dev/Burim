#[path = "work_review/evidence.rs"]
mod evidence;
use super::*;
use crate::i18n::{Message, Text};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    time::SystemTime,
};

// Keep clean Git blobs by object id. Bound the transient contents for every
// other file. A missing baseline must never turn into an invented addition.
const CAP: usize = 32 * 1024 * 1024;
#[derive(PartialEq)]
enum Version {
    Blob(git2::Oid),
    Bytes(Vec<u8>),
    Unknown(Option<(u64, SystemTime)>),
}
#[derive(Default)]
pub(crate) struct Snapshot {
    start: i64,
    cursors: evidence::Cursors,
    files: BTreeMap<String, Version>,
    partial: bool,
    incomplete: bool,
    bytes: usize,
}

fn snapshot(root: &Path) -> Snapshot {
    let mut s = Snapshot::default();
    let start = SystemTime::now();
    let repo = discover(root).unwrap_or_else(|_| {
        s.incomplete = true;
        None
    });
    let mut paths = BTreeSet::new();
    let mut clean = BTreeMap::new();
    if let Some(repo) = repo.as_ref() {
        let git = || -> Option<(BTreeMap<String, git2::Oid>, BTreeSet<String>)> {
            let base = repo.workdir()?;
            let mut blobs = BTreeMap::new();
            let mut dirty = BTreeSet::new();
            for row in repo.index().ok()?.iter() {
                let path = base.join(std::str::from_utf8(&row.path).ok()?);
                if let Ok(rel) = path.strip_prefix(root) {
                    if !matches!(row.mode, 0o100644 | 0o100755) {
                        continue;
                    }
                    blobs.insert(rel.to_str()?.to_string(), row.id);
                }
            }
            let mut opt = StatusOptions::new();
            opt.include_untracked(true)
                .recurse_untracked_dirs(true)
                .include_ignored(false)
                .include_unreadable(true)
                .update_index(false);
            for row in repo.statuses(Some(&mut opt)).ok()?.iter() {
                if let Some(delta) = row.index_to_workdir() {
                    for file in [delta.old_file(), delta.new_file()] {
                        if let Some(path) = file.path() {
                            if let Ok(rel) = base.join(path).strip_prefix(root) {
                                let key = rel.to_str()?.to_string();
                                blobs.remove(&key);
                                if !row.status().contains(git2::Status::WT_DELETED) {
                                    dirty.insert(key);
                                }
                            }
                        }
                    }
                }
            }
            Some((blobs, dirty))
        };
        if let Some((tracked, modified)) = git() {
            clean = tracked;
            paths = modified;
        } else {
            s.incomplete = true;
        }
    }
    if repo.is_none() || s.incomplete {
        let mut pending = vec![root.to_owned()];
        while let Some(dir) = pending.pop() {
            if dir.canonicalize().as_ref().ok() != Some(&dir) {
                s.incomplete = true;
                continue;
            }
            let Ok(entries) = fs::read_dir(dir) else {
                s.incomplete = true;
                continue;
            };
            for entry in entries {
                let Ok(e) = entry else {
                    s.incomplete = true;
                    continue;
                };
                let Ok(kind) = e.file_type() else {
                    s.incomplete = true;
                    continue;
                };
                let path = e.path();
                if kind.is_dir() {
                    if !matches!(
                        e.file_name().to_str(),
                        Some(".git" | "node_modules" | "target" | ".build")
                    ) {
                        pending.push(path);
                    } else if e.file_name() != ".git" {
                        s.partial = true;
                    }
                } else if kind.is_file() {
                    if let Some(rel) = path.strip_prefix(root).ok().and_then(Path::to_str) {
                        paths.insert(rel.to_string());
                    } else {
                        s.incomplete = true;
                    }
                }
                if paths.len() >= MAX_LINES {
                    s.incomplete = true;
                    pending.clear();
                    break;
                }
            }
        }
    }
    for (name, id) in clean {
        s.files.insert(name, Version::Blob(id));
    }
    for name in paths {
        let version = (|| {
            let path = Path::new(&name);
            let full = root.join(path);
            let meta = full.symlink_metadata().ok()?;
            if !meta.is_file()
                || meta.len() > (CAP - s.bytes) as u64
                || meta.modified().ok()? > start
            {
                return None;
            }
            let data = disk(root, path).ok()?;
            if data.len() > CAP - s.bytes || full.metadata().ok()?.modified().ok()? > start {
                return None;
            }
            s.bytes += data.len();
            Some(Version::Bytes(data))
        })()
        .unwrap_or_else(|| {
            s.partial = true;
            let info = root
                .join(&name)
                .symlink_metadata()
                .ok()
                .and_then(|m| Some((m.len(), m.modified().ok()?)));
            Version::Unknown(info)
        });
        s.files.insert(name, version);
    }
    s
}

#[derive(Serialize, Default)]
pub(crate) struct ResultSet {
    partial: bool,
    files: Vec<Change>,
}
#[derive(Serialize)]
struct Change {
    participants: Vec<evidence::Participant>,
    path: String,
    status: &'static str,
    plus: usize,
    minus: usize,
    diff: Option<Comparison>,
    reason: &'static str,
}

fn changes(root: &Path, before: &Snapshot, after: &Snapshot) -> ResultSet {
    let incomplete = before.incomplete || after.incomplete;
    let mut result = ResultSet {
        partial: incomplete || before.partial || after.partial,
        files: Vec::new(),
    };
    let repo = discover(root).ok().flatten();
    let read = |version: Option<&Version>| -> Option<Vec<u8>> {
        match version {
            None if !incomplete => Some(Vec::new()),
            Some(Version::Bytes(b)) => Some(b.clone()),
            Some(Version::Blob(id)) => {
                let repo = repo.as_ref()?;
                if repo.odb().ok()?.read_header(*id).ok()?.0 > MAX_BYTES {
                    return None;
                }
                Some(repo.find_blob(*id).ok()?.content().to_vec())
            }
            _ => None,
        }
    };
    let mut bytes = 0;
    let mut lines = 0;
    for path in before
        .files
        .keys()
        .chain(after.files.keys())
        .collect::<BTreeSet<_>>()
    {
        let old = before.files.get(path);
        let new = after.files.get(path);
        if old == new {
            continue;
        }
        let status = if matches!(old, Some(Version::Unknown(_)))
            || matches!(new, Some(Version::Unknown(_)))
            || incomplete && (old.is_none() || new.is_none())
        {
            "unreadable"
        } else if old.is_none() {
            "added"
        } else if new.is_none() {
            "deleted"
        } else {
            "modified"
        };
        let mut entry = Change {
            participants: Vec::new(),
            path: path.clone(),
            status,
            plus: 0,
            minus: 0,
            diff: None,
            reason: "review.unavailable",
        };
        if let (Some(a), Some(b)) = (read(old), read(new)) {
            if a == b && status == "modified" {
                continue;
            }
            let valid = |data: &[u8]| {
                std::str::from_utf8(data).is_ok_and(|t| editor::document::validate_text(t).is_ok())
            };
            if !valid(&a) || !valid(&b) {
                entry.reason = "git.binary";
            } else if bytes + a.len() + b.len() > CAP {
                entry.reason = "git.large";
            } else {
                let base = new.and_then(|_| std::str::from_utf8(&b).ok().map(editor::digest));
                match compare_buffers(&a, &b, base) {
                    Err("large") => entry.reason = "git.large",
                    Err(_) => entry.reason = "git.unreadable",
                    Ok(cmp) if lines + cmp.lines.len() > MAX_LINES => entry.reason = "git.large",
                    Ok(cmp) => {
                        bytes += a.len() + b.len();
                        lines += cmp.lines.len();
                        entry.plus = cmp.lines.iter().filter(|l| l.old.is_none()).count();
                        entry.minus = cmp.lines.iter().filter(|l| l.new.is_none()).count();
                        entry.diff = Some(cmp);
                    }
                }
            }
        }
        if entry.diff.is_none() {
            if [old, new].into_iter().any(|v| matches!(v, Some(Version::Unknown(Some((size, _)))) if *size > MAX_BYTES as u64)) {
                entry.reason = "git.large";
            }
            result.partial = true;
        }
        result.files.push(entry);
    }
    result
}

#[tauri::command]
pub(crate) async fn work_interval(
    window: tauri::Window,
    desktop: tauri::State<'_, Desktop>,
    id: u32,
    key: u32,
    action: String,
) -> Result<ResultSet, Text> {
    let invalid = || Message::new("git.failed");
    if window.label() != "main" {
        return Err(invalid().into());
    }
    let boundary = chrono::Utc::now().timestamp_millis();
    let (root, previous, live, projects, generation) = {
        let mut spaces = desktop.workspaces.lock().map_err(crate::message)?;
        let generation = spaces.review_generation;
        let projects = spaces
            .folders
            .values()
            .map(|w| w.path.clone())
            .collect::<Vec<_>>();
        let w = spaces.folder_mut(id)?;
        let previous = match action.as_str() {
            "start" if w.intervals.len() < 8 && !w.intervals.contains_key(&key) => None,
            "read" => Some(w.intervals.get(&key).ok_or_else(invalid)?.clone()),
            "finish" => Some(w.intervals.remove(&key).ok_or_else(invalid)?),
            _ => return Err(invalid().into()),
        };
        (
            w.path.clone(),
            previous,
            evidence::live(&desktop, w),
            projects,
            generation,
        )
    };
    let (state, mut result, observed) = tauri::async_runtime::spawn_blocking(move || {
        if let Some(old) = previous {
            let mut result = changes(&root, &old, &snapshot(&root));
            evidence::collect(&mut result, &root, &projects, &old, &live, boundary);
            (None, result, live)
        } else {
            let cursors = evidence::mark(&root, &projects, live);
            let mut current = snapshot(&root);
            current.start = boundary;
            current.cursors = cursors;
            let partial = current.partial || current.incomplete;
            (
                Some(current),
                ResultSet {
                    partial,
                    files: vec![],
                },
                Default::default(),
            )
        }
    })
    .await
    .map_err(crate::message)?;
    let mut spaces = desktop.workspaces.lock().map_err(crate::message)?;
    if generation != spaces.review_generation {
        return Err(invalid().into());
    }
    let w = spaces.folder_mut(id)?;
    if let Some(state) = state {
        if w.intervals.len() >= 8 || w.intervals.contains_key(&key) {
            return Err(invalid().into());
        }
        w.intervals.insert(key, std::sync::Arc::new(state));
    } else if result.files.iter().any(|f| !f.participants.is_empty()) {
        let current = evidence::live(&desktop, w);
        for file in &mut result.files {
            file.participants.retain(|p| {
                current
                    .get(&p.terminal)
                    .is_some_and(|s| observed.get(&p.terminal) == Some(s))
            });
        }
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlapping_comparisons_keep_separate_baselines_without_writing_the_index() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = Repository::init(&root).unwrap();
        let mut index = repo.index().unwrap();
        let file = root.join("one");
        fs::write(&file, "staged\n").unwrap();
        index.add_path(Path::new("one")).unwrap();
        index.write().unwrap();
        let index_bytes = fs::read(repo.path().join("index")).unwrap();
        let first = snapshot(&root);
        fs::write(&file, "unsaved on disk\n").unwrap();
        let second = snapshot(&root);
        fs::write(&file, "finished\n").unwrap();
        let end = snapshot(&root);
        for (base, expected) in [(&first, "staged"), (&second, "unsaved on disk")] {
            let result = changes(&root, base, &end);
            assert_eq!(result.files.len(), 1);
            let lines = &result.files[0].diff.as_ref().unwrap().lines;
            assert_eq!(lines[0].text, expected);
            assert_eq!(lines[1].text, "finished");
        }
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index_bytes);
        assert_eq!(fs::read(&file).unwrap(), b"finished\n");
    }

    #[test]
    fn large_workspace_releases_baseline_and_detects_changes_beyond_recent_history() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let content = "a".repeat(1024);
        for n in 0..4096 {
            fs::write(root.join(n.to_string()), &content).unwrap();
        }
        let begin = std::time::Instant::now();
        let start = std::sync::Arc::new(snapshot(&root));
        eprintln!(
            "baseline paths={} bytes={} elapsed={:?}",
            start.files.len(),
            start.bytes,
            begin.elapsed()
        );
        assert_eq!(start.bytes, 4096 * 1024);
        let weak = std::sync::Arc::downgrade(&start);
        for n in 0..120 {
            fs::write(root.join(n.to_string()), "b").unwrap();
        }
        let result = changes(&root, &start, &snapshot(&root));
        drop(start);
        assert!(weak.upgrade().is_none());
        assert!(!result.partial);
        assert_eq!(result.files.len(), 120);
    }

    #[test]
    fn compare_interval() {
        for git in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let write = |path: &str, data: &str| std::fs::write(root.join(path), data).unwrap();
            write("a", "initial\nold\nkeep\n");
            write("deleted", "d\n");
            write("undo", "u\n");
            if git {
                let repo = git2::Repository::init(&root).unwrap();
                let mut index = repo.index().unwrap();
                for path in ["a", "deleted", "undo"] {
                    index.add_path(Path::new(path)).unwrap();
                }
                index.write().unwrap();
            }
            write("a", "prior\nold\nkeep\n");
            for i in 0..256 {
                write(&format!("file-{i}"), "hello\n");
            }
            let now = std::time::Instant::now();
            let start = snapshot(&root);
            eprintln!(
                "git={git} paths={} bytes={} elapsed={:?}",
                start.files.len(),
                start.bytes,
                now.elapsed()
            );
            write("a", "prior\nnew\nkeep\nadd\n");
            write("new", "1\n2\n");
            std::fs::remove_file(root.join("deleted")).unwrap();
            write("undo", "x\n");
            write("undo", "u\n");
            let end = snapshot(&root);
            write("a", "later\n");
            let result = changes(&root, &start, &end);
            assert!(!result.partial);
            assert_eq!(result.files.len(), 3);
            assert_eq!(result.files.iter().map(|f| f.plus).sum::<usize>(), 4);
            assert_eq!(result.files.iter().map(|f| f.minus).sum::<usize>(), 2);
            let large = root.join("large");
            std::fs::File::create(&large)
                .unwrap()
                .set_len((MAX_BYTES + 1) as u64)
                .unwrap();
            let prior = snapshot(&root);
            std::fs::File::create(&large)
                .unwrap()
                .set_len((MAX_BYTES + 2) as u64)
                .unwrap();
            let unavailable = changes(&root, &prior, &snapshot(&root));
            assert!(
                unavailable.partial
                    && unavailable
                        .files
                        .iter()
                        .any(|e| e.path == "large" && e.diff.is_none())
            );
            write("binary", "a\0b");
            assert!(changes(&root, &end, &snapshot(&root)).partial);
        }
    }
}

#[cfg(test)]
mod participation_tests {
    use super::*;
    use crate::agent_launch::Agent;
    use serde_json::json;

    #[test]
    fn overlapping_writes_only_credit_successful_in_scope_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let files = ["one", "shared", "external"];
        let mut result = changes(&root, &snapshot(&root), &{
            for name in files {
                fs::write(root.join(name), "change").unwrap();
            }
            snapshot(&root)
        });
        let change = |name: &str, thread: &str, status: &str, ms: i64| {
            json!({
            "type":"event_msg","payload":{"type":"item_completed","thread_id":thread,"turn_id":"turn",
                "completed_at_ms":ms,"item":{"type":"FileChange","status":status,"id":"call",
                "changes":{(root.join(name).to_str().unwrap()):{"type":"add"}}}}
        }).to_string()
        };
        let rows = [
            change("one", "x", "completed", 11),
            change("shared", "x", "completed", 13),
            change("shared", "x", "completed", 13),
            change("external", "x", "failed", 13),
            change("external", "y", "completed", 13),
            change("external", "x", "completed", 9),
            change("external", "x", "completed", 16),
            change("../external", "x", "completed", 14),
        ]
        .join("\n")
            + "\n";
        let paths = evidence::writes(rows.as_bytes(), Agent::Codex, "x", &root, 10, 15);
        assert_eq!(paths.len(), 2);
        assert_eq!(
            evidence::writes(rows.as_bytes(), Agent::Codex, "x", &root, 12, 15).len(),
            1
        );
        let claude = |file: &str, side: bool| {
            json!({
            "type":"user","sessionId":"y","isSidechain":side,"cwd":root,"timestamp":"1970-01-01T00:00:00.014Z",
            "toolResultWriteKind":"create","promptId":"prompt","sourceToolAssistantUUID":"tool",
            "toolUseResult":{"type":"create","userModified":false,"filePath":root.join(file)}
        }).to_string()
        };
        let records = format!(
            "{}\n{}\n{}\n",
            claude("shared", false),
            claude("external", true),
            claude("external", false).replace("create", "failed")
        );
        let others = evidence::writes(records.as_bytes(), Agent::Claude, "y", &root, 10, 15);
        assert_eq!(others.len(), 1);
        for (number, agent, paths) in [(1, Agent::Codex, paths), (2, Agent::Claude, others)] {
            evidence::attach(
                &mut result,
                &root,
                &paths,
                evidence::Participant {
                    terminal: number,
                    number,
                    agent: agent.label(),
                    name: Some("same".into()),
                },
            );
        }
        assert_eq!(
            result
                .files
                .iter()
                .map(|c| (c.path.as_str(), c.participants.len()))
                .collect::<Vec<_>>(),
            [("external", 0), ("one", 1), ("shared", 2)]
        );
    }
}
