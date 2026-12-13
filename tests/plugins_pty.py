"""Exercise the separately distributed plugin using an isolated Burim profile."""
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path
from unittest.mock import patch

from dashboard_pty import start, message
from editor_pty import ROOT, BINARY, Terminal, DOWN, ESCAPE, projects

EXAMPLE = ROOT / "plugins/project-tags"


def package(base, a, b):
    path = base / "Project tags"
    path.mkdir()
    shutil.copy2(EXAMPLE / "plugin.json", path)
    shutil.copy2(ROOT / "target/debug/project-tags", path)
    (path / "projects.json").write_text(json.dumps({str(a.resolve()): "[API]", str(b.resolve()): "[WEB]"}))
    return path


def contract(path, folders):
    for folder, prefix in zip(folders, ["[API]", "[WEB]", ""]):
        data = dict(version=1, hook="alert-title", project=str(folder.resolve()), kind="question")
        run = subprocess.run([path / "project-tags"], cwd=path, input=json.dumps(data),
                             text=True, capture_output=True, check=True, timeout=4)
        assert json.loads(run.stdout) == {"prefix": prefix}, run.stdout


def choose(term, n):
    term.send(DOWN * n + b"\r")


def register(term, path, row=0):
    term.send("p")
    term.expect("Register local package")
    choose(term,row)
    term.expect("Local plugin folder")
    term.send(str(path)+"\r")


def registrations(plugin):
    registry=Path(os.environ["BURIM_PLUGIN_CONFIG_DIR"])/"plugins.json"
    other=plugin.parent/"duplicate"
    shutil.copytree(plugin,other)
    with Terminal(bare=True) as term:
        term.expect("Open workspace")
        register(term,plugin)
        term.expect("Registered")
        register(term,plugin,1)
        term.expect("Registered")
        original=registry.read_bytes()
        assert len(json.loads(original)["plugins"])==1
        register(term,other,1)
        term.expect("ID already registered")
        assert registry.read_bytes()==original
        term.send("q")
        term.exit_cleanly()


def detail(term, state):
    term.send("p")
    term.expect("Project tags · "+state)
    choose(term,0)
    term.expect("Add a project label")


def one_request(term):
    start(term,1)
    message(term,"ask")
    term.expect("1 pending")


def title(term, prefix=""):
    term.send("a")
    term.expect("Pending requests")
    term.expect("› "+prefix+"#1")
    term.send(ESCAPE)
    term.expect("Quit Burim")


def lifecycle(plugin,a):
    with Terminal(bare=True) as term:
        term.expect("Open workspace")
        register(term,plugin)
        term.expect("Registered")
        term.send("q")
        term.exit_cleanly()
    with Terminal(a) as term:
        term.expect("Open workspace")
        one_request(term)
        title(term)
        for current, action, result, prefix in [
            ("Off","Enable","Enabled","[API] "),("On","Disable","Disabled",""),("Off","Enable","Enabled","[API] "),
        ]:
            detail(term,current)
            term.expect(action)
            choose(term,0)
            term.expect(result)
            title(term,prefix)
        title(term,"[API] ")
        term.send("qy")
        term.exit_cleanly()
    with Terminal(a) as term:
        term.expect("Open workspace")
        one_request(term)
        title(term,"[API] ")
        detail(term,"On")
        choose(term,1)
        term.expect("Remove registration")
        choose(term,1)
        term.expect("Removed")
        title(term)
        term.send("qy")
        term.exit_cleanly()
    assert (plugin/"project-tags").is_file()
    with Terminal(a) as term:
        term.expect("Open workspace")
        one_request(term)
        title(term)
        register(term,plugin)
        term.expect("Registered")
        term.send("qy")
        term.exit_cleanly()


def fixture(folder, body, version=1):
    folder.mkdir()
    manifest=json.loads((EXAMPLE/"plugin.json").read_text())
    manifest["version"]=version
    (folder/"plugin.json").write_text(json.dumps(manifest))
    program=folder/"project-tags"
    program.write_text("#!/bin/sh\n"+body+"\n")
    program.chmod(0o755)
    return folder


def set_enabled(term, before, after):
    detail(term,before)
    choose(term,0)
    term.expect(after)


