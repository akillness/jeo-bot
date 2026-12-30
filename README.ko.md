<p align="center">
  <img src="./docs/assets/brand-hero.webp" alt="청동 기어와 검증 방패가 놓인 3-영역 커맨드 콘솔에서 봉제 동반자 봇들을 오케스트레이션하는 jeo-bot 붉은 가재 코딩 마법사 마스코트" width="100%" />
</p>

<h1 align="center">jeo-bot</h1>

<p align="center">
  <strong>Rust SuperAgent 비서 봇 프레임워크 + Rattle 검증 정책 코어 + 얇은 Bun/npm CLI</strong>
</p>

<p align="center">
  <a href="./README.md">English</a> · <a href="./README.ko.md">한국어</a>
</p>

<p align="center">
  <a href="#설치">설치</a> · <a href="#빠른-실행-가이드">빠른 실행 가이드</a> · <a href="#실동작-웹-대시보드-및-자가진화-워크플로우">실동작 웹 대시보드</a> · <a href="#명령어-요약">명령어 요약</a> · <a href="#아키텍처-및-기능">아키텍처 및 기능</a> · <a href="#검증-벤치마크">검증 벤치마크</a> · <a href="#문서">문서</a>
</p>

<p align="center">
  <img src="./docs/assets/brand-character.webp" alt="홀로그램 체크리스트와 봉제 동반자 봇들 곁에서 검증 방패-기어 문장을 들고 있는 jeo-bot 붉은 가재 코딩 마법사 마스코트" width="320" />
</p>

> **이미지 안내**: 상단의 히어로 배너와 마스코트 이미지는 JEO 붉은 가재 코딩 마법사 아이덴티티에 맞춘 `jeo-bot` 브랜드 캐릭터 일러스트이며, 아래의 모든 웹 대시보드·CLI 스크린샷은 실제 실행 화면 캡처입니다.

