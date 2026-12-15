"""Exercise the interactive Burim dashboard through a real PTY."""
from pathlib import Path
import sys
import tempfile

from editor_pty import Terminal, projects, LEAVE_SCREEN, DOWN, ESCAPE, CTRL_G, CTRL_Q, CTRL_S


def entry(a, b):
    for paths in [(), (a, b)]:
        with Terminal(*paths, bare=not paths, shell=True) as term:
            term.expect("Burim")
            term.expect("No open workspaces" if not paths else "client-a/api")
            term.expect("Open workspace")
            term.expect("Quit Burim")
            term.send("q")
            term.expect(LEAVE_SCREEN)
            term.expect("SHELL-READY")
            term.line("next-command")
            term.expect("shell:next-command")
            term.exit_cleanly()


def folders(a, b):
    with Terminal() as term:
        term.expect("No open workspaces")
        for path in [a, b, b, b / "missing"]:
            term.send("o")
            term.expect("Folder path")
            term.send(str(path) + "\r")
            term.expect("open project directory" if path.name == "missing" else f"Workspace · {path.resolve()}")
        term.send("x")
        term.expect(f"Workspace · {a.resolve()}")
        term.send("x")
        term.expect("No open workspaces")
        term.send("o")
        term.expect("Folder path")
        term.send(str(b) + "\r")
        term.expect(f"Workspace · {b.resolve()}")
        term.send("q")
        term.exit_cleanly()


def message(term, text):
    term.send("i")
    term.expect("Message to")
    term.send(text + "\r")


def start(term, index):
    term.send("n")
    term.expect(f"Session #{index} · ready")


def sessions(a, b):
    with Terminal(a, b) as term:
        term.expect("Open workspace")
        start(term, 1)
        message(term, "ask")
        term.expect("[1 waiting]")
        term.send(DOWN)
        term.expect(f"Workspace · {b.resolve()}")
        start(term, 2)
        message(term, "approval")
        term.expect("2 pending")
        term.send("a")
        term.expect("Pending requests")
        term.send(DOWN + b"\r")
        term.expect("Approve fixture action")
        term.send("accept\r")
        term.expect("approval accepted accept")
        term.expect("1 pending")
        term.send("a\r")
        term.expect("Which word?")
        term.send("Blue\r")
        term.expect("ask accepted Blue")
        term.send("i")
        term.expect("Message to #1")
        term.send("same-folder\r")
        term.expect("client-a:same-folder")
        term.send("d")
        term.expect("Session #1 · Ended")
        term.send("qy")
        term.exit_cleanly()


def prompt_cursor(a, _b):
    with Terminal(a) as term:
        term.expect("Open workspace")
        start(term, 1)
        term.send("i")
        term.expect("Message to #1")
        term.send("가나다라마바사".encode() + b"\x1b[1;9D" + "한글".encode() + b"\r")
        term.expect("client-a:한글가나다라마바사")
        term.send("i")
        term.expect("Message to #1")
        term.send("가나다라마바사".encode() + b"\x1b[1;9D\x1b[C\x1b[C\x1b[C" + "한글".encode() + b"\r")
        term.expect("client-a:가나다한글라마바사")
        term.send("i")
        term.expect("Message to #1")
        term.send("ask\r")
        term.expect("1 pending")
        term.send("a\r")
        term.expect("Which word?")
        term.send("가나".encode() + b"\x1b[1;9D\x1b[C" + "한글".encode() + b"\x1b[1;9C" + "끝\r".encode())
        term.expect("ask accepted 가한글나끝")
        term.send("qy")
        term.exit_cleanly()


def external(a, b):
    import os

    with Terminal(agent="codex", cwd=a) as codex, Terminal(agent="claude", cwd=a) as claude:
        with Terminal(a, b) as ui:
            ui.expect(f"Codex · running · pid={codex.pid}", 15)
            ui.expect(f"Claude Code · running · pid={claude.pid}", 15)
            # Only this test's child is terminated. The remaining CLI must stay live.
            ui.send("x")
            ui.expect(f"Workspace · {b.resolve()}")
            ui.send("o")
            ui.expect("Folder path")
            ui.send(str(a)+"\r")
            ui.expect(f"Claude Code · running · pid={claude.pid}")
            ui.send("q")
            ui.exit_cleanly()
        os.kill(claude.pid, 0)
        claude.send(b"\x1b[B")
        with Terminal(a, b) as ui:
            ui.expect(f"Claude Code · running · pid={claude.pid}", 15)
            ended = claude.pid
            claude.stop()
            ui.expect(f"Claude Code · ended · pid={ended}", 15)
            ui.expect(f"Codex · running · pid={codex.pid}")
            ui.send("x")
            ui.expect(f"Workspace · {b.resolve()}")
            ui.send("q")
            ui.exit_cleanly()
        os.kill(codex.pid, 0)
        codex.send(b"\x1b[1;1R")
        codex.send("typing")
        codex.expect("typing", 12)


