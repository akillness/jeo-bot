// Release tooling: manifest, package gate, install.sh and the GitHub release upload script.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const platArch = `${process.platform}-${process.arch}`;
const skip = process.platform === "win32" ? "needs a POSIX shell" : false;

const sha256 = (data) => createHash("sha256").update(data).digest("hex");

function makeTempDir(t, name) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), `jeobts-${name}-`));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

// Copies what the npm package is built from, so the manifest never touches this checkout.
function copyPackageSources(t) {
  const dir = makeTempDir(t, "package");
  const { files } = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
  for (const entry of [...files, "package.json", ".gitignore", "packaging"]) {
    const name = entry === "docs/*.md" ? "docs" : entry;
    fs.cpSync(path.join(root, name), path.join(dir, name), {
      recursive: true,
      filter: (src) => src !== path.join(root, "docs/assets") && path.basename(src) !== "native-manifest.json",
    });
  }
  return dir;
}

test("release scripts pin every binary and check-package --release enforces it", { skip }, (t) => {
  const pkgDir = copyPackageSources(t);
  const { version } = JSON.parse(fs.readFileSync(path.join(pkgDir, "package.json"), "utf8"));
  const assets = path.join(pkgDir, "dist");
  fs.mkdirSync(assets);
  const node = (...args) => spawnSync(process.execPath, args, { cwd: pkgDir, encoding: "utf8" });

  const noManifest = node("scripts/check-package.mjs", "--release");
  assert.equal(noManifest.status, 1);
  assert.match(noManifest.stderr, /native-manifest\.json is missing/);
  assert.equal(node("scripts/check-package.mjs").status, 0);

  const targets = ["darwin-arm64", "darwin-x64", "linux-x64", "linux-arm64", "win32-x64", "win32-arm64"];
  const nameOf = (target) => `jbs-${target}${target.startsWith("win32") ? ".exe" : ""}`;
  for (const target of targets.slice(1)) {
    fs.writeFileSync(path.join(assets, nameOf(target)), `binary for ${target}`);
  }
  const incomplete = node("scripts/write-native-manifest.mjs", "dist");
  assert.equal(incomplete.status, 1);
  assert.match(incomplete.stderr, /jbs-darwin-arm64 is missing/);
  assert.equal(node("scripts/write-native-manifest.mjs", "dist", "--allow-missing").status, 0);
  assert.match(node("scripts/check-package.mjs").stderr, /no asset for darwin-arm64/);

  fs.writeFileSync(path.join(assets, nameOf("darwin-arm64")), "binary for darwin-arm64");
  const written = node("scripts/write-native-manifest.mjs", "dist");
  assert.equal(written.status, 0, written.stderr);
  const manifestFile = path.join(pkgDir, "bin/native-manifest.json");
  const manifest = JSON.parse(fs.readFileSync(manifestFile, "utf8"));
  assert.equal(manifest.version, version);
  for (const target of targets) {
    assert.deepEqual(manifest.assets[target], {
      name: nameOf(target),
      sha256: sha256(`binary for ${target}`),
      size: `binary for ${target}`.length,
    });
  }
  const released = node("scripts/check-package.mjs", "--release");
  assert.equal(released.status, 0, released.stderr);

  // The manifest is git-ignored but must still be packed.
  const pack = spawnSync("npm", ["pack", "--pack-destination", assets, "--silent"], { cwd: pkgDir, encoding: "utf8" });
  assert.equal(pack.status, 0, pack.stderr);
  const listing = spawnSync("tar", ["-tzf", path.join(assets, `jeobts-${version}.tgz`)], { encoding: "utf8" });
  assert.match(listing.stdout, /^package\/bin\/native-manifest\.json$/m);
  assert.equal(node("scripts/write-native-manifest.mjs", "dist", "--sums-only").status, 0);
  const sums = fs.readFileSync(path.join(assets, "SHA256SUMS"), "utf8").trim().split("\n");
  assert.equal(sums.length, targets.length + 2, "six binaries, the manifest and the tarball");
  for (const line of sums) {
    const [hash, name] = line.split("  ");
    assert.equal(hash, sha256(fs.readFileSync(path.join(assets, name))), name);
  }

  fs.writeFileSync(manifestFile, JSON.stringify({ ...manifest, version: "0.0.0" }));
  assert.match(node("scripts/check-package.mjs").stderr, /does not match package version/);
});

