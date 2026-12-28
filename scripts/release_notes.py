#!/usr/bin/env python3
"""Build release notes from the matching English and Korean README entries."""

from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]


def changes_for_tag(document, tag, filename):
    escaped_tag = re.escape(tag)
    heading = re.compile(
        rf"^###[ \t]+\[{escaped_tag}\]\(https://github\.com/[^\r\n)]+/releases/tag/{escaped_tag}\)[ \t]*$",
        re.MULTILINE,
    )
    matches = list(heading.finditer(document))
    if len(matches) != 1:
        raise ValueError(f"{filename} must contain one release history entry for {tag}.")
    following = document[matches[0].end():]
    changes = re.split(r"^#{1,3}[ \t]+", following, maxsplit=1, flags=re.MULTILINE)[0]
    changes = re.sub(r"<!--.*?-->", "", changes, flags=re.DOTALL).strip()
    if not changes:
        raise ValueError(f"{filename} must describe the changes in {tag}.")
    return changes


def release_notes(tag, repo, english, korean):
    version = tag[1:]
    asset = f"Burim_{version}_macos_arm64.dmg"
    english_changes = changes_for_tag(english, tag, "README.md")
    korean_changes = changes_for_tag(korean, tag, "README.ko.md")
    return f"""## English

{english_changes}

Download **{asset}** and **SHA256SUMS**. This release is for Apple Silicon and uses an ad hoc signature without Apple notarization. Review the first-launch steps in the [English README](https://github.com/{repo}/blob/{tag}/README.md). [Full release history](https://github.com/{repo}/blob/{tag}/HISTORY.md#english)

## 한국어

{korean_changes}

Apple Silicon Mac에서 **{asset}**과 **SHA256SUMS**를 내려받으세요. Apple 공증이 없는 배포본입니다. 첫 실행 절차는 [한국어 README](https://github.com/{repo}/blob/{tag}/README.ko.md)에서 확인하세요. [전체 변경 내역](https://github.com/{repo}/blob/{tag}/HISTORY.md#한국어)
"""


if __name__ == "__main__":
    try:
        if len(sys.argv) != 3:
            raise ValueError("Usage: release_notes.py REPO TAG")
        repository, release_tag = sys.argv[1:]
        print(
            release_notes(
                release_tag,
                repository,
                (ROOT / "README.md").read_text(encoding="utf-8"),
                (ROOT / "README.ko.md").read_text(encoding="utf-8"),
            ),
            end="",
        )
    except (OSError, ValueError) as error:
        sys.exit(str(error))
