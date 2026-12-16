use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::i18n::Message;
use crate::{Text, message, skills::Repository};

const VERSION: u32 = 1;

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Session {
    version: u32,
    selected: Option<PathBuf>,
    workspaces: Vec<Workspace>,
    #[serde(default)]
    recovered: Vec<RecoveredDraft>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Workspace {
    path: PathBuf,
    active: Option<usize>,
    tabs: Vec<Tab>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Tab {
    Terminal { number: u32 },
    Editor { path: PathBuf, draft: Option<Draft> },
}

#[derive(Debug, Deserialize, Serialize)]
struct RecoveredDraft {
    path: PathBuf,
    draft: Draft,
}

#[derive(Debug, Deserialize, Serialize)]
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
pub(super) fn load_workspace_session() -> Result<Option<Session>, Text> {
    read(&location()?).map_err(|error| {
        Message::new("workspace_restore.read_failed")
            .with_text("detail", message(error))
            .into()
    })
}

pub(super) fn save(session: &Session) -> Result<(), Text> {
    write(&location()?, session).map_err(|error| {
        Message::new("workspace_restore.write_failed")
            .with_text("detail", message(error))
            .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut future = value;
        future["version"] = 2.into();
        fs::write(&file, future.to_string()).unwrap();
        assert_eq!(read(&file).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::write(&file, b"{").unwrap();
        assert!(read(&file).is_err());
    }
}