test("install.sh installs the pinned binary and refuses anything else", { skip }, async (t) => {
  const dir = makeTempDir(t, "install-sh");
  const home = path.join(dir, "home");
  const assets = path.join(dir, "assets");
  fs.mkdirSync(home);
  fs.mkdirSync(assets);
  const good = "#!/bin/sh\necho 'JeoBts v9.8.7'\n";
  let body = good;
  const requests = [];
  const server = http.createServer((req, res) => {
    requests.push(req.url);
    res.end(body);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());

  const render = (sum) => {
    const manifest = { version: "9.8.7", assets: { [platArch]: { sha256: sum } } };
    fs.writeFileSync(path.join(assets, "native-manifest.json"), JSON.stringify(manifest));
    const res = spawnSync(process.execPath, [path.join(root, "packaging/render-install-scripts.mjs"), assets]);
    assert.equal(res.status, 0, String(res.stderr));
  };
  const install = async (env = {}) => {
    const proc = spawn("sh", [path.join(assets, "install.sh")], {
      cwd: dir,
      env: {
        PATH: process.env.PATH,
        HOME: home,
        JEO_BOT_DOWNLOAD_BASE: `http://127.0.0.1:${server.address().port}`,
        ...env,
      },
    });
    let output = "";
    proc.stdout.on("data", (chunk) => (output += chunk));
    proc.stderr.on("data", (chunk) => (output += chunk));
    const status = await new Promise((resolve) => proc.on("close", resolve));
    return { status, output };
  };
  const binDir = path.join(home, ".jeo-bot/bin");

  render(sha256(good));
  const first = await install();
  assert.equal(first.status, 0, first.output);
  assert.deepEqual(requests, [`/v9.8.7/jbs-${platArch}`]);
  assert.match(first.output, /Installed JeoBts v9\.8\.7/);
  assert.match(first.output, /export PATH=/);
  assert.deepEqual(fs.readdirSync(binDir).sort(), ["jb", "jbs", "jeobts"]);
  assert.equal(spawnSync(path.join(binDir, "jb"), { encoding: "utf8" }).stdout, "JeoBts v9.8.7\n");

  // A relative directory on PATH would run whatever a cloned repository puts there.
  const relative = await install({ JEO_BOT_HOME: "state", CDPATH: home });
  assert.equal(relative.status, 0, relative.output);
  assert.ok(relative.output.includes(`export PATH="${fs.realpathSync(dir)}/state/bin:`), relative.output);

  // Neither a changed file nor one that cannot run may replace the working install.
  body = good.replace("9.8.7", "6.6.6");
  const tampered = await install();
  assert.equal(tampered.status, 1);
  assert.match(tampered.output, /SHA-256 mismatch/);
  body = "#!/bin/sh\nexit 1\n";
  render(sha256(body));
  const broken = await install();
  assert.equal(broken.status, 1);
  assert.match(broken.output, /does not run on this system/);
  assert.deepEqual(fs.readdirSync(binDir).sort(), ["jb", "jbs", "jeobts"]);
  assert.equal(fs.readFileSync(path.join(binDir, "jbs"), "utf8"), good);

  const insecure = await install({ JEO_BOT_DOWNLOAD_BASE: "http://mirror.example" });
  assert.match(insecure.output, /must start with https/);
  const template = spawnSync("sh", [path.join(root, "packaging/install.sh")], { encoding: "utf8" });
  assert.equal(template.status, 1);
  assert.match(template.stderr, /unreleased template/);
});

const pwsh = spawnSync("pwsh", ["-NoProfile", "-Command", "1"]).status === 0;

test("install.ps1 prints a PATH command that works for every directory", { skip: skip || (pwsh ? false : "needs PowerShell") }, async (t) => {
  const dir = fs.realpathSync(makeTempDir(t, "install-ps1"));
  const body = "a Windows binary";
  const assets = { "win32-x64": { sha256: sha256(body) } };
  fs.writeFileSync(path.join(dir, "native-manifest.json"), JSON.stringify({ version: "9.8.7", assets }));
  assert.equal(spawnSync(process.execPath, [path.join(root, "packaging/render-install-scripts.mjs"), dir]).status, 0);
  const server = http.createServer((req, res) => res.end(req.url === "/v9.8.7/jbs-win32-x64.exe" ? body : ""));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());

  // Neither a relative directory nor a user called O'Brien may break the printed command.
  const proc = spawn("pwsh", ["-NoProfile", "-File", path.join(dir, "install.ps1")], {
    cwd: dir,
    env: {
      PATH: process.env.PATH,
      HOME: dir,
      PROCESSOR_ARCHITECTURE: "AMD64",
      JEO_BOT_HOME: "O'Brien",
      JEO_BOT_DOWNLOAD_BASE: `http://127.0.0.1:${server.address().port}`,
    },
  });
  let output = "";
  proc.stdout.on("data", (chunk) => (output += chunk));
  proc.stderr.on("data", (chunk) => (output += chunk));
  assert.equal(await new Promise((resolve) => proc.on("close", resolve)), 0, output);
  assert.equal(fs.readFileSync(path.join(dir, "O'Brien/bin/jbs.exe"), "utf8"), body);
  assert.ok(output.includes(` + ';${dir}/O''Brien/bin', 'User')`), output);
});

