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
bun ~/.bun/bin/jbs --version       # only on macOS and Linux without Node.js
jbs
```

`SHA256SUMS` lists the hash of every file.

