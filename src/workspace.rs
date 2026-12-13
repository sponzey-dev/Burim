mod dashboard;
mod editor;
#[cfg(target_os = "macos")]
mod external;

use crate::i18n::{Locale, Message, Text};
use crate::session::{self, Event, Mode, Output, PendingRequest, SessionStatus};
use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

const COMMANDS: &str = "Commands: /open <path>, /folders, /folder <number>, /start, /sessions, /session <number>, /end <number>, /alerts, /alert <number>, /answer <response>, /files [directory], /edit [file], /quit";

enum Update {
    Line(io::Result<String>, Sender<()>),
    InputClosed,
    Session(usize, Output),
    Finished(usize, Result<(), Text>),
    #[cfg(target_os = "macos")]
    External(Result<crate::watch::Snapshot, String>),
}

struct Session {
    folder: usize,
    input: Sender<Event>,
    worker: Option<JoinHandle<()>>,
    retired: bool,
    transcript: Vec<TranscriptLine>,
    partial: String,
    status: SessionStatus,
}

enum TranscriptLine {
    Text(String),
    Notice(Message),
    Input(String),
    Status(SessionStatus),
}

impl TranscriptLine {
    fn render(&self, locale: Locale) -> String {
        match self {
            Self::Text(line) => line.clone(),
            Self::Notice(message) => message
                .render(locale)
                .split('\n')
                .map(display_text)
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Input(input) => locale.format("tui.raw_input", &[("input", input)]),
            Self::Status(status) => locale.format(
                "tui.status",
                &[("status", &display_text(&status.render(locale)))],
            ),
        }
    }
}

struct Alert {
    session: usize,
    request: PendingRequest,
    pending: bool,
}

struct Workspace {
    executable: PathBuf,
    send: Sender<Update>,
    folders: Vec<PathBuf>,
    sessions: Vec<Session>,
    folder: Option<usize>,
    selected: Option<usize>,
    alerts: Vec<Alert>,
    selected_alert: Option<usize>,
    editor: Option<editor::Editor>,
    editing: bool,
    dashboard: bool,
    #[cfg(target_os = "macos")]
    external: external::External,
}

pub(crate) fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

pub(crate) fn run(args: &[OsString]) -> Result<(), String> {
    let mut paths = args;
    let mut executable = Path::new("codex");
    if let Some(flag) = args.iter().position(|arg| arg == "--codex") {
        let [_, value] = &args[flag..] else {
            return Err("workspace expects --codex <executable> after the folders".into());
        };
        executable = Path::new(value);
        paths = &args[..flag];
    }
    let (send, inbox) = mpsc::channel();
    let mut workspace = Workspace {
        executable: crate::executable_path(executable)?,
        send: send.clone(),
        folders: Vec::new(),
        sessions: Vec::new(),
        folder: None,
        selected: None,
        alerts: Vec::new(),
        selected_alert: None,
        editor: None,
        editing: false,
        dashboard: interactive(),
        #[cfg(target_os = "macos")]
        external: external::External::default(),
    };
    if workspace.dashboard {
        #[cfg(target_os = "macos")]
        let _watch = external::observe(send.clone());
        return dashboard::run(&mut workspace, &inbox, paths);
    }
    println!("Workspace\n{COMMANDS}");
    for path in paths {
        if let Err(error) = workspace.open(Path::new(path)) {
            println!("{}", display_text(&error));
        }
    }
    if !workspace.folders.is_empty() {
        workspace.select_folder(0);
    }
    #[cfg(target_os = "macos")]
    let _watch = external::observe(send.clone());
    // Wait for the workspace to finish each command before reading another
    // line, so the raw-mode editor can own stdin until it returns.
    thread::spawn(move || {
        let (permit, proceed) = mpsc::channel();
        for line in io::stdin().lock().lines() {
            if send.send(Update::Line(line, permit.clone())).is_err() || proceed.recv().is_err() {
                return;
            }
        }
        let _ = send.send(Update::InputClosed);
    });
    for update in &inbox {
        match update {
            Update::InputClosed => {
                if workspace.editor.as_ref().is_some_and(editor::Editor::dirty) {
                    return Err("Input closed with unsaved edits.".into());
                }
                break;
            }
            Update::Line(line, permit) => {
                let line = line.map_err(|error| error.to_string())?;
                match workspace.handle_line(line.trim(), &inbox) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(error) => println!("{}", display_text(&error)),
                }
                let _ = permit.send(());
            }
            update => workspace.background(update),
        }
        let _ = io::stdout().flush();
    }
    Ok(())
}

