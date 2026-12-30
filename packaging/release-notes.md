## Install

| System | Download |
|---|---|
| macOS (Apple Silicon and Intel) | [jeobts-macos.pkg](@URL@/jeobts-macos.pkg) |
| Windows (x64 and ARM64) | [jeobts-windows-setup.exe](@URL@/jeobts-windows-setup.exe) |
| Debian, Ubuntu | [x64 .deb](@URL@/jeobts-linux-x64.deb) or [arm64 .deb](@URL@/jeobts-linux-arm64.deb) |
| Other Linux (glibc 2.35 or newer) | [x64 .tar.gz](@URL@/jeobts-linux-x64.tar.gz) or [arm64 .tar.gz](@URL@/jeobts-linux-arm64.tar.gz) |

With Bun:

```bash
bun remove -g jeobts               # only if an older version is installed
bun add -g @URL@/jeobts-@VERSION@.tgz
jbs
```

On macOS and Linux without Node.js, run this once after every install and update:

```bash
bun --env-file=/dev/null --config=/dev/null ~/.bun/bin/jbs --version
```

On Windows without Node.js, use the installer instead of Bun.

`SHA256SUMS` lists the hash of every file.