// Stands in for the GitHub CLI: a release is a folder, "draft" is a file next to it. The file
// "tag" holds the commit of the tag, "public" the tags of the other public releases.
const FAKE_GH = `#!/bin/bash
set -eu
[ -z "\${GH_FAIL:-}" ] || { echo "HTTP 502" >&2; exit 1; }
if [ "$1" = api ]; then cat "$GH_STATE/tag"; exit; fi
if [ "$2" = list ]; then cat "$GH_STATE/public"; exit; fi
command=$2 tag=$3; shift 3
release="$GH_STATE/$tag"
echo "$command \${*##*/}" >>"$GH_STATE/log"
if [ "$command" = create ]; then mkdir "$release"; echo "$*" >"$release.draft"; exit; fi
[ -d "$release" ] || { echo "release not found" >&2; exit 1; }
case "$command" in
  view)
    case "$2" in
      assets) cd "$release"; for f in *; do [ -e "$f" ] || continue
        state=uploaded; [ -s "$f" ] || state=starter
        echo "$f $(sha256sum "$f" | cut -d ' ' -f 1) $state"; done ;;
      isDraft) [ -e "$release.draft" ] && echo true || echo false ;;
    esac ;;
  upload) [ ! -e "$release/\${1##*/}" ] || { echo "already exists" >&2; exit 1; }; cp "$1" "$release/" ;;
  download) cp "$release/$4" "$2/" ;;
  delete-asset) rm "$release/$1" ;;
  edit) rm "$release.draft" ;;
esac
`;

