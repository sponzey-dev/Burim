#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 2 ]]; then
    echo 'Usage: package_macos.sh VERSION DESTINATION' >&2
    exit 2
fi
version=$1
mkdir -p "$2"
output=$(cd "$2" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
target="${CARGO_TARGET_DIR:-$root/desktop/src-tauri/target}"
if [[ "$target" != /* ]]; then
    echo 'Use an absolute CARGO_TARGET_DIR.' >&2
    exit 2
fi
bundle="$target/aarch64-apple-darwin/release/bundle/dmg"
asset="Burim_${version}_macos_arm64.dmg"
[[ "$(uname -m)" == arm64 ]]

cd "$root/desktop"
product_name=$(node -p 'require("./src-tauri/tauri.conf.json").productName')
before=$(shasum -a 256 package-lock.json src-tauri/Cargo.lock)
APPLE_SIGNING_IDENTITY=- npm exec -- tauri build --target aarch64-apple-darwin --bundles dmg -- --locked
[[ "$before" == "$(shasum -a 256 package-lock.json src-tauri/Cargo.lock)" ]]
image="$bundle/${product_name}_${version}_aarch64.dmg"
if [[ ! -f "$image" ]]; then
    printf 'Expected Tauri DMG at %s\n' "$image" >&2
    exit 1
fi

hdiutil verify "$image"
mount=$(mktemp -d)
cleanup() {
    hdiutil detach "$mount" >/dev/null 2>&1 || true
    rmdir "$mount"
}
trap cleanup EXIT
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$image"
app="$mount/$product_name.app"
plist="$app/Contents/Info.plist"
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleName' "$plist")" == "$product_name" ]]
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")" == com.sponzey.burim ]]
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$plist")" == "$version" ]]
[[ "$(lipo -archs "$app/Contents/MacOS/burim-desktop")" == arm64 ]]
codesign --verify --deep --strict --verbose=2 "$app"
codesign -dv --verbose=4 "$app" 2>&1 | tee "$output/signature.log"
grep -Fx 'Signature=adhoc' "$output/signature.log"
cmp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cmp "$root/THIRD_PARTY_LICENSES.txt" "$app/Contents/Resources/THIRD_PARTY_LICENSES.txt"
spctl --assess --type execute -vv "$app" 2>&1 || true
sw_vers
xcodebuild -version
/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$plist"
cp "$image" "$output/$asset"
(cd "$output" && shasum -a 256 "$asset" > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
