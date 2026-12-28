#!/usr/bin/env python3
"""Validate a staged or checked-out public source tree."""

import argparse
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys

ROOT_FILES = {
    ".gitignore", "Cargo.toml", "Cargo.lock", "README.md", "README.ko.md", "HISTORY.md",
    "LICENSE", "THIRD_PARTY_LICENSES.txt", "run.sh",
}
TERMINAL_STARTUP = "desktop/src-tauri/src/agent_startup.zsh"
DIRECTORIES = {"desktop", "plugins", "src", "tests", "scripts"}
PRIVATE_NAME = {"node_modules", "target", "dist", "gen", ".git", ".DS_Store", "__pycache__"}
EXTENSIONS = {
    ".rs", ".m", ".toml", ".lock", ".json", ".js", ".html", ".css", ".png", ".icns",
    ".md", ".sh", ".py", ".txt", ".yml", ".yaml",
}
REQUIRED = {
    "README.md", "README.ko.md", "HISTORY.md", "LICENSE", "THIRD_PARTY_LICENSES.txt", "Cargo.lock",
    "desktop/package-lock.json", "desktop/src-tauri/Cargo.lock",
    "desktop/src/controls.js", "desktop/src/file-dialogs.js",
    "desktop/src/skill-diagnostics.js", "desktop/src/skill-diagnostics.test.js",
    "src/skills/clipboard.rs", "src/skills/targets/unregistration.rs",
    "tests/fixtures/codex", ".github/workflows/release-macos.yml",
    "scripts/check_public_tree.py", "scripts/release_version.py",
    "scripts/package_macos.sh", "scripts/publish_macos.sh", "scripts/release_notes.py",
    TERMINAL_STARTUP,
}
SECRET_PATTERNS = [
    rb"/Users/dongwooshin(?:/|\b)",
    rb"-----BEGIN (?:[A-Z ]+ )?PRIVATE KEY-----",
    rb"(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{50,})",
]


def icon_paths():
    config = Path("desktop/src-tauri/tauri.conf.json")
    directory = PurePosixPath("resources/icons")
    expected = {directory / "macos/Burim.icns", directory / "windows/Burim.ico"}
    expected.update(directory / f"linux/{size}x{size}.png" for size in (16, 24, 32, 48, 64, 96, 128, 256, 512))
    paths = []
    for icon in json.loads(config.read_text())["bundle"]["icon"]:
        path = (config.parent / icon).resolve().relative_to(Path.cwd())
        paths.append(path)
    if set(paths) != expected or len(paths) != len(expected):
        missing = ", ".join(str(path) for path in sorted(expected - set(paths)))
        unexpected = ", ".join(str(path) for path in sorted(set(paths) - expected))
        raise ValueError(f"Invalid app icon list (missing: {missing}; unexpected: {unexpected}; entries: {len(paths)})")
    return {str(path) for path in expected | {directory / "Burim.png"}}


def permitted(name):
    path = PurePosixPath(name)
    return name in ROOT_FILES or name in {"tests/fixtures/codex", TERMINAL_STARTUP} or (
        len(path.parts) >= 2 and path.parts[0] in DIRECTORIES
        and not any(part.startswith(".") or part in PRIVATE_NAME for part in path.parts)
        and path.suffix.lower() in EXTENSIONS
    ) or name == ".github/workflows/release-macos.yml"


def problems(names):
    icons = icon_paths()
    issues = [f"Missing required file: {name}" for name in sorted((REQUIRED | icons) - names)]
    for name in sorted(names):
        file = Path(name)
        if (name not in icons and not permitted(name)) or file.is_symlink() or not file.is_file():
            issues.append(f"Unexpected path: {name}")
            continue
        if name == "scripts/check_public_tree.py":
            continue
        if any(re.search(pattern, file.read_bytes()) for pattern in SECRET_PATTERNS):
            issues.append(f"Private data pattern in {name}")
    return issues


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tracked", action="store_true", required=True)
    parser.parse_args()
    output = sys.stdin.buffer.read()
    if not output:
        output = subprocess.check_output(["git", "ls-files", "-z"])
    names = {n.decode() for n in output.split(b"\0") if n}
    issues = problems(names)
    if issues:
        sys.exit("\n".join(issues))
    print(f"Validated {len(names)} public paths.")


if __name__ == "__main__":
    main()