// A release with a fake GitHub behind it.
function makeRelease(t, tag = "v9.8.7") {
  const dir = makeTempDir(t, "release");
  const dist = path.join(dir, "dist");
  const state = path.join(dir, "state");
  const uploaded = path.join(state, tag);
  const output = path.join(dir, "output");
  fs.mkdirSync(path.join(dir, "bin"));
  fs.mkdirSync(state);
  fs.writeFileSync(path.join(dir, "bin/gh"), FAKE_GH, { mode: 0o755 });
  const setTag = (commit) => fs.writeFileSync(path.join(state, "tag"), `${commit}\n`);
  const setPublic = (...tags) => fs.writeFileSync(path.join(state, "public"), tags.map((tag) => `${tag}\n`).join(""));
  setTag("commit-a");
  setPublic("v0.5.0", "v9.8.6");
  const release = (command, env = {}) => {
    fs.writeFileSync(output, "");
    const sums = path.join(uploaded, "SHA256SUMS");
    const res = spawnSync("bash", [path.join(root, "packaging/release-assets.sh"), command, tag, dist], {
      env: {
        PATH: `${dir}/bin:${process.env.PATH}`,
        GH_REPO: "akillness/jeo-bot",
        GH_STATE: state,
        GITHUB_OUTPUT: output,
        COMMIT: "commit-a",
        SUMS_SHA256: fs.existsSync(sums) ? sha256(fs.readFileSync(sums)) : "",
        ...env,
      },
      encoding: "utf8",
    });
    return { ...res, github: fs.readFileSync(output, "utf8") };
  };
  // Every build produces other bytes, like a real rebuild.
  const build = (id, commit = "commit-a") => {
    fs.rmSync(dist, { recursive: true, force: true });
    fs.mkdirSync(dist);
    fs.writeFileSync(path.join(dist, "commit.txt"), `${commit}\n`);
    for (const name of ["jbs-linux-x64", "jbs-win32-x64.exe", "jeobts-macos.pkg"]) {
      fs.writeFileSync(path.join(dist, name), `${name} from build ${id}`);
    }
  };
  const writeSums = () => {
    const names = fs.readdirSync(dist).filter((name) => name !== "SHA256SUMS");
    const lines = names.map((name) => `${sha256(fs.readFileSync(path.join(dist, name)))}  ${name}\n`);
    fs.writeFileSync(path.join(dist, "SHA256SUMS"), lines.join(""));
  };
  const read = (folder, name) => fs.readFileSync(path.join(folder, name), "utf8");
  return { dist, state, uploaded, release, build, writeSums, read, setTag, setPublic };
}

test("release-assets.sh resumes a release and never replaces an uploaded asset", { skip }, (t) => {
  const { dist, state, uploaded, release, build, writeSums, read } = makeRelease(t);

  // A GitHub outage is an error, not "there is no release yet".
  build(1);
  assert.equal(release("fetch", { GH_FAIL: "1" }).status, 1);

  // The first run creates a draft with install links and uploads everything.
  assert.equal(release("fetch").github, "complete=false\n");
  writeSums();
  const fresh = release("upload");
  assert.equal(fresh.status, 0, fresh.stderr);
  assert.deepEqual(fs.readdirSync(uploaded).sort(), fs.readdirSync(dist).sort());
  assert.match(
    fs.readFileSync(`${uploaded}.draft`, "utf8"),
    /bun add -g https:\/\/github\.com\/akillness\/jeo-bot\/releases\/download\/v9\.8\.7\/jeobts-9\.8\.7\.tgz/,
  );

  // Pretend that it died after one binary, in the middle of the second.
  fs.rmSync(path.join(uploaded, "SHA256SUMS"));
  fs.rmSync(path.join(uploaded, "jeobts-macos.pkg"));
  fs.writeFileSync(path.join(uploaded, "jbs-win32-x64.exe"), "");

  // Build 2 keeps the finished upload and adds the rest, SHA256SUMS last.
  build(2);
  const resumed = release("fetch");
  assert.equal(resumed.status, 0, resumed.stderr);
  assert.equal(resumed.github, "complete=false\n");
  assert.equal(read(dist, "jbs-linux-x64"), "jbs-linux-x64 from build 1");
  writeSums();
  fs.writeFileSync(path.join(state, "log"), "");
  const upload = release("upload");
  assert.equal(upload.status, 0, upload.stderr);
  const uploads = read(state, "log").split("\n").filter((line) => line.startsWith("upload"));
  assert.deepEqual(uploads, ["upload jbs-win32-x64.exe", "upload jeobts-macos.pkg", "upload SHA256SUMS"]);
  assert.equal(read(uploaded, "jbs-linux-x64"), "jbs-linux-x64 from build 1");
  assert.equal(read(uploaded, "jbs-win32-x64.exe"), "jbs-win32-x64.exe from build 2");

  // Build 3 of the same tag: the finished release wins completely.
  build(3);
  const complete = release("fetch");
  assert.equal(complete.status, 0, complete.stderr);
  assert.equal(complete.github, "complete=true\n");
  assert.equal(read(dist, "jeobts-macos.pkg"), "jeobts-macos.pkg from build 2");
  assert.equal(release("upload").status, 0);

  // Uploading other bytes under an existing name is refused.
  build(4);
  writeSums();
  const replaced = release("upload");
  assert.equal(replaced.status, 1);
  assert.match(replaced.stderr, /will not be replaced/);
  assert.equal(read(uploaded, "jbs-linux-x64"), "jbs-linux-x64 from build 1");

  assert.equal(release("publish").status, 0);
  assert.ok(!fs.existsSync(`${uploaded}.draft`));
  assert.match(release("publish").stdout, /already published/);
});

