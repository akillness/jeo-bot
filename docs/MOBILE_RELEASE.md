# Mobile & Desktop Release Checklist

Step-by-step release checklist for all four JeoBts client/installer platforms: **macOS (`.pkg`)**, **Windows (`setup.exe`)**, **iOS (TestFlight / App Store)**, and **Android (APK / AAB Play Store)**.

> English · [한국어](MOBILE_RELEASE.ko.md)

## Overview: today vs after account activation

Apple Developer and Google Play developer accounts take time to activate. JeoBts is structured so every platform has a working **unsigned** path right now:

| Platform | Artifact | Unsigned path (today) | Signed store path (after activation) |
| --- | --- | --- | --- |
| **macOS** | `dist/jeobts-macos.pkg` (arm64 + x64) | `.github/workflows/npm-publish.yml` (`dry_run: true`, or tag push without Apple secrets) | Developer ID signing + notarization + stapling |
| **Windows** | `dist/jeobts-windows-setup.exe` (x64 + arm64) | `.github/workflows/npm-publish.yml` (`dry_run: true`, or tag push without Windows cert secrets) | Authenticode signing via `packaging/windows/sign.ps1` |
| **iOS** | PWA today; `.ipa` later | Home-screen PWA + simulator build (`CODE_SIGNING_ALLOWED=NO`) | Universal Links (`apple-app-site-association`) + TestFlight + App Store |
| **Android** | PWA today; `.apk` / `.aab` later | Home-screen PWA + `./gradlew assembleDebug` APK | Digital Asset Links (`assetlinks.json`) + signed AAB + Google Play |

See [`mobile/README.md`](../mobile/README.md) for wrapper templates and security boundaries.

---

## 1. Pre-release checks (shared)

Before cutting a desktop release or mobile wrapper version:

1. Sync version across `package.json` and `Cargo.toml` (`npm run bump:patch` if bumping).
2. Confirm repository checks pass:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `node scripts/check-version.mjs`
   - `node scripts/check-rattle-parity.mjs`
   - `node scripts/check-package.mjs`
   - `npm test`
3. Confirm mobile templates and PWA manifest validate cleanly via `.github/workflows/mobile-ci.yml`.
4. Confirm no secrets, `.p12`, `.pfx`, `.jks`, `.env*`, or `target/` files are committed.

---

## 2. macOS (`.pkg`)

Workflow: [`.github/workflows/npm-publish.yml`](../.github/workflows/npm-publish.yml) (`build-macos` job, `macos-15`).

### Unsigned build (works today)
1. Go to **Actions → Publish npm package → Run workflow**.
2. Set `ref` to the branch/tag and leave `dry_run: true`.
3. Download the `build-macos` artifact containing:
   - `jbs-darwin-arm64`
   - `jbs-darwin-x64`
   - `jeobts-macos.pkg` (unsigned universal installer built by `packaging/macos/build-pkg.sh`)
4. Local install smoke test:
   ```bash
   sudo installer -pkg dist/jeobts-macos.pkg -target /
   /usr/local/bin/jeobts --version
   arch -x86_64 /usr/local/bin/jbs --version
   ```

### Signed & notarized build (after Apple Developer activation)
1. Create a **Developer ID Application** and **Developer ID Installer** certificate, export both into a password-protected `.p12`.
2. Add GitHub Actions secrets:
   - `MACOS_CERTIFICATES_P12` (base64-encoded `.p12`)
   - `MACOS_CERTIFICATES_PASSWORD`
   - `APPLE_ID`
   - `APPLE_TEAM_ID`
   - `APPLE_APP_PASSWORD` (app-specific password for `notarytool`)
3. Push tag `vX.Y.Z` (or dispatch with `dry_run: false` on that tag).
4. Verify `xcrun notarytool submit` succeeds and `xcrun stapler staple dist/jeobts-macos.pkg` completes.
5. Spot-check on a clean Mac:
   ```bash
   spctl --assess --type install -vv dist/jeobts-macos.pkg
   ```

---

## 3. Windows (`jeobts-windows-setup.exe`)

Workflow: [`.github/workflows/npm-publish.yml`](../.github/workflows/npm-publish.yml) (`build-windows` job, `windows-latest`).

### Unsigned build (works today)
1. Run **Actions → Publish npm package → Run workflow** with `dry_run: true`.
2. Download the `build-windows` artifact containing:
   - `jbs-win32-x64.exe`
   - `jbs-win32-arm64.exe`
   - `jeobts-windows-setup.exe` (unsigned Inno Setup installer from `packaging/windows/jeobts.iss`)
3. Silent install/uninstall smoke test (PowerShell):
   ```powershell
   Start-Process -Wait dist\jeobts-windows-setup.exe '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
   & "$env:LOCALAPPDATA\Programs\JeoBts\jbs.exe" --version
   Start-Process -Wait "$env:LOCALAPPDATA\Programs\JeoBts\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
   ```

