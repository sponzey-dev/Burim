//! The PTY and verified conversation belong to the native shell, not its WebView.
use super::{
    Desktop, ShellExit, TerminalEvent, TerminalStart, Workspaces, agent_launch::Agent, message,
    pty_size,
};
use crate::i18n::{Message, Text};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{State, ipc::Channel};

// Only retain a bounded tail of PTY output in this shell's memory.
const MAX_REPLAY: usize = 128 * 1024;

#[derive(Default)]
struct Stream {
    channel: Option<Channel<TerminalEvent>>,
    tail: VecDeque<u8>,
    ended: Option<Option<String>>,
    exited: bool,
}

#[derive(Clone, Default)]
pub(super) struct Output(Arc<Mutex<Stream>>);

impl Output {
    pub(super) fn new(channel: Channel<TerminalEvent>) -> Self {
        Self(Arc::new(Mutex::new(Stream {
            channel: Some(channel),
            ..Default::default()
        })))
    }

    pub(super) fn send(&self, event: TerminalEvent) {
        let Ok(mut stream) = self.0.lock() else {
            return;
        };
        match &event {
            TerminalEvent::Output(bytes) => {
                let excess = (stream.tail.len() + bytes.len()).saturating_sub(MAX_REPLAY);
                let discard = excess.min(stream.tail.len());
                stream.tail.drain(..discard);
                stream.tail.extend(&bytes[excess - discard..]);
            }
            TerminalEvent::Ended(error) => stream.ended = Some(error.clone()),
            TerminalEvent::ShellExited => stream.exited = true,
            _ => {}
        }
        // Losing the WebView listener must not stop the reader and block the PTY.
        if let Some(channel) = &stream.channel
            && channel.send(event).is_err()
        {
            stream.channel = None;
        }
    }

    pub(super) fn attach(&self, channel: Channel<TerminalEvent>) -> Result<(), Text> {
        // Serialize replay and listener replacement with the reader, including EOF.
        let mut stream = self.0.lock().map_err(message)?;
        if !stream.tail.is_empty() {
            channel
                .send(TerminalEvent::Replay(stream.tail.iter().copied().collect()))
                .map_err(message)?;
        }
        if stream.exited {
            channel.send(TerminalEvent::ShellExited).map_err(message)?;
        } else if let Some(error) = &stream.ended {
            channel
                .send(TerminalEvent::Ended(error.clone()))
                .map_err(message)?;
        }
        stream.channel = Some(channel);
        Ok(())
    }
}

#[derive(Serialize)]
pub(super) struct LiveFolder {
    path: PathBuf,
    tabs: Vec<LiveTab>,
}

#[derive(Serialize)]
struct LiveTab {
    terminal: u32,
    number: u32,
}

impl Workspaces {
    pub(super) fn reload_tabs(&mut self) -> Option<Vec<LiveFolder>> {
        if !std::mem::replace(&mut self.view_loaded, true) && self.folders.is_empty() {
            return None;
        }
        Some(
            self.folders
                .values()
                .map(|folder| LiveFolder {
                    path: folder.path.clone(),
                    tabs: folder
                        .shells
                        .iter()
                        .map(|(&terminal, shell)| LiveTab {
                            terminal,
                            number: shell.number,
                        })
                        .collect(),
                })
                .collect(),
        )
    }

    pub(super) fn attach_output(
        &mut self,
        id: u32,
        terminal: u32,
        size: portable_pty::PtySize,
        output: Channel<TerminalEvent>,
    ) -> Result<TerminalStart, Text> {
        let shell = self.shell_mut(id, terminal)?;
        if !matches!(shell.exit, ShellExit::Exited) && shell.running()? {
            shell.pty.resize(size).map_err(message)?;
        }
        shell.output.attach(output)?;
        let pending = shell.pending_codex.is_some();
        Ok(TerminalStart {
            terminal,
            codex: shell.launched_agent == Some(Agent::Codex),
            agent: shell.launched_agent.is_some(),
            retry: pending && !shell.source_missing,
            source_missing: pending && shell.source_missing,
        })
    }
}

