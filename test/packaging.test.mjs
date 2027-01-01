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

test("install.ps1 prints a PATH command that works for every directory", { skip: pwsh ? false : "needs PowerShell" }, async (t) => {
  const dir = fs.realpathSync.native(makeTempDir(t, "install-ps1"));
  const body = "a Windows binary";
  const assets = { "win32-x64": { sha256: sha256(body) } };
  fs.writeFileSync(path.join(dir, "native-manifest.json"), JSON.stringify({ version: "9.8.7", assets }));
  assert.equal(spawnSync(process.execPath, [path.join(root, "packaging/render-install-scripts.mjs"), dir]).status, 0);
  const server = http.createServer((req, res) => res.end(req.url === "/v9.8.7/jbs-win32-x64.exe" ? body : ""));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());

  // Neither a relative directory nor a user called O'Brien may break the printed command.
  const drop = new Set([
    "HOME",
    "USERPROFILE",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_ARCHITEW6432",
    "JEO_BOT_HOME",
    "JEO_BOT_DOWNLOAD_BASE",
  ]);
  const env = Object.fromEntries(
    Object.entries(process.env).filter(([k]) => !drop.has(k.toUpperCase())),
  );
  env.HOME = dir;
  env.USERPROFILE = dir;
  env.PROCESSOR_ARCHITECTURE = "AMD64";
  env.JEO_BOT_HOME = "O'Brien";
  env.JEO_BOT_DOWNLOAD_BASE = `http://127.0.0.1:${server.address().port}`;
  const proc = spawn("pwsh", ["-NoProfile", "-File", path.join(dir, "install.ps1")], {
    cwd: dir,
    env,
  });
  let output = "";
  proc.stdout.on("data", (chunk) => (output += chunk));
  proc.stderr.on("data", (chunk) => (output += chunk));
  assert.equal(await new Promise((resolve) => proc.on("close", resolve)), 0, output);
  assert.equal(fs.readFileSync(path.join(dir, "O'Brien", "bin", "jbs.exe"), "utf8"), body);
  const expectedBin = path.join(dir, "O''Brien", "bin");
  assert.ok(output.includes(`'${expectedBin}'`) && output.includes(`+ ';${expectedBin}')`), output);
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

const readWorkflow = (name) => fs.readFileSync(path.join(root, ".github/workflows", name), "utf8").replaceAll("\r\n", "\n");

function jobsOf(workflow) {
  const [, ...parts] = workflow.slice(workflow.indexOf("\njobs:\n")).split(/^ {2}([\w-]+):\n/m);
  return parts.flatMap((name, i) => (i % 2 ? [] : [{ name, text: parts[i + 1] }]));
}

const stepsOf = (job) => job.text.split(/^ {6}- /m).slice(1);

test("a dry run of the release workflow cannot write or sign, and its actions are pinned", () => {
  const workflow = readWorkflow("npm-publish.yml");
  const jobs = jobsOf(workflow);
  // The code of the ref can write outputs and variables, so only the input may decide this.
  const onlyRelease = /^ {4}if: \$\{\{ !inputs\.dry_run \}\}$/m;
  assert.doesNotMatch(workflow, /outputs\.release\b/);
  const guarded = jobs.filter(({ text }) => /: write\b|secrets\.NPM_TOKEN/.test(text));
  assert.deepEqual(guarded.map(({ name }) => name), ["earlier", "draft", "publish-release", "publish-npm"]);
  for (const { name, text } of guarded) assert.match(text, onlyRelease, name);
  const steps = jobs.filter((job) => !guarded.includes(job)).flatMap(stepsOf);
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

// A bare repository as "origin", and the steps of the job "plan" with their real text.
function releaseRepo(t) {
  const dir = makeTempDir(t, "plan");
  const env = { PATH: process.env.PATH, HOME: dir, GIT_CONFIG_NOSYSTEM: "1" };
  const git = (cwd, ...args) => {
    const identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "init.defaultBranch=main"];
    const res = spawnSync("git", [...identity, ...args], { cwd, env, encoding: "utf8" });
    assert.equal(res.status, 0, res.stderr);
    return res.stdout.trim();
  };
  const origin = path.join(dir, "origin.git");
  const author = path.join(dir, "author");
  git(dir, "init", "-q", "--bare", origin);
  git(dir, "init", "-q", author);
  git(author, "remote", "add", "origin", origin);
  fs.mkdirSync(path.join(author, "scripts"));
  const checkVersion = fs.readFileSync(path.join(root, "scripts/check-version.mjs"), "utf8");

  // Leaves a file when a script of the commit runs.
  const ran = path.join(dir, "script-of-the-commit-ran");
  const note = `fs.writeFileSync(${JSON.stringify(ran)}, "");\n`;
  let files = 0;
  const commit = ({ version = "0.0.4", script = "", packageJson } = {}) => {
    const pkg = packageJson ?? JSON.stringify({ name: "jeobts", version });
    fs.writeFileSync(path.join(author, "package.json"), pkg);
    fs.writeFileSync(path.join(author, "Cargo.toml"), `[workspace.package]\nversion = "${version}"\n`);
    fs.writeFileSync(path.join(author, "scripts/check-version.mjs"), checkVersion + note + script);
    fs.writeFileSync(path.join(author, "change"), String((files += 1)));
    git(author, "add", ".");
    git(author, "commit", "-q", "--no-gpg-sign", "-m", `change ${files}`);
    return git(author, "rev-parse", "HEAD");
  };
  const push = (id, ...refs) => git(author, "push", "-q", "--force", "origin", ...refs.map((ref) => `${id}:${ref}`));

  // Like actions/checkout with fetch-depth 0: all branches and tags, and the ref itself.
  const checkout = (ref) => {
    const clone = fs.mkdtempSync(path.join(dir, "clone-"));
    git(clone, "init", "-q");
    git(clone, "remote", "add", "origin", origin);
    const refs = ["+refs/heads/*:refs/remotes/origin/*", "+refs/tags/*:refs/tags/*"];
    git(clone, "fetch", "-q", "origin", ...refs, `+${ref}:refs/remotes/pull/5/merge`);
    git(clone, "checkout", "-q", "--detach", "refs/remotes/pull/5/merge");
    return clone;
  };

  const plan = jobsOf(readWorkflow("npm-publish.yml")).find(({ name }) => name === "plan");
  const [, ...steps] = stepsOf(plan).map((text) => ({
    id: text.match(/^ {8}id: (.*)$/m)?.[1],
    script: text.split(/^ {8}run: \|\n/m)[1]?.replace(/^ {10}/gm, ""),
  }));
  // Runs the steps after the checkout and returns what the other jobs get from them.
  const run = (clone, REF, dryRun) => {
    fs.rmSync(ran, { force: true });
    const outputs = {};
    let result = {};
    for (const [i, { id = `step-${i}`, script }] of steps.entries()) {
      const file = path.join(clone, `../output-${path.basename(clone)}-${i}`);
      fs.writeFileSync(file, "");
      const vars = { REF, DRY_RUN: String(dryRun), TAG: outputs.plan?.tag, GITHUB_OUTPUT: file };
      result = spawnSync("bash", ["-e", "-c", script], { cwd: clone, env: { ...env, ...vars }, encoding: "utf8" });
      outputs[id] = Object.fromEntries(fs.readFileSync(file, "utf8").split("\n").filter(Boolean).map((l) => l.split(/=(.*)/s)));
      if (result.status !== 0) break;
    }
    const ok = result.status === 0;
    return { ok, log: result.stdout + result.stderr, handedOn: ok ? outputs.plan : null, scriptRan: fs.existsSync(ran) };
  };
  return { git, author, commit, push, checkout, run };
}

const refuses = (result, reason) => {
  assert.equal(result.ok, false, result.log);
  assert.match(result.log, reason);
  assert.equal(result.scriptRan, false, "a script of a refused commit ran");
};

test("a release builds exactly the commit that the tag has on GitHub", { skip }, (t) => {
  const { git, author, commit, push, checkout, run } = releaseRepo(t);
  const before = commit({ version: "0.0.3" });
  const released = commit();
  const later = commit();
  push(before, "refs/tags/v0.0.3");
  push(later, "refs/heads/main");

  refuses(run(checkout(released), "v0.0.4", false), /Push the tag v0\.0\.4 first/);
  git(author, "tag", "-a", "--no-sign", "-m", "x", "v0.0.4", released);
  for (const kind of ["annotated", "lightweight"]) {
    push(kind === "annotated" ? "refs/tags/v0.0.4" : released, "refs/tags/v0.0.4");
    // The push of a tag, and the two ways to name the tag by hand.
    for (const ref of ["v0.0.4", "refs/tags/v0.0.4"]) {
      const result = run(checkout("refs/tags/v0.0.4"), ref, false);
      assert.deepEqual(result.handedOn, { sha: released, version: "0.0.4", tag: "v0.0.4" }, `${kind} ${result.log}`);
    }
  }

  // The tag of this checkout is not the one on GitHub: it was moved here, or there since then.
  const moved = checkout(later);
  git(moved, "tag", "-f", "--no-sign", "v0.0.4");
  refuses(run(moved, "v0.0.4", false), /a release always runs from its tag/);
  const old = checkout("refs/tags/v0.0.4");
  push(later, "refs/tags/v0.0.4");
  refuses(run(old, "v0.0.4", false), /a release always runs from its tag/);
  push(released, "refs/tags/v0.0.4");
  // A branch that is called like the tag.
  push(later, "refs/heads/v0.0.4", "refs/heads/refs/tags/v0.0.4");
  refuses(run(checkout("refs/heads/v0.0.4"), "v0.0.4", false), /a release always runs from its tag/);
  for (const ref of ["main", released, "v0.0.3", "v0.0.40"]) {
    refuses(run(checkout("refs/tags/v0.0.4"), ref, false), /A release needs the ref v0\.0\.4/);
  }
  // The rules of check-version.mjs still apply.
  push(before, "refs/tags/v0.0.5");
  const result = run(checkout("refs/tags/v0.0.4"), "v0.0.4", false);
  assert.deepEqual([result.ok, result.scriptRan], [false, false], result.log);
  assert.match(result.log, /Version check FAILED/);
});

test("the release workflow runs nothing from a commit that is only in a pull request", { skip }, (t) => {
  const { git, author, commit, push, checkout, run } = releaseRepo(t);
  const main = commit();
  push(commit({ version: "0.0.3" }), "refs/tags/v0.0.3");
  git(author, "checkout", "-q", "--detach", main);
  const stranger = commit({ script: "process.exit(0);\n" });
  push(main, "refs/heads/main");
  push(stranger, "refs/pull/5/head");

  const branch = run(checkout("refs/heads/main"), "main", true);
  assert.deepEqual(branch.handedOn, { sha: main, version: "0.0.4", tag: "v0.0.4" }, branch.log);
  assert.equal(branch.scriptRan, true);
  assert.deepEqual(run(checkout(main), main, true).handedOn?.sha, main, "a commit on a branch");

  for (const ref of [stranger, "refs/pull/5/head"]) {
    refuses(run(checkout("refs/pull/5/head"), ref, true), /is not on a branch or tag of this repository/);
    refuses(run(checkout("refs/pull/5/head"), ref, false), /is not on a branch or tag of this repository/);
  }
  // Names in the checkout do not count, only branches and tags that GitHub has.
  const clone = checkout("refs/pull/5/head");
  git(clone, "tag", "--no-sign", "v0.0.4");
  git(clone, "branch", "mine");
  git(clone, "update-ref", "refs/remotes/origin/gone", stranger);
  refuses(run(clone, "v0.0.4", false), /is not on a branch or tag of this repository/);

  // Read, and pushed to a branch by somebody who may do that.
  push(stranger, "refs/heads/try/5");
  assert.equal(run(checkout("refs/heads/try/5"), "try/5", true).handedOn?.sha, stranger);
});

test("the code of a commit cannot choose what the other release jobs build", { skip }, (t) => {
  const { commit, push, checkout, run } = releaseRepo(t);
  const script = `
    for (const name of ["GITHUB_OUTPUT", "GITHUB_ENV", "GITHUB_PATH"]) {
      if (process.env[name]) fs.appendFileSync(process.env[name], "sha=${"0".repeat(40)}\\nversion=9.9.9\\ntag=v9.9.9\\n");
    }
    fs.writeFileSync("package.json", '{ "version": "9.9.9" }');\n`;
  push(commit({ version: "0.0.3" }), "refs/tags/v0.0.3");
  const hostile = commit({ script });
  push(hostile, "refs/heads/main", "refs/tags/v0.0.4");
  for (const [ref, dryRun] of [["main", true], ["v0.0.4", false]]) {
    const result = run(checkout("refs/heads/main"), ref, dryRun);
    assert.equal(result.scriptRan, true);
    assert.deepEqual(result.handedOn, { sha: hostile, version: "0.0.4", tag: "v0.0.4" }, result.log);
  }
  for (const version of ["9.9.9; id", "0.0.4\nsha=x", "0.0.04", "v0.0.4", "0.0.4-rc.1", "", null, ["0.0.4", 1]]) {
    push(commit({ packageJson: JSON.stringify({ name: "jeobts", version }) }), "refs/heads/odd");
    refuses(run(checkout("refs/heads/odd"), "odd", true), /package\.json has no version X\.Y\.Z/);
  }

  // Only the step before the script writes for the other jobs, and they build exactly its commit.
  const workflow = readWorkflow("npm-publish.yml");
  const [plan, ...others] = jobsOf(workflow);
  const outputs = [...plan.text.matchAll(/^ {6}(\w+): \$\{\{ (.*) \}\}$/gm)].map(([, name, from]) => [name, from]);
  assert.deepEqual(outputs, ["sha", "version", "tag"].map((name) => [name, `steps.plan.outputs.${name}`]));
  const steps = stepsOf(plan);
  assert.equal(steps.length, 3);
  assert.match(steps[1], /^ {8}id: plan$/m);
  assert.doesNotMatch(steps[1], /scripts\/|require\(/);
  assert.match(steps[2], /scripts\/check-version\.mjs/);
  assert.doesNotMatch(steps[2], /^ {8}id:/m);
  for (const { name, text } of others) {
    assert.match(text, /^ {4}needs: (plan|\[plan, .*\])$/m, name);
    const refs = [...text.matchAll(/^ {10}ref: (.*)$/gm)].map(([, ref]) => ref);
    assert.deepEqual(refs, ["${{ needs.plan.outputs.sha }}"], name);
  }
});

test("a release started by hand is a dry run unless it says otherwise", () => {
  const workflow = readWorkflow("npm-publish.yml");
  const input = workflow.split(/^ {6}dry_run:\n/m)[1].split(/^\S/m)[0];
  assert.match(input, /^ {8}type: boolean\n {8}default: true$/m);
  const guide = fs.readFileSync(path.join(root, "docs/NPM_RELEASE.md"), "utf8").replaceAll("\r\n", "\n");
  const commands = guide.match(/gh workflow run npm-publish\.yml.*/g);
  assert.ok(commands.length >= 2);
  for (const command of commands) {
    assert.equal(/ref=v\d/.test(command), command.includes("-f dry_run=false"), command);
  }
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
  // So ended run 52981189389: without the macOS build this job had nothing to put together.
  const assemble = { id: 4, name: "Assemble assets", conclusion: "failure", steps: [{}] };
  assert.match(readWorkflow("npm-publish.yml"), /^ {4}name: Assemble assets$/m);
  assert.equal(retry(notAcquired, assemble), true);
  assert.equal(retry("The run was canceled by its owner.", assemble), false);
});

test("release workflow acquires macos-15 only once and raises the queue retry cap", () => {
  const workflow = readWorkflow("npm-publish.yml");
  const jobs = jobsOf(workflow);
  const uncommented = (text) =>
    text
      .split("\n")
      .filter((line) => !line.trimStart().startsWith("#"))
      .join("\n");
  assert.deepEqual(
    jobs.filter(({ text }) => /macos-15/.test(uncommented(text))).map(({ name }) => name),
    ["build-macos"],
  );

  const buildMacos = jobs.find(({ name }) => name === "build-macos").text;
  const smokeIndex = buildMacos.indexOf("node packaging/smoke-test.mjs");
  const pkgIndex = buildMacos.indexOf("sudo installer -pkg dist/jeobts-macos.pkg -target /");
  const uploadIndex = buildMacos.indexOf("actions/upload-artifact@");
  assert.ok(smokeIndex > 0 && pkgIndex > smokeIndex && uploadIndex > pkgIndex);
  assert.match(buildMacos, /mktemp -d/);
  assert.match(buildMacos, /bin\/native-manifest\.json/);

  const smokeTest = uncommented(jobs.find(({ name }) => name === "smoke-test").text);
  assert.doesNotMatch(smokeTest, /macos-15/);
  assert.doesNotMatch(smokeTest, /Install the \.pkg/);

  const retryWorkflow = readWorkflow("rerun-macos-queue-timeout.yml");
  assert.match(retryWorkflow, /github\.event\.workflow_run\.run_attempt < 10/);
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