def errors(base,a):
    for label, body, expected in [
        ("unsupported","touch should-not-run","Incompatible contract"),
        ("failure","exit 7","exit status: 7"),
        ("malformed","echo bad","Invalid plugin output"),
        ("overflow","head -c 4100 /dev/zero","exceeded 4096 bytes"),
        ("wide",'''echo '{"prefix":"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"}' ''',"prefix exceeds 24 columns"),
        ("slow","echo $$ > pid; exec sleep 20","timed out"),
    ]:
        plugin=fixture(base/label,body,version=2 if label=="unsupported" else 1)
        with patch.dict(os.environ,{"BURIM_PLUGIN_CONFIG_DIR":str(base/(label+"-profile"))}), Terminal(a) as term:
            term.expect("Open workspace")
            register(term,plugin)
            term.expect("Registered")
            detail(term,"Off")
            choose(term,0)
            if label=="unsupported":
                term.expect(expected)
                assert not (plugin/"should-not-run").exists()
                one_request(term)
            else:
                term.expect("Enabled")
                one_request(term)
                term.send("p")
                term.expect("Plugins")
                term.expect(expected)
                term.send(ESCAPE)
                term.expect("Quit Burim")
                if label=="slow": assert_dead(int((plugin/"pid").read_text()))
            term.send("a")
            term.expect("› #1")
            choose(term,0)
            term.expect("Which word")
            term.send("Blue\r")
            term.expect("ask accepted Blue")
            if label!="unsupported":
                set_enabled(term,"On","Disabled")
            term.send("qy")
            term.exit_cleanly()
        print("PASS fallback",label)


def running_pid(plugin):
    deadline=time.monotonic()+1.5
    while time.monotonic()<deadline:
        try:
            pid=int((plugin/"pid").read_text())
            os.kill(pid,0)
            return pid
        except (FileNotFoundError, ValueError, ProcessLookupError):
            time.sleep(.01)
    raise AssertionError("Plugin did not start")


def cancelled_jobs(base,a):
    for action in ("disable","remove","answer","quit"):
        plugin=fixture(base/("cancel-"+action),"""echo $$ > pid
while [ ! -e release ]; do sleep .03; done
echo '{"prefix":"[LATE]"}'""")
        with patch.dict(os.environ,{"BURIM_PLUGIN_CONFIG_DIR":str(base/("profile-"+action))}), Terminal(a) as term:
            term.expect("Open workspace")
            register(term,plugin)
            term.expect("Registered")
            set_enabled(term,"Off","Enabled")
            one_request(term)
            pid=running_pid(plugin)
            if action=="disable":
                set_enabled(term,"On","Disabled")
            elif action=="remove":
                detail(term,"On")
                choose(term,1)
                term.expect("Remove registration")
                choose(term,1)
                term.expect("Removed")
            elif action=="answer":
                term.send("a\r")
                term.expect("Which word?")
                term.send("Blue\r")
                term.expect("ask accepted Blue")
            else:
                term.send("qy")
                term.exit_cleanly()
            assert_dead(pid)
            (plugin/"release").touch()
            if action in ("disable","remove"):
                title(term)
            if action!="quit":
                term.send("qy")
                term.exit_cleanly()
    print("PASS child cleanup on disable, remove, answer and quit")


def editor_failure(base,a,b):
    from editor_pty import readme, CTRL_G, CTRL_Q, CTRL_S
    plugin=fixture(base/"editor-failure","echo $$ > pid; while [ ! -e release ]; do sleep .02; done; echo bad")
    original=(a/"README.md").read_text()
    other=(b/"README.md").read_bytes()
    with patch.dict(os.environ,{"BURIM_PLUGIN_CONFIG_DIR":str(base/"editor-profile")}), Terminal(a,b) as term:
        term.expect("Open workspace")
        register(term,plugin)
        term.expect("Registered")
        set_enabled(term,"Off","Enabled")
        term.send(DOWN)
        term.expect(str(b.resolve()))
        start(term,1)
        message(term,"ask while editing")
        term.expect("working")
        term.send(b"\x1b[A"*2)
        term.expect(str(a.resolve()))
        readme(term)
        term.expect("가나다")
        term.send("Edited ")
        term.expect("Edited 가나다")
        (b/"ask-ready").touch()
        term.expect("1 pending")
        pid=running_pid(plugin)
        (plugin/"release").touch()
        until=time.monotonic()+1.5
        while time.monotonic()<until:
            try: os.kill(pid,0)
            except ProcessLookupError: break
            time.sleep(.02)
        assert_dead(pid)
        term.send(CTRL_S)
        term.expect("Saved.")
        term.send(CTRL_G)
        term.expect("File suspended")
        term.send("p")
        term.expect("Invalid plugin output")
        term.send(ESCAPE)
        term.expect("Quit Burim")
        term.send("a\r")
        term.expect("Which word?")
        term.send("Blue\r")
        term.expect("ask while editing accepted Blue")
        term.send("e")
        term.expect("Edited 가나다")
        term.send(CTRL_Q)
        term.expect("File closed")
        term.send("qy")
        term.exit_cleanly()
    assert (a/"README.md").read_text()=="Edited "+original
    assert (b/"README.md").read_bytes()==other
    print("PASS malformed output while editing, save in A and reply to B")


def assert_dead(pid):
    try: os.kill(pid,0)
    except ProcessLookupError: return
    raise AssertionError(f"Plugin process {pid} survived")


