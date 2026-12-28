# npm Release & Automated GitHub Actions Guide (`jeobts`)

`JeoBts` publishes to `https://registry.npmjs.org/` as the npm package **`jeobts`** (bins: `jbs`, `jeobts`, `jb`; launcher: `bin/jeobts.mjs`). The GitHub repository (`akillness/jeo-bot`), internal Cargo crates (`crates/jeo-bot-*`), `JEO_BOT_*` environment variables, and `~/.jeo-bot` state directory remain unchanged for compatibility.

## Monotonic `+0.0.1` Versioning Rule

Starting from `0.0.1` on the `jeobts` package, versions increment strictly by one patch digit (`0.0.1` → `0.0.2` → `0.0.3` …):

```bash
# Bump package.json + Cargo.toml (+ Cargo.lock) by strictly +0.0.1
npm run bump:patch

# Verify strict equality, semver format, and monotonic +0.0.1 progression
node scripts/check-version.mjs
node scripts/check-version.mjs --release-tag v0.0.2
```

- Legacy pre-rename `jeo-bot` tags (`v0.1.0`–`v0.5.0`) are explicitly ignored by `scripts/check-version.mjs`.
- Both `.github/workflows/ci.yml` and `.github/workflows/npm-publish.yml` enforce `check-version.mjs` (minor/major jumps, skipped patches, and regressions fail closed).

## Zero-Failure Automated Publishing with `NPM_TOKEN`

Repository `akillness/jeo-bot` has GitHub immutable OIDC subjects enabled (`use_immutable_subject: true`), which currently causes keyless npm OIDC Trusted Publishing to fail with `E404` ([npm/cli#9969](https://github.com/npm/cli/issues/9969)).

To make GitHub Actions publish `jeobts` cleanly on every release without interactive 2FA:

1. On `npmjs.com` → **Access Tokens** → **Generate New Token** → **Granular Access Token**:
   - **Packages and scopes**: **Read and write** (All packages or selected `jeobts` once created)
   - **Bypass 2FA**: enabled for automation (if permitted by your npm account policy)
   - Set an expiration window you prefer and copy the generated token once.
2. Register the token as a GitHub Actions secret (never commit it):
   ```bash
   gh secret set NPM_TOKEN -R akillness/jeo-bot
   ```
3. Release any version (starting with `0.0.1`):
   ```bash
   git tag -a v0.0.1 -m "JeoBts v0.0.1"
   git push origin v0.0.1
   gh release create v0.0.1 --title "JeoBts v0.0.1" --generate-notes
   ```
   - `build-macos-binaries` builds `jbs-darwin-arm64` and `jbs-darwin-x64`.
   - `build-binaries` builds `jbs-linux-x64` and `jbs-win32-x64.exe`.
   - `attach-release-binaries` validates `--release-tag` and attaches `jbs-*`, `jeobts-*`, and legacy `jeo-bot-*` assets to the GitHub Release.
   - `publish` runs `npm install -g npm@latest`, full Rust/parity/package/CLI checks, verifies `npm whoami` using `NPM_TOKEN` (no `--provenance` conflict), publishes `jeobts@<version>`, and confirms via `npm view jeobts@<version> version`.
   - If the version is already on npm, the publish step logs a notice and exits `0` cleanly.

## CI Runner Resilience

- `.github/workflows/ci.yml` runs `verify (ubuntu-24.04)` on `push` and `pull_request`, while `verify (macos-15)` runs on the weekly Monday schedule (`0 3 * * 1`) and manual `workflow_dispatch` (`run_macos`), so hosted macOS arm64 capacity dropouts do not block push/PR CI.
- `.github/workflows/rerun-macos-queue-timeout.yml` watches `Publish npm package` completions (`run_attempt < 3`) and triggers `rerun-failed-jobs` **only** when at least one job was cancelled with zero steps (`steps.length === 0`) and zero jobs failed, timed out, or were cancelled mid-run.
