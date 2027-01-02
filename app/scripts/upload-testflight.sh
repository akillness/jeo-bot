#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: upload-testflight.sh [ios|macos|all]

Exports and uploads JeoBts Xcode archives to App Store Connect / TestFlight.

Environment variables:
  ASC_ISSUER_ID   App Store Connect API Issuer ID (required for API key auth).
  ASC_KEY_ID      App Store Connect API Key ID (default: PAJ876N2W4).
  ASC_KEY_PATH    Path to AuthKey_<KEY_ID>.p8
                  (default: $HOME/.appstoreconnect/private_keys/AuthKey_<KEY_ID>.p8).

Fallback if you already have an exported .ipa or .pkg:
  xcrun altool --upload-app --type ios -f <path-to.ipa> \
    --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"
  xcrun altool --upload-app --type osx -f <path-to.pkg> \
    --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"
EOF
}

TARGET="${1:-all}"
case "$TARGET" in
  ios|macos|all) ;;
  -h|--help)
    usage
    exit 0
    ;;
  *)
    echo "Error: invalid target '$TARGET'. Expected ios, macos, or all." >&2
    usage >&2
    exit 1
    ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

KEY_ID="${ASC_KEY_ID:-PAJ876N2W4}"
KEY_PATH="${ASC_KEY_PATH:-$HOME/.appstoreconnect/private_keys/AuthKey_${KEY_ID}.p8}"
ISSUER_ID="${ASC_ISSUER_ID:-}"

AUTH_ARGS=()
if [[ -n "$ISSUER_ID" ]]; then
  if [[ ! -f "$KEY_PATH" ]]; then
    echo "Error: ASC_ISSUER_ID is set, but API key file was not found at: $KEY_PATH" >&2
    exit 1
  fi
  AUTH_ARGS=(
    -authenticationKeyPath "$KEY_PATH"
    -authenticationKeyID "$KEY_ID"
    -authenticationKeyIssuerID "$ISSUER_ID"
  )
else
  echo "Notice: ASC_ISSUER_ID is not set; proceeding without App Store Connect API key flags."
  echo "        Set ASC_ISSUER_ID (and ensure $KEY_PATH exists) for headless TestFlight uploads."
fi

export_archive() {
  local platform="$1"
  local archive_path="$2"
  local export_path="$3"
  local export_options="$4"
  local altool_type="$5"
  local artifact_ext="$6"

  if [[ ! -d "$archive_path" ]]; then
    echo "Error: $platform archive not found at: $archive_path" >&2
    exit 1
  fi
  if [[ ! -f "$export_options" ]]; then
    echo "Error: $platform ExportOptions plist not found at: $export_options" >&2
    exit 1
  fi

  mkdir -p "$export_path"
  echo "==> Exporting/uploading $platform archive: $archive_path"
  xcodebuild -exportArchive \
    -archivePath "$archive_path" \
    -exportPath "$export_path" \
    -exportOptionsPlist "$export_options" \
    -allowProvisioningUpdates \
    "${AUTH_ARGS[@]+"${AUTH_ARGS[@]}"}"

  cat <<EOF
Fallback: if you already exported a .${artifact_ext} for ${platform}, upload it directly with:
  xcrun altool --upload-app --type ${altool_type} -f <path-to.${artifact_ext}> --apiKey "${KEY_ID}" --apiIssuer "\$ASC_ISSUER_ID"
EOF
}

if [[ "$TARGET" == "ios" || "$TARGET" == "all" ]]; then
  export_archive \
    "iOS" \
    "$APP_DIR/build/ios/JeoBts-iOS.xcarchive" \
    "$APP_DIR/build/ios/export" \
    "$APP_DIR/ios/ExportOptions.plist" \
    "ios" \
    "ipa"
fi

if [[ "$TARGET" == "macos" || "$TARGET" == "all" ]]; then
  export_archive \
    "macOS" \
    "$APP_DIR/build/macos/JeoBts-macOS.xcarchive" \
    "$APP_DIR/build/macos/export" \
    "$APP_DIR/macos/ExportOptions.plist" \
    "osx" \
    "pkg"
fi
