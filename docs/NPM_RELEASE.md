# Releasing JeoBts

One tag push builds, tests and publishes everything. The npm package is **`jeobts`** (commands `jbs`, `jeobts`, `jb`). The GitHub repository `akillness/jeo-bot`, the Cargo crates `jeo-bot-*`, the `JEO_BOT_*` variables and `~/.jeo-bot` keep their old names for compatibility.

## Release steps

```bash
npm run bump:patch                    # package.json, Cargo.toml and Cargo.lock: strictly +0.0.1
node scripts/check-version.mjs
# commit, merge to main, wait for CI, then:
git tag -a v0.0.4 -m "JeoBts v0.0.4"
git push origin v0.0.4
```

Do not create the GitHub release by hand. Versions move by exactly `+0.0.1`, so the previous version must have its tag too. The old `jeo-bot` tags `v0.1.0` to `v0.5.0` are ignored.

To try the pipeline without releasing anything:

```bash
gh workflow run npm-publish.yml --ref my-branch -f ref=my-branch -f dry_run=true
```

## What the workflow does

`.github/workflows/npm-publish.yml` ("Publish npm package") runs these jobs in order:

1. **plan** checks the version against all tags.
2. **verify** (fmt, clippy, tests, parity, package) and the **builds** run in parallel.
3. **draft** pins the SHA-256 of every binary in `bin/native-manifest.json`, packs the npm tarball with it, and uploads all assets to a draft release.
4. **smoke-test** installs those same files on Ubuntu, macOS and Windows: install script, `bun add -g` of the tarball, and the system's installer.
5. **publish-release** turns the draft into the latest release. Until then users see nothing.
6. **publish-npm** publishes the same tarball if npm accepts `NPM_TOKEN`. Otherwise the run stays green, shows a warning, and prints the command to run by hand.

| Asset | Content |
|---|---|
| `jbs-<platform>-<arch>[.exe]` | Bare binary for macOS, Linux and Windows, each `arm64` and `x64` |
| `jeobts-macos.pkg` | Universal installer: `/usr/local/bin/jbs`, `jb`, `jeobts` |
| `jeobts-windows-setup.exe` | Per-user installer for x64 and ARM64; adds itself to PATH |
| `jeobts-linux-{x64,arm64}.deb`, `.tar.gz` | Linux packages |
| `install.sh`, `install.ps1` | Scripts with this version and its hashes built in |
| `jeobts-<version>.tgz` | The npm package |
| `native-manifest.json`, `SHA256SUMS` | Hashes |
| `jeo-bot-*` | Copies for users of the old `jeo-bot` npm package |

The Linux binaries are built on Ubuntu 22.04 and run on **glibc 2.35 or newer** (Ubuntu 22.04, Debian 12, Fedora 36). `packaging/linux/build-packages.sh` fails if a build needs more. Alpine and other musl systems are not supported.

### Running a release again

Use "Re-run failed jobs", or start the workflow for the same tag:

```bash
gh workflow run npm-publish.yml --ref v0.0.4 -f ref=v0.0.4
```

An uploaded asset is never replaced. A new run downloads what is already there, adds only what is missing, and uses the uploaded bytes for the smoke test and npm. If a released file is wrong, release the next patch version.

`.github/workflows/rerun-macos-queue-timeout.yml` retries a run by itself when GitHub never assigned a runner to a job.

## Publishing to npm

npm trusted publishing (OIDC) does not work for this repository because of its immutable OIDC subject ([npm/cli#9969](https://github.com/npm/cli/issues/9969)). There are two ways to publish.

**By hand**, after the GitHub release is out:

```bash
npm login
npm publish https://github.com/akillness/jeo-bot/releases/download/v0.0.4/jeobts-0.0.4.tgz --access public
```

Always publish that tarball. A checkout has no manifest, so a package made from it could not download its binary, and an npm version can never be replaced. `prepublishOnly` refuses such a publish.

**From the workflow**: create a granular access token on npmjs.com (read and write, bypass 2FA), store it, and run the workflow again for the tag:

```bash
gh secret set NPM_TOKEN -R akillness/jeo-bot
```

## Signing

Installers are unsigned until these repository secrets exist. All secrets of a row are needed.

| System | Secrets |
|---|---|
| macOS | `MACOS_CERTIFICATES_P12` (base64; Developer ID Application and Installer), `MACOS_CERTIFICATES_PASSWORD`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` |
| Windows | `WINDOWS_CERTIFICATE_PFX` (base64), `WINDOWS_CERTIFICATE_PASSWORD` |

What users of an unsigned installer see:

- **macOS** blocks the first attempt because Apple cannot check the file. They open System Settings, Privacy & Security, and choose "Open Anyway". `sudo installer -pkg jeobts-macos.pkg -target /` in a terminal also works.
- **Windows** SmartScreen shows "Windows protected your PC". They choose "More info", then "Run anyway".

`bun add -g`, `install.sh` and `install.ps1` do not trigger these prompts.

## How the npm launcher finds the binary

`bin/jeobts.mjs` has no install hook. On the first run it downloads the binary for its own version, checks size and SHA-256 against `bin/native-manifest.json`, and keeps it in `~/.jeo-bot/bin/<version>/`. Later runs are offline.

| Variable | Effect |
|---|---|
| `JEO_BOT_BIN` | Use this binary and nothing else |
| `JEO_BOT_HOME` | State directory instead of `~/.jeo-bot` |
| `JEO_BOT_NO_DOWNLOAD=1` | Never download; use a binary installed by hand |
| `JEO_BOT_DOWNLOAD_BASE` | Mirror that serves `v<version>/<asset>`; `https`, or `http` on localhost |

A source checkout has no manifest. There the launcher uses `target/release/jbs` or an installed binary and never downloads.

### Bun without Node.js

Bun links `jbs` to `bin/jeobts.mjs`, whose first line must stay `#!/usr/bin/env node` because the npm and Bun commands on Windows are made from it. On macOS and Linux without Node.js, `jbs` therefore stops with "node: No such file or directory". The second command here repairs that:

```bash
bun add -g jeobts                  # install, and later update
bun ~/.bun/bin/jbs --version       # only without Node.js, once after every install or update
jbs
```

`bun "$(bun pm bin -g)/jbs" --version` is the same for a Bun directory other than `~/.bun`.

There the launcher finds no Node.js on PATH and changes the first line of its own installed copy to `#!/usr/bin/env bun`. It changes nothing when Node.js is there, never touches the links in `~/.bun/bin`, and leaves other installs alone. An update brings a new file, so it needs the command again. To go back to the original file, run `bun remove -g jeobts` and `bun add -g jeobts`.

Do not replace the links with shell scripts instead: Bun 1.3 overwrites them, and Bun 1.5 then fails to update the package and leaves the scripts behind when it is removed.

Installers, `install.sh` and `install.ps1` need neither Bun nor Node.js.

### Rules for documented commands

- Start an installed `jbs` as `jbs` or by its path, never through `bunx`, `npx` or a similar runner. On npm the name `jbs` is unregistered and `jb` belongs to somebody else, so where JeoBts is not installed, a runner would download and run a stranger's code. `test/packaging.test.mjs` fails when a file recommends this.
- The same is true for `jeobts` until its first version is on npm. Until then, use the tarball of the GitHub release in place of the name.
- To update an install made from a tarball, run `bun remove -g jeobts` first. Bun 1.3 stops with "dependency loop" when one tarball replaces another.
- Update with `bun add -g jeobts`. `bun update -g jeobts` reports success and does nothing, because Bun saves `^0.0.4` and that range does not include `0.0.5`.
