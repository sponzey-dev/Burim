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

- See Codex and Claude Code sessions across all open projects in **Agents**. Run agents in workspace terminals and select a session to return to its terminal. **Blocked** marks a session that needs input, and **Done** stays visible until you return.
- Use **⌘←** and **⌘→** to move to the start or end of a line in the macOS terminal. Terminal dashboard prompts now have an editing cursor and support pasting at the cursor.
- Check the installed version and project links in **About Sponzey Burim**. Sidebar section arrows indicate whether each section is expanded.

Download **$asset** and **SHA256SUMS**. This release is for Apple Silicon and uses an ad hoc signature without Apple notarization. Review the first-launch steps in the [English README](https://github.com/$repo/blob/$tag/README.md).

## 한국어

- **에이전트**에서 열린 모든 프로젝트의 Codex·Claude Code 세션을 확인합니다. 작업 공간 터미널에서 에이전트를 실행하고 목록에서 해당 터미널로 돌아가세요. **입력 필요**는 응답을 기다리는 상태이고, **완료**는 해당 터미널로 돌아갈 때까지 표시됩니다.
- macOS 터미널에서 **⌘←**와 **⌘→**로 줄 처음·끝으로 이동합니다. 터미널 대시보드 입력란에 편집 커서가 표시되며 커서 위치에 붙여넣을 수 있습니다.
- **Sponzey Burim 정보**에서 설치 버전과 프로젝트 링크를 확인합니다. 사이드바 화살표가 펼침·접힘 상태를 표시합니다.

Apple Silicon Mac에서 **$asset**과 **SHA256SUMS**를 내려받으세요. Apple 공증이 없는 배포본입니다. 첫 실행 절차는 [한국어 README](https://github.com/$repo/blob/$tag/README.ko.md)에서 확인하세요.
NOTES
    gh release create "$tag" --repo "$repo" --verify-tag --draft --title "Burim $tag" --notes-file "$directory/notes.md"
    release=$(lookup_release)
fi
jq -e --arg marker "$marker" '.draft and (.body | contains($marker))' <<<"$release" >/dev/null
gh release upload "$tag" "$asset" SHA256SUMS --clobber --repo "$repo"
verify_assets "$(lookup_release)"
gh release edit "$tag" --repo "$repo" --draft=false --prerelease=false --latest
