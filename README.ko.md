# jeo-bot

**Rust SuperAgent 비서 봇 프레임워크 + Rattle 검증 정책 코어 + 얇은 크로스플랫폼 npm CLI**

[English](./README.md) · [한국어](./README.ko.md)

`jeo-bot`은 [`jeo-code`](https://github.com/akillness/jeo-code)의 도메인 구조를 그대로 미러링하면서, 전체 런타임을 **zero-`unsafe` Rust 2021**(MSRV `1.87`)으로 재아키텍처링한 비서 봇 프레임워크입니다. 경량 SQLite WAL 저장소, `ureq` + `rustls` 기반 멀티 프로바이더 LLM 라우터, 스코프 제한 MCP stdio 전송, Orca 없이 동작하는 오케스트레이션 백엔드(`tmux` → `headless`), 그리고 얇은 npm 런처(`jeo-bot` / `jb`)를 제공합니다.

## 아키텍처

```mermaid
flowchart TD
    User["사용자 또는 스크립트"] --> NpmCli["얇은 npm CLI (bin/jeo-bot.mjs)"]
    NpmCli --> Bin["네이티브 바이너리 (crates/jeo-bot-cli)"]
    Bin --> Bots["봇 오케스트레이터 (crates/jeo-bot-bots)"]
    Bin --> Orch["오케스트레이션 및 데몬 (crates/jeo-bot-orch)"]
    Bots --> Agent["비서 프롬프트 및 가드 (crates/jeo-bot-agent)"]
    Bots --> Ai["LLM 라우터 ureq/rustls (crates/jeo-bot-ai)"]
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
    participant DB as SQLite WAL (SAVEPOINT)
    participant A as alpha 봇
    participant B as beta 봇

    H->>CLI: room post ops check @alpha
    CLI->>DB: SAVEPOINT 메시지 1 저장 및 @alpha 예약 (hop 1/4)
    DB-->>CLI: 핸드오프 ho-1 큐잉 (source_seq=1)
    CLI->>A: group-room 컨텍스트로 턴 실행
    A-->>CLI: over to @beta 응답
    CLI->>DB: SAVEPOINT 메시지 2 저장 및 @beta 예약 (hop 2/4)
    CLI->>B: group-room 컨텍스트로 턴 실행
    B-->>CLI: NO_REPLY 응답 (무음 억제)
    CLI->>DB: 핸드오프를 quiet 상태로 기록 (메시지 미추가)
    H->>CLI: room stop ops
    CLI->>DB: SAVEPOINT stopped_through_seq = MAX(seq) 갱신 및 대기/실행 취소
```

## `jeo-code` → `jeo-bot` 구조 매핑

| `jeo-code` 경로 | `jeo-bot` 크레이트 | 역할 |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | 공용 도메인 타입 (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | `rattle/crates/*`의 순수 Rust 미러 (zero `unsafe`): 도구 게이트, 룸 `@mention` 파서/상한, `ORCA_` 제거 환경 필터, 시크릿 마스킹, 크론 FSM, CUA 위험 정책, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL(`busy_timeout` 선적용), `SAVEPOINT` 트랜잭션, 봇 레지스트리(`0700`/`0600`), FTS5 메모리 및 14일 삭제 가드, 감사 로그 |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | `ureq` + `rustls` 기반 멀티 프로바이더 라우터(Anthropic, OpenAI, Gemini, Ollama) + 오프라인 `--dry-run` 목 모드 |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | 봇별 `tools.json` 검증, URL/시크릿 검사, JSON-RPC 2.0 stdio 전송(NDJSON + `Content-Length`), 허용 목록 필터 |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + `MEMORY.md`(200줄 제한) + `skills/*.md` 프롬프트 조립, 펜스 이스케이프, 루프 가드, 도구/CUA 게이트 |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, 원자적 WAL 룸 핸드오프, 격리 자식 환경, 스케줄러 틱, 웹훅 훅, 시크릿 마스킹 `import` |
| `src/orch/`, `src/server/`, `native/jeo-botd` | `crates/jeo-bot-orch` | Orca-free 백엔드 리졸버(`tmux` → `headless`, `orca`는 명시적 옵트인 전용) + 루프백 HTTP/JSON-RPC 데몬 |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` 바이너리 및 대화형 비서 REPL (`/bots`, `/room`, `/schedule`, `/memory`, `/policy`, `/doctor`, `/help`, `/exit`) |

## Rattle 검증 현황 (정직한 고지)

> `rattle/`의 4개 명세 크레이트(`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`)는 [`anthropics/rattle`](https://github.com/anthropics/rattle) 커밋 `3237c1496bb7566637d2bacf51c67d8c984d4e56`(`Apache-2.0`, 리서치 프리뷰, 보안 감사 미수행) 문법을 따릅니다.
>
> 업스트림 Rattle 컴파일러는 **x86-64 Linux, AVX2, 32 GiB RAM, Bazel**이 필요하므로, Apple Silicon(`arm64`) macOS 환경에서는 **`rattle`/`antt` 컴파일러로 증명을 기계 검증하지 않았습니다**. 대신 `node scripts/check-rattle-parity.mjs` 정적 패리티 검사와 `cargo test --workspace`, `jeo-bot policy verify` 런타임 검사를 통과합니다. x86-64 Linux 검증 절차는 [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)를 참고하세요.

## 빠른 시작

```bash
# 네이티브 릴리스 바이너리 빌드 (Rust >= 1.87)
cargo build --release --bin jeo-bot

# 환경 및 정책 미러 점검
node bin/jeo-bot.mjs doctor
node bin/jeo-bot.mjs policy verify

# 읽기 전용 비서 봇 생성 및 오프라인 질의
node bin/jeo-bot.mjs create Alpha --slug alpha --workspace "$PWD" --access readonly
node bin/jeo-bot.mjs ask alpha "오늘 우선순위를 요약해줘" --dry-run

# Orca 없는 백엔드 확인 및 기존 봇 가져오기(dry-run)
node bin/jeo-bot.mjs orch backends
node bin/jeo-bot.mjs import --dry-run --json
```

## 보안 특징

- 9개 전체 Rust 크레이트에 `#![forbid(unsafe_code)]` 강제.
- `readonly` 모드에서 `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` 엄격 교집합 적용.
- `build_bot_child_env`가 `ORCA_*`, 메신저 토큰(`DISCORD_*`, `TELEGRAM_*`, `SLACK_*`), 미등록 호스트 시크릿을 모두 제거.
- `bot.json` / `tools.json` 내 평문 시크릿 키 저장 금지 및 Unix `0600`/`0700` 권한 적용.
- 기본 루프백 바인드, 상수 시간 bearer 토큰 검증, `Origin` CSRF 차단, IP별 레이트 리미트 적용.
- CUA 위험 정책으로 `com.apple.Passwords` 및 `cmd+...+q` 변형 단축키, 분할 위험 명령 차단.
