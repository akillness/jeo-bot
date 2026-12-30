#!/bin/bash
# Moves release assets between a local directory and the GitHub release for a tag.
#
#   release-assets.sh fetch  <tag> <dir>   Bring back what an earlier run already uploaded.
#   release-assets.sh upload <tag> <dir>   Create the draft release if needed and add new files.
#   release-assets.sh publish <tag>        Turn the draft into the latest release.
#
# An uploaded asset is never replaced: people and the npm package may already rely on its hash.
# So a re-run starts from the uploaded bytes instead of its own rebuild. SHA256SUMS is uploaded
# last, and its presence means that the set of assets is complete.
#
# Needs GH_TOKEN and GH_REPO.
set -euo pipefail

command=$1 tag=$2 dir=${3:-}

# Prints "<name> <sha256> <state>" for each asset; prints nothing when there is no release.
list_assets() {
  gh release view "$tag" --json assets \
    --jq '.assets[] | [.name, (.digest // "" | ltrimstr("sha256:")), .state] | join(" ")'
}

release_exists() {
  # "release not found" is the normal first run. Anything else, such as a network error, is not.
  local error
  if error=$(gh release view "$tag" --json tagName 2>&1 >/dev/null); then return 0; fi
  case "$error" in
    *"release not found"*) return 1 ;;
    *) echo "::error::cannot read release $tag: $error" >&2 && exit 1 ;;
  esac
}

local_sha256() {
  sha256sum "$1" | cut -d ' ' -f 1
}

case "$command" in
  fetch)
    complete=false
    if release_exists; then
      assets=$(list_assets)
      if grep -q '^SHA256SUMS .* uploaded$' <<<"$assets"; then
        echo "Release $tag already has all its assets; using them as they are."
        rm -rf "$dir"
        complete=true
      elif [ -n "$assets" ]; then
        echo "Release $tag has part of its assets; keeping those and adding the rest."
      fi
      mkdir -p "$dir"
      while read -r name _ state; do
        if [ -n "$name" ] && [ "$state" = uploaded ]; then
          gh release download "$tag" --dir "$dir" --pattern "$name" --clobber
        fi
      done <<<"$assets"
      if [ "$complete" = true ]; then (cd "$dir" && sha256sum --check --strict SHA256SUMS); fi
    fi
    echo "complete=$complete" >>"${GITHUB_OUTPUT:-/dev/stdout}"
    ;;

  upload)
    if ! release_exists; then
      url="https://github.com/$GH_REPO/releases/download/$tag"
      notes=$(sed -e "s|@URL@|$url|g" -e "s|@VERSION@|${tag#v}|g" "$(dirname "$0")/release-notes.md")
      # GitHub appends its generated list of changes to these notes.
      gh release create "$tag" --draft --verify-tag --title "JeoBts $tag" --notes "$notes" --generate-notes
    fi
    assets=$(list_assets)
    # Binaries go first because everything else is derived from them, SHA256SUMS goes last.
    for file in "$dir"/jbs-* $(find "$dir" -maxdepth 1 -type f ! -name 'jbs-*' ! -name SHA256SUMS | sort) "$dir/SHA256SUMS"; do
      name=$(basename "$file")
      read -r _ digest state <<<"$(grep "^$name " <<<"$assets" || true)" || true
      if [ "${state:-}" = uploaded ]; then
        if [ "$digest" != "$(local_sha256 "$file")" ]; then
          echo "::error::$name is already part of $tag with other contents; it will not be replaced" >&2
          exit 1
        fi
        echo "$name is already uploaded"
        continue
      fi
      if [ -n "${state:-}" ]; then
        gh release delete-asset "$tag" "$name" --yes # an upload that never finished
      fi
      gh release upload "$tag" "$file"
      echo "uploaded $name"
    done
    ;;

  publish)
    if [ "$(gh release view "$tag" --json isDraft --jq .isDraft)" = true ]; then
      gh release edit "$tag" --draft=false --latest
    else
      echo "$tag is already published"
    fi
    ;;

  *)
    echo "usage: release-assets.sh fetch|upload|publish <tag> [dir]" >&2
    exit 1
    ;;
esac
