use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::codex_resume::session_id;

pub(super) type Titles = HashMap<String, String>;

#[derive(PartialEq, Eq)]
struct IndexVersion {
    path: PathBuf,
    device: u64,
    inode: u64,
    size: u64,
    modified: SystemTime,
}

#[derive(Default)]
struct Index {
    version: Option<IndexVersion>,
    titles: Arc<Titles>,
}

static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(|| Mutex::new(Index::default()));

pub(super) fn codex_home() -> io::Result<PathBuf> {
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".codex")))
        .filter(|path| path.is_absolute())
        .ok_or(io::ErrorKind::NotFound)?;
    home.canonicalize()
}

pub(super) fn titles() -> Arc<Titles> {
    let mut index = INDEX.lock().unwrap_or_else(|error| error.into_inner());
    index.refresh(
        codex_home()
            .ok()
            .map(|home| home.join("session_index.jsonl")),
    );
    Arc::clone(&index.titles)
}

impl Index {
    fn refresh(&mut self, path: Option<PathBuf>) {
        let version = path.and_then(|path| {
            let metadata = fs::metadata(&path).ok()?;
            metadata.is_file().then(|| IndexVersion {
                path,
                device: metadata.dev(),
                inode: metadata.ino(),
                size: metadata.len(),
                modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            })
        });
        if self.version == version {
            return;
        }
        let fresh = match version.as_ref().map(|version| load_titles(&version.path)) {
            Some(Ok(titles)) => titles,
            Some(Err(_)) => return,
            None => Titles::new(),
        };
        if *self.titles != fresh {
            self.titles = Arc::new(fresh);
        }
        self.version = version;
    }
}

fn load_titles(path: &Path) -> io::Result<Titles> {
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        thread_name: String,
    }

    let mut reader = BufReader::new(File::open(path)?);
    let mut titles = Titles::new();
    let mut line = Vec::new();
    // Codex appends a complete JSONL row for each name change.
    while reader.read_until(b'\n', &mut line)? > 0 && line.ends_with(b"\n") {
        if let Ok(entry) = serde_json::from_slice::<Entry>(&line)
            && session_id(&entry.id)
        {
            if entry.thread_name.trim().is_empty() {
                titles.remove(&entry.id);
            } else {
                titles.insert(entry.id, entry.thread_name);
            }
        }
        line.clear();
    }
    Ok(titles)
}

pub(super) fn rename(
    executable: &Path,
    project: &Path,
    id: &str,
    name: &str,
    started: Option<u64>,
    before_write: impl FnOnce(&Path, Option<&str>) -> bool,
) -> io::Result<String> {
    let home = codex_home()?;
    rename_in(executable, &home, project, id, name, started, before_write)
}