test("release-assets.sh never mixes files of two commits", { skip }, (t) => {
  const { dist, uploaded, release, build, writeSums, read, setTag } = makeRelease(t);
  build(1);
  writeSums();
  assert.equal(release("upload").status, 0);
  assert.equal(read(uploaded, "commit.txt"), "commit-a\n");

  // The tag of the draft moves to a fixed commit. The old run must stop, and so must the new one
  // until the old draft is gone.
  setTag("commit-b");
  for (const command of ["fetch", "upload", "publish"]) {
    const old = release(command);
    assert.equal(old.status, 1, command);
    assert.match(old.stderr, /v9\.8\.7 points at commit-b, but this run built commit-a/);
  }
  build(2, "commit-b");
  const complete = release("fetch", { COMMIT: "commit-b" });
  assert.equal(complete.status, 1);
  assert.match(complete.stderr, /not built from commit-b.*gh release delete v9\.8\.7 --yes/s);
  assert.equal(read(dist, "jbs-linux-x64"), "jbs-linux-x64 from build 2");

  // The same for a draft that is only partly filled, or whose origin nobody knows.
  fs.rmSync(path.join(uploaded, "SHA256SUMS"));
  assert.equal(release("fetch", { COMMIT: "commit-b" }).status, 1);
  fs.rmSync(path.join(uploaded, "commit.txt"));
  assert.equal(release("fetch", { COMMIT: "commit-b" }).status, 1);

  // After the documented way out, the new commit gets its own files.
  fs.rmSync(uploaded, { recursive: true });
  assert.equal(release("fetch", { COMMIT: "commit-b" }).github, "complete=false\n");
  writeSums();
  assert.equal(release("upload", { COMMIT: "commit-b" }).status, 0);
  assert.equal(release("publish", { COMMIT: "commit-b" }).status, 0);

  // Moving the tag of a public release cannot be repaired by deleting anything.
  setTag("commit-c");
  const moved = release("fetch", { COMMIT: "commit-c" });
  assert.equal(moved.status, 1);
  assert.match(moved.stderr, /next patch version/);
});

test("release-assets.sh publishes only tested files and never puts an old version on top", { skip }, (t) => {
  const { uploaded, release, build, writeSums, setPublic } = makeRelease(t, "v0.0.4");
  const isDraft = () => fs.existsSync(`${uploaded}.draft`);
  build(1);
  writeSums();
  assert.equal(release("upload").status, 0);

  // A finished draft is reused, so the log says how to get rid of a bad one.
  assert.match(release("fetch").stdout, /gh release delete v0\.0\.4 --yes/);

  const other = release("publish", { SUMS_SHA256: sha256("another build") });
  assert.equal(other.status, 1);
  assert.match(other.stderr, /other files than the ones this run tested/);

  setPublic("v0.0.3", "v0.0.10", "v0.5.0");
  const late = release("publish");
  assert.equal(late.status, 1);
  assert.match(late.stderr, /v0\.0\.10 is already public/);
  assert.ok(isDraft());

  setPublic("v0.0.3", "v0.5.0"); // v0.5.0 is from the old series
  assert.equal(release("publish").status, 0);
  assert.ok(!isDraft());
  assert.doesNotMatch(release("fetch").stdout, /gh release delete/, "a public release stays");
});

