//! Keep only a cursor into each verified local transcript. A disk difference
//! alone says nothing about which task wrote the file.
use super::ResultSet;
use crate::{
    Desktop, Workspace,
    agent_launch::{Agent, Conversation},
    codex_history::Source,
    codex_resume::Owner,
    codex_title,
    conversation_recovery::{belongs, codex_source, file_key, matches_source},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Serialize)]
pub(super) struct Participant {
    #[serde(skip)]
    pub(super) terminal: u32,
    pub(super) number: u32,
    pub(super) agent: &'static str,
    pub(super) name: Option<String>,
}

#[derive(PartialEq)]
pub(super) struct Session {
    agent: Agent,
    id: String,
    cwd: PathBuf,
    owner: Owner,
    revision: u64,
    number: u32,
    transcript: Option<PathBuf>,
}
pub(super) type Sessions = BTreeMap<u32, Session>;

pub(super) fn live(desktop: &Desktop, workspace: &Workspace) -> Sessions {
    let Ok(runtime) = desktop.agent_launch.lock() else {
        return Sessions::new();
    };
    workspace
        .shells
        .iter()
        .filter_map(|(&terminal, shell)| {
            let (agent, cwd, id) = shell.agent.as_ref()?.conversation.as_ref()?;
            let (owner, revision, transcript) = match agent {
                Agent::Codex => {
                    let current = shell.resume.reported(shell.pty.as_ref())?;
                    if !current.same_profile()
                        || current.cwd() != cwd
                        || current.id.as_ref() != Some(id)
                    {
                        return None;
                    }
                    (
                        shell.resume.owner()?.clone(),
                        shell.resume.generation(),
                        None,
                    )
                }
                Agent::Claude => {
                    let current = runtime
                        .as_ref()?
                        .live_claude(terminal, shell.pty.as_ref())?;
                    if current.cwd != *cwd || current.session_id != *id {
                        return None;
                    }
                    (current.owner, 0, Some(current.transcript_path))
                }
            };
            Some((
                terminal,
                Session {
                    agent: *agent,
                    id: id.clone(),
                    cwd: cwd.clone(),
                    owner,
                    revision,
                    number: shell.number,
                    transcript,
                },
            ))
        })
        .collect()
}

pub(super) struct Cursor {
    session: Session,
    path: PathBuf,
    identity: String,
    offset: u64,
}
pub(super) type Cursors = BTreeMap<u32, Cursor>;

pub(super) fn mark(root: &Path, projects: &[PathBuf], live: Sessions) -> Cursors {
    live.into_iter()
        .filter_map(|(terminal, session)| {
            if !belongs(root, &session.cwd, projects) {
                return None;
            }
            let path = match &session.transcript {
                // A fresh Claude transcript initially contains only the route record.
                // Check the live path now, then verify the session header before reading edits.
                Some(p) => {
                    crate::agent_launch::claude_transcript(&crate::agent_launch::ClaudeSession {
                        install: None,
                        session_id: session.id.clone(),
                        cwd: session.cwd.clone(),
                        transcript_path: p.clone(),
                    })?
                }
                None => match codex_source(&session.cwd, &session.id)? {
                    Source::File(p) if p.extension()? == "jsonl" => p,
                    _ => return None,
                },
            };
            let identity = file_key(&path).ok()?;
            let offset = fs::metadata(&path).ok()?.len();
            Some((
                terminal,
                Cursor {
                    session,
                    path,
                    identity,
                    offset,
                },
            ))
        })
        .collect()
}

