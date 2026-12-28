# npm Release & OIDC Trusted Publishing Guide

`JeoBts` publishes as the npm package `jeo-bot` (npm does not allow uppercase package names) to `https://registry.npmjs.org/` via **GitHub Actions OIDC Trusted Publishing** (`.github/workflows/npm-publish.yml`), with an optional `NPM_TOKEN` secret fallback only if explicitly configured.

## One-Time Initial Registration on `npmjs.com`

Because npm Trusted Publishers can only be bound to an existing package, complete these steps once for the first release (`0.1.0`):

1. Authenticate locally (owner account):
   ```bash
   npm login
   ```
2. Verify tarball contents cleanly:
   ```bash
   node scripts/check-package.mjs
   npm publish --dry-run
   ```
3. Publish the initial bootstrap version (after verifying CI passes):
   ```bash
   npm publish --access public --registry https://registry.npmjs.org/
   ```
4. Configure OIDC Trusted Publisher on `npmjs.com`:
   - Open package **`jeo-bot`** → **Settings** → **Trusted Publisher** → **GitHub Actions**
   - **Owner**: `akillness`
   - **Repository**: `jeo-bot`
   - **Workflow filename**: `npm-publish.yml`
   - **Environment**: *(leave blank)*
5. Subsequent releases: create a GitHub Release (e.g. `v0.4.0`) or manually dispatch `npm-publish.yml` with `ref` and `dry_run`. On `release` events:
   - One consolidated `macos-15` job (`build-macos-binaries`) builds both `darwin-arm64` and `darwin-x64` release binaries with `--locked`, while `build-binaries` builds `linux-x64` (`ubuntu-24.04`) and `win32-x64` (`windows-latest`).
   - A decoupled `attach-release-binaries` job (`permissions.contents: write`) verifies the release tag matches `package.json`, asserts all 4 artifacts exist and are non-empty, and uploads them via `gh release upload --clobber`.
   - The `publish` job verifies tests/parity with `--locked`, uses OIDC Trusted Publishing (`--provenance`) when `NPM_TOKEN` is unset, and automatically falls back to `NODE_AUTH_TOKEN` (without `--provenance`) if an optional `NPM_TOKEN` secret is configured. (Manual `workflow_dispatch` builds artifacts and runs dry-run or publish without attaching to a GitHub Release.)

## CI Runner Resilience

- `.github/workflows/ci.yml` always runs `verify (ubuntu-24.04)` on `push` and `pull_request`, while `verify (macos-15)` runs on the weekly Monday off-peak schedule (`0 3 * * 1`) and manual `workflow_dispatch` (`run_macos`), so hosted macOS arm64 capacity dropouts do not block push/PR CI.
- `.github/workflows/rerun-macos-queue-timeout.yml` watches `Publish npm package` completions (bounded to `run_attempt < 3`) and triggers `rerun-failed-jobs` **only** when at least one job was cancelled with zero steps (`steps.length === 0`) and zero jobs failed, timed out, or were cancelled mid-run.
