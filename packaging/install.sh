#!/bin/sh
# Installs the JeoBts native binary for macOS or Linux into ~/.jeo-bot/bin.
#
#   curl -fsSL https://github.com/akillness/jeo-bot/releases/latest/download/install.sh | sh
#
# Settings: JEO_BOT_HOME            state directory (default: ~/.jeo-bot)
#           JEO_BOT_DOWNLOAD_BASE   mirror of https://github.com/akillness/jeo-bot/releases/download
#
# render-install-scripts.mjs fills in the version and the hashes for each release.
set -eu

VERSION="@VERSION@"

die() {
  echo "JeoBts install failed: $*" >&2
  exit 1
}

# Everything runs from main, so a download of this script that was cut short does nothing.
main() {
  case "$VERSION" in
    @*) die "this is the unreleased template; use install.sh from a GitHub release" ;;
  esac

  os=$(uname -s)
  arch=$(uname -m)
  # A shell running under Rosetta reports x86_64 on Apple Silicon.
  if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
    arch=arm64
  fi
  case "$os-$arch" in
    Darwin-arm64) target=darwin-arm64 sha256="@SHA256:darwin-arm64@" ;;
    Darwin-x86_64) target=darwin-x64 sha256="@SHA256:darwin-x64@" ;;
    Linux-x86_64) target=linux-x64 sha256="@SHA256:linux-x64@" ;;
    Linux-aarch64 | Linux-arm64) target=linux-arm64 sha256="@SHA256:linux-arm64@" ;;
    *) die "there is no prebuilt binary for $os $arch; build from source with cargo" ;;
  esac

  base=${JEO_BOT_DOWNLOAD_BASE:-https://github.com/akillness/jeo-bot/releases/download}
  case "$base" in
    https://* | http://localhost[:/]* | http://127.0.0.1[:/]*) ;;
    *) die "JEO_BOT_DOWNLOAD_BASE must start with https://" ;;
  esac
  url="${base%/}/v$VERSION/jbs-$target"
  dir="${JEO_BOT_HOME:-$HOME/.jeo-bot}/bin"

  (umask 077 && mkdir -p "$dir")
  dir=$(unset CDPATH && cd -- "$dir" && pwd) # a relative directory must not get into PATH
  tmp=$(mktemp "$dir/.jbs.XXXXXX")
  trap 'rm -f "$tmp"' EXIT
  trap 'exit 1' HUP INT TERM

  echo "Downloading JeoBts v$VERSION for $target"
  if command -v curl >/dev/null 2>&1; then
    curl -fL --progress-bar -o "$tmp" "$url" || die "could not download $url"
  elif command -v wget >/dev/null 2>&1; then
    wget -O "$tmp" "$url" || die "could not download $url"
  else
    die "curl or wget is required"
  fi

  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp")
  else
    actual=$(shasum -a 256 "$tmp")
  fi
  actual=${actual%% *}
  [ "$actual" = "$sha256" ] || die "SHA-256 mismatch (expected $sha256, got $actual); nothing was installed"

  chmod 755 "$tmp"
  "$tmp" --version >/dev/null ||
    die "the binary does not run on this system (Linux needs glibc 2.35 or newer); nothing was installed"
  mv -f "$tmp" "$dir/jbs"
  ln -sf jbs "$dir/jb"
  ln -sf jbs "$dir/jeobts"

  echo "Installed $("$dir/jbs" --version) to $dir/jbs"
  case ":$PATH:" in
    *":$dir:"*) echo "Run: jbs" ;;
    *)
      echo "To run it as 'jbs', add this line to your shell profile (~/.zshrc or ~/.bashrc) and open a new terminal:"
      echo "  export PATH=\"$dir:\$PATH\""
      ;;
  esac
}

main "$@"
