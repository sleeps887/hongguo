#!/bin/bash
set -euo pipefail

MACOS_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "$MACOS_DIR/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
VERSION="$(awk -F'"' '/^version = / { print $2; exit }' "$MACOS_DIR/Cargo.toml")"
ARCH="$(uname -m)"
APP_NAME="红果.app"
APP_PATH="$MACOS_DIR/$APP_NAME"
DMG_NAME="红果-${VERSION}-macos-${ARCH}.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"
ZIP_NAME="红果-${VERSION}-macos-${ARCH}.zip"
ZIP_PATH="$DIST_DIR/$ZIP_NAME"

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=13.0

echo "==> [1/4] 编译 Release 二进制 (v${VERSION}, ${ARCH})..."
cd "$MACOS_DIR"
cargo build --locked --release

echo "==> [2/4] 组装并签名 ${APP_NAME}..."
rm -rf "$APP_PATH"
mkdir -p "$APP_PATH/Contents/MacOS"
cp "$MACOS_DIR/Info.plist" "$APP_PATH/Contents/"
install -m 755 "$MACOS_DIR/target/release/hongguo" "$APP_PATH/Contents/MacOS/hongguo"
codesign --force --sign - "$APP_PATH"
codesign --verify --strict "$APP_PATH"

echo "==> [3/4] 生成 DMG 安装包..."
mkdir -p "$DIST_DIR"
STAGING_DIR="$(mktemp -d /tmp/hongguo-dmg.XXXXXX)"
trap 'rm -rf "$STAGING_DIR"' EXIT
cp -R "$APP_PATH" "$STAGING_DIR/"
ln -s /Applications "$STAGING_DIR/Applications"
rm -f "$DMG_PATH"
hdiutil create \
    -volname "红果 ${VERSION}" \
    -srcfolder "$STAGING_DIR" \
    -ov \
    -format UDZO \
    -imagekey zlib-level=9 \
    "$DMG_PATH" >/dev/null

echo "==> [4/4] 生成 ZIP 压缩包..."
rm -f "$ZIP_PATH"
ditto -c -k --sequesterRsrc --keepParent "$APP_PATH" "$ZIP_PATH"

echo ""
echo "打包完成:"
du -sh "$APP_PATH" "$DMG_PATH" "$ZIP_PATH"
