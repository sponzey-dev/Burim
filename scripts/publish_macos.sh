#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 5 ]]; then
    echo 'Usage: publish_macos.sh REPO TAG COMMIT VERSION ASSET_DIRECTORY' >&2
    exit 2
fi
repo=$1 tag=$2 commit=$3 version=$4
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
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
{
    printf '%s\n\n' "$marker"
    python3 "$script_dir/release_notes.py" "$repo" "$tag"
} > "$directory/notes.md"

if [[ "$release" == null ]]; then
    gh release create "$tag" --repo "$repo" --verify-tag --draft --title "Burim $tag" --notes-file "$directory/notes.md"
    release=$(lookup_release)
    # A successful create can precede visibility in the paginated release list.
    # Retry only the read, never creation, upload or publication.
    for delay in 1 2 4; do
        [[ "$release" == null ]] || break
        sleep "$delay"
        release=$(lookup_release)
    done
    if [[ "$release" == null ]]; then
        echo "Created draft for $tag is still missing from the release list." >&2
        exit 1
    fi
fi
jq -e --arg marker "$marker" '.draft and (.body | contains($marker))' <<<"$release" >/dev/null
if [[ "$(jq -r '.body' <<<"$release")" != "$(cat "$directory/notes.md")" ]]; then
    gh release edit "$tag" --repo "$repo" --notes-file "$directory/notes.md"
fi
gh release upload "$tag" "$asset" SHA256SUMS --clobber --repo "$repo"
verify_assets "$(lookup_release)"
gh release edit "$tag" --repo "$repo" --draft=false --prerelease=false --latest
