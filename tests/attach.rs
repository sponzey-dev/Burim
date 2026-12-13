use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use tungstenite::{Message, WebSocket, accept};

fn receive(socket: &mut WebSocket<UnixStream>) -> Value {
    serde_json::from_str(socket.read().unwrap().into_text().unwrap().as_str()).unwrap()
}

fn send(socket: &mut WebSocket<UnixStream>, message: Value) {
    socket
        .send(Message::Text(message.to_string().into()))
        .unwrap()
}

fn reply(socket: &mut WebSocket<UnixStream>, method: &str, result: Value) -> Value {
    let request = receive(socket);
    assert_eq!(request["method"], method);
    send(socket, json!({"id": request["id"], "result": result}));
    request
}

#[test]
fn selects_a_loaded_thread_answers_its_pending_request_and_unsubscribes() {
    exercise_attached_session(false);
}

#[test]
fn stops_the_client_when_the_server_closes_the_selected_thread() {
    exercise_attached_session(true);
}

fn exercise_attached_session(server_closes_thread: bool) {
    let directory = tempfile::Builder::new()
        .prefix("burim-")
        .tempdir_in("/tmp")
        .unwrap();
    let socket_path = directory.path().join("local.sock");
    let listener = UnixListener::bind(&socket_path).unwrap();
    let project = directory.path().canonicalize().unwrap();
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex");
    let requested_project = project.clone();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let timeout = Some(Duration::from_secs(4));
        stream.set_read_timeout(timeout).unwrap();
        stream.set_write_timeout(timeout).unwrap();
        let mut socket = accept(stream).unwrap();
        reply(&mut socket, "initialize", json!({}));
        assert_eq!(receive(&mut socket)["method"], "initialized");
        reply(
            &mut socket,
            "thread/loaded/list",
            json!({"data": ["wanted", "same-folder", "other-folder"]}),
        );
        reply(
            &mut socket,
            "thread/list",
            json!({
                "data": [
                    {"id": "wanted", "cwd": requested_project, "preview": "visible"},
                    {"id": "same-folder", "cwd": requested_project, "preview": "separate conversation"},
                    {"id": "other-folder", "cwd": "/elsewhere", "preview": "unrelated"},
                    {"id": "saved-only", "cwd": requested_project, "preview": "cold history"}
                ],
                "nextCursor": null
            }),
        );
        reply(
            &mut socket,
            "thread/loaded/list",
            json!({"data": ["wanted", "same-folder"]}),
        );
        let request = reply(
            &mut socket,
            "thread/resume",
            json!({
                "thread": {"id": "wanted", "cwd": requested_project,
                    "status": {"type": "active", "activeFlags": ["waitingOnUserInput"]}}
            }),
        );
        assert_eq!(request["params"]["threadId"], "wanted");

        send(
            &mut socket,
            json!({"method": "thread/closed", "params": {"threadId": "same-folder"}}),
        );
        for (id, target) in [(4, "same-folder"), (5, "other-folder"), (6, "wanted")] {
            let question = if target == "wanted" {
                "Color?"
            } else {
                "Unselected question"
            };
            send(
                &mut socket,
                json!({"method": "item/tool/requestUserInput", "id": id,
                "params": {"threadId": target, "questions": [
                    {"id": "color", "question": question, "options": [{"label": "Blue"}]}
                ]}}),
            );
        }
        let answer = receive(&mut socket);
        assert_eq!(
            answer,
            json!({"id": 6, "result": {"answers": {"color": {"answers": ["Blue"]}}}})
        );
        send(
            &mut socket,
            json!({"method": "serverRequest/resolved", "params": {"threadId": "wanted", "requestId": 7}}),
        );
        for (id, question) in [
            (7, "Already answered in the terminal"),
            (8, "Follow-up color?"),
        ] {
            send(
                &mut socket,
                json!({"method": "item/tool/requestUserInput", "id": id,
                "params": {"threadId": "wanted", "questions": [
                    {"id": "follow-up", "question": question, "options": [{"label": "Red"}]}
                ]}}),
            );
        }
        assert_eq!(
            receive(&mut socket),
            json!({"id": 8, "result": {"answers": {"follow-up": {"answers": ["Red"]}}}})
        );
        if server_closes_thread {
            send(
                &mut socket,
                json!({"method": "thread/closed", "params": {"threadId": "wanted"}}),
            );
        } else {
            let unsubscribe = receive(&mut socket);
            assert_eq!(unsubscribe["method"], "thread/unsubscribe");
            assert_eq!(unsubscribe["params"]["threadId"], "wanted");
        }
        assert!(matches!(socket.read(), Ok(Message::Close(_))));
    });

    let mut child = Command::new(env!("CARGO_BIN_EXE_burim"))
        .args(["attach", project.to_str().unwrap(), "--codex", fixture])
        .env("BURIM_TEST_SOCKET", socket_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (send_output, output) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if send_output.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    let mut input = child.stdin.take().unwrap();
    let mut observed = Vec::new();
    let mut wait_for = |expected: &str| loop {
        match output.recv_timeout(Duration::from_secs(5)) {
            Ok(line) => {
                let reached = line.contains(expected);
                observed.push(line);
                if reached {
                    break;
                }
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{expected}: {error}. Observed: {observed:?}");
            }
        }
    };
    wait_for("Select a session");
    writeln!(input, "/attach wanted").unwrap();
    wait_for("Color?");
    writeln!(input, "/answer 1").unwrap();
    wait_for("Follow-up color?");
    writeln!(input, "/answer Red").unwrap();
    if !server_closes_thread {
        writeln!(input, "/quit").unwrap();
        wait_for("Status: disconnected");
    }
    server.join().unwrap();
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.success(), !server_closes_thread);
    if server_closes_thread {
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            error.contains("Codex closed the selected session"),
            "{error}"
        );
    }
    assert!(observed.iter().any(|line| line == "wanted  visible"));
    assert!(
        observed
            .iter()
            .any(|line| line == "same-folder  separate conversation")
    );
    assert!(!observed.iter().any(|line| line == "Unselected question"));
    assert!(
        !observed
            .iter()
            .any(|line| line.contains("Already answered"))
    );
    assert!(
        observed
            .iter()
            .all(|line| !line.contains("other-folder") && !line.contains("saved-only"))
    );
}
