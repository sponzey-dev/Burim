"""Exercise recent workspaces through Burim with isolated user settings."""
import fcntl
import json
import os
import struct
import sys
import tempfile
import termios
from pathlib import Path
from unittest.mock import patch

from editor_pty import (
    CTRL_Q, CTRL_S, DOWN, ESCAPE, Terminal, message, projects, quit_sessions, readme, session,
)
from profiles_pty import close, switch
from skills_pty import choose


def direct(term, path, expected=None):
    term.send("o")
    term.expect("Folder path")
    term.send(str(path) + "\r")
    term.expect(expected or f"Workspace · {path.resolve()}")


def history_file(profile):
    home = Path(os.environ["BURIM_SKILLS_HOME"])
    return home / f"Library/Application Support/Burim/{profile.lower()}-recent-folders.json"


def stored(profile):
    return [Path(value) for value in json.loads(history_file(profile).read_text())]


def recording(base):
    a, b = projects(base)
    alias = base / "alias"
    alias.symlink_to(a, target_is_directory=True)
    c = base / "personal/api"
    c.mkdir(parents=True)
    with Terminal(bare=True) as term:
        term.expect("No open workspaces")
        direct(term, c)
        switch(term, "Work")
        close(term)
    with Terminal(a, b) as term:
        term.expect("U Profile · Work")
        term.expect(f"Workspace · {a}")
        assert stored("Work") == [b, a]
        direct(term, alias)
        direct(term, base / "missing", "open project directory")
        term.send(DOWN)
        term.expect(f"Workspace · {b}")
        term.send("x")
        term.expect(f"Workspace · {a}")
        close(term)
    with Terminal(bare=True) as term:
        term.expect("U Profile · Work")
        term.expect("No open workspaces")
        assert stored("Work") == [a, b]
        assert stored("Personal") == [c]
        close(term)
    print("PASS direct/argv, restart, alias deduplication, profile separation, navigation, failed and closed folders")


def recent(term, profile, paths):
    term.send("r")
    term.expect("Recent folders · " + profile)
    for i, path in enumerate(paths):
        term.expect(("› " if i == 0 else "  ") + str(path))


def selection(base):
    a, b = projects(base)
    with Terminal(bare=True) as term:
        term.expect("R Recent folders")
        recent(term, "Personal", [])
        term.expect("No recent folders")
        term.expect("Open workspace by path")
        choose(term, 0)
        term.expect("Folder path")
        term.send(str(a) + "\r")
        term.expect(f"Workspace · {a}")
        direct(term, b)
        close(term)
    with Terminal(bare=True) as term:
        term.expect("No open workspaces")
        recent(term, "Personal", [b, a])
        choose(term, 0)
        term.expect(f"Workspace · {b}")
        recent(term, "Personal", [b, a])
        term.send(DOWN + ESCAPE)
        term.expect(f"Workspace · {b}")
        direct(term, a)
        recent(term, "Personal", [a, b])
        choose(term, 1)
        term.expect(f"Workspace · {b}")
        recent(term, "Personal", [b, a])
        choose(term, 0)
        term.expect(f"Workspace · {b}")
        frame = term.expect("R Recent folders")
        assert frame.count(b"client-b/api") == 1, frame
        close(term)
    print("PASS empty-list instructions, reopen, cancel, select existing and single sidebar row")


def recovery(base):
    a, b = projects(base)
    moved = base / "moved/api"
    moved.parent.mkdir()
    with Terminal(a, b) as term:
        term.expect(f"Workspace · {a}")
        b.rename(moved)
        recent(term, "Personal", [b, a])
        choose(term, 0)
        frame = term.expect(f"open project directory {b}")
        assert f"Workspace · {a}".encode() in frame
        assert stored("Personal") == [b, a]
        recent(term, "Personal", [b, a])
        choose(term, 1)
        term.expect(f"Workspace · {a}")
        direct(term, moved)
        previous = [moved, a, b]
        assert stored("Personal") == previous
        settings = history_file("Personal").parent
        mode = settings.stat().st_mode & 0o777
        settings.chmod(0o555)
        try:
            direct(term, a)
            term.expect("Cannot save recent folders")
            readme(term)
            term.expect("가나다")
            term.send(CTRL_Q)
            term.expect("File closed")
        finally:
            settings.chmod(mode)
        close(term)
    with Terminal(bare=True) as term:
        term.expect("No open workspaces")
        recent(term, "Personal", previous)
        choose(term, 1)
        term.expect(f"Workspace · {a}")
        switch(term, "Work")
        term.expect(f"Workspace · {a}")
        recent(term, "Work", [])
        term.expect("No recent folders")
        close_picker(term)
        direct(term, moved)
        switch(term, "Personal")
        term.expect(f"Workspace · {moved}")
        recent(term, "Personal", [a, moved, b])
        close_picker(term)
        close(term)
    print("PASS missing path and current selection, moved path, write failure, readable workspace, restart and retry")


