"""Exercise profile-specific plugin settings in isolated Burim terminals."""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

from editor_pty import ROOT, Terminal, DOWN, projects
from dashboard_pty import message, start
from plugins_pty import (
    assert_dead, choose, detail, fixture, one_request, package, register,
    running_pid, set_enabled, title,
)
from profiles_pty import check_sources, close, dashboard, repository, save, switch


def status(term, profile, entries):
    term.send("p")
    term.expect("Plugins · " + profile)
    for name, state in entries:
        term.expect(f"{name} · {state}")
    dashboard(term)


def legacy(base):
    config = Path(os.environ["BURIM_PLUGIN_CONFIG_DIR"])
    config.mkdir()
    entries = []
    for name, enabled in [("Alpha", True), ("Beta", False)]:
        root = fixture(base / name, "exit 0")
        manifest_file = root / "plugin.json"
        manifest = json.loads(manifest_file.read_text())
        manifest.update(id=name.lower(), name=name)
        manifest_file.write_text(json.dumps(manifest))
        entries.append(dict(root=str(root), manifest=manifest, enabled=enabled))
    path = config / "plugins.json"
    path.write_text(json.dumps(dict(version=1, plugins=entries)))
    before = [("Alpha", "On"), ("Beta", "Off")]
    after = [("Alpha", "Off"), ("Beta", "On")]
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        status(term, "Personal", before)
        switch(term, "Work")
        status(term, "Work", before)
        switch(term, "Personal")
        for i, (name, state) in enumerate(before):
            term.send("p")
            term.expect(f"{name} · {state}")
            choose(term, i)
            term.expect("Add a project label")
            choose(term, 0)
            term.expect("Disabled" if i == 0 else "Enabled")
        close(term)
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        status(term, "Personal", after)
        switch(term, "Work")
        status(term, "Work", before)
        close(term)
    current = json.loads(path.read_text())["plugins"]
    assert [(e["manifest"]["id"], e["root"]) for e in current] == [
        (e["manifest"]["id"], e["root"]) for e in entries
    ]
    print("PASS legacy On/Off inherited by both, Personal edits survive restart independently")


def states(term, profile, enabled):
    status(term, profile, [("Project tags", "On" if enabled else "Off")])


def empty(term, profile):
    term.send("p")
    term.expect("Plugins · " + profile)
    frame = term.expect("› Register local package")
    assert b"Project tags" not in frame
    dashboard(term)


def management(base):
    plugin = fixture(base / "tags", "exit 0")
    cfg = Path(os.environ["BURIM_PLUGIN_CONFIG_DIR"])
    settings = cfg / "plugins.json"
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        register(term, plugin)
        term.expect("Registered")
        states(term, "Personal", False)
        switch(term, "Work")
        states(term, "Work", False)
        set_enabled(term, "Off", "Enabled")
        close(term)
    with Terminal(bare=True) as work, Terminal(bare=True) as personal:
        work.expect("U Profile · Work")
        personal.expect("U Profile · Work")
        states(work, "Work", True)
        switch(personal, "Personal")
        states(personal, "Personal", False)
        before = settings.read_bytes()
        mode = cfg.stat().st_mode & 0o777
        detail(personal, "Off")
        cfg.chmod(0o555)
        try:
            choose(personal, 0)
            personal.expect("Permission denied")
        finally:
            cfg.chmod(mode)
        assert settings.read_bytes() == before
        states(personal, "Personal", False)
        states(work, "Work", True)
        detail(work, "On")
        set_enabled(personal, "Off", "Enabled")
        choose(work, 0)
        work.expect("settings changed")
        set_enabled(work, "On", "Disabled")
        states(personal, "Personal", True)
        states(work, "Work", False)
        before = settings.read_bytes()
        detail(work, "Off")
        choose(work, 1)
        work.expect("from both profiles")
        choose(work, 0)
        work.expect("Cancelled")
        assert settings.read_bytes() == before
        states(personal, "Personal", True)
        states(work, "Work", False)
        detail(work, "Off")
        choose(work, 1)
        work.expect("from both profiles")
        choose(work, 1)
        work.expect("Removed")
        empty(work, "Work")
        empty(personal, "Personal")
        assert json.loads(settings.read_text())["plugins"] == []
        register(personal, plugin)
        personal.expect("Registered")
        states(personal, "Personal", False)
        states(work, "Work", False)
        close(work)
        close(personal)
    print("PASS shared registration, both defaults, restart, failed write, two-window retry, cancel/remove/re-register")


