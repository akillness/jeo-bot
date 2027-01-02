#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

APP_PATH="${1:-}"
OUT_DMG="${2:-$APP_DIR/build/macos/dist/JeoBts-App-macOS.dmg}"
VOL_NAME="${3:-JeoBts}"

if [[ -z "$APP_PATH" ]]; then
  RELEASE_APP="$APP_DIR/build/macos/Build/Products/Release/JeoBts.app"
  ARCHIVE_APP="$APP_DIR/build/macos/JeoBts-macOS.xcarchive/Products/Applications/JeoBts.app"
  if [[ -x "$RELEASE_APP/Contents/MacOS/JeoBts" ]]; then
    APP_PATH="$RELEASE_APP"
  else
    APP_PATH="$ARCHIVE_APP"
  fi
fi

if [[ ! -f "$APP_PATH/Contents/Info.plist" ]]; then
  echo "Error: missing Info.plist in app bundle: $APP_PATH" >&2
  exit 1
fi
if [[ ! -x "$APP_PATH/Contents/MacOS/JeoBts" ]]; then
  echo "Error: missing executable Contents/MacOS/JeoBts in app bundle: $APP_PATH" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUT_DMG")"

STAGE=""
MNT=""
cleanup() {
  if [[ -n "$MNT" ]]; then
    hdiutil detach "$MNT" -force >/dev/null 2>&1 || true
    rmdir "$MNT" >/dev/null 2>&1 || true
  fi
  if [[ -n "$STAGE" && -d "$STAGE" ]]; then
    rm -rf "$STAGE"
  fi
}
trap cleanup EXIT

STAGE="$(mktemp -d)"
COPYFILE_DISABLE=1 ditto "$APP_PATH" "$STAGE/JeoBts.app"
xattr -dr com.apple.quarantine "$STAGE/JeoBts.app" 2>/dev/null || true
ln -s /Applications "$STAGE/Applications"

created=false
for attempt in 1 2 3; do
  echo "==> Creating DMG (attempt $attempt/3): $OUT_DMG"
  if hdiutil create \
    -volname "$VOL_NAME" \
    -srcfolder "$STAGE" \
    -ov \
    -format UDZO \
    -imagekey zlib-level=9 \
    -fs HFS+ \
    "$OUT_DMG"; then
    created=true
    break
  fi
  if [[ "$attempt" -lt 3 ]]; then
    echo "Warning: hdiutil create failed on attempt $attempt; retrying in 2s..." >&2
    sleep 2
  fi
done
if [[ "$created" != "true" ]]; then
  echo "Error: failed to create DMG after 3 attempts: $OUT_DMG" >&2
  exit 1
fi

if [[ -n "${DEVELOPER_ID_APP:-}" ]]; then
  echo "==> Signing DMG with Developer ID: $DEVELOPER_ID_APP"
  codesign --force --timestamp --sign "$DEVELOPER_ID_APP" "$OUT_DMG"
fi

echo "==> Verifying DMG integrity: $OUT_DMG"
hdiutil verify "$OUT_DMG"

echo "==> Running read-only mount smoke test"
MNT="$(mktemp -d)"
hdiutil attach "$OUT_DMG" -mountpoint "$MNT" -nobrowse -readonly -quiet

if [[ ! -x "$MNT/JeoBts.app/Contents/MacOS/JeoBts" ]]; then
  echo "Error: mounted DMG missing executable JeoBts.app/Contents/MacOS/JeoBts" >&2
  exit 1
fi
APPS_LINK="$(readlink "$MNT/Applications" || true)"
if [[ "$APPS_LINK" != "/Applications" ]]; then
  echo "Error: mounted DMG Applications symlink is '$APPS_LINK' (expected '/Applications')" >&2
  exit 1
fi

detached=false
for attempt in 1 2 3; do
  if hdiutil detach "$MNT" -quiet; then
    detached=true
    break
  fi
  sleep 1
done
if [[ "$detached" != "true" ]]; then
  hdiutil detach "$MNT" -force -quiet
fi
rmdir "$MNT"
MNT=""

echo "==> DMG ready and verified: $OUT_DMG ($(du -h "$OUT_DMG" | awk '{print $1}'))"
