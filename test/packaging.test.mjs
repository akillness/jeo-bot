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

// Stands in for the GitHub CLI: a release is a folder, "draft" is a file next to it.
const FAKE_GH = `#!/bin/bash
set -eu
[ -z "\${GH_FAIL:-}" ] || { echo "HTTP 502" >&2; exit 1; }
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

test("release-assets.sh resumes a release and never replaces an uploaded asset", { skip }, (t) => {
  const dir = makeTempDir(t, "release");
  const dist = path.join(dir, "dist");
  const state = path.join(dir, "state");
  const uploaded = path.join(state, "v9.8.7");
  const output = path.join(dir, "output");
  fs.mkdirSync(path.join(dir, "bin"));
  fs.mkdirSync(state);
  fs.writeFileSync(path.join(dir, "bin/gh"), FAKE_GH, { mode: 0o755 });
  const release = (command, env = {}) => {
    fs.writeFileSync(output, "");
    const res = spawnSync("bash", [path.join(root, "packaging/release-assets.sh"), command, "v9.8.7", dist], {
      env: {
        PATH: `${dir}/bin:${process.env.PATH}`,
        GH_REPO: "akillness/jeo-bot",
        GH_STATE: state,
        GITHUB_OUTPUT: output,
        ...env,
      },
      encoding: "utf8",
    });
    return { ...res, github: fs.readFileSync(output, "utf8") };
  };
  // Every build produces other bytes, like a real rebuild.
  const build = (id) => {
    fs.rmSync(dist, { recursive: true, force: true });
    fs.mkdirSync(dist);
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

// On npm, `jbs` belongs to nobody and `jb` to somebody else. Where jeobts is not installed, a
// package runner that gets one of these names downloads and runs that stranger's code.
test("nothing tells users to start jbs or jb through a package runner", () => {
  const runner = String.raw`\b(?:bunx|npx|pnpx|bun\s+x|(?:npm|pnpm)\s+(?:exec|x|dlx)|yarn\s+dlx)`;
  const flags = String.raw`(?:\s+-(?!p\b|-package\b)\S*)*`; // with -p jeobts the package is named
  const unsafe = new RegExp(String.raw`${runner}${flags}\s+(?:jbs|jb)(?![\w-])`);

  for (const run of ["bunx", "npx", "bun x", "npm exec", "bunx --bun", "npx -y", "npm exec --"]) {
    for (const name of ["jbs", "jb", "jb.", "jbs@latest"]) assert.match(`run \`${run} ${name}\``, unsafe);
    for (const rest of ["jeobts setup", "-p jeobts jbs", "jbs-other"]) assert.doesNotMatch(`${run} ${rest}`, unsafe);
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
  const offending = files.filter((name) => unsafe.test(fs.readFileSync(path.join(root, name), "utf8")));
  assert.deepEqual(offending, []);
});
