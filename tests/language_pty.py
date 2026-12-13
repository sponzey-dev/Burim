"""Change the shared setting while the same dashboard is running in a PTY."""
import json
import os
from pathlib import Path
import tempfile
from unittest.mock import patch

from dashboard_pty import message, start
from editor_pty import Terminal, LEAVE_SCREEN, CTRL_G, CTRL_Q, CTRL_S, DOWN, END, ESCAPE, projects, readme
from plugins_pty import fixture, register


def change(path, mode):
    temp = path.with_suffix(".tmp")
    temp.write_text(json.dumps(mode))
    temp.replace(path)


def verify_dual_request(config, root):
    a, b = projects(root)
    a_file, b_file = a / "README.md", b / "README.md"
    a_original, b_original = a_file.read_bytes(), b_file.read_bytes()
    change(config, "en")
    with Terminal(a, b, shell=True) as term:
        start(term, 1)
        message(term, "ask")
        term.expect("[1 waiting]")
        term.send(DOWN)
        term.expect(f"Workspace · {b.resolve()}")
        start(term, 2)
        message(term, "approval")
        term.expect("Approve fixture action")
        readme(term)
        term.send("한글 초안")
        term.expect("[Modified]")
        change(config, "ko")
        term.expect("[수정됨]")
        assert b_file.read_bytes() == b_original
        term.send(CTRL_G)
        term.expect("편집 보류")
        term.send("a")
        term.expect("#2 승인 요청")
        term.send("\r")
        term.expect("Which word?")
        term.send("한글\r")
        term.expect("ask accepted 한글")
        term.send("a\r")
        term.expect("이유: Approve fixture action")
        term.send("decline\r")
        term.expect("approval accepted decline")
        term.send("e")
        term.expect("한글 초안")
        term.send(CTRL_S)
        term.expect("저장했습니다.")
        term.send(CTRL_Q)
        term.expect("파일을 닫았습니다.")
        term.send("qy")
        term.expect("SHELL-READY")
        term.line("after-both")
        term.expect("shell:after-both")
        term.exit_cleanly()
    assert a_file.read_bytes() == a_original
    assert b_file.read_bytes() == "한글 초안".encode() + b_original


def verify_narrow_editor(config, root):
    project = root / ("긴경로-" * 12 + "e\u0301") / "api"
    project.mkdir(parents=True)
    file = project / "README.md"
    text = "A한e\u0301" + "나x" * 35 + "|tail\n"
    file.write_text(text)
    change(config, "en")
    with Terminal(project, shell=True, columns=80) as term:
        readme(term)
        term.expect("A한e\u0301나x")
        term.send(b"\x1b[C" * 3)
        term.expect("Ln 1, Col 5")
        term.send(b"\x7f")
        term.expect("A한나x")
        term.send("e\u0301")
        term.expect("A한e\u0301나x")
        term.send(END)
        term.expect("|tail")
        term.expect("Ln 1, Col 115")
        change(config, "ko")
        term.expect("1행 115열")
        term.send("끝")
        term.expect("|tail끝")
        term.expect("1행 117열")
        term.send(CTRL_S)
        term.expect("저장했습니다.")
        term.send(CTRL_Q)
        term.expect("파일을 닫았습니다.")
        term.send("q")
        term.expect("SHELL-READY")
        term.line("after-narrow")
        term.expect("shell:after-narrow")
        term.exit_cleanly()
    assert file.read_text() == text.replace("|tail", "|tail끝")


