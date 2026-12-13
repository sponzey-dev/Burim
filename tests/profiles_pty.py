"""Run Burim's local profile workflows with isolated macOS user data."""
import fcntl
import json
import os
import struct
import tempfile
import termios
from pathlib import Path
from unittest.mock import patch

from editor_pty import ESCAPE, Terminal
from skills_pty import choose, sources, target_menu


def repository(root, name):
    source = root / "skills" / name
    source.mkdir(parents=True)
    (source / "SKILL.md").write_text(f"---\nname: {name}\ndescription: Profile test\n---\n{name}\n")
    return root.resolve()


def configure(term, root):
    term.send("s")
    term.expect("Skill library")
    choose(term, 4)
    term.expect("Main repository path")
    term.send(str(root) + "\r")


def dashboard(term):
    term.send(ESCAPE)
    term.expect("Quit Burim")


def check_sources(term, root, name):
    sources(term)
    term.expect(str(root))
    term.expect(name)
    dashboard(term)


def close(term):
    term.send("q")
    term.exit_cleanly()


def switch(term, profile):
    term.send("u")
    term.expect("Choose profile")
    term.send(b"\x1b[A")
    choose(term, 0 if profile == "Personal" else 1)
    term.expect("U Profile · " + profile)


def save(term, root):
    configure(term, root)
    term.expect("Skill library · " + str(root))
    dashboard(term)


def switching(home, a, b):
    legacy = home / "Library/Application Support/Burim/skills-repository.json"
    legacy.parent.mkdir(parents=True)
    legacy.write_text(json.dumps(str(a)))
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        check_sources(term, a, "personal-note")
        switch(term, "Work")
        term.send("s")
        term.expect("Skill library · " + str(home / "SponzeySkills"))
        dashboard(term)
        save(term, b)
        check_sources(term, b, "team-review")
        switch(term, "Personal")
        check_sources(term, a, "personal-note")
        switch(term, "Work")
        close(term)
    with Terminal(bare=True) as term:
        term.expect("U Profile · Work")
        check_sources(term, b, "team-review")
        switch(term, "Personal")
        check_sources(term, a, "personal-note")
        close(term)
    print("PASS personal legacy, work default, live list switch, restart")


def recover(home, a, b, replacement):
    settings = home / "Library/Application Support/Burim"
    mode = settings.stat().st_mode & 0o777
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        check_sources(term, a, "personal-note")
        settings.chmod(0o555)
        try:
            configure(term, replacement)
            term.expect("Cannot save repository")
            check_sources(term, a, "personal-note")
        finally:
            settings.chmod(mode)
        close(term)
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        check_sources(term, a, "personal-note")
        switch(term, "Work")
        check_sources(term, b, "team-review")
        switch(term, "Personal")
        save(term, replacement)
        check_sources(term, replacement, "replacement-note")
        switch(term, "Work")
        check_sources(term, b, "team-review")
        close(term)
    print("PASS write failure, both old values after restart and successful retry")


def environment(a, b, third):
    with patch.dict(os.environ, {"BURIM_SKILLS_REPOSITORY": str(third)}), Terminal(bare=True) as term:
        term.expect("U Profile · Work")
        check_sources(term, third, "environment-skill")
        switch(term, "Personal")
        check_sources(term, third, "environment-skill")
        close(term)
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        check_sources(term, a, "replacement-note")
        switch(term, "Work")
        check_sources(term, b, "team-review")
        close(term)
    print("PASS environment override is temporary for both profiles")


def separate_windows(a, b):
    with Terminal(bare=True) as work, Terminal(bare=True) as personal:
        work.expect("U Profile · Work")
        personal.expect("U Profile · Work")
        switch(personal, "Personal")
        # Submit from independently open windows before inspecting either result.
        configure(work, b)
        configure(personal, a)
        for term, root in [(work, b), (personal, a)]:
            term.expect("Skill library · " + str(root))
            dashboard(term)
            close(term)
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        check_sources(term, a, "personal-note")
        switch(term, "Work")
        check_sources(term, b, "team-review")
        close(term)
    print("PASS separate windows persist to their selected profiles")


def install_in_selected_project(base, personal, work):
    project_a, project_b = (base / "client-a/api", base / "client-b/api")
    for path in (project_a, project_b):
        path.mkdir(parents=True)
    with Terminal(project_a, project_b) as term:
        term.expect("U Profile · Work")
        term.expect(str(project_a))
        # Keep the full path distinguishable even when it wraps across terminal rows.
        term.send("s")
        title = " Skill library · " + str(work)
        term.expect(title)
        term.expect("Source · team-review")
        width = 42
        fcntl.ioctl(term.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, width, 0, 0))
        for offset in range(0, len(title), width):
            term.expect(title[offset:offset + width])
        term.expect("Source · team-review")
        fcntl.ioctl(term.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 140, 0, 0))
        term.expect(title)
        dashboard(term)
        target_menu(term, 2, 0)
        choose(term, 0)
        term.expect("Choose source")
        choose(term, 0)
        term.expect("Install team-review")
        choose(term, 1)
        term.expect("Installed")
        link = project_a / ".agents/skills/team-review"
        assert link.is_symlink() and link.resolve(strict=True) == work / "skills/team-review"
        assert not os.path.lexists(project_b / ".agents/skills/team-review")
        switch(term, "Personal")
        check_sources(term, personal, "personal-note")
        close(term)
    print(f"PASS work link {link} -> {link.resolve()}, no B install, restored {personal}")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir="/tmp") as directory:
        base = Path(directory).resolve()
        home = base / "home"
        a = repository(base / "personal/skills", "personal-note")
        b = repository(base / "work/skills", "team-review")
        with patch.dict(os.environ, {"BURIM_SKILLS_HOME": str(home), "BURIM_PLUGIN_CONFIG_DIR": str(base / "plugins")}):
            os.environ.pop("BURIM_SKILLS_REPOSITORY", None)
            switching(home, a, b)
            replacement = repository(base / "replacement/skills", "replacement-note")
            recover(home, a, b, replacement)
            environment(replacement, b, repository(base / "environment/skills", "environment-skill"))
            new_work = repository(base / "new-work/skills", "team-review")
            separate_windows(a, new_work)
            install_in_selected_project(base, a, new_work)