def route(base, a, b, plugin, state):
    ready=b/"ask-ready"
    ready.unlink(missing_ok=True)
    with patch.dict(os.environ,{"BURIM_PLUGIN_CONFIG_DIR":str(base/("route-"+state))}), Terminal(a,b) as term:
        term.expect("Open workspace")
        register(term,plugin)
        term.expect("Registered")
        if state!="off":
            set_enabled(term,"Off","Enabled")
        start(term,1)
        message(term,"approval")
        term.expect("1 pending")
        term.send(DOWN)
        term.expect(str(b.resolve()))
        start(term,2)
        message(term,"ask while editing")
        term.expect("working")
        term.send("a")
        term.expect("Pending requests")
        prefix_a="[API] " if state=="active" else ""
        prefix_b="[WEB] " if state=="active" else ""
        term.expect("› "+prefix_a+"#1 approval")
        ready.touch()
        term.expect("  "+prefix_b+"#2 question")
        if state == "active":
            for before, after, labels in [
                ("On", "Disabled", ("", "")), ("Off", "Enabled", (prefix_a, prefix_b))
            ]:
                term.send(ESCAPE)
                term.expect("Quit Burim")
                set_enabled(term, before, after)
                term.send("a")
                term.expect("› " + labels[0] + "#1 approval")
                term.expect("  " + labels[1] + "#2 question")
        choose(term,1)
        term.expect("Which word?")
        term.send("Blue\r")
        term.expect("ask while editing accepted Blue")
        term.expect("1 pending")
        term.send("a")
        term.expect("› "+prefix_a+"#1 approval")
        choose(term,0)
        term.expect("Approve fixture action")
        term.send("accept\r")
        term.expect("approval accepted accept")
        message(term,"read README")
        term.expect("File content: "+(a/"README.md").read_text().splitlines()[0])
        term.send("qy")
        term.exit_cleanly()
    print("PASS two pending sessions:",state, str(a.resolve()), str(b.resolve()))


def routing(base, a, b, plugin):
    failing=fixture(base/"route-error-package","exit 7")
    for state in ("active","off","failed"):
        route(base,a,b,failing if state=="failed" else plugin,state)


def call_count(base, a):
    plugin = fixture(base / "recording", """cat >> requests
echo >> requests
echo '{"prefix":"[API]"}'""")
    with patch.dict(os.environ, {"BURIM_PLUGIN_CONFIG_DIR": str(base / "record-profile")}), Terminal(a) as term:
        term.expect("Open workspace")
        register(term, plugin)
        term.expect("Registered")
        one_request(term)
        set_enabled(term, "Off", "Enabled")
        for _ in range(3):
            title(term, "[API] ")
        receipt = plugin / "requests"
        expected = dict(project=str(a.resolve()), kind="question", version=1, hook="alert-title")
        assert [json.loads(line) for line in receipt.read_text().splitlines()] == [expected]
        set_enabled(term, "On", "Disabled")
        title(term)
        set_enabled(term, "Off", "Enabled")
        title(term, "[API] ")
        assert [json.loads(line) for line in receipt.read_text().splitlines()] == [expected] * 2
        term.send("qy")
        term.exit_cleanly()
    print("PASS exact protocol fields and one invocation per activation")


def from_skills(base):
    from skills_pty import alert_during_installation
    base.mkdir()
    plugin = package(base, base / "a/api", base / "b/api")
    with patch.dict(os.environ, {"BURIM_PLUGIN_CONFIG_DIR": str(base / "profile")}):
        with Terminal(bare=True) as term:
            term.expect("Open workspace")
            register(term, plugin)
            term.expect("Registered")
            set_enabled(term, "Off", "Enabled")
            term.send("q")
            term.exit_cleanly()
        alert_during_installation(base / "repo", expected_prefix="[WEB]")
    print("PASS F2 shows B's prefix, B receives Blue, installation resumes in A")


if __name__ == "__main__":
    digest = hashlib.sha256(BINARY.read_bytes()).hexdigest()
    subprocess.run(["cargo", "build", "--offline", "--locked", "--manifest-path", EXAMPLE / "Cargo.toml",
                    "--target-dir", ROOT / "target"], check=True)
    with tempfile.TemporaryDirectory() as directory:
        base = Path(directory)
        a, b = projects(base)
        plugin = package(base, a, b)
        contract(plugin, [a,b,base])
        print("PASS independent Rust package: API, WEB and unmapped folder")
        with patch.dict(os.environ, {"BURIM_PLUGIN_CONFIG_DIR": str(base/"profile")}):
            lifecycle(plugin,a)
        print("PASS dashboard lifecycle and restart")
        with patch.dict(os.environ, {"BURIM_PLUGIN_CONFIG_DIR": str(base/"duplicates-profile")}):
            registrations(plugin)
        print("PASS duplicate and conflicting registrations")
        errors(base,a)
        cancelled_jobs(base,a)
        editor_failure(base,a,b)
        routing(base,a,b,plugin)
        call_count(base, a)
        from_skills(base / "f2")
    assert hashlib.sha256(BINARY.read_bytes()).hexdigest() == digest
    print(f"PASS same Burim executable before and after independent packaging, SHA-256 {digest}")
