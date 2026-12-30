use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::i18n::Message;
use crate::{ShellExit, Text, Workspaces, codex_resume::Resume, message, skills::Repository};

const VERSION: u32 = 1;

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Session {
    version: u32,
    selected: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<serde_json::Value>,
    workspaces: Vec<Workspace>,
    #[serde(default)]
    recovered: Vec<RecoveredDraft>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Workspace {
    path: PathBuf,
    #[serde(
        default,
        rename = "agentsCollapsed",
        deserialize_with = "read_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    agents_collapsed: bool,
    #[serde(
        default,
        rename = "searchPinned",
        deserialize_with = "read_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    search_pinned: bool,
    active: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<serde_json::Value>,
    tabs: Vec<Tab>,
}

fn read_flag<'de, D: serde::Deserializer<'de>>(input: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(input)? == true)
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Tab {
    Terminal {
        number: u32,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_tab_name"
        )]
        name: Option<String>,
        #[serde(
            default,
            rename = "codexDraft",
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_tab_name"
        )]
        codex_draft: Option<String>,
        #[serde(
            default,
            rename = "nameDraft",
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_name_draft"
        )]
        name_draft: Option<NameDraft>,
        #[serde(default, skip_serializing)]
        terminal: Option<u32>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_resume"
        )]
        codex: Option<Resume>,
    },
    Editor {
        path: PathBuf,
        draft: Option<Draft>,
    },
}

#[derive(Debug, Deserialize, Serialize)]
struct NameDraft {
    agent: String,
    id: Option<String>,
    value: String,
}

fn read_name_draft<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<NameDraft>, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(serde_json::from_value::<NameDraft>(value).ok().filter(|d| {
        matches!(d.agent.as_str(), "Codex" | "Claude Code")
            && d.id.as_deref().is_none_or(crate::codex_resume::session_id)
            && !d.value.trim().is_empty()
    }))
}

fn read_tab_name<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(value
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned))
}

fn read_resume<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Resume>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(input)?).ok())
}

impl Workspace {
    fn remove_exited_shells(&mut self, exited: impl Fn(u32) -> bool) {
        let mut index = 0;
        let mut removed_before_active = 0;
        let count = self.tabs.len();
        self.tabs.retain(|tab| {
            let closed = matches!(tab, Tab::Terminal { terminal: Some(id), .. } if exited(*id));
            if closed && self.active.is_some_and(|active| index < active) {
                removed_before_active += 1;
            }
            index += 1;
            !closed
        });
        if self.tabs.len() != count {
            self.active = self
                .active
                .zip(self.tabs.len().checked_sub(1))
                .map(|(active, last)| active.saturating_sub(removed_before_active).min(last));
        }
    }
}

impl Session {
    pub(super) fn reconcile_named_tabs(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        for workspace in &self.workspaces {
            for tab in &workspace.tabs {
                if let Tab::Terminal { codex: Some(r), .. } = tab
                    && let Some(id) = &r.id
                {
                    seen.insert(id.clone());
                }
            }
        }
        for workspace in &mut self.workspaces {
            let mut terminals = workspace
                .tabs
                .iter_mut()
                .filter(|tab| matches!(tab, Tab::Terminal { .. }));
            let Some(Tab::Terminal {
                codex: Some(resume),
                codex_draft: Some(name),
                ..
            }) = terminals.next()
            else {
                continue;
            };
            if terminals.next().is_none()
                && let Some(saved) = resume.matching_saved_tab(&workspace.path, name)
                && let Some(id) = &saved.id
                && seen.insert(id.clone())
            {
                *resume = saved;
            }
        }
    }