def pending(base):
    plugin = fixture(base / "tags", """echo $$ > pid
echo call >> calls
while [ -f hold ]; do sleep .02; done
if [ -f fail ]; then exit 7; fi
echo '{"prefix":"[API]"}'""")
    a, _ = projects(base)
    with Terminal(a) as term:
        term.expect("U Profile · Personal")
        register(term, plugin)
        term.expect("Registered")
        switch(term, "Work")
        set_enabled(term, "Off", "Enabled")
        one_request(term)
        title(term, "[API] ")
        switch(term, "Personal")
        title(term)
        switch(term, "Work")
        title(term, "[API] ")
        title(term, "[API] ")
        assert (plugin / "calls").read_text().splitlines() == ["call", "call"]

        switch(term, "Personal")
        title(term)
        (plugin / "hold").touch()
        (plugin / "pid").unlink()
        switch(term, "Work")
        pid = running_pid(plugin)
        switch(term, "Personal")
        assert_dead(pid)
        (plugin / "hold").unlink()
        title(term)
        (plugin / "fail").touch()
        switch(term, "Work")
        term.send("p")
        term.expect("exit status: 7")
        dashboard(term)
        term.send("a")
        term.expect("› #1 question")
        choose(term, 0)
        term.expect("Which word?")
        term.send("Blue\r")
        term.expect("ask accepted Blue")
        term.send("qy")
        term.exit_cleanly()
    print("PASS same pending question, one prefix per activation, delayed child cancelled and original session answered after failure")


def routing(base):
    a, b = projects(base)
    subprocess.run(["cargo", "build", "--offline", "--locked", "--manifest-path",
                    ROOT / "plugins/project-tags/Cargo.toml", "--target-dir", ROOT / "target"], check=True)
    plugin = package(base, a, b)
    personal = repository(base / "personal/skills", "personal-note")
    work = repository(base / "work/skills", "team-review")
    with Terminal(bare=True) as term:
        term.expect("U Profile · Personal")
        save(term, personal)
        register(term, plugin)
        term.expect("Registered")
        switch(term, "Work")
        save(term, work)
        set_enabled(term, "Off", "Enabled")
        close(term)
    with Terminal(a, b) as term:
        term.expect("U Profile · Work")
        check_sources(term, work, "team-review")
        start(term, 1)
        message(term, "ask")
        term.expect("1 pending")
        term.send(DOWN)
        term.expect(str(b.resolve()))
        start(term, 2)
        message(term, "approval")
        term.expect("2 pending")
        term.send("a")
        term.expect("› [API] #1 question")
        term.expect("  [WEB] #2 approval")
        dashboard(term)
        switch(term, "Personal")
        check_sources(term, personal, "personal-note")
        term.send("a")
        term.expect("› #1 question")
        term.expect("  #2 approval")
        choose(term, 1)
        term.expect("Approve fixture action")
        term.send("accept\r")
        term.expect("approval accepted accept")
        term.expect("1 pending")
        message(term, "confirm-workdir-B")
        term.expect("client-b:confirm-workdir-B")
        switch(term, "Work")
        check_sources(term, work, "team-review")
        term.send("a")
        term.expect("› [API] #1 question")
        choose(term, 0)
        term.expect("Which word?")
        term.send("Blue\r")
        term.expect("ask accepted Blue")
        message(term, "confirm-workdir-A")
        term.expect("client-a:confirm-workdir-A")
        term.send("qy")
        term.exit_cleanly()
    print(f"PASS {b}: accept in Personal; {a}: Blue in Work; both skill roots restored")


if __name__ == "__main__":
    cases = {"legacy": legacy, "management": management, "pending": pending, "routing": routing}
    for case in sys.argv[1:] or cases:
        with tempfile.TemporaryDirectory(dir="/tmp") as directory:
            base = Path(directory).resolve()
            env = {"BURIM_SKILLS_HOME": str(base / "home"), "BURIM_PLUGIN_CONFIG_DIR": str(base / "settings")}
            with patch.dict(os.environ, env):
                os.environ.pop("BURIM_SKILLS_REPOSITORY", None)
                cases[case](base)