def closing(a, b):
    import os
    from editor_pty import readme

    with Terminal(a, b, shell=True) as term:
        term.expect("Open workspace")
        start(term, 1)
        readme(term)
        term.expect("가나다")
        term.send(b"keep-" + CTRL_G)
        term.expect("File suspended")
        term.send(DOWN)
        term.expect(f"Workspace · {b.resolve()}")
        start(term, 2)
        message(term, "record pid")
        term.expect("PID recorded")
        pid = int((b / "pid").read_text())
        term.send("x")
        term.expect("End sessions and close workspace")
        term.expect("#2")
        term.send(ESCAPE)
        term.expect("Cancelled.")
        message(term, "after-cancel")
        term.expect("client-b:after-cancel")
        term.send("xy")
        term.expect(f"Workspace · {a.resolve()}")
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            pass
        else:
            raise AssertionError("Closed workspace's agent is still running")
        term.send(DOWN)
        message(term, "after-close")
        term.expect("client-a:after-close")
        term.send("q")
        term.expect("End sessions and quit")
        term.send("y")
        term.expect("Save changes before you quit Burim?")
        term.send(ESCAPE)
        term.expect("Close cancelled.")
        term.send(CTRL_G)
        term.expect("File suspended")
        message(term, "still-here")
        term.expect("client-a:still-here")
        (a / "README.md").chmod(0o444)
        term.send("xy")
        term.expect("Save changes before you close workspace?")
        term.send("s")
        term.expect("read-only")
        assert not (a / "README.md").read_text().startswith("keep-")
        (a / "README.md").chmod(0o644)
        term.send("s")
        term.expect("No open workspaces")
        assert (a / "README.md").read_text().startswith("keep-")
        term.send("q")
        term.expect("SHELL-READY")
        term.line("verified")
        term.expect("shell:verified")
        term.exit_cleanly()


def quit_with_conflict(a, b):
    import os
    from editor_pty import readme

    with Terminal(a, b, shell=True) as term:
        term.expect("Open workspace")
        start(term, 1)
        message(term, "record pid")
        term.expect("PID recorded")
        readme(term)
        term.expect("가나다")
        term.send(b"unsaved-" + CTRL_G)
        term.expect("File suspended")
        (a / "README.md").write_text("External edit")
        term.send(DOWN)
        start(term, 2)
        message(term, "record pid")
        term.expect("PID recorded")
        term.send("q")
        term.expect("End sessions and quit")
        term.expect("#1 Codex")
        term.expect("#2 Codex")
        term.send("y")
        term.expect("Save changes before you quit Burim?")
        term.send("s")
        term.expect("Edited buffer")
        term.expect("External edit")
        term.send(ESCAPE)
        term.expect("Kept both versions.")
        term.send(CTRL_G)
        term.expect("File suspended")
        for path in (a, b):
            os.kill(int((path / "pid").read_text()), 0)
        term.send("qy")
        term.expect("Save changes before you quit Burim?")
        term.send("d")
        term.expect("SHELL-READY")
        term.line("restored")
        term.expect("shell:restored")
        term.exit_cleanly()
        assert (a / "README.md").read_text() == "External edit"
        for path in (a, b):
            try:
                os.kill(int((path / "pid").read_text()), 0)
            except ProcessLookupError:
                continue
            raise AssertionError("Owned session survived confirmed app exit")


if __name__ == "__main__":
    cases = {case.__name__: case for case in (entry, folders, sessions, prompt_cursor, closing, quit_with_conflict, external)}
    for name in sys.argv[1:] or ("entry", "folders", "sessions", "prompt_cursor", "closing", "quit_with_conflict"):
        with tempfile.TemporaryDirectory() as temp:
            cases[name](*projects(Path(temp)))
        print("PASS", name, flush=True)
