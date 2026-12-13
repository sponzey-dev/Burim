"""Run the editor's public workspace flow in a macOS pseudo-terminal."""

import errno
import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import sys
import tempfile
import termios
import time

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target/debug/burim"
# Workspace opens persist recent folders, including when testing unrelated features.
_TEST_HOME = tempfile.TemporaryDirectory(prefix="burim-pty-")
LEAVE_SCREEN = b"\x1b[?1049l"
CTRL_G = b"\x07"
CTRL_Q = b"\x11"
CTRL_S = b"\x13"
ESCAPE = b"\x1b"
END = b"\x1b[F"
DOWN = b"\x1b[B"
LEFT = b"\x1b[D"
DELETE = b"\x1b[3~"


class Terminal:
    def __init__(self, *paths, fixture=True, bare=False, shell=False, agent=None, cwd=None, columns=140):
        args = [str(BINARY)] if bare else [str(BINARY), "workspace", *map(str, paths)]
        env = os.environ.copy()
        env.setdefault("BURIM_SKILLS_HOME", _TEST_HOME.name)
        settings_home = Path(env["BURIM_SKILLS_HOME"]).resolve()
        temp_roots = {Path(tempfile.gettempdir()).resolve(), Path("/tmp").resolve()}
        if not agent and any(root in settings_home.parents for root in temp_roots):
            language = settings_home / "Library/Application Support/Burim/language.json"
            language.parent.mkdir(parents=True, exist_ok=True)
            try:
                with language.open("x") as file:
                    file.write('"en"')
            except FileExistsError:
                pass
        env["TERM"] = "xterm-256color"
        if fixture and not bare:
            args += ["--codex", str(ROOT / "tests/fixtures/codex")]
            env["BURIM_TEST_WORKSPACE"] = "1"
        if shell:
            args = ["/bin/sh", "-c", 'saved=$(stty -g); "$@"; result=$?; test "$saved" = "$(stty -g)" || exit 3; echo SHELL-READY; read -r reply; echo "shell:$reply"; exit "$result"', "sh", *args]
        if agent:
            from shutil import which
            args = [which(agent)]
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24, columns, 0, 0))
            if cwd:
                os.chdir(cwd)
            os.execve(args[0], args, env)
        self.buffer = b""

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop()

    def stop(self):
        if self.fd is not None:
            os.close(self.fd)
            self.fd = None
        if self.pid is None:
            return
        os.kill(self.pid, signal.SIGTERM)
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            if os.waitpid(self.pid, os.WNOHANG)[0]:
                break
            time.sleep(.02)
        else:
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
        self.pid = None

    def send(self, keys):
        os.write(self.fd, keys if isinstance(keys, bytes) else keys.encode())

    def line(self, command):
        self.send(command + "\n")

    def expect(self, fragment, timeout=6):
        needle = fragment if isinstance(fragment, bytes) else fragment.encode()
        deadline = time.monotonic() + timeout
        while needle not in self.buffer:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([self.fd], [], [], remaining)[0]:
                raise AssertionError(f"Missing {fragment!r}. Output: {self.buffer[-2500:]!r}")
            try:
                block = os.read(self.fd, 8192)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                block = b""
            if not block:
                raise AssertionError(f"Terminal exited before {fragment!r}: {self.buffer[-2500:]!r}")
            self.buffer += block
        end = self.buffer.index(needle) + len(needle)
        matched, self.buffer = self.buffer[:end], self.buffer[end:]
        return matched

    def exit_cleanly(self):
        deadline = time.monotonic() + 6
        while time.monotonic() < deadline:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.pid = None
                assert os.waitstatus_to_exitcode(status) == 0, status
                return
            if select.select([self.fd], [], [], 0.05)[0]:
                try:
                    os.read(self.fd, 8192)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
        raise AssertionError("Workspace did not quit")


def projects(root):
    a, b = root / "client-a/api", root / "client-b/api"
    for folder, content in [(a, "가나다\n둘째\n"), (b, "B-ORIGINAL\n")]:
        folder.mkdir(parents=True)
        (folder / "README.md").write_text(content, encoding="utf-8")
        (folder / "marker").write_text(folder.parent.name)
    return a, b


def session(term, index):
    term.send("n")
    term.expect(f"Session #{index} · ready")


def message(term, text):
    term.send("i")
    term.expect("Message to")
    term.send(text + "\r")


def readme(term):
    term.send("f")
    term.expect("Project files")
    term.expect("README.md")
    term.send(b"\r")


def quit_sessions(term):
    term.send("qy")
    term.exit_cleanly()


