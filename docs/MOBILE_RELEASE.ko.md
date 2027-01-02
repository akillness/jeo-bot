# 모바일 및 데스크톱 릴리스 체크리스트

JeoBts의 4개 플랫폼 **macOS(`.pkg`)**, **Windows(`setup.exe`)**, **iOS(TestFlight / App Store)**, **Android(APK / AAB Play Store)** 단계별 릴리스 체크리스트입니다.

> [English](MOBILE_RELEASE.md) · 한국어

## 개요: 지금 가능한 것 vs 계정 활성화 후 열리는 것

Apple Developer 및 Google Play 개발자 계정은 활성화까지 시간이 걸립니다. JeoBts는 서명 인증서 없이도 모든 플랫폼에서 **비서명(unsigned) 경로**로 미리 검증할 수 있도록 구성되어 있습니다.

| 플랫폼 | 산출물 | 지금 가능 (비서명) | 개발자 계정 활성화 후 |
| --- | --- | --- | --- |
| **macOS** | `dist/jeobts-macos.pkg` (arm64 + x64) | `.github/workflows/npm-publish.yml` (`dry_run: true`, 또는 Apple 시크릿 없이 태그 푸시) | Developer ID 서명 + 공증(`notarytool`) + 스테이플링 |
| **Windows** | `dist/jeobts-windows-setup.exe` (x64 + arm64) | `.github/workflows/npm-publish.yml` (`dry_run: true`, 또는 Windows 인증서 시크릿 없이 태그 푸시) | `packaging/windows/sign.ps1` 기반 Authenticode 서명 |
| **iOS** | 현재 PWA / 이후 `.ipa` | 홈 화면 PWA + 시뮬레이터 빌드(`CODE_SIGNING_ALLOWED=NO`) | Universal Links(`apple-app-site-association`) + TestFlight + App Store |
| **Android** | 현재 PWA / 이후 `.apk` / `.aab` | 홈 화면 PWA + `./gradlew assembleDebug` APK | Digital Asset Links(`assetlinks.json`) + 서명된 AAB + Google Play |

래퍼 템플릿과 보안 원칙은 [`mobile/README.md`](../mobile/README.md)를 참고하세요.

---

## 1. 공통 사전 점검

데스크톱 릴리스 또는 모바일 래퍼 버전을 올리기 전에 확인합니다:

1. `package.json`과 `Cargo.toml` 버전 동기화(패치 증가 시 `npm run bump:patch`).
2. 저장소 검증 통과 확인:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `node scripts/check-version.mjs`
   - `node scripts/check-rattle-parity.mjs`
   - `node scripts/check-package.mjs`
   - `npm test`
3. `.github/workflows/mobile-ci.yml`로 모바일 템플릿 및 PWA 매니페스트 유효성 통과 확인.
4. 시크릿, `.p12`, `.pfx`, `.jks`, `.env*`, `target/` 파일이 커밋되지 않았는지 확인.

---

## 2. macOS (`.pkg`)

워크플로: [`.github/workflows/npm-publish.yml`](../.github/workflows/npm-publish.yml) (`build-macos` 잡, `macos-15`).

### 비서명 빌드 (지금 가능)
1. **Actions → Publish npm package → Run workflow** 실행.
2. `ref`에 브랜치/태그를 지정하고 `dry_run: true` 유지.
3. `build-macos` 아티팩트 다운로드:
   - `jbs-darwin-arm64`
   - `jbs-darwin-x64`
   - `jeobts-macos.pkg` (`packaging/macos/build-pkg.sh`로 생성된 비서명 유니버설 설치 파일)
4. 로컬 설치 스모크 테스트:
   ```bash
   sudo installer -pkg dist/jeobts-macos.pkg -target /
   /usr/local/bin/jeobts --version
   arch -x86_64 /usr/local/bin/jbs --version
   ```

