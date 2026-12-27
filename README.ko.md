# jeo-bot

![jeo-bot Hero](./docs/assets/jeo-bot-hero.png)

**Rust SuperAgent 비서 봇 프레임워크 + Rattle 검증 정책 코어 + 얇은 Bun/npm CLI**

[English](./README.md) · [한국어](./README.ko.md)

[설치](#설치) · [빠른 실행 가이드](#빠른-실행-가이드) · [명령어 요약](#명령어-요약) · [아키텍처 및 기능](#아키텍처-및-기능) · [검증 벤치마크](#검증-벤치마크) · [문서](#문서)

`jeo-bot`은 [`jeo-code`](https://github.com/akillness/jeo-code)의 도메인 구조를 미러링하면서 전체 런타임을 **zero-`unsafe` Rust 2021**(MSRV `1.87`)으로 재설계한 비서 봇 프레임워크입니다. 경량 SQLite WAL + FTS5 3계층 메모리 저장소, `ureq` + `rustls` 기반 스마트 LLM 라우터(로컬 `claude-cli` 포함), 텍스트 전용 OpenAI/Anthropic 호환 프록시(`jeo-bot serve`), 멀티 봇 룸, Discord/Slack 채널, 스코프 제한 MCP stdio 전송, 독립 실행 네이티브 오케스트레이션(`tmux` → `headless`), 그리고 얇은 크로스플랫폼 Bun/npm 런처(`jeo-bot` / `jb`)를 제공합니다.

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

`jeo-bot` `v0.3.0`은 보안상 **`postinstall` 훅과 미검증 자동 다운로드를 포함하지 않습니다**. 새 머신에서는 [GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest)에서 OS/아키텍처에 맞는 바이너리(`jeo-bot-darwin-arm64`, `jeo-bot-darwin-x64`, `jeo-bot-linux-x64`, `jeo-bot-win32-x64.exe`)를 내려받아 SHA-256 해시를 대조한 뒤 `~/.jeo-bot/bin/`에 두세요(Bun/Node 없이 단독 바이너리로도 직접 실행할 수 있습니다).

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

### 1단계 — 가이드 설정 (`jeo-bot setup`)

```bash
# 대화형 마법사 (로컬 Claude CLI 로그인 및 API 키 환경 변수 유무만 감지, 값은 출력하지 않음)
jeo-bot setup

# 비대화형 설정 + 기본 `router` 기반 `secretary` 봇 생성
jeo-bot setup --non-interactive --yes --default-bot secretary

# 파일 쓰기 없이 미리보기
jeo-bot setup --non-interactive --dry-run --json
```

> `jeo-bot setup`은 `--yes` / `--non-interactive`(또는 `--dry-run`) 없이 파이프 입력으로 실행할 수 없으며, 기존 `router.json`을 덮어쓰려면 `--force`가 필요합니다.

### 2단계 — 단발 질의 (`jeo-bot ask`)

지원 프로바이더: `mock`(오프라인 `--dry-run`), `router`(자동 라우팅 및 서킷 브레이커 폴백), `claude-cli`(로컬 `claude auth login` 세션), `anthropic`(`ANTHROPIC_API_KEY`), `openai`(`OPENAI_API_KEY`), `gemini`(`GEMINI_API_KEY` 또는 `GOOGLE_API_KEY`), `openrouter`(`OPENROUTER_API_KEY`), `ollama`(`OLLAMA_HOST`, 루프백 전용).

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

# 대화형 비서 REPL (`secretary` 봇이 있으면 바로 실연동 대화, 없으면 드라이런 REPL)
# 종료 전까지 봇별 대화 기록을 메모리에 유지(최대 20회 왕복 / 약 16,000토큰), `/new`로 새 대화 시작
jeo-bot
jeo-bot chat --bot secretary --live --provider router
```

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

### 6단계 — 진단 및 점검

```bash
jeo-bot doctor --json
jeo-bot router status
jeo-bot policy verify
```

### 명령어 요약

모든 명령어는 `jeo-bot` 또는 짧은 별칭 `jb`로 동일하게 실행할 수 있습니다.

| 명령어 | 역할 |
|---|---|
| `jeo-bot setup` | 스마트 라우터, 기본 `ThinkingLevel`, 기본 봇 가이드 마법사 (`--non-interactive --yes`) |
| `jeo-bot doctor [--json]` | 홈/DB, 라우터 가용 라우트, Claude CLI 로그인(`--effort`), 오케스트레이션, 정책 미러 점검 |
| `jeo-bot [--plain\|--no-tui]` / `jeo-bot tui` | TTY에서 `ratatui` + `crossterm` 전체 TUI 실행(비-TTY 자동 plain 폴백); `Ctrl+M` 모드, `Ctrl+T` 사고수준, `NeedsConfirm` 수신함 |
| `jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789]` | 루프백 내장 웹 대시보드(SSE 실시간 동기화, 쿠키/Bearer 인증, `state.db` v5 공유; `jeo-bot serve --ui` 지원) |
| `jeo-bot tasks list\|show\|submit\|cancel\|confirm` | SQLite v5 다중 작업 큐 및 원자적 `NeedsConfirm` 수신함 (`MAX_CONCURRENT_TASKS = 4`) |
| `jeo-bot ask <bot> <prompt>` | 단발 질의 (`--provider`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jeo-bot chat [--bot <slug>] [--live]` | 향상된 plain 비서 REPL (`/model /thinking /profile /tasks /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jeo-bot router init\|show\|add\|remove\|test\|status\|reset-health` | 스마트 라우터 라우트 및 서킷 브레이커 상태 관리 |
| `jeo-bot serve [--host 127.0.0.1] [--port 7878]` | 루프백 HTTP/JSON-RPC 데몬, OpenAI/Anthropic 프록시 및 서명 채널 인그레스 |
| `jeo-bot create\|list\|show\|edit\|rm` | 봇 페르소나 레지스트리 (`0700`/`0600`, 기본 `readonly`) |
| `jeo-bot room create\|list\|post\|history\|stop` | 원자적 WAL `@mention` 핸드오프, `NO_REPLY`, 시퀀스 펜스 중단 |
| `jeo-bot memory add\|list\|search\|stats\|compact\|forget` | 3계층 Core / FTS5 Recall / Archival 메모리 및 14일 삭제 가드 |
| `jeo-bot channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack 웹훅, Bot/Web API 및 로컬 폴링 브리지 |
| `jeo-bot schedule add\|list\|tick\|remove` | 크론 / 주기 / 1회성 스케줄러 (Discord/Slack 전송 지원) |
| `jeo-bot mcp list\|check <bot>` | 봇별 MCP `tools.json` 검증 및 허용 목록 확인 |
| `jeo-bot evolve status\|cua-status\|kg\|skill\|jev\|code` | 자가 진화 현황, CUA 게이트 상태, KG/온톨로지 스냅샷, 스킬 HITL 원장, JEV 상태, 코드 인덱스 |
| `jeo-bot orch status\|backends [--json]` | 독립 실행 네이티브 오케스트레이션 백엔드 (`tmux` → `headless`) |
| `jeo-bot import [--source <dir>] [--dry-run]` | 시크릿 마스킹 이식형 봇 디렉터리 가져오기 (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jeo-bot policy verify [--json]` | 순수 Rust 정책 미러 자체 검증 실행 |

---

## 아키텍처 및 기능

![jeo-bot Architecture](./docs/assets/jeo-bot-architecture.png)

- **경량 11-크레이트 zero-`unsafe` Rust 2021 워크스페이스** (MSRV `1.87`): 전체 크레이트 `#![forbid(unsafe_code)]`, `tokio`/`reqwest`/`hyper`/`clap` 없는 동기 스택, SQLite WAL(`state.db` v5 + 분리된 `kg.db` v1, `busy_timeout = 10000` 선적용) 및 최외곽 `BEGIN IMMEDIATE` 쓰기 트랜잭션.
- **토큰 최적화 및 3계층 메모리 (`jeo-skills` 참고)**: `SKILL.toon`(`1536 B` 상한) 우선 로드, 상위 `3`개 어휘 라우팅(`6144`자) 및 일상 대화 기권(`0`개 주입), 정적→동적 프롬프트 캐시 순서(`persona → core → skills → recall → group-room`), `ask --json`의 `PromptBudgetStats` 텔레메트리.
- **보안 특징**: `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` 엄격 교집합, `build_bot_child_env` 화이트리스트(메신저 토큰, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, 호스트 시크릿 제거), 명시적 argv + `0600` RAII `--system-prompt-file` 기반 `claude-cli` 실행, 환경 변수 이름 전용 시크릿(`0600`/`0700`), SSRF 호스트 핀닝, 상수 시간 bearer/`x-api-key` 검증 및 `Origin` CSRF 차단, CUA 위험 정책.
- **Rattle 정책 패리티 현황 (정직한 고지)**: `rattle/`의 6개 명세 크레이트(`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`)는 [`anthropics/rattle`](https://github.com/anthropics/rattle) 커밋 `3237c1496bb7566637d2bacf51c67d8c984d4e56`(`Apache-2.0`, 리서치 프리뷰)에 고정되어 있습니다. 업스트림 Rattle 컴파일러는 **x86-64 Linux, AVX2, 32 GiB RAM, Bazel**이 필요하므로 Apple Silicon(`arm64`) macOS에서는 **`rattle`/`antt` 컴파일러로 증명을 실행하지 않았습니다**(`rattleCompilerExecuted: false`). 대신 `node scripts/check-rattle-parity.mjs`(`140`개 상수/시그니처 + `36`개 상태 전이 정적 패리티 검사)와 `cargo test --workspace`, `jeo-bot policy verify`를 통과합니다. 상세 절차: [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>크레이트 및 <code>jeo-code</code> 구조 매핑</summary>

| `jeo-code` 경로 | `jeo-bot` 크레이트 | 역할 |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | 공용 도메인 타입 (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | `rattle/crates/*` 순수 Rust 미러 (zero `unsafe`): 도구 게이트, 룸 `@mention` FSM, 엄격 환경 필터, 시크릿 마스킹, 크론 FSM, CUA 위험 정책, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL + FTS5 메모리, 14일 SHA-256 삭제 가드, `BEGIN IMMEDIATE` 트랜잭션, 봇 레지스트리(`0700`/`0600`), 감사 로그 |
| — (Phase B/C) | `crates/jeo-bot-jev` | 선택적 로컬 JEV HTTP 클라이언트(`qev-gateway`, `bge-m3`, `bge-reranker-v2-m3`), 우선순위 벌크헤드, 서킷 브레이커, RTK 압축기, 유휴 전용 P2 평가 러너(`rusqlite` 없음) |
| — (Phase B/C) | `crates/jeo-bot-kg` | 분리된 `kg.db` v1(`max_page_count = 65536`), 연속 온톨로지·Ring-16 스냅샷, 스킬 HITL 원장, 코드 인덱스, 리콜/섀도우 테이블(`ureq` 없음, 트리거 전용 FTS) |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | `ureq` + `rustls` 라우터(Anthropic, OpenAI, Gemini, OpenRouter, Ollama), 격리 `claude-cli` 어댑터, 오프라인 목 모드 |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | 봇별 `tools.json` 검증, JSON-RPC 2.0 stdio 전송(NDJSON + `Content-Length`), 허용 목록 필터 |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md` + FTS5 Recall + `SKILL.toon`/`SKILL.md` 라우팅, 펜스 이스케이프, 루프 가드, 도구/CUA 게이트 |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, 원자적 WAL 룸 핸드오프, 격리 자식 환경, 스케줄러 틱, Discord/Slack 채널, 시크릿 마스킹 `import` |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | 독립 실행 네이티브 백엔드 리졸버(`tmux` → `headless`) + 루프백 HTTP/JSON-RPC 데몬 및 호환 프록시 |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` 바이너리 + `ratatui`/`crossterm` TUI(`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` 수신함) + plain/비-TTY REPL 폴백 |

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
| 스마트 라우터 & 호환 프록시 (`v0.3.0`) | 라이브 `ask --provider router` **2.3초**, OpenAI/Anthropic 2턴 프록시 **2.3초**, 무응답 기본 라우트 폴백 **3.0초**(HTTP) / **5.2초**(`claude-cli`), `58` Rattle 정적 패리티 체크(`rattleCompilerExecuted: false`) |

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
