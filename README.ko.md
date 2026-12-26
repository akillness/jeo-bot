# jeo-bot

![jeo-bot Hero](./docs/assets/jeo-bot-hero.png)

**Rust SuperAgent 비서 봇 프레임워크 + Rattle 검증 정책 코어 + 얇은 크로스플랫폼 npm CLI**

[English](./README.md) · [한국어](./README.ko.md)

`jeo-bot`은 [`jeo-code`](https://github.com/akillness/jeo-code)의 도메인 구조를 그대로 미러링하면서, 전체 런타임을 **zero-`unsafe` Rust 2021**(MSRV `1.87`)으로 재아키텍처링한 비서 봇 프레임워크입니다. 경량 SQLite WAL 저장소, `ureq` + `rustls` 기반 멀티 프로바이더 LLM 라우터(로컬 `claude-cli` 어댑터 포함), 스코프 제한 MCP stdio 전송, 독립 실행 네이티브 오케스트레이션 백엔드(`tmux` → `headless`), 그리고 얇은 npm 런처(`jeo-bot` / `jb`)를 제공합니다.

## 아키텍처

![jeo-bot Architecture](./docs/assets/jeo-bot-architecture.png)

```mermaid
flowchart TD
    User["사용자 또는 스크립트"] --> NpmCli["얇은 npm CLI (bin/jeo-bot.mjs)"]
    NpmCli --> Bin["네이티브 바이너리 (crates/jeo-bot-cli)"]
    Bin --> Bots["봇 오케스트레이터 (crates/jeo-bot-bots)"]
    Bin --> Orch["오케스트레이션 및 데몬 (crates/jeo-bot-orch)"]
    Bots --> Agent["비서 프롬프트 및 가드 (crates/jeo-bot-agent)"]
    Bots --> Ai["LLM 라우터 및 claude-cli (crates/jeo-bot-ai)"]
    Bots --> Mcp["스코프 제한 MCP stdio (crates/jeo-bot-mcp)"]
    Bots --> Store["SQLite WAL + FTS5 (crates/jeo-bot-store)"]
    Agent --> Policy["정책 미러 (crates/jeo-bot-policy)"]
    Bots --> Policy
    Mcp --> Policy
    Orch --> Policy
    Store --> Types["도메인 타입 (crates/jeo-bot-types)"]
    Policy --> Types
    Rattle["Rattle 명세 (rattle/crates/*)"] -.->|"정적 패리티 검증 (로컬 컴파일러 미실행)"| Policy
```

## 멀티 봇 룸 핸드오프 및 시퀀스 펜스 중단

```mermaid
sequenceDiagram
    participant H as 사용자
    participant CLI as jeo-bot CLI
    participant DB as SQLite WAL (BEGIN IMMEDIATE)
    participant A as alpha 봇
    participant B as beta 봇

    H->>CLI: room post <room_id> check @alpha
    CLI->>DB: BEGIN IMMEDIATE 메시지 1 저장 및 @alpha 예약 (hop 1/4)
    DB-->>CLI: 핸드오프 ho-1 큐잉 (source_seq=1)
    CLI->>A: group-room 컨텍스트로 턴 실행
    A-->>CLI: over to @beta 응답
    CLI->>DB: BEGIN IMMEDIATE 메시지 2 저장 및 @beta 예약 (hop 2/4)
    CLI->>B: group-room 컨텍스트로 턴 실행
    B-->>CLI: NO_REPLY 응답 (무음 억제)
    CLI->>DB: 핸드오프를 quiet 상태로 기록 (메시지 미추가)
    H->>CLI: room stop <room_id>
    CLI->>DB: BEGIN IMMEDIATE stopped_through_seq = MAX(seq) 갱신 및 대기/실행 취소
```

## 설치방법

### 1. npm CLI (`jeo-bot` / `jb`)

Node.js `>= 20` 환경이 필요합니다. npm 패키지는 `bin/jeo-bot.mjs` 얇은 런처이며 `JEO_BOT_BIN`, `$JEO_BOT_HOME/bin`, `dist/`, `~/.jeo-bot/bin`, `target/release/`, `target/debug/` 경로에서 네이티브 바이너리를 실행합니다.

```bash
# 1단계: 얇은 런처 전역 설치 (`jeo-bot` / `jb` 명령 제공)
# 참고: 새 머신에서는 `jeo-bot --version` 실행 전에 아래 2단계(바이너리 다운로드 또는 소스 빌드)가 필요합니다.
npm install -g jeo-bot

# 전역 설치 없이 런처 호출 (마찬가지로 2단계 필요)
npx jeo-bot --version
```

### 2. GitHub Releases 사전 빌드 바이너리

[GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest)에서 OS/아키텍처에 맞는 파일(`jeo-bot-darwin-arm64`, `jeo-bot-darwin-x64`, `jeo-bot-linux-x64`, `jeo-bot-win32-x64.exe`)을 내려받아 SHA-256 해시를 릴리스 메타데이터와 대조한 뒤 실행하세요.

```bash
# macOS (Apple Silicon)
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-darwin-arm64" \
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

별도 경로의 바이너리를 지정하려면 `JEO_BOT_BIN=/path/to/jeo-bot` 환경 변수를 사용하세요.

### 3. 소스 빌드 (Rust `>= 1.87`)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot
cargo build --release --bin jeo-bot
node bin/jeo-bot.mjs --version
```

## 실행방법 및 빠른 시작

### 진단 및 초기화

```bash
jeo-bot doctor
jeo-bot doctor --json
jeo-bot policy verify
jeo-bot init
```

### 봇 생성 및 질의 (`dry-run` / `claude-cli` / API 키 프로바이더)

지원 프로바이더:
- `mock` (오프라인 `--dry-run`)
- `claude-cli` (로컬에 `claude auth login`으로 로그인된 Claude Code CLI를 직접 호출; 토큰 복사 없이 격리된 환경 변수로 실행)
- `anthropic` (`ANTHROPIC_API_KEY`)
- `openai` (`OPENAI_API_KEY`, 선택 `OPENAI_BASE_URL`)
- `gemini` (`GEMINI_API_KEY` 또는 `GOOGLE_API_KEY`)
- `openrouter` (`OPENROUTER_API_KEY`)
- `ollama` (`OLLAMA_HOST`, 기본 `http://127.0.0.1:11434`)
- `router` (`jeo-bot setup` 또는 `jeo-bot router`로 설정하는 스마트 자동 라우팅 및 서킷 브레이커 폴백)

`jeo-bot setup`, `jeo-bot router`, 자동 폴백, 텍스트 전용 OpenAI/Anthropic 호환 채팅 프록시(`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`) 가이드는 **[`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)**(영문: **[`docs/ROUTER.md`](./docs/ROUTER.md)**)를 참고하세요.

```bash
# 읽기 전용 비서 봇 생성
jeo-bot create Secretary --slug secretary --workspace "$PWD" --access readonly --provider claude-cli
jeo-bot create Reviewer  --slug reviewer  --workspace "$PWD" --access readonly --provider claude-cli

# 오프라인 드라이런
jeo-bot ask secretary "오늘 우선순위를 요약해줘" --dry-run

# 로컬 Claude Code 로그인 계정으로 실실행 (선택: --claude-config-dir / CLAUDE_CONFIG_DIR)
claude auth status
jeo-bot ask secretary "한 줄로 자기소개하고 2+3=?" --provider claude-cli
jeo-bot ask secretary "간단 점검" --provider claude-cli --model sonnet --timeout-secs 60 --json

# API 키 또는 로컬 Ollama 프로바이더 실행
jeo-bot ask secretary "안녕하세요" --provider anthropic
jeo-bot ask secretary "안녕하세요" --provider openai --model gpt-4o-mini
jeo-bot ask secretary "안녕하세요" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jeo-bot ask secretary "안녕하세요" --provider ollama
```

### 멀티 봇 룸 (`@mention` 핸드오프 및 중단 펜스)

```bash
ROOM_ID=$(jeo-bot room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# NO_REPLY 무음 억제 포함 드라이런 핸드오프
jeo-bot room post "$ROOM_ID" "체크리스트 초안 @secretary" \
  --dry-run --mock-reply "secretary=검토 @reviewer" --mock-reply "reviewer=NO_REPLY"

# claude-cli 실연동 핸드오프
jeo-bot room post "$ROOM_ID" "@secretary 한 줄로 점검하고 @reviewer 에게 확인 요청해줘." --provider claude-cli

# 기록 조회 및 시퀀스 펜스 중단
jeo-bot room history "$ROOM_ID"
jeo-bot room stop "$ROOM_ID"
```

### 스케줄, Discord & Slack 채널, 메모리, MCP, 오케스트레이션, 가져오기 및 데몬

Discord & Slack 설정, SSRF 호스트 핀닝, HMAC-SHA256 / Ed25519 검증, 로컬 폴링 및 서명 검증 HTTP 인그레스 상세 가이드는 **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)**(영문: **[`docs/CHANNELS.md`](./docs/CHANNELS.md)**)를 참고하세요.

```bash
# Discord & Slack 채널 (환경 변수 이름만 저장, 평문 시크릿 금지)
jeo-bot channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jeo-bot channel list
jeo-bot channel show ops-slack
jeo-bot channel test ops-slack --dry-run --json
jeo-bot channel send ops-slack --message "일일 상태" --dry-run
jeo-bot channel listen ops-slack --once --interval-secs 5 --dry-run

# 3계층 비서 메모리 (Core / Recall FTS5 / Archival + 14일 삭제 가드)
jeo-bot memory add secretary "간결한 아침 브리핑 선호" --tags schedule
jeo-bot memory list --bot secretary
jeo-bot memory search 브리핑 --bot secretary
jeo-bot memory stats secretary
jeo-bot memory compact secretary --keep 20
jeo-bot memory forget <memory-id>

# 크론 / 주기 / 1회성 스케줄러
jeo-bot schedule add --bot secretary --name morning --cron "0 9 * * 1-5" --prompt "일일 브리핑"
jeo-bot schedule list
jeo-bot schedule tick --dry-run
jeo-bot schedule remove <rule-id>

# 봇별 MCP 설정 및 허용 목록 검증
jeo-bot mcp list secretary
jeo-bot mcp check secretary

# 독립 실행 네이티브 오케스트레이션 백엔드 확인 (tmux -> headless)
jeo-bot orch backends
jeo-bot orch status

# 이식형 봇 디렉터리 시크릿 마스킹 가져오기 (SOUL.md, MEMORY.md, bot.json)
jeo-bot import --source /path/to/bot-dir --dry-run --json

# 루프백 HTTP/JSON-RPC 데몬 (/healthz + CSPRNG bearer 토큰)
jeo-bot serve --host 127.0.0.1 --port 7878
curl -fsS http://127.0.0.1:7878/healthz

# 대화형 비서 REPL (/bots /room /schedule /memory /policy /doctor /help /exit)
jeo-bot
jeo-bot chat --bot secretary --live --provider claude-cli
```

## 토큰 최적화 및 3계층 메모리 (`jeo-skills` 참고)

`jeo-bot`은 `jeo-skills`나 외부 오케스트레이터에 대한 런타임 의존성 없이, 순수 zero-`unsafe` Rust로 토큰 절감 및 3계층 메모리를 구현합니다.

1. **Tier-1 `SKILL.toon` 우선 + Top-K 라우팅 및 기권(Abstention)**:
   - `skills/<name>/SKILL.toon`(`SKILL_TOON_MAX_BYTES = 1536` 상한)을 `SKILL.md`보다 우선 로드하며, 플랫 `.toon`/`.md` 파일도 지원합니다.
   - 사용자 프롬프트와 어휘 점수를 매겨 상위 `DEFAULT_SKILL_TOP_K = 3`개(`DEFAULT_SKILLS_BUDGET_CHARS = 6144` 이내)만 주입하며, 일상 대화에는 `0`개만 주입(기권)합니다.
   - `--skills-dir <dir>`(또는 `bot.skills_dirs`)로 외부 스킬 카탈로그를 읽기 전용 옵트인 연결할 수 있으며 심볼릭 링크 거부, 보호 경로 차단, 시크릿 마스킹을 강제합니다.
2. **프롬프트 캐시 친화적 정적→동적 조립 및 텔레메트리**:
   - `<bot-persona>` → `<bot-memory tier="core">`(`4096`자, 삭제 가드 적용) → `<bot-skills>`(질의 라우팅 상위 `3`개) → `<bot-memory tier="recall">`(FTS5 상위 `6`건, `3072`자, Core 중복 제거·삭제 가드 적용) → `<group-room>`(최근 `16`개 메시지 / `16384`자 상한, `<room-message>` 태그 격리, SQL `COUNT(*)` 기반 생략 수 표시) 순서를 유지합니다.
   - `jeo-bot ask --json` 응답의 `budget`(`PromptBudgetStats`)에서 절감 토큰, 절감률, `SKILL.toon` 사용 수, recall 히트 수 등을 확인할 수 있습니다.
3. **3계층 메모리 (`Core` / `Recall FTS5` / `Archival` + 14일 삭제 가드)**:
   - **Core**: `MEMORY.md` (`BOT_MEMORY_LINE_CAP = 200` 및 예산 상한)
   - **Recall**: SQLite FTS5 BM25 검색 기반 필요 시 주입 (14일 `.forgotten.json` 가드 준수)
   - **Archival**: `memory/*.md` / `memory/archive.md` (전체 자동 주입 금지)
   - `jeo-bot memory stats <bot> [--json]`으로 계층별 통계를 확인하고, `jeo-bot memory compact <bot> [--keep <n>] [--json]`으로 오래된 Core 라인을 Recall FTS5와 `memory/archive.md`로 원자적 이관할 수 있습니다.

## `jeo-code` → `jeo-bot` 구조 매핑

| `jeo-code` 경로 | `jeo-bot` 크레이트 | 역할 |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | 공용 도메인 타입 (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | `rattle/crates/*`의 순수 Rust 미러 (zero `unsafe`): 도구 게이트, 룸 `@mention` 파서/상한, 엄격 화이트리스트 환경 필터(`LD_*` / 메신저 토큰 제거), 시크릿 마스킹, 크론 FSM, CUA 위험 정책, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL(`busy_timeout` 선적용), `BEGIN IMMEDIATE` 트랜잭션, 봇 레지스트리(`0700`/`0600`), FTS5 메모리 및 14일 삭제 가드, 감사 로그 |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | `ureq` + `rustls` 기반 멀티 프로바이더 라우터(Anthropic, OpenAI, Gemini, Ollama), 격리 실행 로컬 `claude-cli` 어댑터, 오프라인 `--dry-run` 목 모드 |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | 봇별 `tools.json` 검증, URL/시크릿 검사, JSON-RPC 2.0 stdio 전송(NDJSON + `Content-Length`), 허용 목록 필터 |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md`(200줄 제한) + FTS5 Recall + Tier-1 `SKILL.toon`/`SKILL.md` 라우팅, 펜스 이스케이프, 루프 가드, 도구/CUA 게이트 |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, 원자적 WAL 룸 핸드오프, 격리 자식 환경, 스케줄러 틱, 웹훅 훅, 시크릿 마스킹 `import` |
| `src/orch/`, `src/server/`, `native/jeo-botd` | `crates/jeo-bot-orch` | 독립 실행 네이티브 백엔드 리졸버(`tmux` → `headless`) + 루프백 HTTP/JSON-RPC 데몬 |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` 바이너리 및 대화형 비서 REPL (`/bots`, `/room`, `/schedule`, `/memory`, `/policy`, `/doctor`, `/help`, `/exit`) |

## 평가 및 벤치마크 결과

상세 수치 표, 측정 방법론, 교차 리뷰 항목별 추적표는 **[`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)**(영문: **[`docs/EVALUATION.md`](./docs/EVALUATION.md)**)에서 확인할 수 있습니다.

| 지표 | 검증 결과 |
|---|---|
| Claude 실질의 `ask` (`claude-opus-5-6`) | **2.2초**, `dry_run: false`, 정답 확인 |
| 2-봇 룸 실연동 `room post` (`@mention` 핸드오프) | **10.9초**, 봇 응답 3건, 핸드오프 4건 (3 `done`, 1 `quiet`), 최대 hop 2 |
| 토큰 절감률 (`SKILL.toon` + Top-K + 기권) | 실질의 **96%** (`3,911 → 147`), 다중 스킬 **97%** (`4,942 → 121`), 기권 **99%** (`4,906 → 49`) |
| 멀티 프로세스 SQLite 동시성 (동일 룸 `40p`) | `24/40` 실패 + `running` 1건 고착 (`f7766c5`) → **`0/40` 실패, 고착 0건** (`652910d`) |
| 멀티 프로세스 SQLite 동시성 (개별 룸 `10p × 10`) | `64/100` 실패 (`f7766c5`) → **`0/100` 실패, locked 0건** (`652910d`) |
| Round 3 검증 및 Pass 2c | **PASS** (공개 노출 조건 Pass 2c 해소); `0C / 0H`; Claude 실연동 `ask` **2.62초**, **97%** 절감(`3,829 → 88`), 동시 Slack 3건 ACK **15–19 ms** / 응답 **6.8초**, `84` 버스트 `72` 수락 + `12` `503`, `40×5` **`0/200`**; `R3-M1`, `R3-M2`, 패닉 가드 및 `R3-L1/L2/L4/L5/L6` 조치; `R3-L3` 문서화; `M1` **`v0.2.0`에서 종결 (Closed in `v0.2.0`)** |
| 스마트 라우터 & 호환 프록시 (`v0.3.0`) | 라이브 `ask --provider router` **2.3초**, OpenAI/Anthropic 2턴 프록시 **2.3초**, 무응답 기본 라우트 폴백 **3.0초**(HTTP) / **5.2초**(`claude-cli`), `58` Rattle 정적 패리티 체크(`rattleCompilerExecuted: false`), `R1`/`R2`/`L13` 하드닝 완료 |

## Rattle 검증 현황 (정직한 고지)

> `rattle/`의 4개 명세 크레이트(`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`)는 [`anthropics/rattle`](https://github.com/anthropics/rattle) 커밋 `3237c1496bb7566637d2bacf51c67d8c984d4e56`(`Apache-2.0`, 리서치 프리뷰, 보안 감사 미수행) 문법을 따릅니다.
>
> 업스트림 Rattle 컴파일러는 **x86-64 Linux, AVX2, 32 GiB RAM, Bazel**이 필요하므로, Apple Silicon(`arm64`) macOS 환경에서는 **`rattle`/`antt` 컴파일러로 증명을 기계 검증하지 않았습니다**. 대신 `node scripts/check-rattle-parity.mjs` 정적 패리티 검사와 `cargo test --workspace`, `jeo-bot policy verify` 런타임 검사를 통과합니다. x86-64 Linux 검증 절차는 [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)를 참고하세요.

## 보안 특징

- 9개 전체 Rust 크레이트에 `#![forbid(unsafe_code)]` 강제.
- `readonly` 모드에서 `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` 엄격 교집합 적용.
- `build_bot_child_env` 엄격 화이트리스트가 메신저 토큰(`DISCORD_*`, `TELEGRAM_*`, `SLACK_*`), 링커 인젝션 변수(`LD_*`, `DYLD_*`, `NODE_OPTIONS`), 외부 하네스 변수, 미등록 호스트 시크릿(`GITHUB_TOKEN`, `AWS_*`, `CLAUDECODE` 등)을 모두 제거.
- `claude-cli`는 셸 보간 없이 명시적 argv로 실행하며 사용자 프롬프트는 stdin, 시스템 프롬프트는 `0600` RAII 임시 파일(`--system-prompt-file`)로 전달합니다(`--tools ""`, `--permission-mode dontAsk`, `--no-session-persistence`, `--safe-mode` 및 구버전 `--setting-sources ""` 폴백, 타임아웃/출력 상한, 오류 시크릿 마스킹).
- `bot.json` / `tools.json` 내 평문 시크릿 키 저장 금지 및 Unix `0600`/`0700` 권한 적용.
- 기본 루프백 바인드, 상수 시간 bearer 토큰 검증, `Origin` CSRF 차단, IP별 레이트 리미트 적용.
- CUA 위험 정책으로 `com.apple.Passwords` 및 `cmd+...+q` 변형 단축키, 분할 위험 명령 차단.
- SQLite WAL(`busy_timeout = 10000` 선적용)과 최외곽 `BEGIN IMMEDIATE` 쓰기 트랜잭션(중첩 시 `SAVEPOINT`), 시퀀스 펜스 기반 `stop_room` 적용.

## 문서

- [`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md) · [`docs/ROUTER.md`](./docs/ROUTER.md)
- [`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md) · [`docs/CHANNELS.md`](./docs/CHANNELS.md)
- [`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md) · [`docs/EVALUATION.md`](./docs/EVALUATION.md)
- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)
- [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)
- [`docs/NPM_RELEASE.md`](./docs/NPM_RELEASE.md)
- [`CHANGELOG.md`](./CHANGELOG.md)
- [`NOTICE`](./NOTICE) · [`LICENSE`](./LICENSE)