#[tauri::command]
pub(super) fn live_workspace_tabs(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
) -> Result<Option<Vec<LiveFolder>>, Text> {
    if window.label() != "main" {
        return Err(Message::new("error.workspace_closed").into());
    }
    let mut workspaces = desktop.workspaces.lock().map_err(message)?;
    let live = workspaces.reload_tabs();
    if live.is_some() {
        workspaces.review_generation += 1;
        desktop.languages.close(None);
        // These handles belonged to the discarded view. Drop locks without
        // retiring checkpoints so load_recovery can offer them again.
        *desktop.recovery.lock().map_err(message)? = Default::default();
        for folder in workspaces.folders.values_mut() {
            folder.editor.clear();
            folder.intervals.clear();
        }
    }
    Ok(live)
}

#[tauri::command]
pub(super) fn attach_terminal(
    window: tauri::Window,
    desktop: State<'_, Desktop>,
    id: u32,
    terminal: u32,
    cols: u16,
    rows: u16,
    output: Channel<TerminalEvent>,
) -> Result<TerminalStart, Text> {
    if window.label() != "main" {
        return Err(Message::new("error.terminal_inactive").into());
    }
    desktop.workspaces.lock().map_err(message)?.attach_output(
        id,
        terminal,
        pty_size(cols, rows)?,
        output,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::sync::mpsc::{self, Receiver};
    use tauri::ipc::InvokeResponseBody;

    fn listener() -> (Channel<TerminalEvent>, Receiver<Value>) {
        let (tx, rx) = mpsc::channel();
        let channel = Channel::new(move |body| {
            let InvokeResponseBody::Json(body) = body else {
                panic!("expected JSON")
            };
            tx.send(serde_json::from_str(&body).unwrap()).unwrap();
            Ok(())
        });
        (channel, rx)
    }

    #[test]
    fn only_cold_start_reads_disk_even_after_closing_every_workspace() {
        let mut workspaces = Workspaces::default();
        assert!(workspaces.reload_tabs().is_none());
        assert!(workspaces.reload_tabs().unwrap().is_empty());
    }

    #[test]
    fn reload_replays_only_output_then_delivers_live_data_and_exit_to_new_view() {
        let (old, old_rx) = listener();
        let output = Output::new(old);
        output.send(TerminalEvent::Output(vec![1]));
        output.send(TerminalEvent::CodexLinked);
        let (next, rx) = listener();
        output.attach(next).unwrap();
        output.send(TerminalEvent::Output(vec![2]));
        output.send(TerminalEvent::Ended(None));
        assert_eq!(old_rx.try_iter().count(), 2);
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            vec![
                json!({"event":"replay","data":[1]}),
                json!({"event":"output","data":[2]}),
                json!({"event":"ended","data":null}),
            ]
        );
        let (next, rx) = listener();
        output.attach(next).unwrap();
        assert_eq!(
            rx.try_recv().unwrap(),
            json!({"event":"replay","data":[1,2]})
        );
        assert_eq!(rx.try_recv().unwrap()["event"], "ended");
        output.send(TerminalEvent::ShellExited);
        let (next, rx) = listener();
        output.attach(next).unwrap();
        assert_eq!(rx.try_recv().unwrap()["event"], "replay");
        assert_eq!(rx.try_recv().unwrap()["event"], "shellExited");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn disconnected_reader_keeps_only_a_bounded_tail() {
        let output = Output::default();
        output.send(TerminalEvent::Output(vec![0]));
        output.send(TerminalEvent::Output(vec![1; MAX_REPLAY + 1]));
        output.send(TerminalEvent::Output(vec![2]));
        let stream = output.0.lock().unwrap();
        assert_eq!(stream.tail.len(), MAX_REPLAY);
        assert_eq!(stream.tail.front(), Some(&1));
        assert_eq!(stream.tail.back(), Some(&2));
    }
}
