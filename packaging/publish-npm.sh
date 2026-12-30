#!/bin/bash
# publish-npm.sh <version>
#
# Publishes the npm tarball of a public GitHub release. It takes the tarball from the release, not
# from this workflow run, because the npm package only works with the binaries of that release.
#
# Needs GH_REPO and SUMS_SHA256, the hash of the SHA256SUMS file that the smoke test used. Without
# a working token in NODE_AUTH_TOKEN it explains how to publish by hand and succeeds.
set -euo pipefail

version=$1
package="jeobts@$version"
tarball="jeobts-$version.tgz"
url="https://github.com/$GH_REPO/releases/download/v$version"
summary=${GITHUB_STEP_SUMMARY:-/dev/null}

fail() {
  echo "::error::$1" >&2
  exit 1
}

not_published() {
  echo "::warning title=npm was NOT published::$1 The GitHub release is complete. Run: npm publish $url/$tarball --access public"
  cat >>"$summary" <<SUMMARY
## npm was NOT published

$1 The GitHub release itself is complete.

To publish \`$package\`, run this on a machine where \`npm login\` is done:

\`\`\`sh
npm publish $url/$tarball --access public
\`\`\`

Or set the NPM_TOKEN secret and run this workflow again for the same tag with dry_run=false.
SUMMARY
  exit 0
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
for file in SHA256SUMS "$tarball"; do
  curl -fsSL --retry 3 -o "$file" "$url/$file" || fail "cannot download $url/$file"
done
[ "$(sha256sum <SHA256SUMS)" = "$SUMS_SHA256  -" ] ||
  fail "the release has other files than the ones this run tested. Start the workflow again for v$version with dry_run=false"
grep -qx "$(sha256sum "$tarball")" SHA256SUMS || fail "$tarball does not match SHA256SUMS"

# Prints nothing when the package or version does not exist; other errors must not look like that.
npm_view() {
  npm view "$@" 2>error.log || grep -q E404 error.log || fail "cannot read the npm registry: $(cat error.log)"
}

# Anybody could have registered the name before us, so an existing version must be our tarball.
integrity="sha512-$(openssl dgst -sha512 -binary "$tarball" | base64 | tr -d '\n')"
published=$(npm_view "$package" dist.integrity)
if [ "$published" = "$integrity" ]; then
  echo "$package is already on npm" | tee -a "$summary"
  exit 0
elif [ -n "$published" ]; then
  fail "npm has another $package ($published) than this release ($integrity). Check who owns it: npm view jeobts maintainers"
fi

latest=$(npm_view jeobts version)
if [ "$(printf '%s\n' "$latest" "$version" | sort -V | tail -n 1)" != "$version" ]; then
  fail "npm already has jeobts $latest, and $version would become the default version again"
fi

[ -n "${NODE_AUTH_TOKEN:-}" ] || not_published "The NPM_TOKEN secret is not set."
npm whoami || not_published "npm did not accept NPM_TOKEN (expired, revoked, or the registry is down)."
npm publish "./$tarball" --access public || not_published "npm refused the tarball; the log shows why."
echo "Published $package to npm" | tee -a "$summary"