def check_edit_and_alert(a, b, live):
    file_a, file_b = a / "README.md", b / "README.md"
    with Terminal(a, b, fixture=not live) as term:
        term.expect("Workspace")
        term.send(DOWN)
        session(term, 1)
        readme(term)
        term.expect("B-ORIGINAL")
        term.send(CTRL_Q)
        term.expect("Session #1")
        message(term,
            "Use the request_user_input tool to ask me to choose Blue or Red. "
            "After my answer print SELECTED- followed immediately by the uppercase chosen color."
            if live else "ask while editing"
        )
        term.expect("Session #1 · working")
        term.send(b"\x1b[A\x1b[A")
        session(term, 2)
        readme(term)
        term.expect("가나다")
        term.send(END + LEFT + DELETE)
        term.expect("Ln 1, Col 5")
        term.send(DOWN + END + " 줄\r추가".encode())
        term.expect("추가")
        term.expect("Ln 3, Col 5")
        if not live:
            (b / "ask-ready").touch()
        term.expect("client-b/api [1 waiting]", timeout=50 if live else 6)
        term.expect("1 pending")
        term.send(CTRL_G)
        term.expect("File suspended")
        term.send("a\r")
        term.expect("Separate answers")
        term.send("Blue\r")
        term.expect("SELECTED-BLUE" if live else "ask while editing accepted Blue", timeout=50 if live else 6)
        term.expect("Session #1 · turn completed")
        term.send("e")
        term.expect("추가")
        term.expect("Ln 3, Col 5")
        term.send(" 확인".encode() + CTRL_S)
        term.expect("Saved.")
        expected = "가나\n둘째 줄\n추가 확인\n"
        assert file_a.read_text() == expected, repr(file_a.read_text())
        assert file_b.read_text() == "B-ORIGINAL\n"
        term.send(CTRL_Q)
        term.expect("Session #2")
        message(term, "Read README.md and quote its last nonempty line." if live else "read README")
        term.expect("추가 확인", timeout=50 if live else 6)
        term.expect("Session #2 · turn completed")
        readme(term)
        term.expect("추가 확인")
        term.send(CTRL_Q)
        term.expect("Session #2")
        term.send("x")
        term.expect("End sessions and close workspace")
        term.expect("#2 Codex")
        term.send("y")
        term.expect(f"Workspace · {b.resolve()}")
        quit_sessions(term)


def check_save_and_close(a, b):
    file = a / "README.md"
    with Terminal(a, b) as term:
        term.expect("Workspace")
        readme(term)
        term.expect("가나다")
        term.send(b"Edited-" + CTRL_Q)
        term.expect("Save changes before you close file?")
        term.send(ESCAPE)
        term.expect("Close cancelled.")
        assert file.read_text() == "가나다\n둘째\n"
        term.send(CTRL_G)
        term.expect("File suspended")
        term.send("q")
        term.expect("Save changes before you quit Burim?")
        term.send(ESCAPE)
        term.expect("Close cancelled.")
        term.expect("Ln 1, Col 8")
        file.write_text("Disk-one\n")
        term.send(CTRL_S)
        term.expect("Edited buffer")
        term.expect("Disk version")
        term.expect("Edited-가나다")
        term.expect("Disk-one")
        assert file.read_text() == "Disk-one\n"
        term.send(ESCAPE)
        term.expect("Kept both versions.")
        term.send(CTRL_S)
        term.expect("Disk-one")
        file.write_text("Disk-two\n")
        term.send("s")
        term.expect("Disk-two")
        assert file.read_text() == "Disk-two\n"
        term.send("s")
        term.expect("Saved.")
        assert file.read_text() == "Edited-가나다\n둘째\n"
        file.chmod(0o444)
        term.send(b"retry-" + CTRL_S)
        term.expect("Save failed for README.md.")
        term.expect("read-only")
        assert file.read_text() == "Edited-가나다\n둘째\n"
        file.chmod(0o644)
        a.chmod(0o555)
        try:
            term.send(CTRL_S)
            term.expect("Save failed for README.md.")
            term.expect("Permission denied")
            assert file.read_text() == "Edited-가나다\n둘째\n"
        finally:
            a.chmod(0o755)
        term.send(CTRL_Q)
        term.expect("Save changes before you close file?")
        term.send("s")
        term.expect("File closed.")
        assert file.read_text() == "Edited-retry-가나다\n둘째\n"
        readme(term)
        term.expect("Edited-retry-가나다")
        term.send(b"Discard-" + CTRL_Q)
        term.expect("Save changes before you close file?")
        term.send("d")
        term.expect("File closed.")
        assert file.read_text() == "Edited-retry-가나다\n둘째\n"
        readme(term)
        term.expect("Edited-retry-가나다")
        term.send("Discard on reload ")
        term.expect("Discard on reload")
        file.write_text("Disk chosen\n")
        term.send(CTRL_S)
        term.expect("Disk chosen")
        term.send("r")
        term.expect("Loaded disk version.")
        assert file.read_text() == "Disk chosen\n"
        term.send(CTRL_Q)
        term.expect("File closed.")
        term.send("q")
        term.exit_cleanly()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        check_edit_and_alert(*projects(Path(temp)), live="--live" in sys.argv)
    print("PASS E1–E3: same-named files, editing, cursor restoration, and alert routing")
    if "--live" not in sys.argv:
        with tempfile.TemporaryDirectory() as temp:
            check_save_and_close(*projects(Path(temp)))
        print("PASS E4–E5: close and quit cancellation, conflict review, save retry, discard")
