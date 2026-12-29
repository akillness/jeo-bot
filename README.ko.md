<p align="center">
  <img src="./docs/assets/brand-hero.webp" alt="JeoBts 워드마크와, 빛나는 콘솔에서 봉제 동반자 봇 넷을 지휘하는 붉은 가재 코딩 마법사 마스코트" width="100%" />
</p>

<h1 align="center">JeoBts</h1>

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
  <img src="./docs/assets/brand-character.webp" alt="봉제 동반자 봇 둘과 함께 금테 JeoBts 방패를 들고 있는 붉은 가재 코딩 마법사 마스코트" width="320" />
</p>

> **이미지 안내**: 상단의 히어로 배너와 마스코트 이미지는 JEO 붉은 가재 코딩 마법사 아이덴티티에 맞춘 `JeoBts` 브랜드 캐릭터 일러스트이며, 아래의 웹 대시보드·CLI·TUI GIF는 모두 실제 실행 화면을 녹화한 것입니다.

`JeoBts`(**Jeo Bots**의 줄임말, 실행 명령 `jbs`)는 [`jeo-code`](https://github.com/akillness/jeo-code)의 도메인 구조를 미러링하면서 전체 런타임을 **zero-`unsafe` Rust 2021**(MSRV `1.87`)으로 재설계한 비서 봇 프레임워크입니다. 경량 SQLite WAL + FTS5 3계층 메모리 저장소(`state.db` v6 + 분리된 `kg.db` v1), `ureq` + `rustls` 기반 스마트 LLM 라우터(로컬 `claude-cli` 포함), 텍스트 전용 OpenAI/Anthropic 호환 프록시(`jbs serve`), 내장 Orca 스타일 3-영역 웹 대시보드(`jbs ui` / `jbs serve --ui`), `ratatui` 터미널 UI, 멀티 봇 룸, Discord/Slack 채널, 스코프 제한 MCP stdio 전송, JEV System-1 라우팅·RTK·옵트인 CUA, 독립 실행 네이티브 오케스트레이션(`tmux` → `headless`), 그리고 얇은 크로스플랫폼 Bun/npm 런처(`jbs` / `jb`)를 제공합니다.

## 설치

### 1. Bun (권장 / 빠름)

**`postinstall` 스크립트가 없고 `--trust` / `trustedDependencies` 설정 없이** 바로 설치되며, `jbs`, `jeobts`, 짧은 별칭 `jb` 명령을 등록합니다.

```bash
# 전역 설치 (npm 패키지 `jeobts`, `jbs`·`jeobts`·`jb` 명령 등록)
bun add -g jeobts
jbs --version

# 전역 설치 없이 바로 실행
bunx jeobts --version
bunx --bun jeobts setup

# 업데이트 / 삭제
bun update -g jeobts
bun remove -g jeobts
```

> **`node`가 `PATH`에 없는 Bun 전용 환경**: `bunx --bun jeobts ...` 또는 `bun ~/.bun/bin/jbs ...` 형식으로 실행하면 Bun 런타임으로 직접 구동됩니다.

### 2. npm (Node.js `>= 20`)

```bash
npm install -g jeobts
jbs --version

# 또는 전역 설치 없이 실행
npx -y jeobts setup
```

### 3. 사전 빌드 단독 바이너리 (GitHub Releases)

`JeoBts` `v0.0.1`은 보안상 **`postinstall` 훅과 미검증 자동 다운로드를 포함하지 않습니다**. 새 머신에서는 [GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest)에서 OS/아키텍처에 맞는 바이너리(`jbs-darwin-arm64`, `jbs-darwin-x64`, `jbs-linux-x64`, `jbs-win32-x64.exe`)를 내려받아 SHA-256 해시를 대조한 뒤 `~/.jeo-bot/bin/`에 두세요(Bun/Node 없이 단독 바이너리로도 직접 실행할 수 있습니다).

```bash
# macOS (Apple Silicon)
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jbs-darwin-arm64" \
  -o ~/.jeo-bot/bin/jbs
shasum -a 256 ~/.jeo-bot/bin/jbs
chmod +x ~/.jeo-bot/bin/jbs

# macOS (Intel)
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jbs-darwin-x64" \
  -o ~/.jeo-bot/bin/jbs
shasum -a 256 ~/.jeo-bot/bin/jbs
chmod +x ~/.jeo-bot/bin/jbs

# Linux (x64)
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jbs-linux-x64" \
  -o ~/.jeo-bot/bin/jbs
sha256sum ~/.jeo-bot/bin/jbs
chmod +x ~/.jeo-bot/bin/jbs
```

```powershell
# Windows (x64 PowerShell)
New-Item -ItemType Directory -Force "$HOME\.jeo-bot\bin" | Out-Null
Invoke-WebRequest "https://github.com/akillness/jeo-bot/releases/latest/download/jbs-win32-x64.exe" `
  -OutFile "$HOME\.jeo-bot\bin\jbs.exe"
Get-FileHash "$HOME\.jeo-bot\bin\jbs.exe" -Algorithm SHA256
```

### 4. 소스 빌드 (Cargo, Rust `>= 1.87`)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot

# ~/.cargo/bin 에 `jbs` 직접 설치
cargo install --path crates/jeo-bot-cli

# 또는 릴리스 바이너리 빌드 (`bin/jeobts.mjs`가 자동 탐색)
cargo build --release --bin jbs
```

### 바이너리 캐시, `JEO_BOT_BIN` 지정 및 상태 확인

얇은 Bun/npm 런처(`bin/jeobts.mjs`, `fs.realpathSync`로 심볼릭 링크 해석)는 아래 순서로 네이티브 바이너리를 찾습니다.

1. `JEO_BOT_BIN` (직접 경로 지정)
2. `$JEO_BOT_HOME/bin/`
3. 패키지 `dist/` 디렉터리
4. `~/.jeo-bot/bin/`
5. `target/release/`, `target/debug/`

위 경로에서 `jbs`, `jeobts`, 이전 이름인 `jeo-bot` 순서로 찾습니다. `v0.4.0` 이하 릴리스에는 `jeo-bot-<platform>-<arch>` 파일만 있으며, `jbs-*`와 `jeobts-*`는 `jeobts` `v0.0.1`부터 제공됩니다.

바이너리가 없으면 OS별 SHA-256 검증 다운로드 안내와 함께 종료 코드 `1`을 반환합니다. 설치 상태 확인:

```bash
jbs --version
jbs doctor          # 또는: jb doctor
```

---

## 빠른 실행 가이드

> **버전 안내 (`jeobts v0.0.1`, 단조증가 `+0.0.1`)**: npm 패키지가 `0.0.1`부터 시작하는 **`jeobts`**로 전환되었으며(`jbs`·`jeobts`·`jb`), `npm run bump:patch`와 `scripts/check-version.mjs`로 뒤 한 자리 단조증가(`0.0.1` → `0.0.2` → `0.0.3` …)를 강제합니다. Orca 기반 밝은 라이트 퍼스트 웹 대시보드(`jbs ui` / `jbs serve --ui`), 세션별 봇 오케스트레이터(`state.db` `SCHEMA_VERSION = 6`), Discord/Slack 실시간 폴링 커넥터 UI, 멀티봇 룸 UI, 모바일 하단 내비게이션 UX, 실시간 JEV 모드 전환기, `tui`, `tasks`, `evolve`, `mcp call`, `account`, `auth`, `code`, `--thinking`, `--plain`을 포함합니다.

### 1단계 — 가이드 설정 및 진단 (`jbs setup` / `jbs doctor`)

```bash
# 대화형 마법사 (로그인된 agy/claude/codex/jeo CLI 에이전트, Orca 계정, API 키 환경 변수 유무 자동 감지; CLI 로그인만으로 API 키 없이 설정 가능, 값 미출력)
jbs setup

# 비대화형 설정 + 기본 `router` 기반 `secretary` 봇 생성
# 반드시 프로젝트 디렉터리에서 실행하거나 --workspace <dir>를 지정하세요 ($HOME에서 실행 금지)
jbs setup --non-interactive --yes --default-bot secretary

# 파일 쓰기 없이 미리보기
jbs setup --non-interactive --dry-run --json

# 홈 디렉터리, SQLite WAL DB, 라우터 라우트, Claude CLI 로그인, 오케스트레이션, 정책 미러 점검
jbs doctor
jbs doctor --json
```

> `jbs setup`은 `--yes` / `--non-interactive`(또는 `--dry-run`) 없이 파이프 입력으로 실행할 수 없으며, 기존 `router.json`을 덮어쓰려면 `--force`가 필요합니다. **`setup --default-bot ...`은 `$HOME`이 아닌 프로젝트 디렉터리에서 실행하거나 `--workspace <dir>`를 지정하세요**: `$HOME`에는 `~/.jeo-bot`이 포함되어 있어 `router.json`이 먼저 생성된 뒤 `overlaps protected config root` 오류로 중간 실패합니다(재시도 시 `--force` 필요).

![JeoBts CLI 녹화: version, doctor, ask, tasks, evolve status, policy verify](./docs/assets/cli-workflow.gif)

*CLI: `doctor`, `ask`, 승인이 필요한 작업, `evolve status`, `policy verify`(`Rattle compiler executed: false`로 표시).*

![JeoBts 터미널 UI 녹화: 대화, 6개 화면, 한국어 전환](./docs/assets/tui-workflow.gif)

*전체 TUI(`jbs`): 대화, `Alt+1..6`으로 여는 6개 화면, `/lang ko` 전환.*

### 2단계 — 일상 대화, 전체 TUI 및 다중 태스크 큐 (`jbs`, `tui`, `chat`, `ask`)

지원 프로바이더: `mock`(오프라인 `--dry-run`), `router`(자동 라우팅 및 서킷 브레이커 폴백), OAuth CLI 에이전트 **`agy-cli`**, **`claude-cli`**, **`codex-cli`**, **`jeo-cli`**(+ 확장 `gemini-cli`, `opencode-cli` [코딩 전용], `pi-cli`), API 프로바이더 `openai`, `anthropic`, `gemini`, `openrouter`(`0600` `~/.jeo-bot/credentials.json` 볼트 또는 환경 변수), 로컬/OpenAI 호환 프로바이더 `ollama`(`OLLAMA_HOST`, 루프백 전용), `llama-cpp`(`LLAMA_CPP_BASE_URL`, `LLAMA_CPP_API_KEY`), `vllm`(`VLLM_BASE_URL`, `VLLM_API_KEY`). `llama-cpp`와 `vllm`은 루프백 `http://`/`https://` 또는 공개 `https://` 엔드포인트와 선택적 API 키를 지원합니다. `jbs setup`과 `jbs router init`에는 하드코딩된 `claude-cli` 기본값이 없습니다. `--providers` 생략 시 준비된 모든 OAuth·API/로컬 프로바이더를 자동 감지하며, 하나도 없으면 `jbs auth login <agent>`와 `jbs provider set <provider> ...` 양쪽 안내를 출력합니다.

### 통합 OAuth + API 프로바이더 (`jbs login`, `jbs logout`, `jbs provider`, `0600` `credentials.json`)

API 프로바이더 키는 `router.json`, `bot.json`, `state.db`, `kg.db`와 완전히 분리된 `0600` `$JEO_BOT_HOME/credentials.json` 볼트에 원자적으로 저장됩니다(명령행 argv의 평문 키 전달은 즉시 거부되며 CLI/API/SSE/로그 응답에 키 원문이 절대 노출되지 않습니다). 런타임 API 키 우선순위는 **(1) 명시적 `route.api_key_env` 환경 변수 → (2) `credentials.json` 저장 키 → (3) 기본 환경 변수(`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, `LLAMA_CPP_API_KEY`, `VLLM_API_KEY`)**입니다.

```bash
# 통합 로그인 / 로그아웃 (API/로컬 설정 또는 OAuth CLI; "gemini"는 API 설정, "gemini-cli"는 CLI OAuth)
jbs login [provider]
jbs logout <agent|provider>

# 모든 OAuth + API/로컬 프로바이더 조회, 연결 테스트 및 사용 가능 모델 조회
jbs provider list [--skip-local-probe] [--json]
jbs provider models [provider] [--all] [--skip-local-probe] [--json]
jbs provider test <provider> [--timeout-ms <ms>] [--json]

# API 또는 로컬 OpenAI 호환 프로바이더 설정 (stdin, 마스킹 TTY 프롬프트, 환경 변수, 키 없는 --local)
printf '%s\n' "$OPENAI_KEY" | jbs provider set openai --model gpt-4.1 --api-key-stdin --sync-router
jbs provider set anthropic --model claude-sonnet-4-6 --api-key-env ANTHROPIC_API_KEY --sync-router
jbs provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router
jbs provider set llama-cpp --local --model local-model --base-url http://127.0.0.1:8080/v1 --sync-router
jbs provider set vllm --local --model default --base-url http://127.0.0.1:8000/v1 --sync-router

# 준비된 모든 OAuth 또는 API/로컬 프로바이더·모델을 기본 라우트나 봇에 지정
jbs provider select openai --model gpt-4.1
jbs provider select agy-cli --bot secretary
jbs provider unset openai --sync-router
```

### 에이전트 로그인 · 모델 라우터 (`jbs account`, `jbs auth` / `agents` 및 `jbs code`)

`JeoBts`는 각 도구의 공식 CLI 명령만 사용해 로그인 상태를 감지하며(토큰/키체인/비공개 파일 스크래핑 없음), `$JEO_BOT_HOME/accounts/<agent>/<id>/`(`0700` 디렉터리, `0600` 비비밀 `accounts.json`) 아래 **멀티 프로바이더·멀티 계정 격리 프로필**(`jeo` 업스트림 `anthropic|openai|gemini|antigravity|ollama` 포함)을 네이티브로 지원합니다. 또한 선택적으로 Orca의 공식 `orca account` CLI를 연동합니다. 참고: **`JeoBts` 관리 계정은 직접 CLI 대화·코딩 실행에 즉시 적용되며(`applies_to_direct_cli: true`), `orca account select`는 Orca 실행에만 적용됩니다(`orca_selection_applies_to_direct_cli: false`).**

```bash
# CLI 프로바이더별 격리 관리 계정 추가/조회/전환/삭제 (jeo 멀티 프로바이더 로그인 포함)
jbs account add --agent claude --label work --select
jbs account add --agent jeo --provider anthropic --label work-claude --select
jbs account list
jbs account select --agent claude --account work
jbs account rm --agent claude --account work --confirm-owner

# 봇 또는 단일 명령에 관리 계정 고정
jbs create coder --agent codex --role coding --account work --coding-workspace "$PWD"
jbs ask secretary "우선순위 요약" --agent claude --account work
jbs code "parser 단위 테스트 추가" --agent jeo --account work-claude --workspace "$PWD" --dry-run

# 로그인 상태, Orca 호스트 계정, 탐색됨(Discovered) vs 카탈로그(Catalog) 모델 확인 (별칭: `jbs agents`)
jbs auth status
jbs auth models --all
jbs auth login claude
jbs auth select --agent agy --model gemini-4-neon-high --role both
jbs auth sync-router
jbs auth logout codex

# 워크스페이스 제한 코딩 에이전트 실행 (드라이런 미리보기 후 --confirm-owner 승인 실행)
jbs code "parser 단위 테스트 추가" --workspace "$PWD" --dry-run
jbs code "parser 단위 테스트 추가" --agent agy --workspace "$PWD" --confirm-owner
```

```bash
# 오프라인 드라이런 (API 키/로그인 불필요)
jbs ask secretary "오늘 우선순위를 요약해줘" --dry-run

# 스마트 라우터 프로파일 실행 (`default|fast|coding|reasoning|cheap|local`)
jbs ask secretary "이 Rust 에러 처리 코드를 리팩터링해줘" --provider router --profile coding

# 로컬 Claude Code CLI 로그인 계정 실행 (토큰 복사 없음, 격리된 자식 환경)
claude auth status
jbs ask secretary "한 줄로 자기소개하고 2+3=?" --provider claude-cli

# API 키 또는 로컬 Ollama 실행
jbs ask secretary "안녕하세요" --provider openai --model gpt-4o-mini
jbs ask secretary "안녕하세요" --provider anthropic
jbs ask secretary "안녕하세요" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jbs ask secretary "안녕하세요" --provider ollama

# 대화형 TTY에서 전체 ratatui TUI 실행 (비-TTY 또는 --plain 시 자동 plain REPL 폴백)
# 단축키: Ctrl+M (모드/모델), Ctrl+T (ThinkingLevel), Tab (포커스/자동완성), x (작업 취소)
# 슬래시 명령: /login, /api, /logout, /provider config|set|unset|test 포함
jbs
jbs tui --bot secretary

# 향상된 plain 비서 REPL (봇별 대화 유지, `/new`로 새 스레드 초기화)
jbs chat --bot secretary --live --provider router

# 헤드리스 SQLite v5 다중 태스크 큐 (`task_fsm`, MAX_CONCURRENT_TASKS = 4, 원자적 NeedsConfirm)
jbs tasks submit secretary "릴리스 노트를 요약해줘" --thinking high --require-confirm
jbs tasks list
jbs tasks confirm <task-id> 1   # 1부터 시작: [1] = Proceed, Web UI 버튼 및 TUI /confirm과 동일
jbs tasks cancel <task-id>
```

> `ThinkingLevel` 우선순위는 **`session > bot > global`**(`--thinking` / `/thinking` / `Ctrl+T` > `bot.json` > `router.json`)이며, `bot.json` 설정은 자동/JEV 선택 수준의 상한으로만 동작합니다. 상세 안내: **[`docs/TUI.ko.md`](./docs/TUI.ko.md)**(영문: **[`docs/TUI.md`](./docs/TUI.md)**).

### 3단계 — OpenAI / Anthropic 호환 프록시 (`jbs serve`)

루프백 데몬 및 텍스트 전용 호환 채팅 프록시(`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`, `/healthz`)를 실행합니다.

```bash
jbs serve --host 127.0.0.1 --port 7878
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
jbs create Reviewer --slug reviewer --workspace "$PWD" --access readonly --provider router
ROOM_ID=$(jbs room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# NO_REPLY 무음 억제를 포함한 @mention 핸드오프 드라이런
jbs room post "$ROOM_ID" "체크리스트 초안 @secretary" \
  --dry-run --mock-reply "secretary=검토 @reviewer" --mock-reply "reviewer=NO_REPLY"

# 시퀀스 펜스 중단
jbs room stop "$ROOM_ID"

# 3계층 메모리 (Core MEMORY.md / Recall FTS5 / Archival + 14일 SHA-256 삭제 가드)
jbs memory add secretary "간결한 아침 브리핑 선호" --tags schedule
jbs memory search 브리핑 --bot secretary
jbs memory stats secretary
jbs memory compact secretary --keep 20
jbs memory forget <memory-id>
```

### 5단계 — Discord & Slack 채널

**환경 변수 이름만** 저장합니다(평문 토큰·웹훅 URL 저장 금지). 상세 설정, SSRF 호스트 핀닝, HMAC-SHA256 / Ed25519 서명 검증 HTTP 인그레스 및 폴링 가이드는 **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)**(영문: **[`docs/CHANNELS.md`](./docs/CHANNELS.md)**)를 참고하세요.

```bash
jbs channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jbs channel listen ops-slack --once --interval-secs 5 --dry-run
```

### 6단계 — 스코프 제한 MCP 도구 및 최종 점검

```bash
# 봇별 허용된 MCP stdio 도구 목록 조회, 검증, 정책 게이트 기반 호출 (옵션으로 JEV P0 gate-tool 적용)
jbs mcp list secretary
jbs mcp check secretary
jbs mcp call secretary <server> <tool> --args-json '{}'
# 민감 도구의 명시적 HITL 승인이 필요할 때 --confirm-owner 추가

# 상태 진단, 라우터 서킷 브레이커, 순수 Rust 정책 미러 점검
jbs doctor --json
jbs router status
jbs policy verify
```

---

## 실동작 웹 대시보드 및 자가진화 워크플로우

### 로컬 내장 웹 대시보드 (`jbs ui`)

빌드 단계 없이 `JeoBts` 바이너리에 내장된 루프백 전용 웹 대시보드를 실행합니다(`include_str!`, 외부 CDN·폰트 없음; `jbs tui` 및 `jbs tasks`와 SQLite WAL `state.db` v6을 공유하며 `kg.db` v1과 분리됩니다).

```bash
# 기본 루프백 바인드(127.0.0.1:4789) 및 stderr로 1회성 CSPRNG 토큰 출력
jbs ui

# 특정 봇 고정 및 환경 변수 토큰 사용 (`--dry-run` / `--no-executor` 선택 지원)
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# 백그라운드 TaskExecutor 없이 데몬/프록시(기본 http://127.0.0.1:7878/)에서 대시보드 활성화
jbs serve --ui
```

브라우저에서 단독 `jbs ui`는 `http://127.0.0.1:4789/`(`jbs serve --ui`는 `http://127.0.0.1:7878/`)에 접속해 토큰을 `HttpOnly; SameSite=Strict` `jeo_ui_session` 쿠키로 교환합니다(`localStorage` 미저장, 모든 변경 `POST /api/ui/*`에 `X-Jeo-Csrf-Token` 필수).

**Orca 기반 밝은 라이트 퍼스트 프레임 셸**(기본 `라이트` + `프레임`; 사이드바 하단에서 `라이트`/`다크`/`자동` 및 `프레임`/`컴팩트` 전환)은 모노그램 **봇 스위처**(`+ 봇`), **활성 세션** 빠른 전환 목록, **그룹별 8개 사이드바 메뉴**(입력창 외 숫자키 `1`–`8` 단축키 지원, `Esc`로 드로어/확인창 닫기), **승인 대기(Needs you)** 바로가기 배지 및 실시간 SSE 배지(`/api/ui/events?bot=<slug>`)가 있는 상단 바, **5탭 모바일 하단 내비게이션**(`<= 768px`), 슬라이드 **작업 상세 인스펙터**로 구성됩니다.

- **오케스트레이터**: **봇 세션** (`1`), **Discord · Slack** (`2`), **대화 · 룸** (`3`), **작업 · 확인함** (`4`)
- **자가진화 · JEV**: **프로바이더 · JEV** (`5`), **스킬 승인** (`6`), **지식 · 온톨로지** (`7`), **브라우저 · CUA** (`8`)

모든 승인 버튼은 CLI `tasks confirm <id> 1` 및 TUI `/confirm`과 동일한 **1부터 시작하는 라벨(`[1]`/`[2]`/`[3]`)**을 표시하며 REST `choice_index`는 0-based입니다. 좌측 사이드바 하단에서 **라이트/다크/자동**, **프레임/컴팩트**, **EN/KO**를 즉시 전환할 수 있습니다.

> **캡처 안내**: 아래 웹 UI GIF는 모두 목업·`--dry-run`·합성 데이터 없이 실제 실행 중인 `jbs ui`와 로그인된 CLI 에이전트(`agy-cli` / `claude-cli`), 로컬 JEV 게이트웨이(`advisory` 모드), `tmux` 백엔드, 실제 `jbs evolve cua-eval` 영수증으로 녹화했습니다. 파란 점은 클릭 위치입니다.

![JeoBts 세션 · 봇 오케스트레이터: 실시간 tmux 백엔드 및 Direct/Discord/Slack/Room 세션 관리](./docs/assets/ui-orchestrator.gif)

*세션 · 오케스트레이터: 실시간 `tmux` 백엔드 배지, Direct/Discord/Slack/Room 필터, 세션별 모델/사고 수준 설정 및 워크스페이스 전환.*

![JeoBts Discord · Slack 채널: 동적 웹훅 인그레스, 환경 변수 준비 상태, 실시간 폴링 제어](./docs/assets/ui-channels.gif)

*Discord · Slack: 동적 HMAC-SHA256/Ed25519 웹훅 인그레스 URL, 환경 변수 준비 상태 배지, 커서 보존 편집, 폴링 제어 및 실제 `테스트`.*

![JeoBts 웹 대시보드: 실시간 프롬프트 전송, 승인 대기 작업 실행, 멀티봇 룸 전환](./docs/assets/ui-chat.gif)

*대화 · 룸: 실시간 프롬프트 및 SSE 응답, **승인 요청 포함** 작업의 `[1]` 승인 실행, 멀티봇 룸 전환.*

![JeoBts 작업 · 확인함: 실시간 작업 조회 및 작업 상세 인스펙터 열기](./docs/assets/ui-tasks.gif)

*작업 · 확인함: KPI 필터, 검색, 실시간 상태 배지, **상세** 작업 인스펙터.*

<p align="center">
  <img src="./docs/assets/ui-mobile-ko.gif" alt="JeoBts 모바일 웹 UI(밝은 모드, 한국어): 하단 내비게이션, Discord/Slack 채널, 접이식 입력 옵션, 드로어" width="320" />
</p>

*모바일 (`390×844`, KO, 밝은 Orca 모드): 하단 내비게이션 바, 탭 가능한 `@secretary` 배지, 접이식 `옵션` 입력 제어, 슬라이드 드로어.*

### 자가진화 · JEV 제어 뷰 (`jbs evolve`)

CLI 또는 좌측 사이드바 전용 뷰(`3`–`6`)에서 스킬 HITL 승격/격리, `kg.db` 온톨로지 드리프트 및 Ring-16 스냅샷, JEV 라우팅 추적·RTK 압축 절감량, 옵트인 CUA 정책 게이트를 통합 관리합니다.

```bash
# 통합 현황 및 CUA 게이트 상태 조회
jbs evolve status --bot secretary
jbs evolve cua-status --bot secretary

# 스킬 HITL 승인/은퇴 (`--confirm-owner` 필수, 디스크 SHA-256 일치 검증)
jbs evolve skill list --bot secretary
jbs evolve skill approve secretary release-brief --confirm-owner
jbs evolve skill quarantine secretary legacy-notes --reason "superseded by release-brief"
jbs evolve skill restore secretary --batch <batch-id>

# 온톨로지 드리프트 조회 및 원자적 Ring-16 롤백
jbs evolve kg ontology secretary
jbs evolve kg rollback secretary --version 1

# 선택적 JEV System-1 상태 및 섀도우 비교 리포트
jbs evolve jev status
jbs evolve jev shadow-report
```

![JeoBts 스킬 승인: 실제 빈 상태 및 소유자 승인 제어 화면](./docs/assets/ui-skills.gif)

*스킬 승인: 목업 없는 실제 초기 상태이며 소유자 확인 기반 승격/복원을 지원합니다.*

![JeoBts 프로바이더 및 실시간 JEV 라우팅 화면 (한국어 밝은 Orca 모드)](./docs/assets/ui-jev-ko-light.gif)

*프로바이더 · JEV (밝은 Orca, KO): 실제 로그인된 OAuth CLI, API/로컬 카드, 실시간 로컬 JEV `advisory` 모드 전환기 및 텔레메트리.*

![JeoBts 지식 · 온톨로지: 실제 kg.db 용량 및 드리프트 현황](./docs/assets/ui-ontology.gif)

*지식 · 온톨로지: 목업 없는 실제 `kg.db` 용량 바, 불변성 검사, 드리프트 모니터링.*

![JeoBts 브라우저 · CUA: 기본 비활성 상태와 실제 Receipt v2 평가 기록](./docs/assets/ui-cua.gif)

*브라우저 · CUA: 기본 비활성이며 실제 `jbs evolve cua-eval`의 `Receipt v2` 커버리지 `100%`(`2/2`), 두 시도 모두 `BLOCKED`입니다.*

> **보안 및 정직성 고지**: 브라우저 / CUA 실행은 **기본 비활성**(`~/.jeo-bot/jev.json`의 `cua.enabled = false`)이며 **외부 OS GUI 드라이버나 OS GUI 주입 기능은 아직 포함되어 있지 않습니다** — fail-closed 정책/위험/`Receipt v2` 게이트 파이프라인(`jbs evolve cua-eval` 및 `/rpc` `cua.evaluate`)만 연결되어 있습니다. 실제 Rattle/AnTT 형식 증명 컴파일은 x86-64 Linux + Bazel 환경에서만 가능합니다(`macOS arm64`에서는 `rattleCompilerExecuted: false`).

상세 문서: **[`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)**(영문: **[`docs/WEB_UI.md`](./docs/WEB_UI.md)**), **[`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md)**(영문: **[`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)**).

---

## 명령어 요약

모든 명령어는 `jbs`, `jeobts`, 또는 짧은 별칭 `jb`로 동일하게 실행할 수 있습니다.

| 명령어 | 역할 |
|---|---|
| `jbs auth\|agents status\|login\|logout\|models\|select\|sync-router` | 공식 CLI 전용 에이전트 로그인 라우터(`agy`/`claude`/`codex`/`jeo`) 및 Orca 계정 브릿지 |
| `jbs account add\|list\|select\|rm` | 격리 `0700` 멀티 프로바이더·멀티 계정 CLI 프로필 관리(`jeo --provider` 포함) |
| `jbs code "<prompt>" [--agent <id>] [--model <id>] [--workspace <dir>] [--dry-run] [--confirm-owner]` | 보호 경로 검사, `ToolGate`, `Receipt v2` 적용 워크스페이스 코딩 에이전트 실행 |
| `jbs setup` | 스마트 라우터, API 키 없는 CLI 에이전트 자동 감지, 기본 `ThinkingLevel`, 기본 봇 가이드 마법사 (`--non-interactive --yes`) |
| `jbs doctor [--json]` | 홈/DB, 라우터 가용 라우트, CLI 에이전트 로그인(`agy`/`claude`/`codex`/`jeo` + Orca), 오케스트레이션, 정책 미러 점검 |
| `jbs [--plain\|--no-tui]` / `jbs tui` | TTY에서 `ratatui` + `crossterm` 전체 TUI 실행(비-TTY 자동 plain 폴백); `Ctrl+M`/`/mode`, `/agents`, `/role`, `/code`, `Ctrl+T` 사고수준, `NeedsConfirm` 수신함 |
| `jbs ui [--bot <slug>] [--host 127.0.0.1] [--port 4789]` | 루프백 내장 Orca 3-영역 웹 대시보드(에이전트 로그인 라우터, 코딩 에이전트 입력기 전환, SSE 실시간 동기화, 쿠키/CSRF 인증, `state.db` v6; `jbs serve --ui` 지원) |
| `jbs tasks list\|show\|submit\|cancel\|confirm` | SQLite v5 다중 작업 큐 및 원자적 `NeedsConfirm` 수신함 (`MAX_CONCURRENT_TASKS = 4`) |
| `jbs ask <bot> <prompt>` | 단발 질의 (`--provider`, `--agent`, `--role`, `--workspace`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jbs chat [--bot <slug>] [--live]` | 향상된 plain 비서 REPL (`/model /thinking /profile /tasks /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jbs router init\|show\|add\|remove\|test\|status\|reset-health` | 스마트 라우터 라우트 및 서킷 브레이커 상태 관리 |
| `jbs serve [--host 127.0.0.1] [--port 7878] [--ui]` | 루프백 HTTP/JSON-RPC 데몬, OpenAI/Anthropic 프록시, 서명 채널 인그레스 및 선택적 내장 UI |
| `jbs create\|list\|show\|edit\|rm` | 봇 페르소나 레지스트리 (`0700`/`0600`, 기본 `readonly`) |
| `jbs room create\|list\|post\|history\|stop` | 원자적 WAL `@mention` 핸드오프, `NO_REPLY`, 시퀀스 펜스 중단 |
| `jbs memory add\|list\|search\|stats\|compact\|forget` | 3계층 Core / FTS5 Recall / Archival 메모리 및 14일 삭제 가드 |
| `jbs channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack 웹훅, Bot/Web API 및 로컬 폴링 브리지 |
| `jbs schedule add\|list\|tick\|remove` | 크론 / 주기 / 1회성 스케줄러 (Discord/Slack 전송 지원) |
| `jbs mcp list\|check\|call` | 봇별 MCP `tools.json` 검증, 허용 목록 확인 및 정책 게이트 기반 stdio 호출 |
| `jbs evolve status\|cua-status\|cua-eval\|kg\|skill\|jev\|code` | 자가 진화 현황, CUA 게이트 상태/평가, KG/온톨로지 스냅샷, 스킬 HITL 원장, JEV 상태, 코드 인덱스 |
| `jbs orch status\|backends [--json]` | 독립 실행 네이티브 오케스트레이션 백엔드 (`tmux` → `headless`) |
| `JeoBts import [--source <dir>] [--dry-run]` | 시크릿 마스킹 이식형 봇 디렉터리 가져오기 (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jbs policy verify [--json]` | 순수 Rust 정책 미러 자체 검증 실행 |

---

## 아키텍처 및 기능

![JeoBts 아키텍처: 사용자 표면, Rust 코어 크레이트, 정책 계층, SQLite 저장소](./docs/assets/diagram-architecture.ko.svg)

- **경량 11-크레이트 zero-`unsafe` Rust 2021 워크스페이스** (MSRV `1.87`): 전체 크레이트 `#![forbid(unsafe_code)]`, `tokio`/`reqwest`/`hyper`/`clap` 없는 동기 스택, SQLite WAL(`state.db` v6 + 분리된 `kg.db` v1, `busy_timeout = 10000` 선적용) 및 최외곽 `BEGIN IMMEDIATE` 쓰기 트랜잭션.
- **토큰 최적화 및 3계층 메모리 (`jeo-skills` 참고)**: `SKILL.toon`(`1536 B` 상한) 우선 로드, 상위 `3`개 어휘 라우팅(`6144`자) 및 일상 대화 기권(`0`개 주입), 정적→동적 프롬프트 캐시 순서(`persona → core → skills → recall → group-room`), `ask --json`의 `PromptBudgetStats` 텔레메트리.
- **보안 특징**: `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` 엄격 교집합, `build_bot_child_env` 화이트리스트(메신저 토큰, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, 호스트 시크릿 제거), 명시적 argv + `0600` RAII `--system-prompt-file` 기반 `claude-cli` 실행, 환경 변수 이름 전용 시크릿(`0600`/`0700`), SSRF 호스트 핀닝, 상수 시간 bearer/`x-api-key` 검증 및 `Origin` + 세션별 `X-Jeo-Csrf-Token` CSRF 차단, 기본 비활성 옵트인 CUA 위험 정책(`P0 enforce` 아래 `100%` `Receipt v2`).
- **Rattle 정책 패리티 현황 (정직한 고지)**: `rattle/`의 6개 명세 크레이트(`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`)는 [`anthropics/rattle`](https://github.com/anthropics/rattle) 커밋 `3237c1496bb7566637d2bacf51c67d8c984d4e56`(`Apache-2.0`, 리서치 프리뷰)에 고정되어 있습니다. 업스트림 Rattle 컴파일러는 **x86-64 Linux, AVX2, 32 GiB RAM, Bazel**이 필요하므로 Apple Silicon(`arm64`) macOS에서는 **`rattle`/`antt` 컴파일러로 증명을 실행하지 않았습니다**(`rattleCompilerExecuted: false`). 대신 `node scripts/check-rattle-parity.mjs`(`182`개 상수/시그니처 + `36`개 `task_fsm` 상태 전이 + `9`개 `room_fsm` `SessionStatus` 전이 + `61`개 `.antt` 명세 상수 정적 패리티 검사)와 `cargo test --workspace`, `jbs policy verify`를 통과합니다. 상세 절차: [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>크레이트 및 <code>jeo-code</code> 구조 매핑</summary>

| `jeo-code` 경로 | `JeoBts` 크레이트 | 역할 |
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
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `JeoBts` 바이너리 + `ratatui`/`crossterm` TUI(`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` 수신함) + plain/비-TTY REPL 폴백 + `ui` / `evolve` / `tasks` / `mcp call` |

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
| 현재 `main` / `v0.5.1` 정적 Rattle 패리티 | `6`개 Rattle 크레이트, **`182`개 상수/시그니처 + `36`개 `task_fsm` 전이 + `9`개 `room_fsm` `SessionStatus` 전이 + `61`개 `.antt` 명세 상수** (`rattleCompilerExecuted: false`) |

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