test("publish-npm.sh publishes the released tarball once and notices a foreign one", { skip }, (t) => {
  const dir = makeTempDir(t, "publish-npm");
  const [bin, remote, state] = ["bin", "remote", "state"].map((name) => path.join(dir, name));
  for (const d of [bin, remote, state]) fs.mkdirSync(d);
  // curl copies from "remote". npm answers "view" from files and only notes a publish.
  const fakes = {
    curl: '#!/bin/bash\nwhile [ "$1" != -o ]; do shift; done\ncp "$REMOTE/${3##*/}" "$2"\n',
    npm: `#!/bin/bash
view() { cat "$STATE/$1" 2>/dev/null || { echo "npm error code \${NPM_ERROR:-E404}" >&2; exit 1; }; }
case "$1 $2 \${3:-}" in
  "view jeobts@0.0.4 dist.integrity") view integrity ;;
  "view jeobts version") view latest ;;
  "whoami  ") [ "$NODE_AUTH_TOKEN" = good ] ;;
  "publish "*) cp "$2" "$STATE/published" ;;
  *) echo "unexpected: npm $*" >&2; exit 1 ;;
esac
`,
  };
  for (const [name, script] of Object.entries(fakes)) fs.writeFileSync(path.join(bin, name), script, { mode: 0o755 });

  const tarball = "the released package";
  const sums = `${sha256(tarball)}  jeobts-0.0.4.tgz\n${sha256("x")}  jbs-linux-x64\n`;
  fs.writeFileSync(path.join(remote, "jeobts-0.0.4.tgz"), tarball);
  fs.writeFileSync(path.join(remote, "SHA256SUMS"), sums);
  const publish = (onNpm = {}, env = {}) => {
    fs.rmSync(path.join(state, "published"), { force: true });
    for (const name of ["integrity", "latest"]) {
      if (onNpm[name]) fs.writeFileSync(path.join(state, name), `${onNpm[name]}\n`);
      else fs.rmSync(path.join(state, name), { force: true }); // `npm view` fails
    }
    const res = spawnSync("bash", [path.join(root, "packaging/publish-npm.sh"), "0.0.4"], {
      env: {
        PATH: `${bin}:${process.env.PATH}`,
        TMPDIR: dir,
        REMOTE: remote,
        STATE: state,
        GH_REPO: "akillness/jeo-bot",
        SUMS_SHA256: sha256(sums),
        NODE_AUTH_TOKEN: "good",
        ...env,
      },
      encoding: "utf8",
    });
    return { ...res, published: fs.existsSync(path.join(state, "published")) };
  };
  const integrity = (data) => `sha512-${createHash("sha512").update(data).digest("base64")}`;

  const first = publish();
  assert.equal(first.status, 0, first.stderr);
  assert.ok(first.published);
  assert.ok(publish({ latest: "0.0.3" }).published);

  const again = publish({ latest: "0.0.4", integrity: integrity(tarball) });
  assert.deepEqual([again.status, again.published], [0, false], again.stderr);
  const foreign = publish({ latest: "0.0.4", integrity: integrity("a stranger's package") });
  assert.deepEqual([foreign.status, foreign.published], [1, false]);
  assert.match(foreign.stderr, /npm has another jeobts@0\.0\.4/);
  const old = publish({ latest: "0.0.10" });
  assert.deepEqual([old.status, old.published], [1, false]);
  assert.match(old.stderr, /npm already has jeobts 0\.0\.10/);

  for (const token of ["", "expired"]) {
    const byHand = publish({}, { NODE_AUTH_TOKEN: token });
    assert.deepEqual([byHand.status, byHand.published], [0, false], "a missing token is not a failed release");
    assert.match(byHand.stdout, /::warning.*npm publish https:\/\/github\.com\/\S+\/v0\.0\.4\/jeobts-0\.0\.4\.tgz/);
  }

  const offline = publish({}, { NPM_ERROR: "ECONNREFUSED" });
  assert.deepEqual([offline.status, offline.published], [1, false], "unknown is not the same as unpublished");

  const untested = publish({}, { SUMS_SHA256: sha256("the files of another run") });
  assert.deepEqual([untested.status, untested.published], [1, false]);
  assert.match(untested.stderr, /other files than the ones this run tested/);
  fs.writeFileSync(path.join(remote, "jeobts-0.0.4.tgz"), "swapped");
  assert.deepEqual([publish().status, publish().published], [1, false]);
});

