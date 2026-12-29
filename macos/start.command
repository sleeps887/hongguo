#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=13.0
profile=debug
if [[ "${1:-}" == --release ]]; then
    profile=release
    shift
    cargo build --locked --release
else
    cargo build --locked
fi
app="$PWD/红果.app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/"
install -m 755 "target/$profile/hongguo" "$app/Contents/MacOS/hongguo"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
if [[ "${1:-}" != --build-only ]]; then
    open "$app" --args "$@"
fi
