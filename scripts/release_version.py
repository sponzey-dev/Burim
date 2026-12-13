#!/usr/bin/env python3
"""Check the release tag, lock files and package versions before packaging."""

import hashlib
import json
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]


def read_toml(path):
    return tomllib.loads((ROOT / path).read_text())


def read_json(path):
    return json.loads((ROOT / path).read_text())


def release_version(tag):
    if not re.fullmatch(r"v\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", tag):
        raise ValueError(f"Invalid release tag: {tag!r}. Use v.MAJOR.MINOR.PATCH.")
    version = tag[2:]

    for folder, name in (("", "burim"), ("desktop/src-tauri/", "burim-desktop")):
        manifest = folder + "Cargo.toml"
        locked = folder + "Cargo.lock"
        package = read_toml(manifest)["package"]
        entries = [p for p in read_toml(locked)["package"] if p["name"] == name and "source" not in p]
        if package["version"] != version or [p["version"] for p in entries] != [version]:
            raise ValueError(f"{manifest} and {locked} must specify {version} for {name}.")

    npm = read_json("desktop/package.json")
    lock = read_json("desktop/package-lock.json")
    tauri = read_json("desktop/src-tauri/tauri.conf.json")
    if any(v != version for v in (npm["version"], lock["version"], lock["packages"][""]["version"], tauri["version"])):
        raise ValueError(f"Tauri, npm and its lock file must specify {version}.")

    notices = (ROOT / "THIRD_PARTY_LICENSES.txt").read_text().splitlines()
    for path in ("desktop/src-tauri/Cargo.lock", "desktop/package-lock.json"):
        digest = hashlib.sha256((ROOT / path).read_bytes()).hexdigest()
        if f"{digest}  {path}" not in notices:
            raise ValueError(f"Review third-party notices for the updated {path}.")
    return version


if __name__ == "__main__":
    try:
        if len(sys.argv) != 2:
            raise ValueError("Usage: release_version.py TAG")
        print(release_version(sys.argv[1]))
    except (ValueError, OSError, KeyError) as error:
        sys.exit(str(error))
