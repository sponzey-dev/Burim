use super::{Desktop, message, project_path};
use crate::i18n::{Message, Text};
use crate::session::{self, Event, Mode, Output, SessionStatus};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use tauri::{State, ipc::Channel};

pub(super) struct ManagedCodex {
    id: u32,
    input: Sender<Event>,
    worker: Option<JoinHandle<()>>,
    pending: Arc<Mutex<Vec<Request>>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub(super) enum CodexEvent {
    Text(String),
    Notice(Message),
    Error(Text),
    Request(Vec<Text>),
    Status { status: SessionStatus },
    Pending(Vec<Request>),
    Ended(Option<Text>),
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Request {
    pub(super) key: u64,
    pub(super) kind: &'static str,
    details: Vec<Text>,
}

fn executable() -> PathBuf {
    if let Some(path) = std::env::var_os("BURIM_CODEX_PATH").filter(|p| !p.is_empty()) {
        return path.into();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home_bin = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/bin"));
    std::env::split_paths(&path)
        .filter(|path| path.is_absolute())
        .chain(home_bin)
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
        .map(|path| path.join("codex"))
        .find(|path| {
            use std::os::unix::fs::PermissionsExt;
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| PathBuf::from("codex"))
}

impl ManagedCodex {
    fn spawn(
        id: u32,
        executable: PathBuf,
        directory: PathBuf,
        mut output: impl FnMut(CodexEvent) + Send + 'static,
    ) -> Result<Self, Text> {
        let (input, events) = mpsc::channel();
        let transport = input.clone();
        let pending = Arc::new(Mutex::new(Vec::new()));
        let worker_pending = pending.clone();
        let worker = thread::Builder::new()
            .name(format!("codex-{id}"))
            .spawn(move || {
                let result = session::drive(
                    &executable,
                    &directory,
                    Mode::Workspace,
                    transport,
                    events,
                    |event| {
                        let event = match event {
                            Output::Text(text) => CodexEvent::Text(text),
                            Output::Notice(message) => CodexEvent::Notice(message),
                            Output::Error(text) => CodexEvent::Error(text),
                            Output::Status(status) => CodexEvent::Status { status },
                            Output::Request(request) => CodexEvent::Request(request.details),
                            Output::Pending(requests) => CodexEvent::Pending(
                                requests
                                    .into_iter()
                                    .map(|r| Request {
                                        key: r.key,
                                        kind: r.kind,
                                        details: r.details,
                                    })
                                    .collect(),
                            ),
                        };
                        if let CodexEvent::Pending(requests) = &event
                            && let Ok(mut pending) = worker_pending.lock()
                        {
                            pending.clone_from(requests);
                        }
                        output(event);
                    },
                );
                if let Ok(mut pending) = worker_pending.lock() {
                    pending.clear();
                }
                output(CodexEvent::Ended(result.err()));
            })
            .map_err(message)?;
        Ok(Self {
            id,
            input,
            worker: Some(worker),
            pending,
        })
    }

    pub(super) fn running(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    }

    pub(super) fn pending(&self) -> (u32, Vec<Request>) {
        let requests = self
            .pending
            .lock()
            .map(|pending| pending.clone())
            .unwrap_or_default();
        (self.id, requests)
    }
}

impl Drop for ManagedCodex {
    fn drop(&mut self) {
        let _ = self.input.send(Event::InputClosed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn input_for(desktop: &Desktop, workspace: u32, session: u32) -> Result<Sender<Event>, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    workspaces
        .folder_mut(workspace)?
        .codex
        .as_ref()
        .filter(|codex| codex.id == session && codex.running())
        .map(|codex| codex.input.clone())
        .ok_or_else(|| Message::new("error.session_closed").into())
}

#[tauri::command]
pub(super) fn start_codex(
    desktop: State<'_, Desktop>,
    workspace: u32,
    output: Channel<CodexEvent>,
) -> Result<u32, Text> {
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let session = workspaces.next_session;
    let folder = workspaces.folder_mut(workspace)?;
    if folder.codex.as_ref().is_some_and(ManagedCodex::running) {
        return Err(Message::new("error.session_running").into());
    }
    let directory = project_path::project_directory(Path::new(&folder.path))?;
    folder.codex = Some(ManagedCodex::spawn(
        session,
        executable(),
        directory,
        move |event| {
            let _ = output.send(event);
        },
    )?);
    workspaces.next_session += 1;
    Ok(session)
}

#[tauri::command]
pub(super) fn send_codex_message(
    desktop: State<'_, Desktop>,
    workspace: u32,
    session: u32,
    text: String,
) -> Result<(), Text> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Message::new("error.empty_message").into());
    }
    if text == "/quit" || text == "/answer" || text.starts_with("/answer ") {
        return Err(Message::new("error.use_request_controls").into());
    }
    input_for(&desktop, workspace, session)?
        .send(Event::Input(Ok(text.to_owned())))
        .map_err(|_| Message::new("error.session_closed").into())
}

#[tauri::command]
pub(super) async fn answer_codex_request(
    desktop: State<'_, Desktop>,
    workspace: u32,
    session: u32,
    key: u64,
    text: String,
) -> Result<(), Text> {
    let input = input_for(&desktop, workspace, session)?;
    let (reply, result) = mpsc::channel();
    input
        .send(Event::Answer {
            request: key,
            text,
            reply: Some(reply),
        })
        .map_err(|_| Message::new("error.session_closed"))?;
    tauri::async_runtime::spawn_blocking(move || {
        result
            .recv()
            .map_err(|_| Message::new("error.answer_undelivered"))?
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub(super) fn stop_codex(
    desktop: State<'_, Desktop>,
    workspace: u32,
    session: u32,
) -> Result<(), Text> {
    let input = input_for(&desktop, workspace, session)?;
    input
        .send(Event::InputClosed)
        .map_err(|_| Message::new("error.session_closed").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    fn wait(events: &Receiver<CodexEvent>, matches: impl Fn(&CodexEvent) -> bool) -> CodexEvent {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        let mut observed = Vec::new();
        loop {
            let event = events
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap_or_else(|error| panic!("expected Codex event, got {error}: {observed:?}"));
            if matches(&event) {
                return event;
            }
            observed.push(event);
        }
    }

    fn test_session(root: &Path, name: &str, id: u32) -> (ManagedCodex, Receiver<CodexEvent>) {
        let path = root.join(name).join("api");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("marker"), name).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/codex");
        let (send, events) = mpsc::channel();
        let codex = ManagedCodex::spawn(id, fixture, path.canonicalize().unwrap(), move |event| {
            let _ = send.send(event);
        })
        .unwrap();
        wait(&events, |event| {
            matches!(
                event,
                CodexEvent::Status {
                    status: SessionStatus::Ready,
                    ..
                }
            )
        });
        (codex, events)
    }

    fn prompt(codex: &ManagedCodex, text: &str) {
        codex.input.send(Event::Input(Ok(text.into()))).unwrap();
    }

    fn next_pending(events: &Receiver<CodexEvent>, kind: &str) -> u64 {
        let CodexEvent::Pending(requests) = wait(
            events,
            |event| matches!(event, CodexEvent::Pending(requests) if !requests.is_empty()),
        ) else {
            unreachable!()
        };
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].kind, kind);
        requests[0].key
    }

    fn respond(codex: &ManagedCodex, key: u64, text: &str) -> Result<(), Text> {
        let (reply, received) = mpsc::channel();
        codex
            .input
            .send(Event::Answer {
                request: key,
                text: text.into(),
                reply: Some(reply),
            })
            .unwrap();
        received
            .recv_timeout(Duration::from_secs(8))
            .expect("answer receipt")
    }

    fn result(events: &Receiver<CodexEvent>, text: &str) {
        wait(
            events,
            |event| matches!(event, CodexEvent::Text(output) if output.contains(text)),
        );
        wait(
            events,
            |event| matches!(event, CodexEvent::Status { status: SessionStatus::Turn(status), .. } if status == "completed"),
        );
    }

    #[test]
    fn identical_request_ids_stay_with_their_sessions() {
        let root = tempfile::tempdir().unwrap();
        let (a, a_events) = test_session(root.path(), "alpha", 1);
        let (b, b_events) = test_session(root.path(), "beta", 2);
        prompt(&a, "duplicate ask");
        prompt(&b, "ask");
        let key_a = next_pending(&a_events, "question");
        let key_b = next_pending(&b_events, "question");
        assert_eq!(key_a, key_b);
        assert_eq!(
            respond(&a, key_a, " ")
                .unwrap_err()
                .render(crate::i18n::Locale::Ko),
            "이 답변을 받을 수 있는 대기 요청이 없습니다."
        );
        respond(&a, key_a, "Alpha").unwrap();
        assert!(respond(&a, key_a, "Duplicate").is_err());
        result(&a_events, "duplicate ask accepted Alpha");
        respond(&b, key_b, "Beta").unwrap();
        result(&b_events, "ask accepted Beta");

        for (codex, events, answer) in [(&a, &a_events, "accept"), (&b, &b_events, "decline")] {
            prompt(codex, "approval");
            let key = next_pending(events, "approval");
            assert!(respond(codex, key, "invalid").is_err());
            respond(codex, key, answer).unwrap();
            result(events, &format!("approval accepted {answer}"));
        }

        prompt(&a, "ask");
        let _ = next_pending(&a_events, "question");
        drop(a);
        wait(&a_events, |event| matches!(event, CodexEvent::Ended(None)));
        prompt(&b, "still open");
        result(&b_events, "beta:still open");
    }
}