    pub(super) fn capture_codex(&mut self, workspaces: &Workspaces) {
        let mut seen = std::collections::BTreeSet::new();
        let mut pending = Vec::new();
        for workspace in &mut self.workspaces {
            let live = workspaces
                .folders
                .values()
                .find(|folder| folder.path == workspace.path);
            workspace.remove_exited_shells(|id| {
                live.and_then(|folder| folder.shells.get(&id))
                    .is_some_and(|shell| matches!(shell.exit, ShellExit::Exited))
            });
            for tab in &mut workspace.tabs {
                let Tab::Terminal {
                    terminal, codex, ..
                } = tab
                else {
                    continue;
                };
                let shell = terminal.take().and_then(|id| live?.shells.get(&id));
                *codex = shell
                    .and_then(|shell| shell.resume.current(shell.pty.as_ref(), &workspace.path));
                if let Some(id) = codex.as_ref().and_then(|resume| resume.id.as_ref()) {
                    if !seen.insert(id.clone()) {
                        *codex = None;
                    }
                } else if let Some(saved) = shell.and_then(|shell| shell.pending_codex.as_ref()) {
                    pending.push((codex, saved));
                }
            }
        }
        // A conversation already open in another tab takes precedence over a pending link.
        for (tab, resume) in pending {
            if resume.id.as_ref().is_some_and(|id| seen.insert(id.clone())) {
                *tab = Some(resume.clone());
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct RecoveredDraft {
    path: PathBuf,
    draft: Draft,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Draft {
    pub base: String,
    pub target: PathBuf,
    pub text: String,
    selection_start: usize,
    selection_end: usize,
}

fn location() -> Result<PathBuf, Text> {
    Ok(Repository::skills_home()?.join("Library/Application Support/Burim/workspace-session.json"))
}

fn read(path: &Path) -> io::Result<Option<Session>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let session: Session = serde_json::from_slice(&bytes)?;
    if session.version != VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unsupported workspace record version",
        ));
    }
    Ok(Some(session))
}

fn write(path: &Path, session: &Session) -> io::Result<()> {
    let directory = path.parent().expect("workspace record parent");
    fs::create_dir_all(directory)?;
    let mut next = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(&mut next, session)?;
    next.write_all(b"\n")?;
    next.as_file().sync_all()?;
    next.persist(path)?;
    Ok(())
}

#[tauri::command]
pub(super) fn load_workspace_session(drafts_only: Option<bool>) -> Result<Option<Session>, Text> {
    read(&location()?)
        .map(|session| {
            session.map(|mut session| {
                if drafts_only == Some(true) {
                    for workspace in &mut session.workspaces {
                        workspace.tabs.retain(|tab| matches!(tab, Tab::Editor { draft: Some(_), .. }));
                    }
                } else {
                    session.reconcile_named_tabs();
                }
                session
            })
        })
        .map_err(|error| {
            Message::new("workspace_restore.read_failed")
                .with_text("detail", message(error))
                .into()
        })
}

// A second window may have replaced the normal session since launch. Serialize
// the read/modify/write with normal quits and compare the original draft.
pub(super) fn session_lock(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::create_dir_all(path.parent().unwrap())?;
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn retire(file: &Path, root: &Path, relative: &Path, old: &Draft) -> io::Result<()> {
    let _guard = session_lock(file)?;
    let Some(mut session) = read(file)? else {
        return Ok(());
    };
    for space in &mut session.workspaces {
        if space.path != root {
            continue;
        }
        for tab in &mut space.tabs {
            if let Tab::Editor { path, draft } = tab
                && path == relative
                && draft.as_ref() == Some(old)
            {
                *draft = None;
                return write(file, &session);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub(super) fn retire_kept_draft(root: PathBuf, relative: PathBuf, old: Draft) -> Result<(), Text> {
    retire(&location()?, &root, &relative, &old).map_err(message)
}

pub(super) fn save(session: &Session) -> Result<(), Text> {
    let path = location()?;
    let _guard = session_lock(&path).map_err(message)?;
    write(&path, session).map_err(|error| {
        Message::new("workspace_restore.write_failed")
            .with_text("detail", message(error))
            .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_names_stay_with_the_original_agent_and_conversation() {
        for agent in ["Codex", "Claude Code"] {
            let draft = serde_json::json!({"agent":agent,"id":"019b1c60-8fb6-7520-8f49-5a970cebce51","value":"초안"});
            let mut tab = serde_json::json!({"kind":"terminal","number":1,"nameDraft":draft});
            let round_trip =
                |tab| serde_json::to_value(serde_json::from_value::<Tab>(tab).unwrap()).unwrap();
            assert_eq!(round_trip(tab.clone()), tab);
            tab["nameDraft"]["id"] = serde_json::json!("broken");
            assert!(round_trip(tab).get("nameDraft").is_none());
        }
    }

    #[test]
    fn optional_workspace_flags_preserve_v1_tabs_and_ignore_bad_values() {
        let original = serde_json::json!({"path":"/api", "active":0,
            "tabs":[{"kind":"terminal","number":1}]});
        for key in ["agentsCollapsed", "searchPinned"] {
            for flag in ["null", "false", "true", "1", "\"true\"", "{}", "[]", "missing"] {
                let mut data = original.clone();
                if flag != "missing" {
                    data[key] = serde_json::from_str(flag).unwrap();
                }
                let decoded: Workspace = serde_json::from_value(data.clone()).unwrap();
                let saved = serde_json::to_value(decoded).unwrap();
                assert_eq!(saved, if flag == "true" { data } else { original.clone() });
            }
        }
    }

    #[test]
    fn forget_only_the_exact_previously_kept_draft() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("session");
        let original = serde_json::json!({
            "target":"/a/x","base":"old","text":"before","selectionStart":1,"selectionEnd":1
        });
        let draft: Draft = serde_json::from_value(original.clone()).unwrap();
        let data = serde_json::json!({
            "version":1, "workspaces":[{"path":"/a","tabs":[
                {"kind":"editor","path":"x","draft":original},
                {"kind":"terminal","number":1}
            ]}]
        });
        fs::write(&file, data.to_string()).unwrap();
        let mut other: Draft = serde_json::from_value(original).unwrap();
        other.text = "other".into();
        retire(&file, Path::new("/a"), Path::new("x"), &other).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), data.to_string());
        retire(&file, Path::new("/a"), Path::new("x"), &draft).unwrap();
        let session = read(&file).unwrap().unwrap();
        let tabs = &session.workspaces[0].tabs;
        assert_eq!(tabs.len(), 2);
        assert!(matches!(tabs[0], Tab::Editor { draft: None, .. }));
    }

    #[test]
    fn unconfirmed_codex_draft_survives_without_inventing_a_thread_id() {
        let tab: Tab = serde_json::from_value(serde_json::json!({
            "kind": "terminal", "number": 2, "name": "shell", "codexDraft": "대화 이름"
        }))
        .unwrap();
        let value = serde_json::to_value(tab).unwrap();
        assert_eq!(value["codexDraft"], "대화 이름");
        assert_eq!(value["name"], "shell");
        assert!(value.get("codex").is_none());
    }

    #[test]
    fn omits_shells_that_exit_during_quit_and_keeps_the_active_draft() {
        let mut workspace: Workspace = serde_json::from_value(serde_json::json!({
            "path": "/api", "active": 1,
            "layout": {"items":["terminal:1","editor:notes.txt","terminal:2"]},
            "tabs": [
                {"kind": "terminal", "number": 1, "terminal": 10, "name": "closed tab"},
                {"kind": "editor", "path": "notes.txt", "draft": {
                    "base": "base", "target": "/api/notes.txt", "text": "draft",
                    "selectionStart": 0, "selectionEnd": 5
                }},
                {"kind": "terminal", "number": 2, "terminal": 11, "name": "남은 탭"}
            ]
        }))
        .unwrap();
        workspace.remove_exited_shells(|id| id == 10);
        assert_eq!(
            workspace.layout.as_ref().unwrap()["items"][1],
            "editor:notes.txt"
        );
        assert_eq!(workspace.active, Some(0));
        assert!(matches!(
            &workspace.tabs[0], Tab::Editor { draft: Some(draft), .. } if draft.text == "draft"
        ));
        assert!(matches!(
            workspace.tabs[1],
            Tab::Terminal {
                terminal: Some(11),
                name: Some(ref name),
                ..
            } if name == "남은 탭"
        ));

        workspace.active = Some(1);
        workspace.remove_exited_shells(|id| id == 11);
        assert_eq!(workspace.active, Some(0));
        assert_eq!(workspace.tabs.len(), 1);
    }

    #[test]
    fn stores_optional_tab_names_under_their_original_workspace() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("workspace-session.json");
        let snapshot: Session = serde_json::from_value(serde_json::json!({
            "version": 1, "selected": "/b/api",
            "layout":{"axis":"x","ratio":0.42,"first":{"path":"/a/api"},"second":{"path":"/b/api"}},
            "workspaces": [
                {"path": "/a/api", "active": 0, "tabs": [
                    {"kind": "terminal", "number": 1, "name": "결제 오류"},
                    {"kind": "terminal", "number": 2}
                ]},
                {"path": "/b/api", "active": 0, "tabs": [
                    {"kind": "terminal", "number": 1, "name": "Review"},
                    {"kind": "terminal", "number": 2, "name": 10}
                ]}
            ]
        }))
        .unwrap();
        write(&path, &snapshot).unwrap();
        let restored = serde_json::to_value(read(&path).unwrap().unwrap()).unwrap();
        assert_eq!(restored["layout"]["ratio"], 0.42);
        let first = &restored["workspaces"][0]["tabs"];
        let second = &restored["workspaces"][1]["tabs"];
        assert_eq!(first[0]["name"], "결제 오류");
        assert_eq!(second[0]["name"], "Review");
        assert!(first[1].get("name").is_none());
        assert!(second[1].get("name").is_none());
        assert_eq!(restored["selected"], "/b/api");
    }

    #[test]
    fn round_trips_workspace_order_and_distinguishes_missing_and_invalid_records() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        assert!(read(&file).unwrap().is_none());
        let value = serde_json::json!({"version": 1, "selected": "/b/api", "recovered": [], "workspaces": [
            {"path": "/a/api", "active": 0, "tabs": [{"kind": "terminal", "number": 2}]},
            {"path": "/b/api", "active": null, "tabs": []}
        ]});
        write(&file, &serde_json::from_value(value.clone()).unwrap()).unwrap();
        assert_eq!(
            serde_json::to_value(read(&file).unwrap().unwrap()).unwrap(),
            value
        );
        let mut invalid_codex = value.clone();
        invalid_codex["workspaces"][0]["tabs"][0]["codex"] = serde_json::json!("invalid");
        invalid_codex["workspaces"][0]["tabs"][0]["terminal"] = 100.into();
        fs::write(&file, invalid_codex.to_string()).unwrap();
        assert_eq!(
            serde_json::to_value(read(&file).unwrap().unwrap()).unwrap(),
            value
        );
        let mut future = value;
        future["version"] = 2.into();
        fs::write(&file, future.to_string()).unwrap();
        assert_eq!(read(&file).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::write(&file, b"{").unwrap();
        assert!(read(&file).is_err());
    }
}
