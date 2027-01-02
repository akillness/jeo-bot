# JeoBts Mobile & Desktop Packaging Prep

Thin-wrapper and verification templates for shipping JeoBts across **macOS, Windows, iOS, and Android**.

Everything in this directory works **without store signing certificates** so you can validate PWA installation, deep-link configuration, and wrapper builds while Apple Developer and Google Play developer accounts are activating.

> Full 4-platform release checklist:
> - English: [`docs/MOBILE_RELEASE.md`](../docs/MOBILE_RELEASE.md)
> - Korean: [`docs/MOBILE_RELEASE.ko.md`](../docs/MOBILE_RELEASE.ko.md)

## Platform readiness matrix

| Platform | Works **today (unsigned)** | Unlocks **after developer account activation** |
| --- | --- | --- |
| **macOS** | Unsigned universal `.pkg` (`dist/jeobts-macos.pkg`, arm64 + x64) via `.github/workflows/npm-publish.yml` (`dry_run: true` or tag push without Apple secrets) | `Developer ID Application` + `Developer ID Installer` signing, `xcrun notarytool` notarization, and stapling |
| **Windows** | Unsigned Inno Setup installer (`dist/jeobts-windows-setup.exe`, x64 + arm64) via `.github/workflows/npm-publish.yml` | EV/OV Authenticode signing via `packaging/windows/sign.ps1` (`WINDOWS_CERTIFICATE_PFX` + `WINDOWS_CERTIFICATE_PASSWORD`) |
| **iOS** | Home-screen **PWA** (`/manifest.webmanifest` + `/sw.js`), WKWebView/Capacitor simulator build with `CODE_SIGNING_ALLOWED=NO` | Apple Team ID in `apple-app-site-association`, signed `.ipa`, TestFlight internal/external beta, App Store release |
| **Android** | Installable **PWA** (`/manifest.webmanifest` + `/sw.js`), unsigned debug APK (`./gradlew assembleDebug`) template for local/CI smoke tests | Play App Signing SHA-256 fingerprint in `assetlinks.json`, signed **AAB** (Android App Bundle), Internal/Closed/Production tracks on Google Play |

## Files in this directory

| Path | Purpose |
| --- | --- |
| [`capacitor.config.json`](capacitor.config.json) | Thin remote-host wrapper config (Capacitor / WKWebView / WebView). Point `server.url` at your own JeoBts HTTPS or Tailnet (`*.ts.net`) URL. No secrets or tokens are embedded. |
| [`android/assetlinks.json.template`](android/assetlinks.json.template) | Digital Asset Links template for Android App Links / TWA. Serve at `https://<your-host>/.well-known/assetlinks.json` after replacing the SHA-256 fingerprint. |
| [`ios/apple-app-site-association.template`](ios/apple-app-site-association.template) | Universal Links & Web Credentials template for iOS. Serve at `https://<your-host>/.well-known/apple-app-site-association` (`application/json`, no `.json` extension) after replacing `TEAM_ID`. |

## Security notes

- `crates/jeo-bot-orch/src/ui/static_assets.rs` keeps a **strict static allow-list**. Placeholder templates in `mobile/` are intentionally **not** embedded or served publicly by `jbs`.
- When you have real values (SHA-256 fingerprint or Apple Team ID), serve them from your HTTPS reverse proxy or TLS terminator at `/.well-known/assetlinks.json` and `/.well-known/apple-app-site-association`.
- Never put JeoBts access tokens, pairing codes, signing certificates (`.p12`, `.pfx`, `.jks`), or API keys in `capacitor.config.json` or Git.

## Using Capacitor locally (optional)

This repository intentionally does **not** commit `node_modules/`, generated `ios/`/`android/` native projects, or signing material. To generate a local thin-wrapper shell pointing at your running JeoBts server:

```bash
# In a separate scratch directory (outside this repo):
npm init -y
npm install @capacitor/core @capacitor/cli @capacitor/android @capacitor/ios
cp /path/to/jeo-bot/mobile/capacitor.config.json ./capacitor.config.json
# Edit server.url to your HTTPS / Tailnet JeoBts URL (never commit secrets)
npx cap add android
npx cap add ios

# Signing-free verification builds:
# Android debug APK
(cd android && ./gradlew assembleDebug)
# iOS simulator build (no signing certificate needed)
xcodebuild -workspace ios/App/App.xcworkspace -scheme App -sdk iphonesimulator \
  -configuration Debug CODE_SIGNING_ALLOWED=NO build
```

## CI workflow

See [`.github/workflows/mobile-ci.yml`](../.github/workflows/mobile-ci.yml):
- Validates `manifest.webmanifest`, `capacitor.config.json`, `assetlinks.json.template`, and `apple-app-site-association.template` on every PR touching `mobile/`, `docs/MOBILE_RELEASE*.md`, or `crates/jeo-bot-orch/assets/manifest.webmanifest`.
- Provides signing-free `workflow_dispatch` readiness jobs for Android debug APK and iOS simulator builds once native wrapper projects are added.
