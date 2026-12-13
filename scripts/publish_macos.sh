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

Burim brings folder tabs, a terminal, text editing, Codex questions and approvals, skill management, and local plugins into one window.

The macOS app and terminal dashboard share an English or Korean language setting. Change the language from the Burim menu while workspaces and sessions are open. This version also includes the new Burim app icon.

Download **$asset** and **SHA256SUMS**. This release is for Apple Silicon and uses an ad hoc signature without Apple notarization. Review the first-launch steps in the [English README](https://github.com/$repo/blob/$tag/README.md).

## 한국어

폴더별 탭과 내장 터미널, 파일 편집, Codex 질문·승인, 스킬 관리와 로컬 플러그인을 한 창에서 사용합니다.

macOS 앱과 터미널 대시보드가 영어·한국어 설정을 공유합니다. 작업 공간과 세션을 연 상태에서 Burim 메뉴로 언어를 바꿀 수 있습니다. 새 Burim 앱 아이콘도 적용했습니다.

Apple Silicon Mac에서 **$asset**과 **SHA256SUMS**를 내려받으세요. Apple 공증이 없는 배포본입니다. 첫 실행 절차는 [한국어 README](https://github.com/$repo/blob/$tag/README.ko.md)에서 확인하세요.
NOTES
    gh release create "$tag" --repo "$repo" --verify-tag --draft --title "Burim $tag" --notes-file "$directory/notes.md"
    release=$(lookup_release)
fi
jq -e --arg marker "$marker" '.draft and (.body | contains($marker))' <<<"$release" >/dev/null
gh release upload "$tag" "$asset" SHA256SUMS --clobber --repo "$repo"
verify_assets "$(lookup_release)"
gh release edit "$tag" --repo "$repo" --draft=false --prerelease=false --latest
