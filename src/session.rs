use crate::local::Connection;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread;

pub(crate) enum Event {
    Server(Value),
    ServerClosed(Result<(), String>),
    Input(io::Result<String>),
    InputClosed,
    Diagnostic(String),
    Answer {
        request: u64,
        text: String,
        reply: Option<Sender<Result<(), String>>>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Start,
    Workspace,
    Attach,
}

enum Transport {
    Owned { child: Child, input: ChildStdin },
    External(Connection),
}

struct Server {
    transport: Transport,
    next_id: u64,
}

impl Server {
    fn start(
        executable: &Path,
        directory: &Path,
        events: Sender<Event>,
        mode: Mode,
    ) -> Result<Self, String> {
        let mut command = Command::new(executable);
        command.arg("app-server");
        if mode == Mode::Workspace {
            command.args(["--enable", "default_mode_request_user_input"]);
            command.stderr(Stdio::piped());
        }
        let mut child = command
            .current_dir(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("start Codex {}: {error}", executable.display()))?;
        let output = child.stdout.take().expect("piped stdout");
        let input = child.stdin.take().expect("piped stdin");
        if let Some(stderr) = child.stderr.take() {
            let diagnostics = events.clone();
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if diagnostics.send(Event::Diagnostic(line)).is_err() {
                        break;
                    }
                }
            });
        }
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let message = line.map_err(|error| error.to_string()).and_then(|line| {
                    serde_json::from_str(&line)
                        .map_err(|error| format!("invalid Codex message: {error}"))
                });
                match message {
                    Ok(message) => {
                        if events.send(Event::Server(message)).is_err() {
                            return;
                        }
                    }
                    Err(error) => {
                        let _ = events.send(Event::ServerClosed(Err(error)));
                        return;
                    }
                }
            }
            let _ = events.send(Event::ServerClosed(Ok(())));
        });
        Ok(Self {
            transport: Transport::Owned { child, input },
            next_id: 1,
        })
    }

    fn attach(executable: &Path, events: Sender<Event>) -> Result<Self, String> {
        Ok(Self {
            transport: Transport::External(Connection::open(executable, events)?),
            next_id: 1,
        })
    }

    fn send(&mut self, message: Value) -> Result<(), String> {
        match &mut self.transport {
            Transport::Owned { input, .. } => {
                writeln!(input, "{message}").map_err(|error| format!("send to Codex: {error}"))
            }
            Transport::External(connection) => connection.send(message),
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"id": id, "method": method, "params": params}))?;
        Ok(id)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Transport::Owned { child, .. } = &mut self.transport {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

#[derive(PartialEq, Eq)]
enum State {
    Ready,
    Working,
    Unknown,
}

struct Request {
    key: u64,
    id: Value,
    method: String,
    params: Value,
}

impl Request {
    fn show(&self, output: &mut impl FnMut(Output)) {
        output(Output::Status("input required".into()));
        output(Output::Text(self.details()));
    }

    fn pending(&self) -> PendingRequest {
        PendingRequest {
            key: self.key,
            kind: if self.method == "item/tool/requestUserInput" {
                "question"
            } else {
                "approval"
            },
            details: self.details(),
        }
    }

    fn details(&self) -> String {
        let mut details = String::new();
        macro_rules! println {
            ($($arg:tt)*) => { details.push_str(&format!("{}\n", format_args!($($arg)*))) };
        }
        match self.method.as_str() {
            "item/tool/requestUserInput" => {
                if let Some(questions) = self.params["questions"].as_array() {
                    for question in questions {
                        println!("{}", question["question"].as_str().unwrap_or("Question"));
                        if let Some(options) = question["options"].as_array() {
                            for (index, option) in options.iter().enumerate() {
                                println!(
                                    "  {}. {}",
                                    index + 1,
                                    option["label"].as_str().unwrap_or("")
                                );
                            }
                        }
                    }
                }
                println!(
                    "Use /answer followed by your answer. Separate answers with | for multiple questions."
                );
            }
            _ => {
                for key in ["reason", "command", "cwd", "itemId"] {
                    if let Some(value) = self.params[key].as_str() {
                        println!("{key}: {value}");
                    }
                }
                println!("Use /answer accept or /answer decline.");
            }
        }
        details
    }

    fn answer(&self, input: &str) -> Option<Value> {
        match self.method.as_str() {
            "item/tool/requestUserInput" => {
                let questions = self.params["questions"].as_array()?;
                let values: Vec<_> = input.split('|').map(str::trim).collect();
                if values.len() != questions.len() || values.iter().any(|value| value.is_empty()) {
                    return None;
                }
                let mut answers = serde_json::Map::new();
                for (question, value) in questions.iter().zip(values) {
                    let chosen = value
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| index.checked_sub(1))
                        .and_then(|index| question["options"].get(index))
                        .and_then(|option| option["label"].as_str())
                        .unwrap_or(value);
                    answers.insert(
                        question["id"].as_str()?.to_owned(),
                        json!({"answers": [chosen]}),
                    );
                }
                Some(json!({"answers": answers}))
            }
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
                if matches!(input, "accept" | "decline") =>
            {
                Some(json!({"decision": input}))
            }
            _ => None,
        }
    }
}