impl Workspace {
    fn background(&mut self, update: Update) {
        match update {
            Update::Session(id, _) | Update::Finished(id, _) if self.sessions[id].retired => {}
            Update::Session(id, output) => self.receive(id, output),
            Update::Finished(id, result) => self.finish(id, result),
            #[cfg(target_os = "macos")]
            Update::External(result) => {
                self.external
                    .update(result, &self.folders, !self.editing && !self.dashboard)
            }
            Update::Line(..) | Update::InputClosed => unreachable!("input is paused in the editor"),
        }
    }

    fn handle_line(&mut self, line: &str, inbox: &Receiver<Update>) -> Result<bool, String> {
        let (command, argument) = line.split_once(' ').unwrap_or((line, ""));
        match command {
            "/edit" => {
                let argument = argument.trim();
                if self.editor.is_none() {
                    if argument.is_empty() {
                        return Err("Use /files to find a file and /edit <file> to open it.".into());
                    }
                    let folder = self.folder.ok_or("Open or select a folder first.")?;
                    self.editor = Some(
                        editor::Editor::open(
                            folder,
                            &self.folders[folder],
                            Path::new(argument),
                            self.selected,
                        )
                        .map_err(|error| format!("Open file {argument}. {error}"))?,
                    );
                } else if !argument.is_empty() {
                    return Err("Use /edit to resume and close the current file first.".into());
                }
                self.edit(inbox, false)
            }
            "/quit" if self.editor.as_ref().is_some_and(editor::Editor::dirty) => {
                self.edit(inbox, true)
            }
            "/quit" => Ok(true),
            _ => self.command(line).map(|()| false),
        }
    }

    fn edit(&mut self, inbox: &Receiver<Update>, quitting: bool) -> Result<bool, String> {
        let mut editor = self.editor.take().expect("open editor");
        self.editing = true;
        let outcome = editor.run(quitting, || {
            for update in inbox.try_iter().take(256) {
                self.background(update);
            }
            let count = self.alerts.iter().filter(|alert| alert.pending).count();
            if count > 0 {
                format!("{count} pending · Ctrl+G")
            } else {
                String::new()
            }
        });
        self.editing = false;
        match outcome {
            Ok(editor::Exit::Close) => {
                if let Some(session) = editor.session {
                    self.select_session(session);
                } else if let Some(folder) = editor.folder {
                    self.select_folder(folder);
                }
                Ok(false)
            }
            Ok(editor::Exit::Quit | editor::Exit::QuitApp | editor::Exit::CloseWorkspace) => {
                Ok(true)
            }
            Ok(editor::Exit::Suspend) => {
                self.editor = Some(editor);
                println!("File suspended. /edit to resume.");
                self.command("/alerts")?;
                Ok(false)
            }
            Err(error) => {
                if editor.dirty() {
                    self.editor = Some(editor);
                }
                Err(error.to_string())
            }
        }
    }

    fn open(&mut self, path: &Path) -> Result<(), String> {
        let path = crate::project_directory(path).map_err(|error| error.to_string())?;
        let id = self.register_folder(path);
        self.select_folder(id);
        Ok(())
    }

    fn register_folder(&mut self, path: PathBuf) -> usize {
        self.folders
            .iter()
            .position(|folder| folder == &path)
            .unwrap_or_else(|| {
                self.folders.push(path);
                self.folders.len() - 1
            })
    }

    fn folder_label(&self, id: usize) -> String {
        display_text(&self.folders[id].to_string_lossy())
    }

    fn select_folder(&mut self, id: usize) {
        self.folder = Some(id);
        self.selected = None;
        self.selected_alert = None;
        if self.dashboard {
            return;
        }
        println!("Folder {}  {}", id + 1, self.folder_label(id));
        self.list_sessions(id);
    }

