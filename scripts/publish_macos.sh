#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 5 ]]; then
    echo 'Usage: publish_macos.sh REPO TAG COMMIT VERSION ASSET_DIRECTORY' >&2
    exit 2
fi
repo=$1 tag=$2 commit=$3 version=$4
cd "$5"
asset="Burim_${version}_macos_arm64.dmg"
hash="$(shasum -a 256 "$asset")"
if [[ "$(cat SHA256SUMS)" != "$hash" ]]; then
    echo 'The artifact does not match SHA256SUMS.' >&2
    exit 1
fi

# Resolve the live tag, including the target of an annotated Git tag.
endpoint="repos/$repo"
ref=$(gh api "$endpoint/git/ref/tags/$tag")
type=$(jq -r '.object.type' <<<"$ref")
sha=$(jq -r '.object.sha' <<<"$ref")
if [[ "$type" == tag ]]; then
    ref=$(gh api "$endpoint/git/tags/$sha")
    type=$(jq -r '.object.type' <<<"$ref")
    sha=$(jq -r '.object.sha' <<<"$ref")
fi
[[ "$type" == commit && "$sha" == "$commit" ]]

directory=$(mktemp -d)
trap 'rm -r -- "$directory"' EXIT
marker="<!-- burim-release:$commit -->"
lookup_release() {
    gh api --paginate "$endpoint/releases?per_page=100" | jq -sc --arg tag "$tag" \
        'map(.[]) | map(select(.tag_name == $tag)) | if length <= 1 then .[0] else error("Duplicate GitHub releases") end'
}
release=$(lookup_release)

verify_assets() {
    local found name id
    found=$(jq -ce --arg dmg "$asset" '.assets | map(select(.state == "uploaded")) |
        if (map(.name) | sort) == ([$dmg, "SHA256SUMS"] | sort) then . else error("Unexpected release assets") end' <<<"$1")
    for name in "$asset" SHA256SUMS; do
        id=$(jq -er --arg name "$name" '.[] | select(.name == $name) | .id' <<<"$found")
        gh api -H 'Accept: application/octet-stream' "$endpoint/releases/assets/$id" > "$directory/$name"
        cmp "$name" "$directory/$name"
    done
}

if [[ "$release" != null ]] && jq -e '.draft == false' <<<"$release" >/dev/null; then
    jq -e '.prerelease == false' <<<"$release" >/dev/null
    verify_assets "$release"
    exit 0
fi
if [[ "$release" == null ]]; then
    cat > "$directory/notes.md" <<NOTES
$marker

## Burim $version for macOS

- Choose a project in the sidebar and switch among its open terminals, files, and conversations in the top tab row.
- Open multiple shells with **+** or **⋯ → New terminal**. Numbered tabs stay with their projects when you switch.
- Browse project files and agent status in the sidebar. Open **Project skills…** in its own window.
- Keep the active tab and the terminal’s bottom row visible in smaller windows.

Download **$asset** and **SHA256SUMS**. This release is for Apple Silicon and uses an ad hoc signature without Apple notarization. Review the first-launch steps in the [English README](https://github.com/$repo/blob/$tag/README.md).

## 한국어

- 왼쪽에서 프로젝트를 선택하고 상단의 터미널·파일·대화 탭으로 전환합니다.
- 상단 **＋** 또는 **⋯ → 새 터미널**에서 셸을 추가합니다. 번호가 붙은 탭과 실행 상태는 프로젝트별로 유지됩니다.
- 왼쪽에서 파일과 에이전트 상태를 확인하고 **프로젝트 스킬…**을 별도 창으로 엽니다.
- 작은 창에서도 선택한 탭과 터미널 마지막 행이 보입니다.

Apple Silicon Mac에서 **$asset**과 **SHA256SUMS**를 내려받으세요. Apple 공증이 없는 배포본입니다. 첫 실행 절차는 [한국어 README](https://github.com/$repo/blob/$tag/README.ko.md)에서 확인하세요.
NOTES
    gh release create "$tag" --repo "$repo" --verify-tag --draft --title "Burim $tag" --notes-file "$directory/notes.md"
    release=$(lookup_release)
fi
jq -e --arg marker "$marker" '.draft and (.body | contains($marker))' <<<"$release" >/dev/null
gh release upload "$tag" "$asset" SHA256SUMS --clobber --repo "$repo"
verify_assets "$(lookup_release)"
gh release edit "$tag" --repo "$repo" --draft=false --prerelease=false --latest