// Never deserialize message bodies, tool arguments, patch contents or command output.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Event>,
    session_id: Option<String>,
    cwd: Option<PathBuf>,
    is_sidechain: Option<bool>,
    timestamp: Option<String>,
    prompt_id: Option<String>,
    #[serde(rename = "sourceToolAssistantUUID")]
    assistant: Option<String>,
    tool_use_result: Option<Write>,
    tool_result_write_kind: Option<String>,
}
#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    thread_id: String,
    turn_id: String,
    completed_at_ms: i64,
    item: Item,
}
#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    status: String,
    changes: BTreeMap<PathBuf, Edit>,
}
#[derive(Deserialize)]
struct Edit {
    #[serde(rename = "type")]
    kind: String,
    move_path: Option<PathBuf>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Write {
    #[serde(rename = "type")]
    kind: Option<String>,
    file_path: PathBuf,
    user_modified: bool,
    structured_patch: Option<Vec<serde::de::IgnoredAny>>,
}

pub(super) fn writes(
    bytes: &[u8],
    agent: Agent,
    id: &str,
    cwd: &Path,
    start: i64,
    end: i64,
) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    let mut add = |p: PathBuf| {
        if p.is_absolute() && !p.components().any(|c| c == Component::ParentDir) {
            paths.insert(p);
        }
    };
    let inside = |time| start < time && time <= end;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if !line.ends_with(b"\n") {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Record>(line) else {
            continue;
        };
        match agent {
            Agent::Codex if row.kind == "event_msg" => {
                let Some(e) = row.payload else { continue };
                if e.kind != "item_completed"
                    || e.thread_id != id
                    || e.turn_id.is_empty()
                    || !inside(e.completed_at_ms)
                    || e.item.kind != "FileChange"
                    || e.item.status != "completed"
                    || e.item.id.is_empty()
                {
                    continue;
                }
                for (path, edit) in e.item.changes {
                    if matches!(edit.kind.as_str(), "add" | "delete" | "update") {
                        add(path);
                        if let Some(target) = edit.move_path {
                            add(target)
                        }
                    }
                }
            }
            Agent::Claude
                if row.kind == "user"
                    && row.session_id.as_deref() == Some(id)
                    && row.cwd.as_deref() == Some(cwd)
                    && row.is_sidechain == Some(false)
                    && row.prompt_id.is_some_and(|v| !v.is_empty())
                    && row.assistant.is_some_and(|v| !v.is_empty()) =>
            {
                let Some(time) = row
                    .timestamp
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
                else {
                    continue;
                };
                let Some(write) = row.tool_use_result else {
                    continue;
                };
                let created = row.tool_result_write_kind.as_deref() == Some("create")
                    && write.kind.as_deref() == Some("create");
                let edited = matches!(write.kind.as_deref(), None | Some("update"))
                    && write.structured_patch.is_some_and(|h| !h.is_empty());
                if inside(time.timestamp_millis()) && !write.user_modified && (created || edited) {
                    add(write.file_path);
                }
            }
            _ => {}
        }
    }
    paths
}

impl Cursor {
    fn read(&self, start: i64, end: i64) -> Option<BTreeSet<PathBuf>> {
        let s = &self.session;
        if !matches_source(&self.path, s.agent, &s.cwd, &s.id) {
            return None;
        }
        let mut file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&self.path)
            .ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || format!("{}-{}", meta.dev(), meta.ino()) != self.identity {
            return None;
        }
        // Bound a review read independently of the lifetime of the conversation.
        let size = meta.len().checked_sub(self.offset)?;
        if size == 0 || size > super::CAP as u64 {
            return None;
        }
        file.seek(SeekFrom::Start(self.offset)).ok()?;
        let mut bytes = Vec::new();
        file.take(size).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 != size || file_key(&self.path).ok()? != self.identity {
            return None;
        }
        Some(writes(&bytes, s.agent, &s.id, &s.cwd, start, end))
    }
}

pub(super) fn attach(
    result: &mut ResultSet,
    root: &Path,
    paths: &BTreeSet<PathBuf>,
    participant: Participant,
) {
    for change in &mut result.files {
        if paths.contains(&root.join(&change.path)) {
            change.participants.push(participant.clone());
        }
    }
}

pub(super) fn collect(
    result: &mut ResultSet,
    root: &Path,
    projects: &[PathBuf],
    before: &super::Snapshot,
    live: &Sessions,
    end: i64,
) {
    if result.files.is_empty() || before.cursors.is_empty() {
        return;
    }
    let titles = codex_title::titles();
    let mut seen = HashSet::new();
    for (&terminal, cursor) in &before.cursors {
        let s = &cursor.session;
        if live.get(&terminal) != Some(s) || !belongs(root, &s.cwd, projects) {
            continue;
        }
        let Some(paths) = cursor.read(before.start, end) else {
            continue;
        };
        if paths.is_empty() || !seen.insert((s.agent, &s.id)) {
            continue;
        }
        let name =
            Conversation::label(root, &s.cwd, s.agent, &s.id, &titles).and_then(|label| label.name);
        attach(
            result,
            root,
            &paths,
            Participant {
                terminal,
                number: s.number,
                agent: s.agent.label(),
                name,
            },
        );
    }
}