    fn list_sessions(&self, folder: usize) {
        for (id, session) in self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| session.folder == folder)
        {
            let waiting = self
                .alerts
                .iter()
                .filter(|alert| alert.pending && alert.session == id)
                .count();
            println!(
                "  #{} Codex · {}{}",
                id + 1,
                session.status,
                waiting_label(waiting)
            );
        }
        #[cfg(target_os = "macos")]
        self.external.list(folder, &self.folders);
    }

    fn select_session(&mut self, id: usize) {
        let session = &self.sessions[id];
        self.folder = Some(session.folder);
        self.selected = Some(id);
        self.selected_alert = None;
        if self.dashboard {
            return;
        }
        println!(
            "Session #{} Codex · {} · {}",
            id + 1,
            self.folder_label(session.folder),
            session.status
        );
        for line in &session.transcript {
            println!("[#{}] {}", id + 1, line.render(Locale::En));
        }
    }

    fn start(&mut self, folder: usize) {
        let id = self.sessions.len();
        let (input, events) = mpsc::channel();
        let server_input = input.clone();
        let executable = self.executable.clone();
        let directory = self.folders[folder].clone();
        let send = self.send.clone();
        let worker = thread::spawn(move || {
            let result = session::drive(
                &executable,
                &directory,
                Mode::Workspace,
                server_input,
                events,
                |output| {
                    let _ = send.send(Update::Session(id, output));
                },
            );
            let _ = send.send(Update::Finished(id, result));
        });
        self.sessions.push(Session {
            folder,
            input,
            worker: Some(worker),
            retired: false,
            transcript: Vec::new(),
            partial: String::new(),
            status: SessionStatus::Starting,
        });
        self.select_session(id);
    }

    fn command(&mut self, line: &str) -> Result<(), String> {
        let (command, argument) = line.split_once(' ').unwrap_or((line, ""));
        let argument = argument.trim();
        match command {
            "/open" => self.open(Path::new(argument))?,
            "/folders" => {
                for id in 0..self.folders.len() {
                    let selected = if self.folder == Some(id) { " *" } else { "" };
                    let waiting = self
                        .alerts
                        .iter()
                        .filter(|alert| alert.pending && self.sessions[alert.session].folder == id)
                        .count();
                    println!(
                        "{}  {}{selected}{}",
                        id + 1,
                        self.folder_label(id),
                        waiting_label(waiting)
                    );
                    self.list_sessions(id);
                }
            }
            "/folder" => self.select_folder(number(argument, self.folders.len(), "folder")?),
            "/start" => self.start(self.folder.ok_or("Open or select a folder first.")?),
            "/sessions" => self.list_sessions(self.folder.ok_or("Open or select a folder first.")?),
            "/files" => {
                let folder = self.folder.ok_or("Open or select a folder first.")?;
                let relative = Path::new(argument);
                let entries = editor::files(&self.folders[folder], relative)
                    .map_err(|error| format!("List files in {}. {error}", relative.display()))?;
                println!("Files · {}", self.folder_label(folder));
                for entry in entries {
                    println!(
                        "  {}{}",
                        display_text(&entry.to_string_lossy()),
                        if self.folders[folder].join(&entry).is_dir() {
                            "/"
                        } else {
                            ""
                        }
                    );
                }
            }
            "/session" => self.select_session(number(argument, self.sessions.len(), "session")?),
            "/end" => {
                let id = number(argument, self.sessions.len(), "session")?;
                self.send_to(id, Event::InputClosed)?;
            }
            "/alerts" => {
                if !self.alerts.iter().any(|alert| alert.pending) {
                    println!("No pending alerts.");
                }
                for (id, alert) in self.alerts.iter().enumerate() {
                    if alert.pending {
                        self.print_alert(id);
                    }
                }
            }
            "/alert" => self.open_alert(number(argument, self.alerts.len(), "alert")?),
            "/answer" if self.selected_alert.is_some() => {
                let alert = &self.alerts[self.selected_alert.expect("selected alert")];
                if !alert.pending {
                    return Err("Select a live request before answering.".into());
                }
                self.send_to(
                    alert.session,
                    Event::Answer {
                        request: alert.request.key,
                        text: argument.to_owned(),
                        reply: None,
                    },
                )?;
            }
            "/help" => println!("{COMMANDS}"),
            "" => {}
            _ => self.send_to(
                self.selected.ok_or("Start or select a session first.")?,
                Event::Input(Ok(line.to_owned())),
            )?,
        }
        Ok(())
    }

    fn print_alert(&self, id: usize) {
        let alert = &self.alerts[id];
        let folder = self.sessions[alert.session].folder;
        println!(
            "Alert {} · {} · Session #{} · {}",
            id + 1,
            alert.request.kind,
            alert.session + 1,
            self.folder_label(folder)
        );
    }

    fn open_alert(&mut self, id: usize) {
        let session_id = self.alerts[id].session;
        if self.alerts[id].pending {
            self.select_session(session_id);
            self.print_alert(id);
            for line in self.alerts[id].request.command_line_details().lines() {
                println!("{}", display_text(line));
            }
        } else {
            let message = if self.sessions[session_id].worker.is_none() {
                "has ended"
            } else {
                "request is no longer pending"
            };
            println!("Alert {} · Session #{} {message}.", id + 1, session_id + 1);
        }
        self.selected_alert = Some(id);
    }

    fn pending(&mut self, session: usize, requests: Vec<PendingRequest>) {
        for alert in self
            .alerts
            .iter_mut()
            .filter(|alert| alert.session == session)
        {
            alert.pending = requests
                .iter()
                .any(|request| request.key == alert.request.key);
        }
        for request in requests {
            if !self
                .alerts
                .iter()
                .any(|alert| alert.session == session && alert.request.key == request.key)
            {
                self.alerts.push(Alert {
                    session,
                    request,
                    pending: true,
                });
                if !self.dashboard && !self.editing {
                    self.print_alert(self.alerts.len() - 1);
                }
            }
        }
    }

    fn send_to(&self, id: usize, input: Event) -> Result<(), String> {
        self.sessions[id]
            .input
            .send(input)
            .map_err(|_| format!("Session #{} has ended.", id + 1))
    }

    fn receive(&mut self, id: usize, output: Output) {
        let session = &mut self.sessions[id];
        let (text, error) = match output {
            Output::Text(text) => (text, false),
            Output::Error(Text::Plain(text)) => (text, true),
            Output::Notice(message) => {
                self.record_notice(id, message, false);
                return;
            }
            Output::Error(Text::Localized(message)) => {
                self.record_notice(id, message, true);
                return;
            }
            Output::Request(request) if self.dashboard => {
                for line in request.details {
                    let output = match line {
                        Text::Plain(line) => Output::Text(format!("{line}\n")),
                        Text::Localized(message) => Output::Notice(message),
                    };
                    self.receive(id, output);
                }
                return;
            }
            Output::Request(request) => (request.command_line_details(), false),
            Output::Pending(requests) => {
                self.pending(id, requests);
                return;
            }
            Output::Status(status) => {
                if status != SessionStatus::InputRequired {
                    session.status = status.clone();
                }
                if !session.partial.is_empty() {
                    let partial = std::mem::take(&mut session.partial);
                    if !self.dashboard && !self.editing && self.selected == Some(id) {
                        println!("[#{}] {partial}", id + 1);
                    }
                    session.transcript.push(TranscriptLine::Text(partial));
                }
                let line = TranscriptLine::Status(status);
                if !self.dashboard && !self.editing && self.selected == Some(id) {
                    println!("[#{}] {}", id + 1, line.render(Locale::En));
                }
                session.transcript.push(line);
                return;
            }
        };
        for part in text.split_inclusive('\n') {
            if let Some(line) = part.strip_suffix('\n') {
                session.partial.push_str(&display_text(line));
                let line = std::mem::take(&mut session.partial);
                if !self.dashboard && !self.editing && (self.selected == Some(id) || error) {
                    println!("[#{}] {line}", id + 1);
                }
                session.transcript.push(TranscriptLine::Text(line));
            } else {
                session.partial.push_str(&display_text(part));
            }
        }
    }

    fn record_notice(&mut self, id: usize, message: Message, error: bool) {
        let session = &mut self.sessions[id];
        let echo = !self.dashboard && !self.editing && (self.selected == Some(id) || error);
        if !session.partial.is_empty() {
            let partial = std::mem::take(&mut session.partial);
            if echo {
                println!("[#{}] {partial}", id + 1);
            }
            session.transcript.push(TranscriptLine::Text(partial));
        }
        let line = TranscriptLine::Notice(message);
        if echo {
            println!("[#{}] {}", id + 1, line.render(Locale::En));
        }
        session.transcript.push(line);
    }

    fn finish(&mut self, id: usize, result: Result<(), Text>) {
        self.pending(id, Vec::new());
        let session = &mut self.sessions[id];
        if let Some(worker) = session.worker.take() {
            let _ = worker.join();
        }
        if !session.partial.is_empty() {
            let line = std::mem::take(&mut session.partial);
            if !self.dashboard && !self.editing && self.selected == Some(id) {
                println!("[#{}] {line}", id + 1);
            }
            session.transcript.push(TranscriptLine::Text(line));
        }
        session.status = match result {
            Ok(()) => SessionStatus::Ended,
            Err(error) => SessionStatus::Failed(error),
        };
        if !self.dashboard && !self.editing {
            println!("[#{}] {}", id + 1, session.status);
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        for session in &self.sessions {
            let _ = session.input.send(Event::InputClosed);
        }
        for session in &mut self.sessions {
            if let Some(worker) = session.worker.take() {
                let _ = worker.join();
            }
        }
    }
}

fn number(input: &str, length: usize, subject: &str) -> Result<usize, String> {
    input
        .parse::<usize>()
        .ok()
        .and_then(|value| value.checked_sub(1))
        .filter(|id| *id < length)
        .ok_or_else(|| format!("Unknown {subject} number."))
}

fn waiting_label(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        format!(" [{count} waiting]")
    }
}

fn display_text(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || *ch == '\t')
        .collect()
}