`jeo-bot`은 [`jeo-code`](https://github.com/akillness/jeo-code)의 도메인 구조를 미러링하면서 전체 런타임을 **zero-`unsafe` Rust 2021**(MSRV `1.87`)으로 재설계한 비서 봇 프레임워크입니다. 경량 SQLite WAL + FTS5 3계층 메모리 저장소(`state.db` v5 + 분리된 `kg.db` v1), `ureq` + `rustls` 기반 스마트 LLM 라우터(로컬 `claude-cli` 포함), 텍스트 전용 OpenAI/Anthropic 호환 프록시(`jeo-bot serve`), 내장 Orca 스타일 3-영역 웹 대시보드(`jeo-bot ui` / `jeo-bot serve --ui`), `ratatui` 터미널 UI, 멀티 봇 룸, Discord/Slack 채널, 스코프 제한 MCP stdio 전송, JEV System-1 라우팅·RTK·옵트인 CUA, 독립 실행 네이티브 오케스트레이션(`tmux` → `headless`), 그리고 얇은 크로스플랫폼 Bun/npm 런처(`jeo-bot` / `jb`)를 제공합니다.

## 설치

### 1. Bun (권장 / 빠름)

**`postinstall` 스크립트가 없고 `--trust` / `trustedDependencies` 설정 없이** 바로 설치되며, `jeo-bot`과 짧은 별칭 `jb`를 모두 등록합니다.

```bash
# 전역 설치 (`jeo-bot` 및 `jb` 등록)
bun add -g jeo-bot

# 전역 설치 없이 바로 실행
bunx jeo-bot --version
bunx --bun jeo-bot setup

# 업데이트 / 삭제
bun update -g jeo-bot
bun remove -g jeo-bot
```

> **`node`가 `PATH`에 없는 Bun 전용 환경**: `bunx --bun jeo-bot ...` 또는 `bun ~/.bun/bin/jeo-bot ...` 형식으로 실행하면 Bun 런타임으로 직접 구동됩니다.

### 2. npm (Node.js `>= 20`)

```bash
npm install -g jeo-bot

# 또는 전역 설치 없이 실행
npx -y jeo-bot setup
```

### 3. 사전 빌드 단독 바이너리 (GitHub Releases)

`jeo-bot` `v0.4.0`은 보안상 **`postinstall` 훅과 미검증 자동 다운로드를 포함하지 않습니다**. 새 머신에서는 [GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest)에서 OS/아키텍처에 맞는 바이너리(`jeo-bot-darwin-arm64`, `jeo-bot-darwin-x64`, `jeo-bot-linux-x64`, `jeo-bot-win32-x64.exe`)를 내려받아 SHA-256 해시를 대조한 뒤 `~/.jeo-bot/bin/`에 두세요(Bun/Node 없이 단독 바이너리로도 직접 실행할 수 있습니다).

```bash
# macOS (Apple Silicon)
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-darwin-arm64" \
  -o ~/.jeo-bot/bin/jeo-bot
shasum -a 256 ~/.jeo-bot/bin/jeo-bot
chmod +x ~/.jeo-bot/bin/jeo-bot

# macOS (Intel)
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-darwin-x64" \
  -o ~/.jeo-bot/bin/jeo-bot
shasum -a 256 ~/.jeo-bot/bin/jeo-bot
chmod +x ~/.jeo-bot/bin/jeo-bot

# Linux (x64)
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-linux-x64" \
  -o ~/.jeo-bot/bin/jeo-bot
sha256sum ~/.jeo-bot/bin/jeo-bot
chmod +x ~/.jeo-bot/bin/jeo-bot
```

```powershell
# Windows (x64 PowerShell)
New-Item -ItemType Directory -Force "$HOME\.jeo-bot\bin" | Out-Null
Invoke-WebRequest "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-win32-x64.exe" `
  -OutFile "$HOME\.jeo-bot\bin\jeo-bot.exe"
Get-FileHash "$HOME\.jeo-bot\bin\jeo-bot.exe" -Algorithm SHA256
```

### 4. 소스 빌드 (Cargo, Rust `>= 1.87`)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot

# ~/.cargo/bin 에 `jeo-bot` 직접 설치
cargo install --path crates/jeo-bot-cli

# 또는 릴리스 바이너리 빌드 (`bin/jeo-bot.mjs`가 자동 탐색)
cargo build --release --bin jeo-bot
```

### 바이너리 캐시, `JEO_BOT_BIN` 지정 및 상태 확인

얇은 Bun/npm 런처(`bin/jeo-bot.mjs`, `fs.realpathSync`로 심볼릭 링크 해석)는 아래 순서로 네이티브 바이너리를 찾습니다.

1. `JEO_BOT_BIN` (직접 경로 지정)
2. `$JEO_BOT_HOME/bin/`
3. 패키지 `dist/` 디렉터리
4. `~/.jeo-bot/bin/`
5. `target/release/`, `target/debug/`

바이너리가 없으면 OS별 SHA-256 검증 다운로드 안내와 함께 종료 코드 `1`을 반환합니다. 설치 상태 확인:

```bash
jeo-bot --version
jeo-bot doctor          # 또는: jb doctor
```

---

## 빠른 실행 가이드

> **버전 안내 (`main` / `release/v0.4.0` vs 배포된 npm `v0.3.0`)**: `ui`, `serve --ui`, `tui`, `tasks`, `evolve`, `mcp call`, `account`, `auth`, `code`, `--thinking`, `--plain`은 `main` 및 `release/v0.4.0`에 있으며(`--version` 출력 `jeo-bot v0.4.0`, [설치](#설치) 4번 소스 빌드 필요), 배포된 npm 레지스트리 패키지(`bunx jeo-bot` / `npx jeo-bot`) 및 GitHub Release 사전 빌드 바이너리는 `v0.4.0` GitHub Release / npm 배포 전까지 `v0.3.0`을 제공합니다.

### 1단계 — 가이드 설정 및 진단 (`jeo-bot setup` / `jeo-bot doctor`)

```bash
# 대화형 마법사 (로그인된 agy/claude/codex/jeo CLI 에이전트, Orca 계정, API 키 환경 변수 유무 자동 감지; CLI 로그인만으로 API 키 없이 설정 가능, 값 미출력)
jeo-bot setup

# 비대화형 설정 + 기본 `router` 기반 `secretary` 봇 생성
# 반드시 프로젝트 디렉터리에서 실행하거나 --workspace <dir>를 지정하세요 ($HOME에서 실행 금지)
jeo-bot setup --non-interactive --yes --default-bot secretary

# 파일 쓰기 없이 미리보기
jeo-bot setup --non-interactive --dry-run --json

# 홈 디렉터리, SQLite WAL DB, 라우터 라우트, Claude CLI 로그인, 오케스트레이션, 정책 미러 점검
jeo-bot doctor
jeo-bot doctor --json
```

> `jeo-bot setup`은 `--yes` / `--non-interactive`(또는 `--dry-run`) 없이 파이프 입력으로 실행할 수 없으며, 기존 `router.json`을 덮어쓰려면 `--force`가 필요합니다. **`setup --default-bot ...`은 `$HOME`이 아닌 프로젝트 디렉터리에서 실행하거나 `--workspace <dir>`를 지정하세요**: `$HOME`에는 `~/.jeo-bot`이 포함되어 있어 `router.json`이 먼저 생성된 뒤 `overlaps protected config root` 오류로 중간 실패합니다(재시도 시 `--force` 필요).

![jeo-bot CLI 워크플로우 합성 이미지: bde35cd7 실제 출력(version, doctor, tasks list, evolve status, cua-status, policy verify)](./docs/assets/cli-tui-workflow.png)

*격리된 합성 `JEO_BOT_HOME`에서 `bde35cd7` 바이너리의 실제 stdout으로 렌더링한 스타일 합성 이미지입니다(홈 경로를 `~/.jeo-bot`으로 축약 표기; 원본 터미널/TUI 스크린샷 아님): `doctor`, `tasks list`, `evolve status`, `evolve cua-status`, `policy verify`(macOS `arm64` 환경에서 `rattleCompilerExecuted: false`를 정직하게 보고).*

### 2단계 — 일상 대화, 전체 TUI 및 다중 태스크 큐 (`jeo-bot`, `tui`, `chat`, `ask`)

지원 프로바이더: `mock`(오프라인 `--dry-run`), `router`(자동 라우팅 및 서킷 브레이커 폴백), OAuth CLI 에이전트 **`agy-cli`**, **`claude-cli`**, **`codex-cli`**, **`jeo-cli`**(+ 확장 `gemini-cli`, `opencode-cli` [코딩 전용], `pi-cli`), API 프로바이더 `openai`, `anthropic`, `gemini`, `openrouter`(`0600` `~/.jeo-bot/credentials.json` 볼트 또는 환경 변수), 로컬 `ollama`(`OLLAMA_HOST`, 루프백 전용). `jeo-bot setup`과 `jeo-bot router init`에는 하드코딩된 `claude-cli` 기본값이 없습니다. `--providers` 생략 시 준비된 모든 OAuth·API/로컬 프로바이더를 자동 감지하며, 하나도 없으면 `jeo-bot auth login <agent>`와 `jeo-bot provider set <provider> ...` 양쪽 안내를 출력합니다.

### 통합 OAuth + API 프로바이더 (`jeo-bot provider`, `0600` `credentials.json`)

API 프로바이더 키는 `router.json`, `bot.json`, `state.db`, `kg.db`와 완전히 분리된 `0600` `$JEO_BOT_HOME/credentials.json` 볼트에 원자적으로 저장됩니다(명령행 argv의 평문 키 전달은 즉시 거부되며 CLI/API/SSE/로그 응답에 키 원문이 절대 노출되지 않습니다). 런타임 API 키 우선순위는 **(1) 명시적 `route.api_key_env` 환경 변수 → (2) `credentials.json` 저장 키 → (3) 기본 환경 변수(`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENROUTER_API_KEY`)**입니다.

```bash
# 모든 OAuth + API/로컬 프로바이더 및 사용 가능 모델 조회
jeo-bot provider list [--json]
jeo-bot provider models [provider] [--all] [--json]

# stdin(또는 대화형 마스킹 TTY 프롬프트) 또는 환경 변수 이름으로 API 프로바이더 설정
printf '%s\n' "$OPENAI_KEY" | jeo-bot provider set openai --model gpt-4.1 --api-key-stdin --sync-router
jeo-bot provider set anthropic --model claude-sonnet-4-6 --api-key-env ANTHROPIC_API_KEY --sync-router
jeo-bot provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router

# 준비된 모든 OAuth 또는 API/로컬 프로바이더·모델을 기본 라우트나 봇에 지정
jeo-bot provider select openai --model gpt-4.1
jeo-bot provider select agy-cli --bot secretary
jeo-bot provider unset openai --sync-router
```

### 에이전트 로그인 · 모델 라우터 (`jeo-bot account`, `jeo-bot auth` / `agents` 및 `jeo-bot code`)

`jeo-bot`은 각 도구의 공식 CLI 명령만 사용해 로그인 상태를 감지하며(토큰/키체인/비공개 파일 스크래핑 없음), `$JEO_BOT_HOME/accounts/<agent>/<id>/`(`0700` 디렉터리, `0600` 비비밀 `accounts.json`) 아래 **멀티 프로바이더·멀티 계정 격리 프로필**(`jeo` 업스트림 `anthropic|openai|gemini|antigravity|ollama` 포함)을 네이티브로 지원합니다. 또한 선택적으로 Orca의 공식 `orca account` CLI를 연동합니다. 참고: **`jeo-bot` 관리 계정은 직접 CLI 대화·코딩 실행에 즉시 적용되며(`applies_to_direct_cli: true`), `orca account select`는 Orca 실행에만 적용됩니다(`orca_selection_applies_to_direct_cli: false`).**

```bash
# CLI 프로바이더별 격리 관리 계정 추가/조회/전환/삭제 (jeo 멀티 프로바이더 로그인 포함)
jeo-bot account add --agent claude --label work --select
jeo-bot account add --agent jeo --provider anthropic --label work-claude --select
jeo-bot account list
jeo-bot account select --agent claude --account work
jeo-bot account rm --agent claude --account work --confirm-owner

# 봇 또는 단일 명령에 관리 계정 고정
jeo-bot create coder --agent codex --role coding --account work --coding-workspace "$PWD"
jeo-bot ask secretary "우선순위 요약" --agent claude --account work
jeo-bot code "parser 단위 테스트 추가" --agent jeo --account work-claude --workspace "$PWD" --dry-run

# 로그인 상태, Orca 호스트 계정, 탐색됨(Discovered) vs 카탈로그(Catalog) 모델 확인 (별칭: `jeo-bot agents`)
jeo-bot auth status
jeo-bot auth models --all
jeo-bot auth login claude
jeo-bot auth select --agent agy --model gemini-4-neon-high --role both
jeo-bot auth sync-router
jeo-bot auth logout codex

# 워크스페이스 제한 코딩 에이전트 실행 (드라이런 미리보기 후 --confirm-owner 승인 실행)
jeo-bot code "parser 단위 테스트 추가" --workspace "$PWD" --dry-run
jeo-bot code "parser 단위 테스트 추가" --agent agy --workspace "$PWD" --confirm-owner
```

```bash
# 오프라인 드라이런 (API 키/로그인 불필요)
jeo-bot ask secretary "오늘 우선순위를 요약해줘" --dry-run

# 스마트 라우터 프로파일 실행 (`default|fast|coding|reasoning|cheap|local`)
jeo-bot ask secretary "이 Rust 에러 처리 코드를 리팩터링해줘" --provider router --profile coding

# 로컬 Claude Code CLI 로그인 계정 실행 (토큰 복사 없음, 격리된 자식 환경)
claude auth status
jeo-bot ask secretary "한 줄로 자기소개하고 2+3=?" --provider claude-cli

# API 키 또는 로컬 Ollama 실행
jeo-bot ask secretary "안녕하세요" --provider openai --model gpt-4o-mini
jeo-bot ask secretary "안녕하세요" --provider anthropic
jeo-bot ask secretary "안녕하세요" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jeo-bot ask secretary "안녕하세요" --provider ollama

# 대화형 TTY에서 전체 ratatui TUI 실행 (비-TTY 또는 --plain 시 자동 plain REPL 폴백)
# 단축키: Ctrl+M (모드/모델), Ctrl+T (ThinkingLevel), Tab (포커스/자동완성), x (작업 취소)
jeo-bot
jeo-bot tui --bot secretary

# 향상된 plain 비서 REPL (봇별 대화 유지, `/new`로 새 스레드 초기화)
jeo-bot chat --bot secretary --live --provider router

# 헤드리스 SQLite v5 다중 태스크 큐 (`task_fsm`, MAX_CONCURRENT_TASKS = 4, 원자적 NeedsConfirm)
jeo-bot tasks submit secretary "릴리스 노트를 요약해줘" --thinking high --require-confirm
jeo-bot tasks list
jeo-bot tasks confirm <task-id> 1   # 1부터 시작: [1] = Proceed, Web UI 버튼 및 TUI /confirm과 동일
jeo-bot tasks cancel <task-id>
```

> `ThinkingLevel` 우선순위는 **`session > bot > global`**(`--thinking` / `/thinking` / `Ctrl+T` > `bot.json` > `router.json`)이며, `bot.json` 설정은 자동/JEV 선택 수준의 상한으로만 동작합니다. 상세 안내: **[`docs/TUI.ko.md`](./docs/TUI.ko.md)**(영문: **[`docs/TUI.md`](./docs/TUI.md)**).

### 3단계 — OpenAI / Anthropic 호환 프록시 (`jeo-bot serve`)

루프백 데몬 및 텍스트 전용 호환 채팅 프록시(`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`, `/healthz`)를 실행합니다.

```bash
jeo-bot serve --host 127.0.0.1 --port 7878
```

다른 터미널에서:

```bash
export JEO_BOT_TOKEN="$(cat ~/.jeo-bot/daemon.token)"

# OpenAI 호환 채팅 완성
curl -fsS http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:coding","messages":[{"role":"user","content":"Rust의 Result를 간단히 설명해줘"}]}'

# Anthropic 호환 메시지
curl -fsS http://127.0.0.1:7878/v1/messages \
  -H "x-api-key: $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:reasoning","max_tokens":512,"messages":[{"role":"user","content":"WAL과 rollback journal을 비교해줘"}]}'

# SDK base URL 환경 변수
export OPENAI_BASE_URL=http://127.0.0.1:7878/v1
export OPENAI_API_KEY="$JEO_BOT_TOKEN"
export ANTHROPIC_BASE_URL=http://127.0.0.1:7878
export ANTHROPIC_API_KEY="$JEO_BOT_TOKEN"
```

> 텍스트 전용 프록시: `tools`, `functions`, 비텍스트 블록 요청은 HTTP `400`(`unsupported_feature`)으로 fail-closed 됩니다. 프로파일, 서킷 브레이커, SSE 스트리밍 및 폴백 상세는 **[`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)**(영문: **[`docs/ROUTER.md`](./docs/ROUTER.md)**)를 참고하세요.

### 4단계 — 멀티 봇 룸 및 3계층 메모리

```bash
# 읽기 전용 봇 추가 및 멀티 봇 룸 생성
jeo-bot create Reviewer --slug reviewer --workspace "$PWD" --access readonly --provider router
ROOM_ID=$(jeo-bot room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# NO_REPLY 무음 억제를 포함한 @mention 핸드오프 드라이런
jeo-bot room post "$ROOM_ID" "체크리스트 초안 @secretary" \
  --dry-run --mock-reply "secretary=검토 @reviewer" --mock-reply "reviewer=NO_REPLY"

# 시퀀스 펜스 중단
jeo-bot room stop "$ROOM_ID"

# 3계층 메모리 (Core MEMORY.md / Recall FTS5 / Archival + 14일 SHA-256 삭제 가드)
jeo-bot memory add secretary "간결한 아침 브리핑 선호" --tags schedule
jeo-bot memory search 브리핑 --bot secretary
jeo-bot memory stats secretary
jeo-bot memory compact secretary --keep 20
jeo-bot memory forget <memory-id>
```

### 5단계 — Discord & Slack 채널

**환경 변수 이름만** 저장합니다(평문 토큰·웹훅 URL 저장 금지). 상세 설정, SSRF 호스트 핀닝, HMAC-SHA256 / Ed25519 서명 검증 HTTP 인그레스 및 폴링 가이드는 **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)**(영문: **[`docs/CHANNELS.md`](./docs/CHANNELS.md)**)를 참고하세요.

```bash
jeo-bot channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jeo-bot channel listen ops-slack --once --interval-secs 5 --dry-run
```

### 6단계 — 스코프 제한 MCP 도구 및 최종 점검

```bash
# 봇별 허용된 MCP stdio 도구 목록 조회, 검증, 정책 게이트 기반 호출 (옵션으로 JEV P0 gate-tool 적용)
jeo-bot mcp list secretary
jeo-bot mcp check secretary
jeo-bot mcp call secretary <server> <tool> --args-json '{}'
# 민감 도구의 명시적 HITL 승인이 필요할 때 --confirm-owner 추가

# 상태 진단, 라우터 서킷 브레이커, 순수 Rust 정책 미러 점검
jeo-bot doctor --json
jeo-bot router status
jeo-bot policy verify
```

---

## 실동작 웹 대시보드 및 자가진화 워크플로우

### 로컬 내장 웹 대시보드 (`jeo-bot ui`)

빌드 단계 없이 `jeo-bot` 바이너리에 내장된 루프백 전용 웹 대시보드를 실행합니다(`include_str!`, 외부 CDN·폰트 없음; `jeo-bot tui` 및 `jeo-bot tasks`와 SQLite WAL `state.db` v5를 공유하며 `kg.db` v1과 분리됩니다).

```bash
# 기본 루프백 바인드(127.0.0.1:4789) 및 stderr로 1회성 CSPRNG 토큰 출력
jeo-bot ui

# 특정 봇 고정 및 환경 변수 토큰 사용 (`--dry-run` / `--no-executor` 선택 지원)
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jeo-bot ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# 백그라운드 TaskExecutor 없이 데몬/프록시(기본 http://127.0.0.1:7878/)에서 대시보드 활성화
jeo-bot serve --ui
```

브라우저에서 단독 `jeo-bot ui`는 `http://127.0.0.1:4789/`(`jeo-bot serve --ui`는 `http://127.0.0.1:7878/`)에 접속해 토큰을 `HttpOnly; SameSite=Strict` `jeo_ui_session` 쿠키로 교환합니다(`localStorage` 미저장, 모든 변경 `POST /api/ui/*`에 `X-Jeo-Csrf-Token` 필수).

**Orca 스타일 3-영역 글래스 셸**은 모노그램 **봇 스위처**, **그룹별 6개 사이드바 메뉴**(입력창 외 숫자키 `1`–`6` 단축키 지원, `Esc`로 드로어/확인창 닫기), **승인 대기(Needs you)** 바로가기 배지 및 실시간 SSE 배지(`/api/ui/events?bot=<slug>`)가 있는 상단 바, 슬라이드 **작업 상세 인스펙터**로 구성됩니다.

- **워크스페이스**: **대화** (`1`), **작업·확인함** (`2`)
- **자가진화 · JEV**: **스킬 승인** (`3`), **지식·온톨로지** (`4`), **JEV 라우팅·압축** (`5`), **브라우저·CUA** (`6`)

모든 승인 버튼은 CLI `tasks confirm <id> 1` 및 TUI `/confirm`과 동일한 **1부터 시작하는 라벨(`[1]`/`[2]`/`[3]`)**을 표시하며 REST `choice_index`는 0-based입니다. 좌측 사이드바 하단에서 **EN/KO** 및 **다크/라이트**를 즉시 전환할 수 있습니다.

> **캡처 안내**: 아래 웹 UI 스크린샷은 격리된 임시 홈의 100% 합성 멀티 봇 데이터와 로컬 `qev-gateway` 실시간 텔레메트리를 사용해 `main`(`bde35cd7`) 바이너리에서 직접 캡처했습니다(시크릿·실제 토큰·개인 경로 없음).

![jeo-bot 실동작 웹 대시보드 — 봇 스위처, 그룹별 6개 메뉴 사이드바, 승인 대기 배너 및 대화 스레드를 갖춘 Orca 3-영역 다크 글래스 셸](./docs/assets/ui-chat-dark.png)

*대화 워크스페이스 (`1440×900`, 다크, EN): 모노그램 봇 스위처, 그룹별 6개 사이드바 메뉴, 승인 대기(Needs you) 바로가기 배지 및 실시간 대화 스레드를 갖춘 Orca 스타일 3-영역 다크 글래스 셸.*

![jeo-bot 작업·확인함 화면: 1-based HITL 승인 버튼과 슬라이드 작업 상세 인스펙터](./docs/assets/ui-tasks-hitl-dark.png)

*작업·확인함 + 작업 상세 인스펙터 (`1440×900`, 다크, EN): `#4 NEEDS CONFIRM` 메타데이터(`router:default -> mock/mock-v1`, `medium`, `PARENT TASK #3`), `[1] Proceed` / `[2] Preview diff first` / `[3] Cancel`, 프롬프트 상세.*

<p align="center">
  <img src="./docs/assets/ui-mobile-ko.png" alt="jeo-bot Web UI 모바일 반응형 한국어 다크 모드 화면" width="320" />
</p>

*모바일 반응형 웹 대시보드 (`390×844` @2x, 다크, KO): 가로 스크롤 없음, 슬라이드 드로어 내비게이션, 잘림 없는 `[1]`/`[2]`/`[3]` 승인 버튼 및 한국어 입력창(`이전 턴에서 이어감 #3`).*

### 자가진화 · JEV 제어 뷰 (`jeo-bot evolve`)

CLI 또는 좌측 사이드바 전용 뷰(`3`–`6`)에서 스킬 HITL 승격/격리, `kg.db` 온톨로지 드리프트 및 Ring-16 스냅샷, JEV 라우팅 추적·RTK 압축 절감량, 옵트인 CUA 정책 게이트를 통합 관리합니다.

```bash
# 통합 현황 및 CUA 게이트 상태 조회
jeo-bot evolve status --bot secretary
jeo-bot evolve cua-status --bot secretary

# 스킬 HITL 승인/은퇴 (`--confirm-owner` 필수, 디스크 SHA-256 일치 검증)
jeo-bot evolve skill list --bot secretary
jeo-bot evolve skill approve secretary release-brief --confirm-owner
jeo-bot evolve skill quarantine secretary legacy-notes --reason "superseded by release-brief"
jeo-bot evolve skill restore secretary --batch <batch-id>

# 온톨로지 드리프트 조회 및 원자적 Ring-16 롤백
jeo-bot evolve kg ontology secretary
jeo-bot evolve kg rollback secretary --version 1

# 선택적 JEV System-1 상태 및 섀도우 비교 리포트
jeo-bot evolve jev status
jeo-bot evolve jev shadow-report
```

![jeo-bot 스킬 승인 화면 다크 모드: SHA-256 검증 기반 HITL 승인 카드 및 격리 스킬 복원](./docs/assets/ui-skills-hitl-dark.png)

*스킬 승인 (`1440×900`, 다크, EN): `release-brief` 소유자 HITL 승인 카드(`D3 Stage-2 100.0% (10000 bps)`, `Rubric 94.0%`, `+620 bps`, `PASS`, 디스크 일치 `SHA-256`/영수증 배지, `Approve`/`Reject`/`Defer`) 및 격리 스킬 `legacy-notes` 복원 카드.*

![jeo-bot JEV 라우팅·압축 화면 한국어 라이트 모드](./docs/assets/ui-jev-routing-ko-light.png)

*JEV 라우팅·압축 (`1440×900`, 라이트, KO): 로컬 `qev-gateway`(`qev-0.8b-text-Q8_0`) 실시간 `ADVISORY` 모드, RTK 절감(`48.8 KiB` / `~12,500` 추정 토큰 / `80%`), 유휴 P2 평가(`3 완료`), 줄바꿈 없는 서킷 브레이커 배지(`local_qev_gateway: closed`, `offline_fallback: closed`), 실시간 라우팅 결정(`132ms`–`233ms`) 및 `Receipt v2` 감사.*

![jeo-bot 지식·온톨로지 화면 다크 모드: kg.db 용량 및 Ring-16 스냅샷](./docs/assets/ui-ontology-dark.png)

*지식·온톨로지 (`1440×900`, 다크, EN): 타입 `5`(`+1 cand`), 술어 `4`, 엔티티 `15`, 엣지 `9`, 드리프트 `0.085`(임계치 `0.25`), `kg.db` 용량(`344.1 KiB / 256.00 MiB`), 불변성 위반 `0`건, 인라인 2단계 `Rollback` 확인이 적용된 Ring-16 스냅샷.*

![jeo-bot 브라우저·CUA 화면 다크 모드: 기본 비활성 fail-closed 안전 모델 및 Receipt v2 100% 커버리지](./docs/assets/ui-cua-gate-dark.png)

*브라우저·CUA (`1440×900`, 다크, EN): `DISABLED (Opt-in Required)` 기본 비활성 히어로(`cua.enabled = false`), 가드레일(`30/min · steps 16 · repeat 3`), `Receipt v2` 커버리지 `100%`(`2/2`), 최근 `opt_in BLOCKED` 거부 로그.*

> **보안 및 정직성 고지**: 브라우저 / CUA 실행은 **기본 비활성**(`~/.jeo-bot/jev.json`의 `cua.enabled = false`)이며 **외부 OS GUI 드라이버나 OS GUI 주입 기능은 아직 포함되어 있지 않습니다** — fail-closed 정책/위험/`Receipt v2` 게이트 파이프라인(`jeo-bot evolve cua-eval` 및 `/rpc` `cua.evaluate`)만 연결되어 있습니다. 실제 Rattle/AnTT 형식 증명 컴파일은 x86-64 Linux + Bazel 환경에서만 가능합니다(`macOS arm64`에서는 `rattleCompilerExecuted: false`).

상세 문서: **[`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)**(영문: **[`docs/WEB_UI.md`](./docs/WEB_UI.md)**), **[`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md)**(영문: **[`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)**).

---

## 명령어 요약

모든 명령어는 `jeo-bot` 또는 짧은 별칭 `jb`로 동일하게 실행할 수 있습니다.

| 명령어 | 역할 |
|---|---|
| `jeo-bot auth\|agents status\|login\|logout\|models\|select\|sync-router\|capabilities` | 18개 CLI/ACP 에이전트(핵심 7종 + ACP 11종: `grok`, `cursor`, `copilot`, `kimi`, `kiro`, `goose`, `hermes`, `qwen-code`, `cline`, `droid`, `devin`) 및 Orca 계정 브릿지 |
| `jeo-bot provider list\|set\|unset\|select\|models` | 통합 OAuth + 클라우드/로컬 API 프로바이더(`openai`, `anthropic`, `gemini`, `openrouter`, `deepseek`, `ollama`, `lmstudio`, `llama-cpp`, `vllm`, `openai-compat`) 및 오리진 고정 `0600` 볼트 |
| `jeo-bot account add\|list\|select\|rm\|clear-cooldown` | 격리 `0700` 멀티 프로바이더·멀티 계정 CLI 프로필(`jeo --provider` 포함), 자동 전환 쿨다운 및 쿨다운 해제 |
| `jeo-bot code "<prompt>" [--agent <id>] [--model <id>] [--workspace <dir>] [--dry-run] [--confirm-owner]` | 보호 경로 검사, `ToolGate`, `Receipt v2` 적용 워크스페이스 코딩 에이전트 실행 |
| `jeo-bot setup` | 스마트 라우터, API 키 없는 CLI 에이전트 자동 감지, 기본 `ThinkingLevel`, 기본 봇 가이드 마법사 (`--non-interactive --yes`) |
| `jeo-bot doctor [--json]` | 홈/DB, 라우터 가용 라우트, CLI 에이전트 로그인(`agy`/`claude`/`codex`/`jeo` + Orca), 오케스트레이션, 정책 미러 점검 |
| `jeo-bot [--plain\|--no-tui]` / `jeo-bot tui` | TTY에서 `ratatui` + `crossterm` 전체 TUI 실행(비-TTY 자동 plain 폴백); `Ctrl+M`/`/mode`, `/agents`, `/role`, `/code`, `Ctrl+T` 사고수준, `NeedsConfirm` 수신함 |
| `jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789]` | 루프백 내장 Orca 3-영역 웹 대시보드(에이전트 로그인 라우터, 코딩 에이전트 입력기 전환, SSE 실시간 동기화, 쿠키/CSRF 인증, `state.db` v5; `jeo-bot serve --ui` 지원) |
| `jeo-bot tasks list\|show\|submit\|cancel\|confirm` | SQLite v5 다중 작업 큐 및 원자적 `NeedsConfirm` 수신함 (`MAX_CONCURRENT_TASKS = 4`) |
| `jeo-bot ask <bot> <prompt>` | 단발 질의 (`--provider`, `--agent`, `--role`, `--workspace`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jeo-bot chat [--bot <slug>] [--live]` | 향상된 plain 비서 REPL (`/model /thinking /profile /tasks /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jeo-bot router init\|show\|add\|remove\|test\|status\|reset-health` | 스마트 라우터 라우트 및 서킷 브레이커 상태 관리 |
| `jeo-bot serve [--host 127.0.0.1] [--port 7878] [--ui]` | 루프백 HTTP/JSON-RPC 데몬, OpenAI/Anthropic 프록시, 서명 채널 인그레스 및 선택적 내장 UI |
| `jeo-bot create\|list\|show\|edit\|rm` | 봇 페르소나 레지스트리 (`0700`/`0600`, 기본 `readonly`) |
| `jeo-bot room create\|list\|post\|history\|stop` | 원자적 WAL `@mention` 핸드오프, `NO_REPLY`, 시퀀스 펜스 중단 |
| `jeo-bot memory add\|list\|search\|stats\|compact\|forget` | 3계층 Core / FTS5 Recall / Archival 메모리 및 14일 삭제 가드 |
| `jeo-bot channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack 웹훅, Bot/Web API 및 로컬 폴링 브리지 |
| `jeo-bot schedule add\|list\|tick\|remove` | 크론 / 주기 / 1회성 스케줄러 (Discord/Slack 전송 지원) |
| `jeo-bot mcp list\|check\|call\|serve` | 봇별 MCP `tools.json` 검증, 허용 목록/핀 확인, stdio/HTTP 서버 모드(`--allow-writes`) |
| `jeo-bot bot tools list\|add\|rm\|connect\|revoke` | SHA-256 rug-pull 피닝 및 Keychain 시크릿 릴레이 기반 동적 봇 MCP 서버 |
| `jeo-bot bot set-provider <bot> --provider <p>` | 봇별 독립 CLI/ACP/API/로컬 프로바이더 지정 |
| `jeo-bot plugin list\|install\|inspect\|reverify\|enable\|disable\|revoke\|remove\|doctor\|extensions\|killlist` | SHA-256 락파일, 6시간 kill-list, 샌드박스 UI 카드, 8개 라이프사이클 훅 지원 Plugins v2 엔진 |
| `jeo-bot skills list\|get\|sync\|unsync` | 독립형 스킬 레지스트리(`SKILL.toon <= 1536 B`) 및 다이제스트 검증 팬아웃 |
| `jeo-bot session list\|start\|send\|show\|resume\|fork\|compact\|stop` | 네이티브 재개·포크·고정 규칙 압축을 지원하는 지속형 멀티턴 프로바이더 세션 |
| `jeo-bot evolve status\|cua-status\|cua-eval\|kg\|skill\|jev [status\|set-backend\|trace]\|code` | 자가 진화 현황, CUA 게이트 상태/평가, KG/온톨로지 스냅샷, 스킬 HITL 원장, JEV 멀티 백엔드 설정/추적(`RouteSkills`/`PruneContext`/`Review`), 코드 인덱스 |
| `jeo-bot orch status\|backends [--json]` | 독립 실행 네이티브 오케스트레이션 백엔드 (`tmux` → `headless`) |
| `jeo-bot import [--source <dir>] [--dry-run]` | 시크릿 마스킹 이식형 봇 디렉터리 가져오기 (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jeo-bot policy verify [--json]` | 순수 Rust 정책 미러 자체 검증 실행 |

---

## 아키텍처 및 기능

```mermaid
flowchart TD
    subgraph Surfaces["사용자 및 연동 표면"]
        CLI["CLI & ratatui TUI (jeo-bot / jb)"]
        WebUI["Orca 3-영역 웹 대시보드 (jeo-bot ui / serve --ui)"]
        Proxy["OpenAI & Anthropic 텍스트 프록시 (jeo-bot serve)"]
        Channels["Discord & Slack 채널 (Ed25519 / HMAC-SHA256)"]
    end

    subgraph Runtime["Zero-Unsafe Rust 2021 코어 (11 크레이트, MSRV 1.87)"]
        Orch["jeo-bot-orch (HTTP / SSE / RPC 데몬)"]
        Bots["jeo-bot-bots (TaskExecutor, 룸, 스케줄러, 자가진화)"]
        Agent["jeo-bot-agent (프롬프트, 스킬, LoopGuard, ToolGate)"]
        AI["jeo-bot-ai (스마트 라우터, ureq + rustls, claude-cli)"]
        MCP["jeo-bot-mcp (스코프 제한 Stdio & HTTP JSON-RPC 2.0)"]
    end

    subgraph Governance["정책 및 선택적 System-1 계층"]
        Policy["jeo-bot-policy (Rattle 1:1 미러: 6개 크레이트)"]
        JEV["jeo-bot-jev (qev-gateway, BGE-M3, RTK, 벌크헤드)"]
        CUA["옵트인 CUA 정책 파이프라인 (기본 enabled=false)"]
    end

    subgraph Storage["분리된 SQLite WAL 저장소"]
        StateDB["state.db v5 (작업, 룸, 메모리, 감사)"]
        KgDB["kg.db v1 (온톨로지, Ring-16, 스킬 HITL, 코드 인덱스)"]
    end

    CLI --> Bots
    WebUI --> Orch
    Proxy --> Orch
    Channels --> Bots
    Orch --> Bots
    Orch --> AI
    Bots --> Agent
    Bots --> AI
    Bots --> MCP
    Agent --> Policy
    Agent --> CUA
    AI --> JEV
    CUA --> JEV
    Bots --> StateDB
    Bots --> KgDB
```

- **경량 11-크레이트 zero-`unsafe` Rust 2021 워크스페이스** (MSRV `1.87`): 전체 크레이트 `#![forbid(unsafe_code)]`, `tokio`/`reqwest`/`hyper`/`clap` 없는 동기 스택, SQLite WAL(`state.db` v5 + 분리된 `kg.db` v1, `busy_timeout = 10000` 선적용) 및 최외곽 `BEGIN IMMEDIATE` 쓰기 트랜잭션.
- **토큰 최적화 및 3계층 메모리 (`jeo-skills` 참고)**: `SKILL.toon`(`1536 B` 상한) 우선 로드, 상위 `3`개 어휘 라우팅(`6144`자) 및 일상 대화 기권(`0`개 주입), 정적→동적 프롬프트 캐시 순서(`persona → core → skills → recall → group-room`), `ask --json`의 `PromptBudgetStats` 텔레메트리.
- **보안 특징**: `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` 엄격 교집합, `build_bot_child_env` 화이트리스트(메신저 토큰, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, 호스트 시크릿 제거), 명시적 argv + `0600` RAII `--system-prompt-file` 기반 `claude-cli` 실행, 환경 변수 이름 전용 시크릿(`0600`/`0700`), SSRF 호스트 핀닝, 상수 시간 bearer/`x-api-key` 검증 및 `Origin` + 세션별 `X-Jeo-Csrf-Token` CSRF 차단, 기본 비활성 옵트인 CUA 위험 정책(`P0 enforce` 아래 `100%` `Receipt v2`).
- **Rattle 정책 패리티 현황 (정직한 고지)**: `rattle/`의 6개 명세 크레이트(`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`)는 [`anthropics/rattle`](https://github.com/anthropics/rattle) 커밋 `3237c1496bb7566637d2bacf51c67d8c984d4e56`(`Apache-2.0`, 리서치 프리뷰)에 고정되어 있습니다. 업스트림 Rattle 컴파일러는 **x86-64 Linux, AVX2, 32 GiB RAM, Bazel**이 필요하므로 Apple Silicon(`arm64`) macOS에서는 **`rattle`/`antt` 컴파일러로 증명을 실행하지 않았습니다**(`rattleCompilerExecuted: false`). 대신 `node scripts/check-rattle-parity.mjs`(`140`개 상수/시그니처 + `36`개 `task_fsm` 상태 전이 정적 패리티 검사)와 `cargo test --workspace`, `jeo-bot policy verify`를 통과합니다. 상세 절차: [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>크레이트 및 <code>jeo-code</code> 구조 매핑</summary>

| `jeo-code` 경로 | `jeo-bot` 크레이트 | 역할 |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | 공용 도메인 타입 (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | `rattle/crates/*` 순수 Rust 미러 (zero `unsafe`): 도구 게이트, 룸 `@mention` FSM, 엄격 환경 필터, 시크릿 마스킹, 크론 FSM, 스킬 라이프사이클 FSM, CUA 위험 정책, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL + FTS5 메모리, 14일 SHA-256 삭제 가드, `BEGIN IMMEDIATE` 트랜잭션, 봇 레지스트리(`0700`/`0600`), 감사 로그 |
| — (자가진화 · JEV) | `crates/jeo-bot-jev` | 선택적 로컬 JEV HTTP 클라이언트(`qev-gateway`, `bge-m3`, `bge-reranker-v2-m3`), 우선순위 벌크헤드, 서킷 브레이커, RTK 압축기, 유휴 전용 P2 평가 러너(`rusqlite` 없음) |
| — (자가진화 · JEV) | `crates/jeo-bot-kg` | 분리된 `kg.db` v1(`max_page_count = 65536`), 연속 온톨로지·Ring-16 스냅샷, 스킬 HITL 원장, 코드 인덱스, 리콜/섀도우 테이블(`ureq` 없음, 트리거 전용 FTS) |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | `ureq` + `rustls` 라우터(Anthropic, OpenAI, Gemini, OpenRouter, Ollama), 격리 `claude-cli` 어댑터, 오프라인 목 모드 |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | 봇별 `tools.json` 검증, JSON-RPC 2.0 stdio/HTTP 전송, 허용 목록 필터, 선택적 `open-ontologies` 브리지 |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md` + FTS5 Recall + `SKILL.toon`/`SKILL.md` 라우팅, 펜스 이스케이프, 루프 가드, 도구/CUA 게이트 |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, `TaskExecutor`, 원자적 WAL 룸 핸드오프, 격리 자식 환경, 스케줄러 틱, Discord/Slack 채널, 자가진화 허브, 시크릿 마스킹 `import` |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | 독립 실행 네이티브 백엔드 리졸버(`tmux` → `headless`), 루프백 HTTP/JSON-RPC 데몬, 호환 프록시 및 내장 Orca 3-영역 웹 대시보드 + SSE 실시간 동기화 |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` 바이너리 + `ratatui`/`crossterm` TUI(`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` 수신함) + plain/비-TTY REPL 폴백 + `ui` / `evolve` / `tasks` / `mcp call` |

</details>

---

## 검증 벤치마크

상세 수치 표, 측정 방법론, 교차 리뷰 항목별 추적표는 **[`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)**(영문: **[`docs/EVALUATION.md`](./docs/EVALUATION.md)**)에서 확인할 수 있습니다.

| 지표 | 검증 결과 |
|---|---|
| Claude 실연동 `ask` (`claude-opus-5-6`) | **2.2초**, `dry_run: false`, 정답 확인 |
| 2-봇 룸 실연동 `room post` (`@mention` 핸드오프) | **10.9초**, 봇 응답 3건, 핸드오프 4건 (3 `done`, 1 `quiet`), 최대 hop 2 |
| 토큰 절감률 (`SKILL.toon` + Top-K + 기권) | 실연동 **96%** (`3,911 → 147`), 다중 스킬 **97%** (`4,942 → 121`), 기권 **99%** (`4,906 → 49`) |
| 멀티 프로세스 SQLite 동시성 (동일 룸 `40p`) | **`0/40` 실패, 고착 0건** (기존 `24/40` 실패에서 개선) |
| 멀티 프로세스 SQLite 동시성 (개별 룸 `10p × 10`) | **`0/100` 실패, locked 0건** (기존 `64/100` 실패에서 개선) |
| Round 3 검증 및 Pass 2c | **PASS** (`0C / 0H`); Claude 실연동 `ask` **2.62초** (**97%** 절감), Slack ACK **15–19 ms** / 응답 **6.8초**, `84` 버스트 (`72` 수락 + `12` `503`), `40×5` **`0/200`**; `M1` **`v0.2.0`에서 종결** |
| 스마트 라우터 & 호환 프록시 (`v0.3.0`) | 라이브 `ask --provider router` **2.3초**, OpenAI/Anthropic 2턴 프록시 **2.3초**, 무응답 기본 라우트 폴백 **3.0초**(HTTP) / **5.2초**(`claude-cli`) |
| 현재 `main` / `release/v0.4.0` 정적 Rattle 패리티 | `6`개 Rattle 크레이트, **`140`개 상수/시그니처 + `36`개 `task_fsm` 전이** (`rattleCompilerExecuted: false`) |

---

## 문서

- [`docs/TUI.ko.md`](./docs/TUI.ko.md) · [`docs/TUI.md`](./docs/TUI.md)
- [`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md) · [`docs/WEB_UI.md`](./docs/WEB_UI.md)
- [`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md) · [`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)
- [`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md) · [`docs/ROUTER.md`](./docs/ROUTER.md)
- [`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md) · [`docs/CHANNELS.md`](./docs/CHANNELS.md)
- [`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md) · [`docs/EVALUATION.md`](./docs/EVALUATION.md)
- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)
- [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)
- [`docs/NPM_RELEASE.md`](./docs/NPM_RELEASE.md)
- [`CHANGELOG.md`](./CHANGELOG.md)
- [`NOTICE`](./NOTICE) · [`LICENSE`](./LICENSE)

## Wave 4 개요 (독립형 커넥터, 서명 웹훅, 둘러보기, 야간 기억 정리, 리치 Bot UX)

- **추가형 SQLite 스키마 v8**: 기존 v5–v7 데이터를 보존하며 `connector_bindings`, `external_conversation_links`, `connector_reply_outbox`, `webhook_hooks`, `webhook_calls`, `webhook_replay_dedup`, `active_turn_journals`, `bot_suggestions`, `bot_home_chats`, `bot_memory_ops_log`, `bot_memory_history`, `agent_mail.chat_id`를 추가합니다.
- **커넥터 & 자동 스킬 바인딩**: `github`, `slack`, `discord`, `telegram`, `linear`, `google`, `webhook` 지원 (`jeo-bot connector list|add|remove|status|test|sync-skills|drain-outbox|check-access`). SHA-256 해시 검증으로 사용자 작성·수정 스킬은 덮어쓰거나 삭제하지 않으며 `connector status`는 읽기 전용입니다. 워크스페이스 격리 실패-폐쇄 `Who can ask`(Slack `team_id` 이벤트/`auth.test`, Discord `guild_id` 이벤트/`GET /channels/{id}`), 신원 분리, `"asked by <name> via <Bot>"` 표기(Slack 제외), TTL 제한 서버 저널 기반 `leave-thread`(`workspace_id` 전파), `slack post --workspace`, `offset` 영속 저장을 갖춘 `telegram updates` 인바운드 처리, 음소거/해제, 원자적 claim·Slack Block Kit `blocks`·HTTP 200 `ok: false` 감지·GitHub 이슈 댓글 URL을 갖춘 영속 outbox 전송을 제공합니다.
- **서명 웹훅**: 6종 어댑터 HMAC-SHA256 검증, 서명 자료 지문 기반 리플레이 차단(500 디스패치 실패 시 롤백), 내부/릴레이 전용 `X-Jeo-Webhook-Epoch` 펜싱(벤더 서명 헤더 아님, 과거/미래 에포크 거부), 시작 시각 기준 시간당 캡, 삭제 시 시크릿 제거, 서명 검증 후 훅별 레이트 리밋, 시크릿 손상 시 일괄 `401` 응답을 적용합니다.
- **Look-Around & 기억 정리**: 읽기 전용 Look-Around는 전역 `--no-optional-locks`를 git 하위 명령 앞에 배치하고 `git config --list --name-only -z` + `GIT_CONFIG_COUNT`로 저장소/워크트리/include/하위 디렉터리의 `filter.*`·`diff.*`·`credential.helper` 키를 무력화합니다. 야간 기억 정리 주기(`daily`/`weekly`/`off`)는 CLI와 Web UI(`GET/POST /api/ui/memory/tidy-up-config`) 모두에서 설정할 수 있습니다.
- **TUI 시그널 제약**: `#![forbid(unsafe_code)]` 및 무의존성(`Cargo.lock` 변경 금지) 제약으로 `jeo-bot tui`는 POSIX `SIGTERM`/`SIGHUP` 핸들러를 등록하지 않으며, `Ctrl-C`와 `/quit`로 터미널을 안전하게 복구합니다.
- **서명 웹훅 + `webhook_ledger_fsm`**: 6개 HMAC-SHA256 어댑터, 재전송 중복 차단/타임스탬프 검사, 훅별 `--hourly-cap`, 원자적 수락 및 실제 작업 디스패치(`run_id = "task:<id>"`), `--secret-env`/`--secret-stdin` 및 1회 `reveal`, 미서명 요청 균일 `401`, Rattle 정적 패리티 검증(`rattleCompilerExecuted: false`, macOS `arm64`).
- **둘러보기 & 야간 기억 정리**: 스케줄 기반 읽기 전용 Look-Around(`git branch` 위치 인자/`--no-index`/`diff.external`/비-`github.com` 차단, 10초 타임아웃) 및 도구 없는 `reply-only` 야간 Memory Tidy-Up(파일 락, 턴 종료 복원, 단어 경계 `forget --fact`, 90일 만료 외부 undo 저장소).
- **리치 Bot UX**: 호출자 범위 제한 Home Chat, 정규화 IPv4/IPv6 SSRF 필터 Slack 카드, 라이트/다크 테마 연동 `<iframe sandbox="" srcdoc>` 인라인 HTML 시각화, Plain REPL 패리티, 신규 Web UI 4개 뷰(`EN == KO`), 16탭 `80x24` TUI.
- **강제 vs 프롬프트 지침 구분**: `Who can ask`, 이중 게시 거부, 서버 저널 `leave-thread`, HMAC/리플레이/에포크/캡, 읽기 전용 허용목록, `reply-only` 정리, SSRF 필터, `sandbox=""` 격리는 코드/SQLite로 강제되며, `SOUL.md ## Never` 및 데이터 펜스 해석은 프롬프트 지침입니다. 이벤트 자동화와 웹훅은 `Who can ask`와 별도의 영향 범위를 가집니다.
