#!/usr/bin/env bash
# ==============================================================================
# DESTRUCTIVE WARNING: Passing --apply AND --i-understand-data-loss will FORMAT
# the target block device with LUKS2 + ext4, permanently erasing ALL existing
# data on that device!
# Defaults to dry-run; refuses to modify any device unless BOTH flags are given.
# ==============================================================================
set -euo pipefail

DEVICE=""
NAME="jeobot-data"
MOUNT_DIR="/var/lib/jeo-bot"
APPLY=0
CONFIRM_LOSS=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --device) DEVICE="${2:-}"; shift 2 ;;
    --name) NAME="${2:-}"; shift 2 ;;
    --mount) MOUNT_DIR="${2:-}"; shift 2 ;;
    --apply) APPLY=1; shift ;;
    --i-understand-data-loss) CONFIRM_LOSS=1; shift ;;
    -h|--help)
      echo "Usage: $0 --device /dev/sdX [--name jeobot-data] [--mount /var/lib/jeo-bot] [--apply --i-understand-data-loss]"
      exit 0
      ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

if [[ -z "$DEVICE" ]]; then
  echo "error: --device is required (dry-run by default)" >&2
  exit 2
fi

echo "[luks-setup] DESTRUCTIVE plan (will wipe ALL data on $DEVICE when applied):"
echo "  1. cryptsetup luksFormat --type luks2 --cipher aes-xts-plain64 --key-size 512 $DEVICE"
echo "  2. cryptsetup open $DEVICE $NAME"
echo "  3. mkfs.ext4 -L $NAME /dev/mapper/$NAME"
echo "  4. install -d -m 0700 $MOUNT_DIR && mount /dev/mapper/$NAME $MOUNT_DIR"

if [[ "$APPLY" -ne 1 ]]; then
  echo "[luks-setup] DRY-RUN complete. Pass --apply --i-understand-data-loss on a dedicated Linux block device to execute."
  exit 0
fi

if [[ "$CONFIRM_LOSS" -ne 1 ]]; then
  echo "error: refusing destructive format without --i-understand-data-loss" >&2
  exit 2
fi

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "error: LUKS2 --apply is supported on Linux only" >&2
  exit 1
fi
command -v cryptsetup >/dev/null 2>&1 || { echo "error: cryptsetup not installed" >&2; exit 1; }
test -b "$DEVICE" || { echo "error: $DEVICE is not a block device" >&2; exit 1; }

cryptsetup luksFormat --type luks2 --cipher aes-xts-plain64 --key-size 512 "$DEVICE"
cryptsetup open "$DEVICE" "$NAME"
mkfs.ext4 -L "$NAME" "/dev/mapper/$NAME"
install -d -m 0700 "$MOUNT_DIR"
mount "/dev/mapper/$NAME" "$MOUNT_DIR"
echo "[luks-setup] Mounted encrypted LUKS2 volume at $MOUNT_DIR"
