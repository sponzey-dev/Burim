//! A candidate is evidence of a local conversation, never of a live terminal.
//! Only known fields are queried. No prompt/title fallback or history repair.
use crate::{codex_resume::session_id, conversation_recovery::file_key};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const STATE: &str = "state_5.sqlite";
const TURNS: &str = "thread_history_1.sqlite";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub(super) enum Source {
    File(PathBuf),
    Database { state: String, turns: String },
}

impl Source {
    pub(super) fn stamp(&self) -> io::Result<String> {
        match self {
            Self::File(path) => file_key(path),
            Self::Database { state, turns } => {
                let home = crate::codex_title::codex_home()?;
                if file_key(&home.join(STATE))? != *state || file_key(&home.join(TURNS))? != *turns
                {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                Ok(format!("{state}/{turns}"))
            }
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Row {
    pub id: String,
    pub cwd: PathBuf,
    pub name: Option<String>,
    pub updated_at_ms: Option<u64>,
    archived: i64,
    source: String,
    history_mode: String,
}

#[derive(Default)]
pub(super) struct Index {
    pub rows: HashMap<String, Row>,
    pub excluded: HashSet<String>,
    pub partial: bool,
    pub source: Option<Source>,
}

#[derive(PartialEq)]
struct Stamp(String, u64, std::time::SystemTime);

fn stamp(p: &Path) -> io::Result<Option<Stamp>> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() => Ok(Some(Stamp(file_key(p)?, m.len(), m.modified()?))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

// SQLite may create or update -shm even on a read-only connection. On macOS
// query a private copy-on-write snapshot including the WAL, never the live files.
// No byte-copy fallback for large databases on unsupported volumes.
#[cfg(target_os = "macos")]
fn clone_file(src: &Path, dst: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let src = CString::new(src.as_os_str().as_bytes())?;
    let target = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: both NUL-terminated paths outlive the call. Refuse symlink traversal.
    if unsafe {
        libc::clonefile(
            src.as_ptr(),
            target.as_ptr(),
            0x0001, /* CLONE_NOFOLLOW */
        )
    } != 0
        || !fs::symlink_metadata(dst)?.is_file()
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn clone_file(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn snapshot(home: &Path, dir: &Path, file: &str) -> io::Result<String> {
    let db = home.join(file);
    let wal = home.join(format!("{file}-wal"));
    let current = || -> io::Result<_> {
        if stamp(&home.join(format!("{file}-journal")))?.is_some() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok((stamp(&db)?.ok_or(io::ErrorKind::NotFound)?, stamp(&wal)?))
    };
    let before = current()?;
    clone_file(&db, &dir.join(file))?;
    if before.1.is_some() {
        clone_file(&wal, &dir.join(format!("{file}-wal")))?;
    } else {
        // macOS SQLite opens a checkpointed WAL-mode DB read-only only when
        // its WAL exists. Supply the empty companion inside the snapshot.
        fs::File::create_new(dir.join(format!("{file}-wal")))?;
    }
    if current()? != before {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    Ok(before.0.0)
}

fn query<T: serde::de::DeserializeOwned>(path: &Path, sql: &str) -> io::Result<Vec<T>> {
    let out = Command::new("/usr/bin/sqlite3")
        .args([
            "-init",
            "/dev/null",
            "-batch",
            "-readonly",
            "-safe",
            "-json",
        ])
        .arg(path)
        .arg(format!(
            "PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; {sql}"
        ))
        .output()?;
    if !out.status.success() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if out.stdout.is_empty() {
        return Ok(vec![]);
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn ids_sql(ids: &[&str]) -> String {
    ids.iter()
        .map(|id| format!("'{id}'"))
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) fn load(home: &Path, root: &Path, files: &[&str]) -> io::Result<Index> {
    let mut index = Index::default();
    for entry in fs::read_dir(home)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with("state_") || name.starts_with("thread_history_"))
            && name.ends_with(".sqlite")
            && name != STATE
            && name != TURNS
        {
            index.partial = true;
        }
    }
    if stamp(&home.join(STATE))?.is_none() {
        index.partial |= stamp(&home.join(TURNS))?.is_some();
        return Ok(index);
    }
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::Builder::new()
        .prefix("burim-index-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let dir = temp.path();
    let state = snapshot(home, dir, STATE)?;
    let cwd = root
        .to_str()
        .ok_or(io::ErrorKind::InvalidInput)?
        .replace('\'', "''");
    let select = "SELECT id,cwd,name,updated_at_ms,source,archived,history_mode FROM threads WHERE";
    let mut rows = query::<Row>(
        &dir.join(STATE),
        &format!(
            "{select} cwd='{cwd}' OR instr(cwd,'{}/')=1",
            cwd.trim_end_matches('/')
        ),
    )?;
    // A moved or archived record must not be resurrected by a stale rollout.
    let seen: HashSet<_> = rows.iter().map(|r| r.id.as_str()).collect();
    let unmatched = files
        .iter()
        .copied()
        .filter(|id| session_id(id) && !seen.contains(*id))
        .collect::<Vec<_>>();
    for batch in unmatched.chunks(400) {
        rows.extend(query::<Row>(
            &dir.join(STATE),
            &format!("{select} id IN ({})", ids_sql(batch)),
        )?);
    }
    for row in rows {
        if !session_id(&row.id)
            || !row.cwd.is_absolute()
            || !matches!(row.archived, 0 | 1)
            || row.updated_at_ms.is_some_and(|n| n > 8_640_000_000_000_000)
        {
            index.partial = true;
            index.excluded.insert(row.id);
        } else if row.archived == 1
            || !row.cwd.starts_with(root)
            || !matches!(row.source.as_str(), "cli" | "vscode")
        {
            if row.archived == 0
                && !matches!(row.source.as_str(), "exec" | "appServer" | "subagent")
                && !row.source.starts_with("{\"subagent\"")
            {
                index.partial = true;
            }
            index.excluded.insert(row.id);
        } else if row.history_mode != "paginated" {
            index.partial = true;
        } else if index.rows.insert(row.id.clone(), row).is_some() {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if index.rows.is_empty() {
        return Ok(index);
    }
    let turns = match snapshot(home, dir, TURNS) {
        Ok(v) => v,
        Err(_) => {
            index.partial = true;
            index.rows.clear();
            return Ok(index);
        }
    };
    #[derive(Deserialize)]
    struct Turn {
        thread_id: String,
    }
    let mut confirmed = HashSet::new();
    let ids = index.rows.keys().map(String::as_str).collect::<Vec<_>>();
    for batch in ids.chunks(400) {
        let sql = format!(
            "SELECT DISTINCT thread_id FROM thread_turns WHERE thread_id IN ({}) AND typeof(first_user_item_id)='text' AND length(first_user_item_id)>0",
            ids_sql(batch)
        );
        let Ok(matches) = query::<Turn>(&dir.join(TURNS), &sql) else {
            index.partial = true;
            index.rows.clear();
            return Ok(index);
        };
        confirmed.extend(matches.into_iter().map(|t| t.thread_id));
    }
    index.rows.retain(|id, _| {
        if confirmed.contains(id) {
            true
        } else {
            index.excluded.insert(id.clone());
            false
        }
    });
    index.source = Some(Source::Database { state, turns });
    Ok(index)
}