def close_picker(term):
    term.send(ESCAPE)
    term.expect("Quit Burim")


def forget_selection(base):
    a, b = projects(base)
    c = base / "third/api"
    c.mkdir(parents=True)
    moved = b.with_name("moved")
    with Terminal(c, b, a) as term:
        term.expect("R Recent folders")
        b.rename(moved)
        recent(term, "Personal", [a, b, c])
        term.expect("d Forget from list")
        term.send(DOWN)
        term.expect(f"› {b}")
        term.expect("d Forget from list")
        term.send("d")
        term.expect(f"› {c}")
        term.expect("d Forget from list")
        assert stored("Personal") == [a, c]
        assert (moved / "README.md").read_text() == "B-ORIGINAL\n"

        term.send("d")
        term.expect(f"› {a}")
        term.expect("d Forget from list")
        assert stored("Personal") == [a]
        choose(term, 0)
        term.expect(f"Workspace · {a}")
        term.expect("Quit Burim")
        recent(term, "Personal", [a])
        term.expect("d Forget from list")
        term.send("d")
        term.expect("No recent folders")
        term.expect("Open workspace by path")
        term.expect("Esc Cancel")
        assert stored("Personal") == []
        choose(term, 0)
        term.expect("Folder path")
        term.send(ESCAPE)
        term.expect("Quit Burim")
        recent(term, "Personal", [])
        term.expect("Esc Cancel")
        close_picker(term)
        close(term)
    print("PASS forget a moved path, next/previous selection, Enter, empty list and Esc")


def forget_recovery(base):
    a, b = projects(base)
    with Terminal(b, a) as term:
        term.expect("R Recent folders")
        recent(term, "Personal", [a, b])
        term.expect("d Forget from list")
        term.send(DOWN)
        term.expect(f"› {b}")
        term.expect("d Forget from list")
        history = history_file("Personal")
        before = history.read_bytes()
        directory = history.parent
        mode = directory.stat().st_mode & 0o777
        directory.chmod(0o555)
        try:
            term.send("d")
            failed = term.expect("Cannot forget recent folder")
            assert f"› {b}".encode() in failed, failed
            term.expect("d Forget from list")
            assert history.read_bytes() == before
        finally:
            directory.chmod(mode)
        term.send("d")
        term.expect(f"› {a}")
        term.expect("d Forget from list")
        assert stored("Personal") == [a]
        close_picker(term)
        close(term)
    print("PASS forget reports write failure, preserves bytes and retries the selected path")


def forget_windows(base):
    a, b = projects(base)
    c, d = base / "third/api", base / "fourth/api"
    for folder in (c, d):
        folder.mkdir(parents=True)
    with Terminal(c, b, a) as left, Terminal(bare=True) as right:
        left.expect("R Recent folders")
        right.expect("No open workspaces")
        recent(left, "Personal", [a, b, c])
        left.expect("d Forget from list")
        left.send(DOWN)
        left.expect(f"› {b}")
        left.expect("d Forget from list")
        direct(right, d)
        left.send("d")
        left.expect(f"  {d}")
        left.expect("d Forget from list")
        assert stored("Personal") == [d, a, c]
        close_picker(left)

        direct(right, b)
        for term in (left, right):
            recent(term, "Personal", [b, d, a, c])
            term.expect("d Forget from list")
        right.send("d")
        right.expect(f"› {d}")
        right.expect("d Forget from list")
        left.send("d")
        left.expect(f"› {d}")
        left.expect("d Forget from list")
        assert stored("Personal") == [d, a, c]
        choose(left, 0)
        left.expect(f"Workspace · {d}")
        close_picker(right)
        close(left)
        close(right)
    print("PASS forget merges concurrent opens and refreshes after another window forgot the same path")


def windows(base):
    a, b = projects(base)
    c = base / "another/api"
    c.mkdir(parents=True)
    with Terminal(bare=True) as left, Terminal(bare=True) as right:
        for term in (left, right):
            term.expect("No open workspaces")
        direct(left, a)
        recent(left, "Personal", [a])
        direct(right, b)
        # The left-hand picker still shows a snapshot predating the right-hand open.
        choose(left, 0)
        left.expect(f"Workspace · {a}")
        assert stored("Personal") == [a, b]
        switch(right, "Work")
        for term in (left, right):
            term.send("o")
            term.expect("Folder path")
        left.send(str(b) + "\r")
        right.send(str(c) + "\r")
        left.expect(f"Workspace · {b}")
        right.expect(f"Workspace · {c}")
        assert stored("Personal") == [b, a] and stored("Work") == [c]
        close(left)
        close(right)
    print("PASS stale picker in two windows merges recent opens; distinct profile histories independent")