test("check-version.mjs names the tag that a skipped release left out", (t) => {
  const dir = makeTempDir(t, "version");
  fs.mkdirSync(path.join(dir, "scripts"));
  fs.copyFileSync(path.join(root, "scripts/check-version.mjs"), path.join(dir, "scripts/check-version.mjs"));
  fs.writeFileSync(path.join(dir, "Cargo.toml"), '[workspace.package]\nversion = "0.0.4"\n');
  fs.writeFileSync(path.join(dir, "package.json"), '{ "name": "jeobts", "version": "0.0.4" }');
  const git = (...args) => {
    const res = spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.invalid", ...args], { cwd: dir });
    assert.equal(res.status, 0, String(res.stderr));
  };
  git("init", "-q");
  git("commit", "-q", "--allow-empty", "--no-gpg-sign", "-m", "x");
  git("tag", "--no-sign", "v0.0.2");
  const check = (...args) =>
    spawnSync(process.execPath, [path.join(dir, "scripts/check-version.mjs"), ...args], { encoding: "utf8" });
  for (const args of [[], ["--release-tag", "v0.0.4"]]) {
    const res = check(...args);
    assert.equal(res.status, 1);
    assert.match(res.stderr, /The tag v0\.0\.3 is missing; docs\/NPM_RELEASE\.md/);
  }
  git("tag", "--no-sign", "v0.0.3");
  assert.equal(check().status, 0);
  assert.equal(check("--release-tag", "v0.0.4").status, 0);
});

const readWorkflow = (name) => fs.readFileSync(path.join(root, ".github/workflows", name), "utf8");

