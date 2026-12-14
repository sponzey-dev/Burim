#!/bin/sh
set -eu

CDPATH= cd "$(dirname "$0")/desktop"
app="src-tauri/target/debug/bundle/macos/Sponzey Burim.app"

if [ ! -x "$app/Contents/MacOS/burim-desktop" ]; then
    npm ci
    CARGO_TARGET_DIR="$PWD/src-tauri/target" npm run bundle
fi

exec /usr/bin/open "$app"
