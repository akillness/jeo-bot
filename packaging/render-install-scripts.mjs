#!/usr/bin/env node
// node packaging/render-install-scripts.mjs <assets-dir>
// Writes install.sh and install.ps1 with the version and hashes of <assets-dir>/native-manifest.json.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const assetsDir = path.resolve(process.argv[2] ?? "dist");
const manifest = JSON.parse(fs.readFileSync(path.join(assetsDir, "native-manifest.json"), "utf8"));

for (const name of ["install.sh", "install.ps1"]) {
  const script = fs
    .readFileSync(path.join(here, name), "utf8")
    .replaceAll("@VERSION@", manifest.version)
    // A platform without a binary (partial CI builds only) gets a hash that never matches.
    .replaceAll(/@SHA256:([a-z0-9-]+)@/g, (_, target) => manifest.assets[target]?.sha256 ?? "unavailable");
  fs.writeFileSync(path.join(assetsDir, name), script, { mode: 0o755 });
  console.log(`rendered ${name} for v${manifest.version}`);
}