pub fn run(executable: &Path, directory: &Path, mode: Mode) -> Result<(), String> {
    let (send, events) = mpsc::channel();
    let input_send = send.clone();
    read_input(move |event| input_send.send(event).is_ok());
    drive(
        executable,
        directory,
        mode,
        send,
        events,
        |output| match output {
            Output::Text(text) => {
                print!("{text}");
                let _ = io::stdout().flush();
            }
            Output::Error(error) => eprint!("{error}"),
            Output::Status(status) => println!("Status: {status}"),
            Output::Pending(_) => {}
        },
    )
}

pub(crate) enum Output {
    Text(String),
    Error(String),
    Status(String),
    Pending(Vec<PendingRequest>),
}

pub(crate) struct PendingRequest {
    pub key: u64,
    pub kind: &'static str,
    pub details: String,
}

pub(crate) fn read_input(mut send: impl FnMut(Event) -> bool + Send + 'static) {
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if !send(Event::Input(line)) {
                return;
            }
        }
        send(Event::InputClosed);
    });
}

pub(crate) fn drive(
    executable: &Path,
    directory: &Path,
    mode: Mode,
    send: Sender<Event>,
    events: mpsc::Receiver<Event>,
    mut output: impl FnMut(Output),
) -> Result<(), String> {
    macro_rules! println {
        ($($arg:tt)*) => { output(Output::Text(format!("{}\n", format_args!($($arg)*)))) };
    }
    macro_rules! eprintln {
        ($($arg:tt)*) => { output(Output::Error(format!("{}\n", format_args!($($arg)*)))) };
    }
    let mut server = match mode {
        Mode::Start | Mode::Workspace => Server::start(executable, directory, send.clone(), mode)?,
        Mode::Attach => Server::attach(executable, send.clone())?,
    };
    let initialize_id = server.request("initialize", json!({
        "clientInfo": {"name": "burim", "title": "Sponzey Burim", "version": env!("CARGO_PKG_VERSION")}
    }))?;
    let mut start_id = None;
    let mut loaded_id = None;
    let mut list_id = None;
    let mut verify_id = None;
    let mut selected = None::<String>;
    let mut loaded = HashSet::<String>::new();
    let mut candidates = HashSet::<String>::new();
    let mut thread_id = None::<String>;
    let mut turn_request = None;
    let mut state = State::Unknown;
    let mut requests = Vec::<Request>::new();
    let mut next_request_key = 1;
    let mut answered = Vec::<Value>::new();
    let mut streamed_messages = HashSet::<String>::new();

    for event in events {
        match event {
            Event::Diagnostic(line) => output(Output::Error(format!("{line}\n"))),
            Event::ServerClosed(Ok(())) => {
                let Transport::Owned { child, .. } = &mut server.transport else {
                    return Err("external Codex connection closed".into());
                };
                let status = child.wait().map_err(|error| error.to_string())?;
                if status.success() && thread_id.is_some() {
                    output(Output::Status("session ended".into()));
                    return Ok(());
                }
                return Err(format!("Codex session failed ({status})"));
            }
            Event::ServerClosed(Err(error)) => return Err(error),
            Event::InputClosed => {
                detach(&mut server, mode, thread_id.as_deref(), &mut output)?;
                return Ok(());
            }
            event @ (Event::Input(_) | Event::Answer { .. }) => {
                let (line, request_key, reply) = match event {
                    Event::Input(line) => (line.map_err(|error| error.to_string())?, None, None),
                    Event::Answer {
                        request,
                        text,
                        reply,
                    } => (format!("/answer {}", text.trim()), Some(request), reply),
                    _ => unreachable!(),
                };
                let text = line.trim();
                if text == "/quit" {
                    detach(&mut server, mode, thread_id.as_deref(), &mut output)?;
                    return Ok(());
                }
                if text.is_empty() {
                    continue;
                }
                if mode == Mode::Attach && thread_id.is_none() {
                    if let Some(target) = text.strip_prefix("/attach ")
                        && candidates.contains(target)
                        && verify_id.is_none()
                        && start_id.is_none()
                    {
                        selected = Some(target.to_owned());
                        verify_id = Some(server.request("thread/loaded/list", json!({}))?);
                    } else {
                        eprintln!("Select an available session with /attach <session id>.");
                    }
                } else if request_key.is_some() || text.starts_with("/answer ") {
                    let answer = text.strip_prefix("/answer ").unwrap_or_default();
                    let index = match request_key {
                        Some(key) => requests.iter().position(|request| request.key == key),
                        None => (!requests.is_empty()).then_some(0),
                    };
                    if let Some(index) = index
                        && let Some(result) = requests[index].answer(answer.trim())
                    {
                        let sent = server.send(json!({"id": requests[index].id, "result": result}));
                        if let Some(reply) = reply {
                            let _ = reply.send(sent.clone());
                        }
                        sent?;
                        answered.push(requests.remove(index).id);
                        output(Output::Pending(
                            requests.iter().map(Request::pending).collect(),
                        ));
                        if let Some(next) = requests.first() {
                            next.show(&mut output);
                        }
                    } else {
                        let message = "No pending request accepts that answer.";
                        if let Some(reply) = reply {
                            let _ = reply.send(Err(message.into()));
                        } else {
                            eprintln!("{message}");
                        }
                    }
                } else if let Some(thread_id) = &thread_id
                    && state == State::Ready
                {
                    turn_request = Some(server.request(
                        "turn/start",
                        json!({
                            "threadId": thread_id, "input": [{"type": "text", "text": text}]
                        }),
                    )?);
                    state = State::Working;
                    output(Output::Status("working".into()));
                } else {
                    eprintln!("Codex cannot start a new turn in the current state.");
                }
            }
            Event::Server(message) => {
                let method = message["method"].as_str();
                let params = &message["params"];
                let id = message["id"].as_u64();
                if method.is_none() && id == Some(initialize_id) {
                    rpc_result(&message)?;
                    server.send(json!({"method": "initialized"}))?;
                    match mode {
                        Mode::Start | Mode::Workspace => {
                            start_id =
                                Some(server.request("thread/start", json!({"cwd": directory}))?);
                        }
                        Mode::Attach => {
                            loaded_id = Some(server.request("thread/loaded/list", json!({}))?);
                        }
                    }
                } else if method.is_none() && id.is_some() && id == loaded_id {
                    loaded = read_loaded(rpc_result(&message)?)?;
                    list_id = Some(server.request("thread/list", json!({"cwd": directory}))?);
                } else if method.is_none() && id.is_some() && id == list_id {
                    let result = rpc_result(&message)?;
                    let rows = result["data"]
                        .as_array()
                        .ok_or("Codex did not return a session list")?;
                    for row in rows {
                        if let Some(target) = row["id"].as_str()
                            && loaded.contains(target)
                            && row["cwd"]
                                .as_str()
                                .is_some_and(|path| Path::new(path) == directory)
                            && candidates.insert(target.to_owned())
                        {
                            let label = row["name"]
                                .as_str()
                                .or_else(|| row["preview"].as_str())
                                .unwrap_or_default();
                            let label: String = label
                                .chars()
                                .filter(|ch| !ch.is_control())
                                .take(120)
                                .collect();
                            println!("{target}  {label}");
                        }
                    }
                    if let Some(cursor) = result["nextCursor"].as_str() {
                        list_id =
                            Some(server.request(
                                "thread/list",
                                json!({"cwd": directory, "cursor": cursor}),
                            )?);
                    } else {
                        list_id = None;
                        if candidates.is_empty() {
                            return Err(format!(
                                "no running Codex sessions in {}",
                                directory.display()
                            ));
                        }
                        println!("Select a session with /attach <session id>, or /quit.");
                    }
                } else if method.is_none() && id.is_some() && id == verify_id {
                    verify_id = None;
                    let current = read_loaded(rpc_result(&message)?)?;
                    let target = selected.as_ref().expect("selected session");
                    if !current.contains(target) {
                        candidates.remove(target);
                        selected = None;
                        eprintln!("The selected session is no longer loaded.");
                    } else {
                        start_id =
                            Some(server.request("thread/resume", json!({"threadId": target}))?);
                    }
                } else if method.is_none() && id.is_some() && id == start_id {
                    start_id = None;
                    let result = rpc_result(&message)?;
                    let thread = &result["thread"];
                    let actual = thread["id"]
                        .as_str()
                        .ok_or("Codex did not return a session ID")?;
                    let cwd = thread["cwd"]
                        .as_str()
                        .ok_or("Codex did not return a project directory")?;
                    if mode == Mode::Attach
                        && (selected.as_deref() != Some(actual) || Path::new(cwd) != directory)
                    {
                        return Err("Codex returned a different session or project".into());
                    }
                    thread_id = Some(actual.to_owned());
                    let status = if mode != Mode::Attach {
                        state = State::Ready;
                        "ready"
                    } else {
                        observe_status(&mut state, &thread["status"])
                    };
                    println!("Session: {actual}\nProject: {cwd}");
                    output(Output::Status(status.into()));
                    match mode {
                        Mode::Attach => {
                            println!("Use /answer for a displayed request, or /quit to disconnect.")
                        }
                        Mode::Start => println!("Enter a message or /quit."),
                        Mode::Workspace => {}
                    }
                } else if method.is_none() && id.is_some() && id == turn_request {
                    turn_request = None;
                    if let Err(error) = rpc_result(&message) {
                        state = State::Ready;
                        eprintln!("{error}");
                    }
                } else if thread_id
                    .as_deref()
                    .is_some_and(|thread_id| params["threadId"] == thread_id)
                {
                    match method {
                        Some("item/agentMessage/delta") => {
                            if let Some(delta) = params["delta"].as_str() {
                                if let Some(item_id) = params["itemId"].as_str() {
                                    streamed_messages.insert(item_id.to_owned());
                                }
                                output(Output::Text(delta.to_owned()));
                            }
                        }
                        Some("item/completed") if params["item"]["type"] == "agentMessage" => {
                            let item = &params["item"];
                            let was_streamed = item["id"]
                                .as_str()
                                .is_some_and(|id| streamed_messages.remove(id));
                            if !was_streamed && let Some(text) = item["text"].as_str() {
                                println!("{text}");
                            }
                        }
                        Some("thread/status/changed") => {
                            let status = &params["status"];
                            if status["type"] == "notLoaded" && mode == Mode::Attach {
                                return Err("the external Codex session is no longer loaded".into());
                            }
                            output(Output::Status(observe_status(&mut state, status).into()));
                        }
                        Some("thread/closed") => {
                            return Err("Codex closed the selected session".into());
                        }
                        Some("turn/completed") => {
                            if !requests.is_empty() {
                                requests.clear();
                                output(Output::Pending(Vec::new()));
                            }
                            answered.clear();
                            streamed_messages.clear();
                            state = State::Ready;
                            output(Output::Text("\n".into()));
                            output(Output::Status(format!(
                                "turn {}",
                                params["turn"]["status"].as_str().unwrap_or("finished")
                            )));
                        }
                        Some("serverRequest/resolved") => {
                            let previous = requests.len();
                            requests.retain(|request| request.id != params["requestId"]);
                            if requests.len() != previous {
                                output(Output::Pending(
                                    requests.iter().map(Request::pending).collect(),
                                ));
                            }
                            if !answered.contains(&params["requestId"]) {
                                answered.push(params["requestId"].clone());
                            }
                            if let Some(next) = requests.first() {
                                next.show(&mut output);
                            }
                        }
                        Some(method) if !message["id"].is_null() => {
                            if answered.contains(&message["id"])
                                || requests.iter().any(|request| request.id == message["id"])
                            {
                                continue;
                            }
                            if matches!(
                                method,
                                "item/tool/requestUserInput"
                                    | "item/commandExecution/requestApproval"
                                    | "item/fileChange/requestApproval"
                            ) {
                                let request = Request {
                                    key: next_request_key,
                                    id: message["id"].clone(),
                                    method: method.into(),
                                    params: params.clone(),
                                };
                                if requests.is_empty() {
                                    request.show(&mut output);
                                }
                                requests.push(request);
                                next_request_key += 1;
                                output(Output::Pending(
                                    requests.iter().map(Request::pending).collect(),
                                ));
                            } else {
                                output(Output::Status(format!(
                                    "unknown (unsupported Codex request {method})"
                                )));
                                if mode != Mode::Attach {
                                    server.send(json!({"id": message["id"], "error": {"code": -32601, "message": "Unsupported Codex request"}}))?;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Err("Codex connection ended".into())
}

fn read_loaded(result: &Value) -> Result<HashSet<String>, String> {
    let rows = result["data"]
        .as_array()
        .ok_or("Codex did not return loaded sessions")?;
    Ok(rows
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect())
}

fn detach(
    server: &mut Server,
    mode: Mode,
    target: Option<&str>,
    output: &mut impl FnMut(Output),
) -> Result<(), String> {
    match mode {
        Mode::Start | Mode::Workspace => output(Output::Status("session ended".into())),
        Mode::Attach => {
            if let Some(target) = target {
                server.request("thread/unsubscribe", json!({"threadId": target}))?;
            }
            output(Output::Status("disconnected".into()));
        }
    }
    Ok(())
}

fn observe_status(state: &mut State, status: &Value) -> &'static str {
    match status["type"].as_str() {
        Some("idle") => {
            *state = State::Ready;
            "ready"
        }
        Some("active") => {
            *state = State::Working;
            if status["activeFlags"].as_array().is_some_and(|flags| {
                flags
                    .iter()
                    .any(|flag| flag == "waitingOnApproval" || flag == "waitingOnUserInput")
            }) {
                "input required"
            } else {
                "working"
            }
        }
        _ => {
            *state = State::Unknown;
            "unknown"
        }
    }
}

fn rpc_result(message: &Value) -> Result<&Value, String> {
    message.get("result").ok_or_else(|| {
        format!(
            "Codex: {}",
            message["error"]["message"]
                .as_str()
                .unwrap_or("invalid response")
        )
    })
}
