use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

struct Workspace {
    child: Child,
    input: ChildStdin,
    lines: Receiver<String>,
}

impl Workspace {
    fn start(a: &std::path::Path, b: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_burim"))
            .arg("workspace")
            .args([a, b])
            .args([
                "--codex",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex"),
            ])
            .env("BURIM_TEST_WORKSPACE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            lines,
        }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.input, "{line}").unwrap();
    }

    fn expect(&self, expected: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        while let Ok(line) = self
            .lines
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if line.contains(expected) {
                return;
            }
            seen.push(line);
        }
        panic!("Expected {expected:?}, received {seen:?}");
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn keeps_same_named_projects_and_three_sessions_independent() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("client-a/api");
    let b = temp.path().join("client-b/api");
    for (path, marker) in [(&a, "alpha"), (&b, "beta")] {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(path.join("marker"), marker).unwrap();
    }
    let mut workspace = Workspace::start(&a, &b);
    workspace.expect("Workspace");
    workspace.send("/open /missing-burim-project");
    workspace.expect("open project directory");
    workspace.send("/start");
    workspace.expect("[#1] Status: ready");
    workspace.send("hold first");
    workspace.expect("[#1] Status: working");
    workspace.send("/start");
    workspace.expect("[#2] Status: ready");
    workspace.send("second");
    workspace.expect("alpha:second");
    workspace.send("/folder 2");
    workspace.send("/start");
    workspace.expect("[#3] Status: ready");
    workspace.send("third");
    workspace.expect("beta:third");
    std::fs::write(a.join("release"), "").unwrap();
    for _ in 0..100 {
        if a.join("received-first").exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(a.join("received-first").exists());
    workspace.send("/session 1");
    workspace.expect("alpha:hold first");
    workspace.send("/end 2");
    workspace.expect("[#2] Ended");
    workspace.send("after-end");
    workspace.expect("alpha:after-end");
    workspace.send("/session 3");
    workspace.send("still-live");
    workspace.expect("beta:still-live");
    workspace.send("/quit");
    assert!(workspace.child.wait().unwrap().success());
}

#[test]
fn routes_simultaneous_alerts_by_request_and_rejects_an_ended_target() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("client-a/api");
    let b = temp.path().join("client-b/api");
    for folder in [&a, &b] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("marker"), "project").unwrap();
    }
    let mut workspace = Workspace::start(&a, &b);
    workspace.expect("Workspace");
    workspace.send("/start");
    workspace.expect("[#1] Status: ready");
    workspace.send("/start");
    workspace.expect("[#2] Status: ready");
    workspace.send("/folder 2");
    workspace.send("/start");
    workspace.expect("[#3] Status: ready");

    workspace.send("/session 1");
    workspace.send("ask");
    workspace.expect("Alert 1 · question · Session #1");
    workspace.send("/session 2");
    workspace.send("approval");
    workspace.expect("Alert 2 · approval · Session #2");
    workspace.send("/session 3");
    workspace.send("/alerts");
    workspace.expect("Alert 1 · question · Session #1");
    workspace.expect("Alert 2 · approval · Session #2");
    workspace.send("/alert 2");
    workspace.expect("Approve fixture action");
    workspace.send("/answer accept");
    workspace.expect("approval accepted accept");
    workspace.expect("[#2] Status: turn completed");
    workspace.send("/folders");
    workspace.expect("[1 waiting]");
    workspace.send("/alert 1");
    workspace.expect("Which word?");
    workspace.send("/answer alpha");
    workspace.expect("ask accepted alpha");
    workspace.expect("[#1] Status: turn completed");
    workspace.send("/alerts");
    workspace.expect("No pending alerts");

    workspace.send("fail turn");
    workspace.expect("[#1] Status: unknown");
    workspace.expect("[#1] Status: turn failed");
    workspace.send("/alerts");
    workspace.expect("No pending alerts");

    workspace.send("ask");
    workspace.expect("Alert 3 · question · Session #1");
    workspace.send("/end 1");
    workspace.expect("[#1] Ended");
    workspace.send("/start");
    workspace.expect("[#4] Status: ready");
    workspace.send("/alert 3");
    workspace.expect("Alert 3 · Session #1 has ended");
    workspace.send("/answer stale");
    workspace.expect("Select a live request");
    workspace.send("/session 4");
    workspace.send("verify");
    workspace.expect("project:verify");
    workspace.send("/quit");
    assert!(workspace.child.wait().unwrap().success());
}

#[test]
fn finds_files_within_the_selected_project_and_reports_missing_files() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("client-a/api");
    let b = temp.path().join("client-b/api");
    for folder in [&a, &b] {
        std::fs::create_dir_all(folder.join("docs")).unwrap();
        std::fs::write(folder.join("README.md"), "read me").unwrap();
    }
    std::fs::write(a.join("docs/only-a.md"), "A").unwrap();
    std::fs::write(b.join("docs/only-b.md"), "B").unwrap();

    let mut workspace = Workspace::start(&a, &b);
    workspace.expect("Workspace");
    workspace.send("/files docs");
    workspace.expect("docs/only-a.md");
    workspace.send("/folder 2");
    workspace.send("/files docs");
    workspace.expect("docs/only-b.md");
    std::fs::remove_file(b.join("docs/only-b.md")).unwrap();
    workspace.send("/edit docs/only-b.md");
    workspace.expect("Open file docs/only-b.md.");
    workspace.send("/files");
    workspace.expect("README.md");
    workspace.send("/quit");
    assert!(workspace.child.wait().unwrap().success());
}
