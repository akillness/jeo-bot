// Platforms (`process.platform`-`process.arch`) with a prebuilt binary in every release.
export const NATIVE_TARGETS = [
  "darwin-arm64",
  "darwin-x64",
  "linux-x64",
  "linux-arm64",
  "win32-x64",
  "win32-arm64",
];

export function assetName(target) {
  return `jbs-${target}${target.startsWith("win32-") ? ".exe" : ""}`;
}

// Returns a list of problems; empty when the manifest can be shipped for `version`.
export function manifestProblems(manifest, version, targets = NATIVE_TARGETS) {
  const problems = [];
  if (manifest?.version !== version) {
    problems.push(`manifest version "${manifest?.version}" does not match package version "${version}"`);
  }
  for (const target of targets) {
    const asset = manifest?.assets?.[target];
    if (!asset) {
      problems.push(`manifest has no asset for ${target}`);
      continue;
    }
    if (asset.name !== assetName(target)) {
      problems.push(`${target}: asset name must be "${assetName(target)}" (found "${asset.name}")`);
    }
    if (!/^[0-9a-f]{64}$/.test(asset.sha256 ?? "")) {
      problems.push(`${target}: sha256 is not 64 lowercase hex characters`);
    }
    if (!Number.isSafeInteger(asset.size) || asset.size <= 0) {
      problems.push(`${target}: size must be a positive integer`);
    }
  }
  return problems;
}