### Signed build (after Windows code-signing certificate activation)
1. Export the OV/EV code-signing certificate as a `.pfx` file.
2. Add GitHub Actions secrets:
   - `WINDOWS_CERTIFICATE_PFX` (base64-encoded `.pfx`)
   - `WINDOWS_CERTIFICATE_PASSWORD`
3. Push tag `vX.Y.Z`. The workflow runs `packaging/windows/sign.ps1` on both binaries and `jeobts-windows-setup.exe`.
4. Spot-check signature on Windows:
   ```powershell
   Get-AuthenticodeSignature dist\jeobts-windows-setup.exe
   ```

---

## 4. iOS (TestFlight / App Store)

### Today (unsigned / no Apple Developer activation needed)
1. **PWA on iPhone/iPad**: open your JeoBts HTTPS/Tailnet URL in Safari → **Share → Add to Home Screen**. Uses `/manifest.webmanifest` (`display: standalone`) and `/sw.js`.
2. **Simulator readiness build**:
   - Copy [`mobile/capacitor.config.json`](../mobile/capacitor.config.json) into a thin Capacitor/WKWebView wrapper project, set `server.url` to your JeoBts HTTPS/Tailnet URL.
   - Build without signing:
     ```bash
     xcodebuild -workspace App.xcworkspace -scheme App -sdk iphonesimulator \
       -configuration Debug CODE_SIGNING_ALLOWED=NO build
     ```
   - Or run [`.github/workflows/mobile-ci.yml`](../.github/workflows/mobile-ci.yml) (`run_native_build_checks: true`).

### After Apple Developer activation
1. Record your 10-character **Apple Team ID** and register bundle ID `app.jeobts` (with **Associated Domains** enabled).
2. Populate [`mobile/ios/apple-app-site-association.template`](../mobile/ios/apple-app-site-association.template):
   - Replace `TEAM_ID.app.jeobts` with `<YOUR_TEAM_ID>.app.jeobts`.
   - Serve at `https://<your-host>/.well-known/apple-app-site-association` with `Content-Type: application/json` (no `.json` extension, HTTPS required, no redirects).
3. In App Store Connect, create the app record (`app.jeobts`), privacy nutrition label, screenshots, and support URL.
4. Archive and upload a signed build (`.ipa`) via Xcode or Fastlane / `xcrun altool` using an App Store Connect API key (stored only in CI secrets).
5. **TestFlight checklist**:
   - Confirm pairing-code login and HTTPS/Tailnet reachability on cellular and Wi-Fi.
   - Confirm safe-area layout (`viewport-fit=cover`), keyboard resize (`interactive-widget=resizes-content`), and dark/light theme parity.
   - Confirm Universal Links open the wrapper app directly.
6. Submit for **App Store Review** once TestFlight verification passes.

---

## 5. Android (APK / AAB Play Store)

### Today (unsigned / no Google Play activation needed)
1. **PWA on Android**: open your JeoBts HTTPS/Tailnet URL in Chrome → **Install app / Add to Home screen**. Uses `/manifest.webmanifest` (including `maskable` 512px icon) and `/sw.js`.
2. **Debug APK build**:
   - Copy [`mobile/capacitor.config.json`](../mobile/capacitor.config.json) into a thin Capacitor/TWA wrapper project, set `server.url` to your JeoBts HTTPS/Tailnet URL.
   - Build unsigned debug APK:
     ```bash
     ./gradlew assembleDebug
     ```
   - Install locally via `adb install -r app/build/outputs/apk/debug/app-debug.apk`.
   - Or run [`.github/workflows/mobile-ci.yml`](../.github/workflows/mobile-ci.yml) (`run_native_build_checks: true`).

### After Google Play Console activation
1. Create the app entry in Google Play Console with package name `app.jeobts`.
2. Enable **Play App Signing** and copy the **App signing key certificate SHA-256 fingerprint**.
3. Populate [`mobile/android/assetlinks.json.template`](../mobile/android/assetlinks.json.template):
   - Replace `REPLACE_WITH_UPPERCASE_COLON_SEPARATED_SHA256_FINGERPRINT`.
   - Serve at `https://<your-host>/.well-known/assetlinks.json` with `Content-Type: application/json`.
4. Generate an upload keystore (keep offline + backed up; never commit `.jks` or `.keystore`).
5. Build a signed **AAB**:
   ```bash
   ./gradlew bundleRelease
   ```
6. Upload the `.aab` through tracks in order:
   - **Internal testing**: verify login, pairing code, notifications/background resume, and back-button navigation.
   - **Closed testing**: run required tester cohort (check current Google Play Console policy for new personal accounts).
   - **Production**: complete Data Safety form, content rating, screenshots, and staged rollout (e.g., 10% → 50% → 100%).

---

## 6. Post-release verification

- Desktop: verify `SHA256SUMS` matches GitHub release assets, and `npm view jeobts version` matches the pushed tag.
- Mobile: confirm `https://<your-host>/.well-known/assetlinks.json` and `/.well-known/apple-app-site-association` return HTTP `200` with `Content-Type: application/json`.
- Record release notes and any platform-specific known issues in `CHANGELOG.md`.