def edit_selected(base):
    a, b = projects(base)
    c = base / "personal/api"
    c.mkdir(parents=True)
    (c / "README.md").write_text("PERSONAL\n")
    with Terminal(bare=True) as term:
        term.expect("No open workspaces")
        direct(term, c)
        switch(term, "Work")
        direct(term, a)
        direct(term, b)
        close(term)
    with Terminal(bare=True) as term:
        term.expect("U Profile · Work")
        term.expect("No open workspaces")
        recent(term, "Work", [b, a])
        # Check the complete selected path before Enter even in a narrow window.
        term.send(DOWN)
        term.expect(f"› {a}")
        width = 30
        fcntl.ioctl(term.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, width, 0, 0))
        title = f" Recent folders · Work · {a}"
        for start in range(0, len(title), width):
            term.expect(title[start:start + width])
        fcntl.ioctl(term.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 140, 0, 0))
        term.expect(f"› {a}")
        term.send("\r")
        term.expect(f"Workspace · {a}")
        readme(term)
        term.expect("가나다")
        term.send("Chosen A: ")
        term.expect("Chosen A: 가나다")
        term.send(CTRL_S)
        term.expect("Saved.")
        term.send(CTRL_Q)
        term.expect("File closed")
        switch(term, "Personal")
        recent(term, "Personal", [c])
        close_picker(term)
        term.send("x")
        term.expect("No open workspaces")
        close(term)
    assert (a / "README.md").read_text() == "Chosen A: 가나다\n둘째\n"
    assert (b / "README.md").read_bytes() == b"B-ORIGINAL\n"
    assert (c / "README.md").read_bytes() == b"PERSONAL\n"
    print(f"PASS restart Work B/A, only {a} reopened and saved; {b} and {c} verified on disk")


def forget_open_workspace(base):
    a, b = projects(base)
    c = base / "third/api"
    c.mkdir(parents=True)
    with Terminal(bare=True) as term:
        term.expect("No open workspaces")
        direct(term, b)
        switch(term, "Work")
        close(term)

    with Terminal(c, b, a) as term:
        term.expect(f"Workspace · {c}")
        term.send(DOWN)
        term.expect(f"Workspace · {b}")
        session(term, 1)
        message(term, "record pid")
        term.expect("PID recorded")
        worker = (b / "pid").read_text()

        recent(term, "Work", [a, b, c])
        term.expect("d Forget from list")
        term.send(DOWN)
        term.expect(f"› {b}")
        term.expect("d Forget from list")
        term.send("d")
        term.expect(f"› {c}")
        term.expect("d Forget from list")
        close_picker(term)

        readme(term)
        term.expect("B-ORIGINAL")
        term.send("Still open: ")
        term.expect("Still open: B-ORIGINAL")
        term.send(CTRL_S)
        term.expect("Saved.")
        term.send(CTRL_Q)
        term.expect("Session #1")
        message(term, "read README")
        term.expect("File content: Still open: B-ORIGINAL")
        message(term, "record pid")
        term.expect("PID recorded")
        assert (b / "pid").read_text() == worker
        assert (b / "README.md").read_text() == "Still open: B-ORIGINAL\n"
        assert (a / "README.md").read_text() == "가나다\n둘째\n"
        recent(term, "Work", [a, c])
        assert stored("Work") == [a, c]
        close_picker(term)
        quit_sessions(term)

    with Terminal(bare=True) as term:
        term.expect("U Profile · Work")
        term.expect("No open workspaces")
        recent(term, "Work", [a, c])
        close_picker(term)
        switch(term, "Personal")
        recent(term, "Personal", [b])
        assert stored("Personal") == [b]
        close_picker(term)
        switch(term, "Work")
        direct(term, b)
        recent(term, "Work", [b, a, c])
        assert stored("Work") == [b, a, c]
        close_picker(term)
        close(term)
    print("PASS forget an open workspace, edit and continue the same session, restart profiles, reopen at top")


if __name__ == "__main__":
    cases = {"recording": recording, "selection": selection, "recovery": recovery,
             "windows": windows, "edit": edit_selected, "forget": forget_selection,
             "forget-recovery": forget_recovery, "forget-windows": forget_windows,
             "forget-open": forget_open_workspace}
    for case in sys.argv[1:] or cases:
        with tempfile.TemporaryDirectory(dir="/tmp") as temp:
            base = Path(temp).resolve()
            with patch.dict(os.environ, {"BURIM_SKILLS_HOME": str(base/"home"),
                                         "BURIM_PLUGIN_CONFIG_DIR": str(base/"plugins")}):
                cases[case](base)