fn rename_in(
    executable: &Path,
    home: &Path,
    project: &Path,
    id: &str,
    name: &str,
    started: Option<u64>,
    before_write: impl FnOnce(&Path, Option<&str>) -> bool,
) -> io::Result<String> {
    let mut client = connect(executable, home, None)?;
    let params = json!({ "threadId": id, "includeTurns": false });
    let thread = client.request(2, "thread/read", params.clone())?;
    let actual_project = thread["thread"]["cwd"]
        .as_str()
        .and_then(|cwd| Path::new(cwd).canonicalize().ok());
    if thread["thread"]["id"].as_str() != Some(id) || actual_project.as_deref() != Some(project) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let current = thread["thread"]["name"].as_str();
    if current == Some(name) {
        return Ok(name.to_owned());
    }
    // Do not transfer a name typed before the first message onto an older
    // conversation loaded in the same process with /resume.
    if let Some(started) = started
        && thread["thread"]["createdAt"]
            .as_u64()
            .is_none_or(|created| created < started)
    {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if !before_write(executable, current) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    client.request(3, "thread/name/set", json!({"threadId": id, "name": name}))?;
    let updated = client.request(4, "thread/read", params)?;
    updated["thread"]["name"]
        .as_str()
        .filter(|actual| *actual == name && updated["thread"]["id"].as_str() == Some(id))
        .map(str::to_owned)
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

pub(super) fn limits(
    executable: &Path,
    home: &Path,
    cancel: mpsc::Receiver<()>,
) -> io::Result<Value> {
    connect(executable, home, Some(cancel))?.request(2, "account/rateLimits/read", json!({}))
}

fn connect(
    executable: &Path,
    home: &Path,
    cancel: Option<mpsc::Receiver<()>>,
) -> io::Result<Client> {
    let mut client = Client::start(executable, home)?;
    client.cancel = cancel;
    client.request(
        1,
        "initialize",
        json!({
            "clientInfo": { "name": "sponzey_burim", "version": env!("CARGO_PKG_VERSION") }
        }),
    )?;
    client.send(json!({"method": "initialized"}))?;
    Ok(client)
}

struct Client {
    cancel: Option<mpsc::Receiver<()>>,
    child: Child,
    input: ChildStdin,
    output: mpsc::Receiver<Value>,
    deadline: Instant,
}

impl Client {
    fn start(executable: &Path, home: &Path) -> io::Result<Self> {
        let mut child = Command::new(executable)
            .arg("app-server")
            .env("CODEX_HOME", home)
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (send, output) = mpsc::sync_channel(16);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line)
                    && send.send(value).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            cancel: None,
            child,
            input,
            output,
            deadline: Instant::now() + Duration::from_secs(10),
        })
    }

    fn send(&mut self, request: Value) -> io::Result<()> {
        writeln!(self.input, "{request}")
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> io::Result<Value> {
        self.send(json!({"id": id, "method": method, "params": params}))?;
        loop {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if let Some(cancel) = &self.cancel {
                if cancel.try_recv() != Err(mpsc::TryRecvError::Empty) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
            }
            let wait = if self.cancel.is_some() {
                remaining.min(Duration::from_millis(200))
            } else {
                remaining
            };
            let mut message = match self.output.recv_timeout(wait) {
                Ok(value) => value,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            };
            if message["id"].as_u64() != Some(id) || message.get("method").is_some() {
                continue;
            }
            return message
                .as_object_mut()
                .and_then(|response| response.remove("result"))
                .ok_or_else(|| io::ErrorKind::InvalidData.into());
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const ENTRY: &str = "019b1c60-8fb6-7520-8f49-5a970cebce51";
    const OTHER: &str = "019b1c60-8fb6-7520-8f49-5a970cebce52";

    #[test]
    fn loads_the_latest_complete_name_and_refreshes_after_append() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session_index.jsonl");
        let mut file = File::create(&path).unwrap();
        for (id, title) in [(ENTRY, "Old"), (OTHER, "Other"), (ENTRY, "결제 오류")] {
            writeln!(file, "{}", json!({"id": id, "thread_name": title})).unwrap();
        }
        let mut index = Index::default();
        index.refresh(Some(path.clone()));
        assert_eq!(index.titles[ENTRY], "결제 오류");
        assert_eq!(index.titles[OTHER], "Other");
        write!(file, "{}", json!({"id": ENTRY, "thread_name": "New"})).unwrap();
        index.refresh(Some(path.clone()));
        assert_eq!(index.titles[ENTRY], "결제 오류");
        writeln!(file).unwrap();
        index.refresh(Some(path));
        assert_eq!(index.titles[ENTRY], "New");
    }

    #[test]
    fn reads_and_renames_only_the_requested_thread_in_its_project() {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path().canonicalize().unwrap();
        let binary = home.join("mock-codex");
        let project = home.join("workspace");
        fs::create_dir(&project).unwrap();
        // The mock requires metadata read before rename and verifies the complete request values.
        let path_json = json!(project).to_string();
        fs::write(&binary, format!(r#"#!/bin/sh
test "$1" = app-server || exit 1
IFS= read -r request; case "$request" in *'"method":"initialize"'*) ;; *) exit 2;; esac
echo '{{"id":1,"result":{{}}}}'
IFS= read -r request; case "$request" in *'"method":"initialized"'*) ;; *) exit 3;; esac
IFS= read -r request; case "$request" in *'"method":"thread/read"'*'"threadId":"{ENTRY}"'*) ;; *) exit 4;; esac
echo '{{"id":2,"result":{{"thread":{{"id":"{ENTRY}","cwd":{path_json},"name":"Old"}}}}}}'
IFS= read -r request || exit 0
echo renamed > rename-requested
case "$request" in *'"method":"thread/name/set"'*'"name":"결제 오류"'*'"threadId":"{ENTRY}"'*) ;; *) exit 5;; esac
echo '{{"method":"thread/name/updated","params":{{"threadId":"{ENTRY}"}}}}'
echo '{{"id":3,"result":{{}}}}'
IFS= read -r request; case "$request" in *'"method":"thread/read"'*'"threadId":"{ENTRY}"'*) ;; *) exit 6;; esac
echo '{{"id":4,"result":{{"thread":{{"id":"{ENTRY}","name":"결제 오류"}}}}}}'
"#)).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();

        assert!(rename_in(&binary, &home, &home, ENTRY, "결제 오류", None, |_, _| true).is_err());
        assert_eq!(
            rename_in(
                &binary,
                &home,
                &project,
                ENTRY,
                "결제 오류",
                Some(1),
                |_, _| true
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            rename_in(&binary, &home, &project, ENTRY, "Old", None, |_, _| true).unwrap(),
            "Old"
        );
        assert_eq!(
            rename_in(
                &binary,
                &home,
                &project,
                ENTRY,
                "결제 오류",
                None,
                |_, _| false
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
        assert!(!home.join("rename-requested").exists());
        assert_eq!(
            rename_in(
                &binary,
                &home,
                &project,
                ENTRY,
                "결제 오류",
                None,
                |_, _| true
            )
            .unwrap(),
            "결제 오류"
        );
        assert!(home.join("rename-requested").is_file());
        // A successful response to name/set alone is insufficient.
        let script = fs::read_to_string(&binary).unwrap();
        let (request, response) = script.rsplit_once("결제 오류").unwrap();
        fs::write(&binary, format!("{request}Old{response}")).unwrap();
        assert!(
            rename_in(
                &binary,
                &home,
                &project,
                ENTRY,
                "결제 오류",
                None,
                |_, _| true
            )
            .is_err()
        );
    }
}
