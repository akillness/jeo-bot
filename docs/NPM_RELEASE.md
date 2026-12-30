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

**Pushing a `v*` tag starts a real release.** Do not create the GitHub release by hand. Versions move by exactly `+0.0.1`, so the previous version must have its tag too. The old `jeo-bot` tags `v0.1.0` to `v0.5.0` are ignored.

### Once, before the bump to 0.0.4

Version 0.0.3 was merged without a tag, so the version check refuses 0.0.4. Tag exactly this commit:

```bash
git tag -a v0.0.3 c50d6cb -m "JeoBts v0.0.3"
git push origin v0.0.3
```

This starts nothing, because the workflow in that commit does not react to tags. The same tag on a later commit would release 0.0.3.

The bump itself must also bring the new installation text of `README.md` and `README.ko.md`, because both ship in the npm package. `npm test` fails until it does.

### Trying the pipeline

```bash
gh workflow run npm-publish.yml --ref my-branch -f ref=my-branch
```

This releases nothing: started by hand, the workflow makes a dry run unless you add `-f dry_run=false`. A dry run cannot write to the repository, and it skips every step that signs or publishes, so its installers are always unsigned.

Still, read the code before you try it. A dry run executes it, and GitHub may hand the signing secrets to the macOS and Windows machines even though the signing steps are skipped.

The branch must be in this repository. The workflow refuses a commit that is only in a pull request or a fork, before it runs anything from it. To try a pull request, read its code first, then push it to a branch here.

## What the workflow does

`.github/workflows/npm-publish.yml` ("Publish npm package") runs these jobs in order:

1. **plan** checks that the commit is on a branch or tag of this repository and, for a release, that it is the commit of the tag on GitHub. Then it checks the version against all tags. All other jobs build exactly the commit that it found.
2. **earlier** fetches what an earlier run already uploaded for this tag.
3. **verify** (fmt, clippy, tests, parity, package) and the **builds** run in parallel.
4. **assemble** pins the SHA-256 of every binary in `bin/native-manifest.json` and packs the npm tarball with it.
5. **draft** uploads all assets to a draft release.
6. **smoke-test** installs those same files on Ubuntu and Windows (x64 and ARM64) and on macOS (Apple Silicon): install script, `bun add -g` of the tarball, and the system's installer. The Intel binary for macOS runs there with Rosetta, not on an Intel Mac.
7. **publish-release** turns the draft into the latest release. Until then users see nothing.
8. **publish-npm** publishes the tarball of that release if npm accepts `NPM_TOKEN`. Otherwise the run stays green, shows a warning, and prints the command to run by hand.

Before it publishes, the workflow checks that the tag still points at the commit it built, that the release has exactly the files it tested, and that no newer version is public.

| Asset | Content |
|---|---|
| `jbs-<platform>-<arch>[.exe]` | Bare binary for macOS, Linux and Windows, each `arm64` and `x64` |
| `jeobts-macos.pkg` | Universal installer: `/usr/local/bin/jbs`, `jb`, `jeobts` |
| `jeobts-windows-setup.exe` | Per-user installer for x64 and ARM64; adds itself to PATH |
| `jeobts-linux-{x64,arm64}.deb`, `.tar.gz` | Linux packages |
| `install.sh`, `install.ps1` | Scripts with this version and its hashes built in |
| `jeobts-<version>.tgz` | The npm package |
| `native-manifest.json`, `SHA256SUMS` | Hashes |
| `commit.txt` | The commit that all these files were built from |
| `jeo-bot-*` | Copies for users of the old `jeo-bot` npm package |

The Linux binaries are built on Ubuntu 22.04 and run on **glibc 2.35 or newer** (Ubuntu 22.04, Debian 12, Fedora 36). `packaging/linux/build-packages.sh` fails if a build needs more. Alpine and other musl systems are not supported.

### Who you have to trust

Anybody who can push branches or tags to this repository. Their code runs in a release and can use the signing certificates and the npm token. They could also change the workflow file in their branch and start that version of it. The checks in **plan** do not protect against these people. They protect against the code of a stranger, for example from a pull request, and against a tag that was moved between the start of a run and its checkout.

### Running a release again

Use "Re-run failed jobs", or start the workflow for the same tag. Without `dry_run=false` it only makes a dry run:

```bash
gh workflow run npm-publish.yml --ref v0.0.4 -f ref=v0.0.4 -f dry_run=false
```

An uploaded asset is never replaced. A new run downloads what is already there, adds only what is missing, and uses the uploaded bytes for the smoke test and npm.

- **A file in the draft is bad**, for example because the smoke test fails: every new run would test the same file again. Delete the draft and start the workflow again with the command above. This keeps the tag.

  ```bash
  gh release delete v0.0.4 --yes
  ```

- **The code is wrong and the release is still a draft:** delete the draft first, then move the tag. A run stops when the draft was filled from another commit.
- **The release is public:** never delete it or move its tag. Release the next patch version.

`.github/workflows/rerun-macos-queue-timeout.yml` retries a run by itself when GitHub reports that no runner took a job.

### Stopping a release

Cancel the run. To make sure that nothing can continue it, also delete the draft, if there is one, and the tag:

```bash
gh release delete v0.0.4 --yes
git push origin :refs/tags/v0.0.4
```

## Publishing to npm

npm trusted publishing (OIDC) does not work for this repository because of its immutable OIDC subject ([npm/cli#9969](https://github.com/npm/cli/issues/9969)). There are two ways to publish.

**By hand**, after the GitHub release is out:

```bash
npm login
npm publish https://github.com/akillness/jeo-bot/releases/download/v0.0.4/jeobts-0.0.4.tgz --access public
```

Always publish that tarball. A checkout has no manifest, so a package made from it could not download its binary, and an npm version can never be replaced. `prepublishOnly` refuses such a publish.

**From the workflow**: create a granular access token on npmjs.com (read and write, bypass 2FA). For the first version choose "All packages", because `jeobts` does not exist yet and cannot be selected. Afterwards, replace the token with one for `jeobts` only. Store it and [run the release again](#running-a-release-again) for the tag:

```bash
gh secret set NPM_TOKEN -R akillness/jeo-bot
gh workflow run npm-publish.yml -R akillness/jeo-bot --ref v0.0.4 -f ref=v0.0.4 -f dry_run=false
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

Bun links `jbs` to `bin/jeobts.mjs`, whose first line must stay `#!/usr/bin/env node` because the npm and Bun commands on Windows are made from it. On macOS and Linux without Node.js, `jbs` therefore stops with "node: No such file or directory". This command repairs that. It is needed once after every install or update:

```bash
bun --env-file=/dev/null --config=/dev/null ~/.bun/bin/jbs --version
```

For a Bun directory other than `~/.bun`, use `"$(bun pm bin -g)/jbs"` as the path.

There the launcher finds no Node.js on PATH and changes the first line of its own installed copy to `#!/usr/bin/env -S bun --env-file=/dev/null --config=/dev/null`. It changes nothing when Node.js is there, never touches the links in `~/.bun/bin`, and leaves other installs alone. An update brings a new file, so it needs the command again. To go back to the original file, remove the package and add it again.

Keep the two options in both places. Without them, Bun reads `.env` and `bunfig.toml` from the current directory. In a cloned repository, these files can set `JEO_BOT_BIN` or run code before the launcher starts.

On **Windows** without Node.js, Bun's own `jbs.exe` starts the launcher with plain `bun`, which reads those files, and the launcher cannot change that. Recommend the installer or `install.ps1` there.

Do not replace the links with shell scripts instead: Bun 1.3 overwrites them, and Bun 1.5 then fails to update the package and leaves the scripts behind when it is removed.

Installers, `install.sh` and `install.ps1` need neither Bun nor Node.js.

### Rules for documented commands

- Start an installed `jbs` as `jbs` or by its path, never through `bunx`, `npx` or a similar runner. On npm the name `jbs` is unregistered and `jb` belongs to somebody else, so where JeoBts is not installed, a runner would download and run a stranger's code. `test/packaging.test.mjs` fails when a file recommends this.
- The same is true for `jeobts` until its first version is on npm: anybody can still register the name. Until then, use the tarball URL of the GitHub release in place of the name, also for `bun add -g`.
- To update an install made from a tarball, run `bun remove -g jeobts` first. Bun 1.3 stops with "dependency loop" when one tarball replaces another.
- Once `jeobts` is on npm, update with `bun add -g jeobts`. `bun update -g jeobts` reports success and does nothing, because Bun saves `^0.0.4` and that range does not include `0.0.5`.