### 서명 및 공증 빌드 (Apple Developer 활성화 후)
1. **Developer ID Application** 및 **Developer ID Installer** 인증서를 발급해 비밀번호로 보호된 `.p12`로 내보냅니다.
2. GitHub Actions 시크릿 등록:
   - `MACOS_CERTIFICATES_P12` (base64 인코딩 `.p12`)
   - `MACOS_CERTIFICATES_PASSWORD`
   - `APPLE_ID`
   - `APPLE_TEAM_ID`
   - `APPLE_APP_PASSWORD` (`notarytool`용 앱 암호)
3. `vX.Y.Z` 태그 푸시(또는 해당 태그에서 `dry_run: false`로 실행).
4. `xcrun notarytool submit` 성공 및 `xcrun stapler staple dist/jeobts-macos.pkg` 완료 확인.
5. 다른 Mac에서 Gatekeeper 평가 확인:
   ```bash
   spctl --assess --type install -vv dist/jeobts-macos.pkg
   ```

---

## 3. Windows (`jeobts-windows-setup.exe`)

워크플로: [`.github/workflows/npm-publish.yml`](../.github/workflows/npm-publish.yml) (`build-windows` 잡, `windows-latest`).

### 비서명 빌드 (지금 가능)
1. **Actions → Publish npm package → Run workflow**에서 `dry_run: true`로 실행.
2. `build-windows` 아티팩트 다운로드:
   - `jbs-win32-x64.exe`
   - `jbs-win32-arm64.exe`
   - `jeobts-windows-setup.exe` (`packaging/windows/jeobts.iss` 기반 비서명 Inno Setup 설치 파일)
3. 무인 설치/제거 스모크 테스트(PowerShell):
   ```powershell
   Start-Process -Wait dist\jeobts-windows-setup.exe '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
   & "$env:LOCALAPPDATA\Programs\JeoBts\jbs.exe" --version
   Start-Process -Wait "$env:LOCALAPPDATA\Programs\JeoBts\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
   ```

### 서명 빌드 (Windows 코드 서명 인증서 활성화 후)
1. OV/EV 코드 서명 인증서를 `.pfx` 파일로 내보냅니다.
2. GitHub Actions 시크릿 등록:
   - `WINDOWS_CERTIFICATE_PFX` (base64 인코딩 `.pfx`)
   - `WINDOWS_CERTIFICATE_PASSWORD`
3. `vX.Y.Z` 태그 푸시. 워크플로가 바이너리 2개와 `jeobts-windows-setup.exe`에 `packaging/windows/sign.ps1`을 실행합니다.
4. Windows에서 서명 확인:
   ```powershell
   Get-AuthenticodeSignature dist\jeobts-windows-setup.exe
   ```

---

## 4. iOS (TestFlight / App Store)

### 지금 가능 (비서명 / Apple Developer 활성화 불필요)
1. **iPhone/iPad PWA**: Safari에서 JeoBts HTTPS/Tailnet URL 열기 → **공유 → 홈 화면에 추가**. `/manifest.webmanifest`(`display: standalone`) 및 `/sw.js`를 사용합니다.
2. **시뮬레이터 빌드 준비 점검**:
   - [`mobile/capacitor.config.json`](../mobile/capacitor.config.json)을 별도 Capacitor/WKWebView 래퍼 프로젝트에 복사하고 `server.url`을 본인 JeoBts HTTPS/Tailnet URL로 설정합니다.
   - 서명 없이 빌드:
     ```bash
     xcodebuild -workspace App.xcworkspace -scheme App -sdk iphonesimulator \
       -configuration Debug CODE_SIGNING_ALLOWED=NO build
     ```
   - 또는 [`.github/workflows/mobile-ci.yml`](../.github/workflows/mobile-ci.yml)을 `run_native_build_checks: true`로 수동 실행합니다.

### Apple Developer 활성화 후
1. 10자리 **Apple Team ID**를 확인하고 번들 ID `app.jeobts`(Associated Domains 활성화)를 등록합니다.
2. [`mobile/ios/apple-app-site-association.template`](../mobile/ios/apple-app-site-association.template) 작성:
   - `TEAM_ID.app.jeobts`를 `<YOUR_TEAM_ID>.app.jeobts`로 교체.
   - `https://<your-host>/.well-known/apple-app-site-association`에서 `Content-Type: application/json`으로 서빙(`.json` 확장자 없음, HTTPS 필수, 리다이렉트 불가).
