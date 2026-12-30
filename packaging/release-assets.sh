#!/bin/bash
# Moves release assets between a local directory and the GitHub release for a tag.
#
#   release-assets.sh fetch  <tag> <dir>   Bring back what an earlier run already uploaded, and
#                                          write commit.txt.
#   release-assets.sh upload <tag> <dir>   Create the draft release if needed and add new files.
#   release-assets.sh publish <tag>        Turn the draft into the latest release.
#
# An uploaded asset is never replaced: people and the npm package may already rely on its hash.
# So a re-run starts from the uploaded bytes instead of its own rebuild. SHA256SUMS is uploaded
# last, and its presence means that the set of assets is complete.
#
# commit.txt is uploaded first. It names the commit that the files were built from, so that a tag
# that moved while its release was still a draft cannot publish the files of the old commit.
#
# Needs GH_TOKEN, GH_REPO and COMMIT, the commit that this run builds. "publish" also needs
# SUMS_SHA256, the hash of the SHA256SUMS file that the smoke test used.
set -euo pipefail

command=$1 tag=$2 dir=${3:-}

fail() {
  echo "::error::$1" >&2
  exit 1
}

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
    *) fail "cannot read release $tag: $error" ;;
  esac
}

is_draft() {
  local draft
  draft=$(gh release view "$tag" --json isDraft --jq .isDraft) || fail "cannot read release $tag"
  [ "$draft" = true ]
}

local_sha256() {
  sha256sum "$1" | cut -d ' ' -f 1
}

tag_commit=$(gh api "repos/$GH_REPO/commits/refs/tags/$tag" --jq .sha) || fail "cannot read the tag $tag; was it deleted?"
[ "$tag_commit" = "$COMMIT" ] || fail "$tag points at $tag_commit, but this run built $COMMIT; stopping"

case "$command" in
  fetch)
    complete=false
    if release_exists; then
      assets=$(list_assets)
      commit_sha256=$(echo "$COMMIT" | sha256sum | cut -d ' ' -f 1)
      if grep -q ' uploaded$' <<<"$assets" && ! grep -q "^commit.txt $commit_sha256 uploaded$" <<<"$assets"; then
        if is_draft; then
          fail "the draft release $tag has files that were not built from $COMMIT. Delete it with 'gh release delete $tag --yes', which keeps the tag, and run the workflow again with dry_run=false"
        fi
        fail "the public release $tag was not built from $COMMIT. Release the next patch version instead"
      fi
      if grep -q '^SHA256SUMS .* uploaded$' <<<"$assets"; then
        echo "Release $tag already has all its assets; using them as they are."
        if is_draft; then
          echo "::notice::$tag is still a draft. If one of its files is bad, delete it with 'gh release delete $tag --yes', which keeps the tag, and run the workflow again with dry_run=false."
        fi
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
    mkdir -p "$dir"
    echo "$COMMIT" >"$dir/commit.txt"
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
    # After commit.txt come the binaries, because everything else is derived from them.
    others=$(find "$dir" -maxdepth 1 -type f ! -name commit.txt ! -name 'jbs-*' ! -name SHA256SUMS | sort)
    for file in "$dir/commit.txt" "$dir"/jbs-* $others "$dir/SHA256SUMS"; do
      name=$(basename "$file")
      read -r _ digest state <<<"$(grep "^$name " <<<"$assets" || true)" || true
      if [ "${state:-}" = uploaded ]; then
        if [ "$digest" != "$(local_sha256 "$file")" ]; then
          fail "$name is already part of $tag with other contents; it will not be replaced"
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
    uploaded_sums=$(list_assets | awk '$1 == "SHA256SUMS" { print $2 }')
    if [ "$uploaded_sums" != "$SUMS_SHA256" ]; then
      fail "release $tag has other files than the ones this run tested. Start the workflow again for $tag with dry_run=false"
    fi
    if ! is_draft; then
      echo "$tag is already published"
      exit 0
    fi
    # A run can finish long after its version was planned. v0.1.0 to v0.5.0 are from the old series.
    public=$(gh release list --exclude-drafts --exclude-pre-releases --limit 100 --json tagName --jq '.[].tagName')
    newest=$(printf '%s\n' "$public" "$tag" | grep -Ev '^(v0\.[1-5]\.0)?$' | sort -V | tail -n 1)
    if [ "$newest" != "$tag" ]; then
      fail "$newest is already public, and $tag would become the latest release again. Delete the draft with 'gh release delete $tag --yes'"
    fi
    gh release edit "$tag" --draft=false --latest
    ;;

  *)
    echo "usage: release-assets.sh fetch|upload|publish <tag> [dir]" >&2
    exit 1
    ;;
esac
