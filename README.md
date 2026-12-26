# jeo-bot

**Rust SuperAgent Secretary Bot Framework + Rattle Verified Policy Core + Thin Cross-Platform npm CLI**

[English](./README.md) · [한국어](./README.ko.md)

`jeo-bot` mirrors the domain structure of [`jeo-code`](https://github.com/akillness/jeo-code) while re-architecting the entire bot runtime in **zero-`unsafe` Rust 2021** (MSRV `1.87`), paired with a lean SQLite WAL store, multi-provider LLM router (`ureq` + `rustls`), scoped MCP stdio transport, Orca-free orchestration backend resolver (`tmux` → `headless`), and a thin cross-platform npm launcher (`jeo-bot` / `jb`).

## Architecture

```mermaid
flowchart TD
    User["User or Script"] --> NpmCli["Thin npm CLI (bin/jeo-bot.mjs)"]
    NpmCli --> Bin["Native Binary (crates/jeo-bot-cli)"]
    Bin --> Bots["Bot Orchestrator (crates/jeo-bot-bots)"]
    Bin --> Orch["Orch & Daemon (crates/jeo-bot-orch)"]
    Bots --> Agent["Secretary Prompt & Guards (crates/jeo-bot-agent)"]
    Bots --> Ai["LLM Router ureq/rustls (crates/jeo-bot-ai)"]
    Bots --> Mcp["Scoped MCP stdio (crates/jeo-bot-mcp)"]
    Bots --> Store["SQLite WAL + FTS5 (crates/jeo-bot-store)"]
    Agent --> Policy["Policy Mirror (crates/jeo-bot-policy)"]
    Bots --> Policy
    Mcp --> Policy
    Orch --> Policy
    Store --> Types["Domain Types (crates/jeo-bot-types)"]
    Policy --> Types
    Rattle["Rattle Specs (rattle/crates/*)"] -.->|"Static parity (no local compiler run)"| Policy
```

## Multi-Bot Room Handoff & Sequence-Fenced Stop

```mermaid
sequenceDiagram
    participant H as Human
    participant CLI as jeo-bot CLI
    participant DB as SQLite WAL (SAVEPOINT)
    participant A as Bot alpha
    participant B as Bot beta

    H->>CLI: room post ops check @alpha
    CLI->>DB: SAVEPOINT insert msg 1 and reserve @alpha (hop 1/4)
    DB-->>CLI: queued handoff ho-1 (source_seq=1)
    CLI->>A: turn with group-room context
    A-->>CLI: reply over to @beta
    CLI->>DB: SAVEPOINT append msg 2 and reserve @beta (hop 2/4)
    CLI->>B: turn with group-room context
    B-->>CLI: reply NO_REPLY (quiet suppression)
    CLI->>DB: mark handoff quiet (no message appended)
    H->>CLI: room stop ops
    CLI->>DB: SAVEPOINT set stopped_through_seq = MAX(seq) and cancel queued/running
```

## `jeo-code` → `jeo-bot` Structural Mapping

| `jeo-code` Source | `jeo-bot` Crate | Responsibility |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | Shared domain types (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | Pure-Rust, zero-`unsafe` mirror of `rattle/crates/*`: tool gates, room `@mention` parser & caps, `ORCA_`-stripping env filter, secret redactor, cron FSM, CUA risk policy, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL (`busy_timeout` before `WAL`), `SAVEPOINT` transactions, bot registry (`0700`/`0600`), FTS5 memory + 14-day tombstone, audit ledger |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | Lean `ureq` + `rustls` router (Anthropic, OpenAI/Codex-compat, Gemini, Ollama) + deterministic offline `--dry-run` mock mode |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | Per-bot `tools.json` validation, clean URL/secret checks, JSON-RPC 2.0 stdio transport (NDJSON + `Content-Length`), allowlist filtering |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + `MEMORY.md` (200-line cap) + `skills/*.md` prompt assembler, fence escaping, repeat/step loop guard, tool/CUA gate |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, atomic WAL room handoffs, isolated child env, scheduler tick loop, webhook hook, opt-in secret-redacted `import` |
| `src/orch/`, `src/server/`, `native/jeo-botd` | `crates/jeo-bot-orch` | Orca-free backend resolver (`tmux` → `headless`; `orca` opt-in only) + loopback HTTP/JSON-RPC daemon (`/healthz`, bearer auth, CSRF `Origin` block, rate limiter) |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` binary + interactive Secretary REPL (`/bots`, `/room`, `/schedule`, `/memory`, `/policy`, `/doctor`, `/help`, `/exit`) |

## Honest Rattle Verification Status

> **Important**: `rattle/` contains 4 specification crates (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`) following upstream [`anthropics/rattle`](https://github.com/anthropics/rattle) commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (`Apache-2.0`, research preview, not security audited).
>
> Because upstream Rattle requires **x86-64 Linux, AVX2, 32 GiB RAM, and Bazel**, the `rattle` / `antt` proof-checking compilers were **NOT executed** on Apple Silicon (`arm64`) macOS. This repository runs **static parity checks** (`node scripts/check-rattle-parity.mjs`) and **Rust mirror tests** (`cargo test --workspace`, `jeo-bot policy verify`). Full x86-64 Linux proof-checking instructions live in [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

## Quickstart

```bash
# Build native release binary (Rust >= 1.87)
cargo build --release --bin jeo-bot

# Verify environment & policy mirror
node bin/jeo-bot.mjs doctor
node bin/jeo-bot.mjs policy verify

# Create two readonly secretary bots
node bin/jeo-bot.mjs create Alpha --slug alpha --workspace "$PWD" --access readonly
node bin/jeo-bot.mjs create Beta  --slug beta  --workspace "$PWD" --access readonly

# Ask a bot in offline dry-run mode
node bin/jeo-bot.mjs ask alpha "Summarize today's priorities" --dry-run

# Create a room and run a bounded multi-bot @mention handoff
ROOM_ID=$(node bin/jeo-bot.mjs room create ops --members alpha,beta --max-hops 4 --max-turns 12 --json | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")
node bin/jeo-bot.mjs room post "$ROOM_ID" "Draft checklist @alpha" --dry-run --mock-reply "alpha=Review @beta" --mock-reply "beta=NO_REPLY"
node bin/jeo-bot.mjs room stop "$ROOM_ID"

# Manage FTS5 memory & schedules
node bin/jeo-bot.mjs memory add alpha "Prefer concise morning briefs" --tags schedule
node bin/jeo-bot.mjs memory search morning --bot alpha
node bin/jeo-bot.mjs schedule add --bot alpha --name morning --cron "0 9 * * 1-5" --prompt "Daily brief"
node bin/jeo-bot.mjs schedule tick --dry-run

# Check Orca-free orchestration backends & optional import
node bin/jeo-bot.mjs orch backends
node bin/jeo-bot.mjs import --dry-run --json

# Launch local loopback HTTP/JSON-RPC daemon
node bin/jeo-bot.mjs serve --host 127.0.0.1 --port 7878
```

## Security Highlights

- `#![forbid(unsafe_code)]` enforced across all 9 Rust crates.
- Strict `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` intersection in `readonly` mode.
- `build_bot_child_env` allowlist strips `ORCA_*`, messaging tokens (`DISCORD_*`, `TELEGRAM_*`, `SLACK_*`), and unlisted host secrets (`GITHUB_TOKEN`, `AWS_*`, etc.).
- Zero raw secret keys allowed in `bot.json` or `tools.json`; private file/dir modes (`0600`/`0700`) on Unix.
- Loopback-only daemon bind by default, CSPRNG bearer token verified in constant time, browser `Origin` CSRF guard, and bounded per-IP rate limiting.
- CUA risk guard blocks `com.apple.Passwords` / credential managers, `cmd+...+q` variants, and split dangerous terminal payloads.
- SQLite WAL (`busy_timeout = 5000` before `journal_mode = WAL`) with atomic `SAVEPOINT` transactions and sequence-fenced `stop_room`.

## Documentation

- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)
- [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)
- [`docs/NPM_RELEASE.md`](./docs/NPM_RELEASE.md)
- [`CHANGELOG.md`](./CHANGELOG.md)
- [`NOTICE`](./NOTICE) · [`LICENSE`](./LICENSE)