def verify():
    with tempfile.TemporaryDirectory(prefix="burim-language-") as folder:
        config = Path(folder) / "Library/Application Support/Burim/language.json"
        config.parent.mkdir(parents=True)
        with patch.dict(os.environ, {"BURIM_SKILLS_HOME": folder}):
            for bare in (True, False):
                change(config, "en")
                with Terminal(bare=bare, shell=True) as term:
                    term.expect("No open workspaces")
                    change(config, "ko")
                    term.expect("열린 작업 공간이 없습니다")
                    term.expect("O 작업 공간 열기")
                    change(config, "en")
                    term.expect("No open workspaces")
                    term.send("q")
                    term.expect(LEAVE_SCREEN)
                    term.expect("SHELL-READY")
                    term.line("next-command")
                    term.expect("shell:next-command")
                    term.exit_cleanly()
            change(config, "ko")
            with Terminal() as term:
                term.expect("열린 작업 공간이 없습니다")
                term.send("o")
                term.expect("폴더 경로")
                term.send("/__burim_test_missing__\r")
                term.expect("작업 폴더를 열 수 없습니다. /__burim_test_missing__")
                term.send("q")
                term.exit_cleanly()
            change(config, "en")
            a, b = projects(Path(folder))
            with Terminal(a, b) as term:
                start(term, 1)
                term.expect("Session: test-thread")
                change(config, "ko")
                term.expect("세션: test-thread")
                term.expect(f"작업 폴더: {str(a.resolve())[:60]}")
                change(config, "en")
                term.expect("Session: test-thread")
                message(term, "ask")
                term.expect("[1 waiting]")
                term.send(DOWN)
                term.expect(f"Workspace · {b.resolve()}")
                start(term, 2)
                message(term, "ask while editing")
                term.send("a")
                term.expect("Pending requests")
                change(config, "ko")
                term.expect("대기 중인 요청")
                (b / "ask-ready").touch()
                term.expect("#2 질문")
                term.send(DOWN + b"\r")
                term.expect("Which word?")
                term.send("둘째\r")
                term.expect("ask while editing accepted 둘째")
                term.send("a\r")
                term.expect("Which word?")
                term.send("첫째\r")
                term.expect("ask accepted 첫째")
                term.send("qy")
                term.exit_cleanly()
            change(config, "en")
            document = a / "README.md"
            before = document.read_text()
            with Terminal(a, b) as term:
                readme(term)
                term.send("한글")
                term.expect("[Modified]")
                change(config, "ko")
                term.expect("[수정됨]")
                term.expect("Ctrl+S 저장")
                term.send(CTRL_S)
                term.expect("저장했습니다.")
                term.send(CTRL_Q)
                term.expect("파일을 닫았습니다.")
                term.send("q")
                term.exit_cleanly()
            assert document.read_text() == "한글" + before
            assert (b / "README.md").read_text().startswith("B-ORIGINAL")
            library = Path(folder) / "library"
            guide = library / "skills/guide"
            guide.mkdir(parents=True)
            (guide / "SKILL.md").write_text("---\nname: guide\ndescription: A source for local language tests.\n---\n")
            with patch.dict(os.environ, {"BURIM_SKILLS_REPOSITORY": str(library)}):
                with Terminal(a, b, columns=80) as term:
                    term.expect("작업 공간")
                    term.expect("P 플러그인")
                    term.send("s")
                    term.expect("스킬 라이브러리")
                    term.expect("원본 스킬")
                    change(config, "en")
                    term.expect("Skill library")
                    term.expect("Source skills")
                    term.send(b"\r")
                    term.expect("guide")
                    change(config, "ko")
                    term.expect("원본 스킬")
                    term.send(ESCAPE)
                    term.expect("N Codex 시작")
                    term.send("p")
                    term.expect("플러그인 · 개인용")
                    term.expect("로컬 패키지 등록")
                    term.send(ESCAPE)
                    term.expect("N Codex 시작")
                    term.send("u")
                    term.expect("프로필 선택")
                    term.expect("업무용")
                    term.send(DOWN + b"\r")
                    term.expect("프로필 · 업무용")
                    term.send("q")
                    term.exit_cleanly()

            verify_dual_request(config, Path(folder) / "dual-request")
            verify_narrow_editor(config, Path(folder) / "narrow")

            change(config, "en")
            index = library / ".sponzey/index.json"
            index.parent.mkdir()
            original = '{"schemaVersion":999,"sources":[]}'
            index.write_text(original)
            with patch.dict(os.environ, {"BURIM_SKILLS_REPOSITORY": str(library)}):
                with Terminal() as term:
                    term.expect("No open workspaces")
                    term.send("s")
                    term.expect("Unrecognized or incomplete repository index.")
                    change(config, "ko")
                    term.expect("저장소 색인이 불완전하거나 지원하지 않는 형식입니다.")
                    change(config, "en")
                    term.expect("Unrecognized or incomplete repository index.")
                    term.send(ESCAPE)
                    term.expect("Quit Burim")
                    term.send("q")
                    term.exit_cleanly()
            assert index.read_text() == original

            plugin = fixture(Path(folder) / "incompatible-plugin", "exit 2", version=2)
            registry = Path(folder) / "plugin-config"
            with patch.dict(os.environ, {"BURIM_PLUGIN_CONFIG_DIR": str(registry)}):
                with Terminal() as term:
                    term.expect("No open workspaces")
                    register(term, plugin)
                    term.expect("Registered")
                    term.send("p")
                    term.expect("Incompatible contract: alert-title v2")
                    change(config, "ko")
                    term.expect("호환되지 않는 플러그인 규약")
                    term.expect("alert-title v2")
                    change(config, "en")
                    term.expect("Incompatible contract: alert-title v2")
                    term.send(ESCAPE)
                    term.expect("Quit Burim")
                    term.send("q")
                    term.exit_cleanly()


if __name__ == "__main__":
    verify()
    print("PASS both TUI entry points, live locale switch, shell return and Korean restart")
    print("PASS active session headings switch live and invalid paths display a Korean error")
    print("PASS new pending request after localization and both replies routed to their sessions")
    print("PASS language switch in a dirty editor preserves draft and original target")
    print("PASS active Skills choice, plugins, and profile selection in an 80-column PTY")
    print("PASS displayed plugin incompatibility changes language with the protocol and version intact")
    print("PASS skill repository index error switches languages without altering the index")
    print("PASS dual requests receive one Korean answer and one decline while the other file draft stays scoped")
    print("PASS 80-column editor scroll, combined grapheme, exact cursor width, saved data and shell return")