test("a dry run of the release workflow cannot write or sign, and its actions are pinned", () => {
  const workflow = readWorkflow("npm-publish.yml");
  const [, ...parts] = workflow.slice(workflow.indexOf("\njobs:\n")).split(/^ {2}([\w-]+):\n/m);
  const jobs = parts.flatMap((name, i) => (i % 2 ? [] : [{ name, text: parts[i + 1] }]));
  // The code of the ref can write outputs and variables, so only the input may decide this.
  const onlyRelease = /^ {4}if: \$\{\{ !inputs\.dry_run \}\}$/m;
  assert.doesNotMatch(workflow, /outputs\.release\b/);
  const guarded = jobs.filter(({ text }) => /: write\b|secrets\.NPM_TOKEN/.test(text));
  assert.deepEqual(guarded.map(({ name }) => name), ["earlier", "draft", "publish-release", "publish-npm"]);
  for (const { name, text } of guarded) assert.match(text, onlyRelease, name);
  const steps = jobs.filter((job) => !guarded.includes(job)).flatMap(({ text }) => text.split(/^ {6}- /m).slice(1));
  const withSecrets = steps.filter((text) => text.includes("secrets."));
  assert.equal(withSecrets.length, 5);
  for (const text of withSecrets) assert.match(text, /^ {8}if: \$\{\{ !inputs\.dry_run && env\.SIGN == 'true' \}\}$/m);
  const signing = workflow.match(/^ +SIGN: .*$/gm);
  assert.equal(signing.length, 2);
  for (const line of signing) assert.match(line, /SIGN: \$\{\{ !inputs\.dry_run && secrets\./);

  for (const [, action] of workflow.matchAll(/uses: (.*)/g)) {
    assert.match(action, /^(actions\/[\w-]+@v\d+|[\w-]+\/[\w-]+@[0-9a-f]{40} # .+)$/);
  }
  assert.doesNotMatch(workflow, /rust-cache|actions\/cache/);
  assert.equal(workflow.match(/actions\/checkout@/g).length, workflow.match(/persist-credentials: false/g).length);
});

test("a release that somebody cancelled is not started again", { skip }, (t) => {
  const dir = makeTempDir(t, "retry");
  const script = readWorkflow("rerun-macos-queue-timeout.yml").match(/<<'NODE'\n(.*?)\n *NODE$/ms)[1];
  fs.writeFileSync(path.join(dir, "retry.cjs"), script);
  const fakeGh = `#!/bin/bash
case "$*" in
  *POST*rerun-failed-jobs) echo rerun ;;
  *check-runs/*) cat "$STATE/annotations" ;;
  *) cat "$STATE/jobs" ;;
esac
`;
  fs.writeFileSync(path.join(dir, "gh"), fakeGh, { mode: 0o755 });
  const retry = (annotation, ...others) => {
    const jobs = [
      { id: 1, name: "Build Linux", conclusion: "success", steps: [{}] },
      { id: 2, name: "Build macOS", conclusion: "cancelled", steps: [] },
      ...others,
    ];
    fs.writeFileSync(path.join(dir, "jobs"), JSON.stringify({ jobs }));
    fs.writeFileSync(path.join(dir, "annotations"), JSON.stringify([{ message: annotation }]));
    const res = spawnSync(process.execPath, [path.join(dir, "retry.cjs")], {
      env: { PATH: `${dir}:${process.env.PATH}`, STATE: dir, REPO: "akillness/jeo-bot", RUN_ID: "1" },
      encoding: "utf8",
    });
    assert.equal(res.status, 0, res.stderr);
    return res.stdout.startsWith("rerun");
  };
  // The first text is from run 52540170365, whose macOS job waited 15 minutes for a runner.
  const notAcquired = "The job was not acquired by Runner of type hosted even after multiple attempts";
  assert.equal(retry(notAcquired), true);
  assert.equal(retry("The run was canceled by its owner."), false);
  assert.equal(retry(notAcquired, { id: 3, name: "Verify", conclusion: "failure", steps: [{}] }), false);
});

// On npm, `jbs` belongs to nobody and `jb` to somebody else. Where jeobts is not installed, a
// package runner that gets one of these names downloads and runs that stranger's code. The same is
// true for `jeobts` until its first version is on npm; then remove it from this test.
test("nothing tells users to start jbs, jb or jeobts through a package runner", () => {
  const runner = String.raw`\b(?:bunx|npx|pnpx|bun\s+x|(?:npm|pnpm)\s+(?:exec|x|dlx)|yarn\s+dlx)`;
  const flags = String.raw`(?:\s+-(?!p\b|-package\b)\S*)*`; // with -p <package> the package is named
  const unsafe = new RegExp(String.raw`${runner}${flags}\s+(?:jbs|jb|jeobts)(?![\w-])`);

  for (const run of ["bunx", "npx", "bun x", "npm exec", "bunx --bun", "npx -y", "npm exec --"]) {
    for (const name of ["jbs", "jb", "jb.", "jbs@latest", "jeobts setup"]) assert.match(`run \`${run} ${name}\``, unsafe);
    for (const rest of ["-p ./jeobts.tgz jbs", "jbs-other"]) assert.doesNotMatch(`${run} ${rest}`, unsafe);
  }

  const list = spawnSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], {
    cwd: root,
    encoding: "utf8",
  });
  assert.equal(list.status, 0, list.stderr);
  const files = list.stdout.split("\0").filter((name) => name && fs.existsSync(path.join(root, name)));
  for (const name of ["README.md", "README.ko.md", "bin/jeobts.mjs", "docs/NPM_RELEASE.md", "packaging/release-notes.md"]) {
    assert.ok(files.includes(name), `${name} was not checked`);
  }
  // The README files get their new installation text together with the bump to 0.0.4.
  const { version } = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
  const pending = version === "0.0.3" ? ["README.md", "README.ko.md"] : [];
  const offending = files.filter((name) => unsafe.test(fs.readFileSync(path.join(root, name), "utf8")));
  assert.deepEqual(offending.filter((name) => !pending.includes(name)), []);
});