3. App Store Connect에 앱(`app.jeobts`), 개인정보 처리방침, 스크린샷, 지원 URL을 등록합니다.
4. Xcode 또는 CI(App Store Connect API 키를 시크릿으로만 보관)에서 서명된 `.ipa`를 아카이브/업로드합니다.
5. **TestFlight 체크리스트**:
   - Wi-Fi/셀룰러 환경에서 페어링 코드 로그인 및 HTTPS/Tailnet 연결 확인.
   - 노치/세이프 영역(`viewport-fit=cover`), 키보드 리사이즈(`interactive-widget=resizes-content`), 라이트/다크 테마 확인.
   - Universal Links가 래퍼 앱으로 바로 열리는지 확인.
6. TestFlight 검증 완료 후 **App Store 심사**에 제출합니다.

---

## 5. Android (APK / AAB Play Store)

### 지금 가능 (비서명 / Google Play 활성화 불필요)
1. **Android PWA**: Chrome에서 JeoBts HTTPS/Tailnet URL 열기 → **앱 설치 / 홈 화면에 추가**. `/manifest.webmanifest`(`maskable` 512px 아이콘 포함) 및 `/sw.js`를 사용합니다.
2. **디버그 APK 빌드**:
   - [`mobile/capacitor.config.json`](../mobile/capacitor.config.json)을 별도 Capacitor/TWA 래퍼 프로젝트에 복사하고 `server.url`을 본인 JeoBts HTTPS/Tailnet URL로 설정합니다.
   - 비서명 디버그 APK 빌드:
     ```bash
     ./gradlew assembleDebug
     ```
   - `adb install -r app/build/outputs/apk/debug/app-debug.apk`로 기기 설치 테스트.
   - 또는 [`.github/workflows/mobile-ci.yml`](../.github/workflows/mobile-ci.yml)을 `run_native_build_checks: true`로 수동 실행합니다.

### Google Play Console 활성화 후
1. Google Play Console에 패키지 이름 `app.jeobts`로 앱을 생성합니다.
2. **Play App Signing**을 활성화하고 **앱 서명 키 인증서 SHA-256 지문**을 복사합니다.
3. [`mobile/android/assetlinks.json.template`](../mobile/android/assetlinks.json.template) 작성:
   - `REPLACE_WITH_UPPERCASE_COLON_SEPARATED_SHA256_FINGERPRINT`를 실제 지문으로 교체.
   - `https://<your-host>/.well-known/assetlinks.json`에서 `Content-Type: application/json`으로 서빙.
4. 업로드용 키스토어 생성(오프라인 안전 백업 필수, `.jks`/`.keystore`는 절대 커밋 금지).
5. 서명된 **AAB** 빌드:
   ```bash
   ./gradlew bundleRelease
   ```
6. 트랙 순서대로 업로드 및 검증:
   - **내부 테스트**: 로그인, 페어링 코드, 백그라운드 복귀, 뒤로 가기 동작 확인.
   - **비공개 테스트**: 테스터 그룹 운영(신규 개인 계정의 경우 최신 Google Play 정책 기준 확인).
   - **프로덕션**: 데이터 보안 설문, 콘텐츠 등급, 스크린샷 완료 후 단계적 출시(예: 10% → 50% → 100%).

---

## 6. 릴리스 후 확인

- 데스크톱: GitHub 릴리스 에셋의 `SHA256SUMS` 일치 여부 및 `npm view jeobts version` 확인.
- 모바일: `https://<your-host>/.well-known/assetlinks.json` 및 `/.well-known/apple-app-site-association`이 HTTP `200`과 `Content-Type: application/json`으로 응답하는지 확인.
- `CHANGELOG.md`에 릴리스 노트와 플랫폼별 알려진 이슈를 기록합니다.
