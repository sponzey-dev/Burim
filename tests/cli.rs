use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn attach_reports_when_it_cannot_locate_the_local_codex_daemon() {
    let output = Command::new(env!("CARGO_BIN_EXE_burim"))
        .args(["attach", ".", "--codex", "/missing/codex"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("locate the local Codex daemon"), "{error}");
    assert!(error.contains("/missing/codex"), "{error}");
}

#[test]
fn reports_an_invalid_project_before_starting_codex() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing");
    for path in ["/dev/null", missing.to_str().unwrap()] {
        let output = Command::new(env!("CARGO_BIN_EXE_burim"))
            .args(["start", path, "--codex", "/missing/codex"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("project directory"));
        assert!(error.contains(path));
    }
}

#[test]
fn reports_the_missing_codex_executable() {
    let output = Command::new(env!("CARGO_BIN_EXE_burim"))
        .args(["start", ".", "--codex", "/missing/codex"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("start Codex"));
    assert!(error.contains("/missing/codex"));
}

#[test]
fn distinguishes_normal_server_exit_from_failure_and_allows_a_new_session() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex");
    for status in [23, 0] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_burim"))
            .args(["start", ".", "--codex", fixture])
            .env("BURIM_TEST_SERVER_EXIT", status.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Keep stdin open so that Codex exiting drives the result.
        let _input = child.stdin.take().unwrap();
        let output = child.wait_with_output().unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stdout.contains("Status: ready"), "{stdout}");
        if status == 0 {
            assert!(output.status.success(), "{stderr}");
            assert!(stdout.contains("Status: session ended"), "{stdout}");
        } else {
            assert!(!output.status.success());
            assert!(
                stderr.contains("Codex session failed (exit status: 23)"),
                "{stderr}"
            );
        }
    }
}

#[test]
fn sends_an_answer_and_follow_up_through_the_same_thread() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex");
    let mut child = Command::new(env!("CARGO_BIN_EXE_burim"))
        .args(["start", ".", "--codex", fixture])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            if send.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    let mut await_line = |expected: &str| {
        let mut seen = Vec::new();
        loop {
            match lines.recv_timeout(Duration::from_secs(3)) {
                Ok(line) if line.contains(expected) => return,
                Ok(line) => seen.push(line),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("waiting for {expected}: {error}. Received: {seen:?}");
                }
            }
        }
    };
    await_line("Status: ready");
    writeln!(input, "first message").unwrap();
    await_line("Status: working");
    await_line("Status: unknown");
    await_line("Status: input required");
    writeln!(input, "/answer 2").unwrap();
    await_line("Recorded Blue");
    await_line("Status: turn completed");
    writeln!(input, "second message").unwrap();
    await_line("Same thread confirmed");
    await_line("Status: turn completed");
    writeln!(input, "/quit").unwrap();
    await_line("Status: session ended");
    assert!(child.wait().unwrap().success());
}
