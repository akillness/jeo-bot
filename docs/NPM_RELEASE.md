# npm Release & OIDC Trusted Publishing Guide

`jeo-bot` publishes to `https://registry.npmjs.org/` via **GitHub Actions OIDC Trusted Publishing** (`.github/workflows/npm-publish.yml`) with **zero stored `NPM_TOKEN` secret**.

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
5. Subsequent releases: create a GitHub Release (e.g. `v0.1.1`) or manually dispatch `npm-publish.yml` with `ref` and `dry_run`. On `release` events, the workflow builds cross-platform binaries (`darwin-arm64`, `darwin-x64`, `linux-x64`, `win32-x64`), attaches them to the GitHub Release, and publishes the npm package with `--provenance`. (Manual `workflow_dispatch` builds artifacts and runs dry-run or publish without attaching to a GitHub Release.)
