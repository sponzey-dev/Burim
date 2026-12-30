//! Local stdio transport. Sessions belong to one workspace and one WebView generation.
use crate::{Desktop, editor};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
};
use tauri::{State, ipc::Channel};

type Failure = &'static str;
const STOPPED: Failure = "stopped";
const LIMIT: usize = 32 * 1024 * 1024;
static NEXT: AtomicU32 = AtomicU32::new(1);

#[derive(Default)]
pub(crate) struct Servers(Mutex<BTreeMap<(u32, String), Server>>);

impl Servers {
    pub(crate) fn close(&self, workspace: Option<u32>) {
        if let Ok(mut live) = self.0.lock() {
            live.retain(|(id, _), _| workspace.is_some_and(|w| w != *id));
        }
    }
}

struct Server {
    token: u32,
    child: Child,
    tx: SyncSender<Value>,
}

impl Drop for Server {
    fn drop(&mut self) {
        // Each launcher owns a fresh process group, including its tsserver children.
        // The child has not been reaped, so its PID cannot have been reused.
        unsafe {
            libc::killpg(self.child.id() as i32, libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}

#[derive(Serialize)]
pub(crate) struct Started {
    token: u32,
    root: String,
    tsserver: Option<PathBuf>,
}

fn paths(projects: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/opt/homebrew/bin"), "/usr/local/bin".into()];
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    dirs.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    dirs.into_iter()
        .filter(|p| p.is_absolute())
        .filter_map(|p| p.canonicalize().ok())
        .filter(|p| {
            !projects.iter().any(|root| p.starts_with(root))
                && !p.ends_with("node_modules/.bin")
                && !p.starts_with("/private/tmp")
        })
        .collect()
}

fn find(dirs: &[PathBuf], names: &[&str], projects: &[PathBuf]) -> Result<PathBuf, Failure> {
    let mut found = BTreeSet::new();
    for dir in dirs {
        for name in names {
            let Ok(bin) = dir.join(name).canonicalize() else {
                continue;
            };
            if projects.iter().any(|root| bin.starts_with(root)) {
                continue;
            }
            if fs::metadata(&bin).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            {
                found.insert(bin);
            }
        }
    }
    if found.len() > 1 {
        return Err("ambiguous");
    }
    found.pop_first().ok_or("missing")
}

fn read_packet(input: &mut impl BufRead) -> io::Result<Value> {
    let mut length = None;
    let mut header = String::new();
    loop {
        let start = header.len();
        let n = input.by_ref().take(8193).read_line(&mut header)?;
        if n == 0 || header.len() > 8192 {
            return Err(io::Error::other(STOPPED));
        }
        let line = header[start..].trim();
        if line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![
        0;
        length
            .filter(|n| *n <= LIMIT)
            .ok_or_else(|| io::Error::other(STOPPED))?
    ];
    input.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

fn spawn(
    root: &Path,
    kind: &str,
    projects: &[PathBuf],
    dirs: &[PathBuf],
    token: u32,
    mut deliver: impl FnMut(Value) -> bool + Send + 'static,
) -> Result<(Server, Started), Failure> {
    let (bin, tsserver) = match kind {
        "python" => (
            find(
                dirs,
                &["pyright-langserver", "basedpyright-langserver"],
                projects,
            )?,
            None,
        ),
        "typescript" => {
            let bin = find(dirs, &["typescript-language-server"], projects)?;
            let sdk = find(dirs, &["tsserver"], projects)?;
            let lib = sdk
                .parent()
                .and_then(Path::parent)
                .ok_or("missing")?
                .join("lib/tsserver.js");
            if !lib.is_file() || lib.canonicalize().ok().as_ref() != Some(&lib) {
                return Err("missing");
            }
            (bin, Some(lib))
        }
        _ => return Err("missing"),
    };
    let started = Started {
        token,
        root: tauri::Url::from_directory_path(root)
            .map_err(|_| STOPPED)?
            .into(),
        tsserver,
    };
    let mut cmd = Command::new(bin);
    cmd.arg("--stdio")
        .current_dir(root)
        .process_group(0)
        .env_clear()
        .env("PATH", env::join_paths(dirs).map_err(|_| STOPPED)?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for key in ["HOME", "TMPDIR", "LANG", "LC_ALL"] {
        if let Some(v) = env::var_os(key) {
            cmd.env(key, v);
        }
    }
    let mut child = cmd.spawn().map_err(|_| "failed")?;
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::sync_channel::<Value>(64);
    thread::spawn(move || {
        for packet in rx {
            let Ok(data) = serde_json::to_vec(&packet) else {
                break;
            };
            if data.len() > LIMIT
                || write!(stdin, "Content-Length: {}\r\n\r\n", data.len()).is_err()
                || stdin.write_all(&data).is_err()
                || stdin.flush().is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        while let Ok(packet) = read_packet(&mut reader) {
            if !deliver(packet) {
                return;
            }
        }
        deliver(Value::Null);
    });
    Ok((Server { token, child, tx }, started))
}

#[tauri::command]
pub(crate) async fn language_start(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    document_id: u32,
    kind: String,
    output: Channel<Value>,
) -> Result<Started, Failure> {
    if window.label() != "main" {
        return Err(STOPPED);
    }
    let (root, projects) = {
        let spaces = desktop.workspaces.lock().map_err(|_| STOPPED)?;
        let space = spaces.folders.get(&id).ok_or(STOPPED)?;
        if !space.editor.contains_key(&document_id) {
            return Err(STOPPED);
        }
        (
            space.path.clone(),
            spaces
                .folders
                .values()
                .map(|w| w.path.clone())
                .collect::<Vec<_>>(),
        )
    };
    let key = (id, kind.clone());
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    let (process, started) = tauri::async_runtime::spawn_blocking(move || {
        spawn(
            &root,
            &kind,
            &projects,
            &paths(&projects),
            token,
            move |packet| output.send(packet).is_ok(),
        )
    })
    .await
    .map_err(|_| STOPPED)??;
    let spaces = desktop.workspaces.lock().map_err(|_| STOPPED)?;
    if !spaces
        .folders
        .get(&id)
        .is_some_and(|w| w.editor.contains_key(&document_id))
    {
        return Err(STOPPED);
    }
    let mut live = desktop.languages.0.lock().map_err(|_| STOPPED)?;
    if live.get(&key).is_some_and(|s| s.token > token) {
        return Err(STOPPED);
    }
    live.insert(key, process);
    Ok(started)
}

#[tauri::command]
pub(crate) fn language_send(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    kind: String,
    token: u32,
    packet: Value,
) -> Result<(), Failure> {
    if window.label() != "main" {
        return Err(STOPPED);
    }
    match packet.get("method").and_then(Value::as_str) {
        None
        | Some(
            "initialize"
            | "initialized"
            | "textDocument/didOpen"
            | "textDocument/didChange"
            | "textDocument/didSave"
            | "textDocument/didClose"
            | "textDocument/completion"
            | "textDocument/definition",
        ) => (),
        Some("workspace/executeCommand")
            if packet["params"]["command"] == "typescript.tsserverRequest"
                && matches!(
                    packet["params"]["arguments"][0].as_str(),
                    Some("syntacticDiagnosticsSync" | "semanticDiagnosticsSync")
                ) =>
        {
            ()
        }
        _ => return Err(STOPPED),
    }
    let servers = desktop.languages.0.lock().map_err(|_| STOPPED)?;
    let server = servers
        .get(&(id, kind))
        .filter(|s| s.token == token)
        .ok_or(STOPPED)?;
    server.tx.try_send(packet).map_err(|_| STOPPED)
}

#[tauri::command]
pub(crate) fn language_stop(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    kind: String,
    token: u32,
) {
    if window.label() == "main"
        && let Ok(mut servers) = desktop.languages.0.lock()
    {
        let key = (id, kind);
        if servers.get(&key).is_some_and(|s| s.token == token) {
            servers.remove(&key);
        }
    }
}

#[tauri::command]
pub(crate) fn language_target(desktop: State<'_, Desktop>, id: u32, uri: String) -> Option<String> {
    let root = desktop
        .workspaces
        .lock()
        .ok()?
        .folders
        .get(&id)?
        .path
        .clone();
    local_target(&root, &uri)
}

fn local_target(root: &Path, uri: &str) -> Option<String> {
    let url = tauri::Url::parse(uri).ok()?;
    if url.scheme() != "file"
        || url.host().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let file = url.to_file_path().ok()?;
    let path = file.strip_prefix(root).ok()?;
    if editor::document::resolve(root, path).ok()? != file || !file.is_file() {
        return None;
    }
    Some(path.to_str()?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn definition_requires_an_existing_file_inside_this_project() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().canonicalize().unwrap().join("api");
        fs::create_dir(&project).unwrap();
        let file = project.join("한 글#.py");
        let other = dir.path().join("other.py");
        fs::write(&file, "").unwrap();
        fs::write(&other, "").unwrap();
        let url = tauri::Url::from_file_path(&file).unwrap();
        assert_eq!(
            local_target(&project, url.as_str()).as_deref(),
            Some("한 글#.py")
        );
        assert!(local_target(&project, "https://example.org/").is_none());
        assert!(
            local_target(
                &project,
                tauri::Url::from_file_path(&other).unwrap().as_str()
            )
            .is_none()
        );
        fs::remove_file(&file).unwrap();
        assert!(local_target(&project, url.as_str()).is_none());
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert!(local_target(&project, url.as_str()).is_none());
    }

    #[test]
    fn workspace_close_and_reload_reap_only_their_processes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let bin = folder.join("pyright-langserver");
        fs::write(&bin, "#!/bin/sh\nexec /bin/cat\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let servers = Servers::default();
        let mut pids = Vec::new();
        for id in [1, 2] {
            let root = folder.join(id.to_string());
            fs::create_dir(&root).unwrap();
            let (server, _) = spawn(
                &root,
                "python",
                std::slice::from_ref(&root),
                std::slice::from_ref(&folder),
                id,
                |_| true,
            )
            .unwrap();
            pids.push(server.child.id() as i32);
            servers
                .0
                .lock()
                .unwrap()
                .insert((id, "python".into()), server);
        }
        let alive = |pid| unsafe { libc::kill(pid, 0) == 0 };
        servers.close(Some(1));
        assert!(!alive(pids[0]) && alive(pids[1]));
        servers.close(None);
        assert!(!alive(pids[1]));
    }
    #[test]
    fn rejects_project_launchers_and_ambiguous_installs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let project = root.join("api");
        fs::create_dir(&project).unwrap();
        for folder in [&root, &project] {
            let bin = folder.join("server");
            fs::write(&bin, "").unwrap();
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let dirs = [root.clone(), project.clone()];
        assert_eq!(find(&dirs, &["server"], &[]), Err("ambiguous"));
        assert_eq!(
            find(&dirs, &["server"], &[project]),
            Ok(root.join("server"))
        );
        assert_eq!(find(&dirs, &["missing"], &[]), Err("missing"));
    }

    #[test]
    fn framed_unicode_and_invalid_length() {
        let data = r#"{"value":"한글🙂"}"#;
        let packet = format!("Content-Length: {}\r\n\r\n{}", data.len(), data);
        assert_eq!(
            read_packet(&mut packet.as_bytes()).unwrap()["value"],
            "한글🙂"
        );
        assert!(read_packet(&mut "Content-Length: 9999999999\r\n\r\n".as_bytes()).is_err());
    }
}
