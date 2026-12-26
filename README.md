# jeo-bot

![jeo-bot Hero](./docs/assets/jeo-bot-hero.png)

**Rust SuperAgent Secretary Bot Framework + Rattle Verified Policy Core + Thin Cross-Platform npm CLI**

[English](./README.md) · [한국어](./README.ko.md)

`jeo-bot` mirrors the domain structure of [`jeo-code`](https://github.com/akillness/jeo-code) while re-architecting the entire bot runtime in **zero-`unsafe` Rust 2021** (MSRV `1.87`), paired with a lean SQLite WAL store, multi-provider LLM router (`ureq` + `rustls` plus local `claude-cli`), scoped MCP stdio transport, standalone native orchestration backend resolver (`tmux` → `headless`), and a thin cross-platform npm launcher (`jeo-bot` / `jb`).

## Architecture

![jeo-bot Architecture](./docs/assets/jeo-bot-architecture.png)

```mermaid
flowchart TD
    User["User or Script"] --> NpmCli["Thin npm CLI (bin/jeo-bot.mjs)"]
    NpmCli --> Bin["Native Binary (crates/jeo-bot-cli)"]
    Bin --> Bots["Bot Orchestrator (crates/jeo-bot-bots)"]
    Bin --> Orch["Orch & Daemon (crates/jeo-bot-orch)"]
    Bots --> Agent["Secretary Prompt & Guards (crates/jeo-bot-agent)"]
    Bots --> Ai["LLM Router & claude-cli (crates/jeo-bot-ai)"]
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
    participant DB as SQLite WAL (BEGIN IMMEDIATE)
    participant A as Bot alpha
    participant B as Bot beta

    H->>CLI: room post <room_id> check @alpha
    CLI->>DB: BEGIN IMMEDIATE insert msg 1 and reserve @alpha (hop 1/4)
    DB-->>CLI: queued handoff ho-1 (source_seq=1)
    CLI->>A: turn with group-room context
    A-->>CLI: reply over to @beta
    CLI->>DB: BEGIN IMMEDIATE append msg 2 and reserve @beta (hop 2/4)
    CLI->>B: turn with group-room context
    B-->>CLI: reply NO_REPLY (quiet suppression)
    CLI->>DB: mark handoff quiet (no message appended)
    H->>CLI: room stop <room_id>
    CLI->>DB: BEGIN IMMEDIATE set stopped_through_seq = MAX(seq) and cancel queued/running
```

## Installation

### 1. npm CLI (`jeo-bot` / `jb`)

Requires Node.js `>= 20`. The npm package is a thin launcher (`bin/jeo-bot.mjs`) that invokes the native `jeo-bot` binary from `JEO_BOT_BIN`, `$JEO_BOT_HOME/bin`, `dist/`, `~/.jeo-bot/bin`, `target/release/`, or `target/debug/`.

```bash
# Step 1: Install the thin launcher globally (provides `jeo-bot` / `jb`)
# NOTE: On a clean machine, Step 2 (binary download or source build) is required
# before `jeo-bot --version` succeeds.
npm install -g jeo-bot

# Or invoke the launcher without global installation (also requires Step 2)
npx jeo-bot --version
```

### 2. Prebuilt Binaries (GitHub Releases)

Download the matching asset from [GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest) (`jeo-bot-darwin-arm64`, `jeo-bot-darwin-x64`, `jeo-bot-linux-x64`, `jeo-bot-win32-x64.exe`) and verify its SHA-256 digest against the release metadata before running:

```bash
# macOS (Apple Silicon) example
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-darwin-arm64" \
  -o ~/.jeo-bot/bin/jeo-bot
shasum -a 256 ~/.jeo-bot/bin/jeo-bot
chmod +x ~/.jeo-bot/bin/jeo-bot

# Linux (x64) example
mkdir -p ~/.jeo-bot/bin
curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-linux-x64" \
  -o ~/.jeo-bot/bin/jeo-bot
sha256sum ~/.jeo-bot/bin/jeo-bot
chmod +x ~/.jeo-bot/bin/jeo-bot
```

```powershell
# Windows (x64 PowerShell) example
New-Item -ItemType Directory -Force "$HOME\.jeo-bot\bin" | Out-Null
Invoke-WebRequest "https://github.com/akillness/jeo-bot/releases/latest/download/jeo-bot-win32-x64.exe" `
  -OutFile "$HOME\.jeo-bot\bin\jeo-bot.exe"
Get-FileHash "$HOME\.jeo-bot\bin\jeo-bot.exe" -Algorithm SHA256
```

You can also point directly to any downloaded or custom binary via `JEO_BOT_BIN=/path/to/jeo-bot`.

### 3. Build from Source (Rust `>= 1.87`)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot
cargo build --release --bin jeo-bot
node bin/jeo-bot.mjs --version
```

## Usage & Quickstart

### Diagnostics & Initialization

```bash
jeo-bot doctor
jeo-bot doctor --json
jeo-bot policy verify
jeo-bot init
```

### Create Bots & Ask (Dry-Run, `claude-cli`, or API-Key Providers)

`jeo-bot` supports:
- `mock` (offline `--dry-run`)
- `claude-cli` (uses your locally authenticated Claude Code CLI via `claude auth login`; zero copied tokens, isolated allowlist child env stripping ambient harness vars and unrelated secrets)
- `anthropic` (`ANTHROPIC_API_KEY`)
- `openai` (`OPENAI_API_KEY`, optional `OPENAI_BASE_URL`)
- `gemini` (`GEMINI_API_KEY` or `GOOGLE_API_KEY`)
- `openrouter` (`OPENROUTER_API_KEY`)
- `ollama` (`OLLAMA_HOST`, default `http://127.0.0.1:11434`)
- `router` (smart auto-routing & circuit-breaker fallback configured via `jeo-bot setup` or `jeo-bot router`)

See **[`docs/ROUTER.md`](./docs/ROUTER.md)** (Korean: **[`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)**) for `jeo-bot setup`, `jeo-bot router`, auto-fallback, and text-only OpenAI/Anthropic compatible chat proxy usage (`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`).

```bash
# Create readonly secretary bots
jeo-bot create Secretary --slug secretary --workspace "$PWD" --access readonly --provider claude-cli
jeo-bot create Reviewer  --slug reviewer  --workspace "$PWD" --access readonly --provider claude-cli

# Offline dry-run
jeo-bot ask secretary "Summarize today's priorities" --dry-run

# Live run using your local Claude Code login (optional --claude-config-dir / CLAUDE_CONFIG_DIR)
claude auth status
jeo-bot ask secretary "Introduce yourself in one line and compute 2+3=?" --provider claude-cli
jeo-bot ask secretary "Quick check" --provider claude-cli --model sonnet --timeout-secs 60 --json

# Live run using API-key or local providers
jeo-bot ask secretary "Hello" --provider anthropic
jeo-bot ask secretary "Hello" --provider openai --model gpt-4o-mini
jeo-bot ask secretary "Hello" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jeo-bot ask secretary "Hello" --provider ollama
```

### Multi-Bot Rooms (`@mention` Handoffs & Stop Fence)

```bash
ROOM_ID=$(jeo-bot room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# Dry-run handoff with NO_REPLY quiet suppression
jeo-bot room post "$ROOM_ID" "Draft checklist @secretary" \
  --dry-run --mock-reply "secretary=Review @reviewer" --mock-reply "reviewer=NO_REPLY"

# Live handoff via claude-cli
jeo-bot room post "$ROOM_ID" "@secretary Draft a 1-line check and ask @reviewer to confirm." --provider claude-cli

# Inspect history and sequence-fenced stop
jeo-bot room history "$ROOM_ID"
jeo-bot room stop "$ROOM_ID"
```

### Schedules, Discord & Slack Channels, Memory, MCP, Orchestration, Import & Daemon

See **[`docs/CHANNELS.md`](./docs/CHANNELS.md)** (Korean: **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)**) for full Discord & Slack setup, SSRF pinning, HMAC-SHA256 / Ed25519 verification, local polling, and signed HTTP ingress details.

```bash
# Discord & Slack channels (env-var names only; zero raw secrets stored)
jeo-bot channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jeo-bot channel list
jeo-bot channel show ops-slack
jeo-bot channel test ops-slack --dry-run --json
jeo-bot channel send ops-slack --message "Daily status" --dry-run
jeo-bot channel listen ops-slack --once --interval-secs 5 --dry-run

# FTS5 persistent secretary memory (3-tier: Core / Recall FTS5 / Archival + 14-day tombstone)
jeo-bot memory add secretary "Prefer concise morning briefs" --tags schedule
jeo-bot memory list --bot secretary
jeo-bot memory search morning --bot secretary
jeo-bot memory stats secretary
jeo-bot memory compact secretary --keep 20
jeo-bot memory forget <memory-id>

# Cron / interval / once scheduler
jeo-bot schedule add --bot secretary --name morning --cron "0 9 * * 1-5" --prompt "Daily brief"
jeo-bot schedule list
jeo-bot schedule tick --dry-run
jeo-bot schedule remove <rule-id>

# Per-bot MCP config & allowlist validation
jeo-bot mcp list secretary
jeo-bot mcp check secretary

# Standalone native orchestration backends (tmux -> headless)
jeo-bot orch backends
jeo-bot orch status

# Portable secret-redacted import from any bot directory (SOUL.md, MEMORY.md, bot.json)
jeo-bot import --source /path/to/bot-dir --dry-run --json

# Loopback HTTP/JSON-RPC daemon (/healthz + CSPRNG bearer token)
jeo-bot serve --host 127.0.0.1 --port 7878
curl -fsS http://127.0.0.1:7878/healthz

# Interactive Secretary REPL (/bots /room /schedule /memory /policy /doctor /help /exit)
jeo-bot
jeo-bot chat --bot secretary --live --provider claude-cli
```

## Token Optimization & 3-Tier Memory (`jeo-skills`-Inspired)

`jeo-bot` implements native, zero-`unsafe` token-budgeting and tiered memory inspired by `jeo-skills` with zero runtime dependency on `jeo-skills` or any external orchestrator:

1. **Tier-1 `SKILL.toon` First + Top-K Routing with Abstention**:
   - Supports `skills/<name>/SKILL.toon` (capped at `SKILL_TOON_MAX_BYTES = 1536`) preferred over `SKILL.md`, plus flat `.toon`/`.md` files.
   - Scores skills lexically against the user prompt and injects only the top `DEFAULT_SKILL_TOP_K = 3` skills within `DEFAULT_SKILLS_BUDGET_CHARS = 6144`. Purely conversational turns abstain (`0` skills injected).
   - Opt-in read-only external catalogs can be attached via `--skills-dir <dir>` (or `bot.skills_dirs`); paths are canonicalized, symlink-rejected, secret-redacted, and checked against protected roots.
2. **Prompt-Cache-Friendly Static-to-Dynamic Assembly & Telemetry**:
   - Sections are emitted strictly from static to dynamic: `<bot-persona>` → `<bot-memory tier="core">` (`4096` chars, tombstone-filtered) → `<bot-skills>` (query-routed top-`3`) → `<bot-memory tier="recall">` (top `6` FTS5 hits, `3072` chars, deduped against Core, tombstone-checked) → `<group-room>` (last `16` messages within `16384` chars, wrapped in `<room-message>` tags with deterministic SQL-backed omission count).
   - `jeo-bot ask --json` includes `budget` (`PromptBudgetStats`: `estimated_full_tokens`, `estimated_injected_tokens`, `estimated_tokens_saved`, `savings_percent`, `skills_total`, `skills_selected`, `toon_skills_used`, `core_memory_lines`, `recall_hits`, `room_messages_omitted`).
3. **3-Tier Memory (`Core` / `Recall FTS5` / `Archival` + 14-day Tombstone)**:
   - **Core** (`MEMORY.md`, bounded by `BOT_MEMORY_LINE_CAP = 200` and budget chars)
   - **Recall** (SQLite FTS5 BM25 query-matched on each turn, respecting 14-day `.forgotten.json` tombstones)
   - **Archival** (`memory/*.md` / `memory/archive.md`, never auto-dumped wholesale)
   - Use `jeo-bot memory stats <bot> [--json]` to inspect tiers and `jeo-bot memory compact <bot> [--keep <n>] [--json]` to move oldest overflow Core lines into Recall FTS5 + `memory/archive.md` atomically while preserving tombstones.

## `jeo-code` → `jeo-bot` Structural Mapping

| `jeo-code` Source | `jeo-bot` Crate | Responsibility |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | Shared domain types (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | Pure-Rust, zero-`unsafe` mirror of `rattle/crates/*`: tool gates, room `@mention` parser & caps, strict allowlist env filter (`LD_*` / messaging token strip), secret redactor, cron FSM, CUA risk policy, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL (`busy_timeout` before `WAL`), `BEGIN IMMEDIATE` transactions, bot registry (`0700`/`0600`), FTS5 memory + 14-day tombstone, audit ledger |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | Lean `ureq` + `rustls` router (Anthropic, OpenAI/Codex-compat, Gemini, Ollama), env-isolated local `claude-cli` subprocess adapter, and deterministic offline `--dry-run` mock mode |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | Per-bot `tools.json` validation, clean URL/secret checks, JSON-RPC 2.0 stdio transport (NDJSON + `Content-Length`), allowlist filtering |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md` (200-line cap) + FTS5 Recall + Tier-1 `SKILL.toon`/`SKILL.md` routing, fence escaping, repeat/step loop guard, tool/CUA gate |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, atomic WAL room handoffs, isolated child env, scheduler tick loop, webhook hook, opt-in secret-redacted `import` |
| `src/orch/`, `src/server/`, `native/jeo-botd` | `crates/jeo-bot-orch` | Standalone native backend resolver (`tmux` → `headless`) + loopback HTTP/JSON-RPC daemon (`/healthz`, bearer auth, CSRF `Origin` block, rate limiter) |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` binary + interactive Secretary REPL (`/bots`, `/room`, `/schedule`, `/memory`, `/policy`, `/doctor`, `/help`, `/exit`) |

## Evaluation & Benchmark Results

Full structured tables, methodology notes, and the finding-by-finding cross-review tracker live in **[`docs/EVALUATION.md`](./docs/EVALUATION.md)** (Korean: **[`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)**).

| Metric | Verified Result |
|---|---|
| Live Claude `ask` (`claude-opus-5-6`) | **2.2 s**, `dry_run: false`, exact answer verified |
| Live 2-bot `room post` (`@mention` handoff) | **10.9 s**, 3 replies, 4 handoffs (3 `done`, 1 `quiet`), max hop 2 |
| Token savings (`SKILL.toon` + Top-K + abstention) | **96%** live (`3,911 → 147`), **97%** multi-skill (`4,942 → 121`), **99%** abstention (`4,906 → 49`) |
| Multi-process SQLite concurrency (`40p` same room) | `24/40` failed + 1 stuck `running` (`f7766c5`) → **`0/40` failed, 0 stuck `running`** (`652910d`) |
| Multi-process SQLite concurrency (`10p × 10` sep. rooms) | `64/100` failed (`f7766c5`) → **`0/100` failed, 0 locked** (`652910d`) |
| Round 3 verification & Pass 2c | **PASS** (public-exposure condition resolved in Pass 2c); `0C / 0H`; live Claude `ask` **2.62 s**, **97%** savings (`3,829 → 88`), 3 concurrent Slack events ACKed **15–19 ms** / answered **6.8 s**, `84` burst `72` accepted + `12` `503`, `40×5` **`0/200`**; `R3-M1`, `R3-M2`, panic guard & `R3-L1/L2/L4/L5/L6` fixed; `R3-L3` documented; `M1` **Closed in `v0.2.0`** |
| Smart Router & Compatible Proxy (`v0.3.0`) | Live `ask --provider router` **2.3 s**, OpenAI/Anthropic two-turn proxy **2.3 s**, hung primary failover **3.0 s** (HTTP) / **5.2 s** (`claude-cli`), `58` Rattle static parity checks (`rattleCompilerExecuted: false`), `R1`/`R2`/`L13` hardened |

## Honest Rattle Verification Status

> **Important**: `rattle/` contains 4 specification crates (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`) following upstream [`anthropics/rattle`](https://github.com/anthropics/rattle) commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (`Apache-2.0`, research preview, not security audited).
>
> Because upstream Rattle requires **x86-64 Linux, AVX2, 32 GiB RAM, and Bazel**, the `rattle` / `antt` proof-checking compilers were **NOT executed** on Apple Silicon (`arm64`) macOS. This repository runs **static parity checks** (`node scripts/check-rattle-parity.mjs`) and **Rust mirror tests** (`cargo test --workspace`, `jeo-bot policy verify`). Full x86-64 Linux proof-checking instructions live in [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

## Security Highlights

- `#![forbid(unsafe_code)]` enforced across all 9 Rust crates.
- Strict `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` intersection in `readonly` mode.
- `build_bot_child_env` strict allowlist strips messaging tokens (`DISCORD_*`, `TELEGRAM_*`, `SLACK_*`), linker-injection vars (`LD_*`, `DYLD_*`, `NODE_OPTIONS`), ambient harness vars, and unlisted host secrets (`GITHUB_TOKEN`, `AWS_*`, `CLAUDECODE`, etc.).
- Local `claude-cli` invokes `claude` directly via explicit argv (no shell interpolation, prompt on stdin, system prompt passed via a `0600` RAII temp file with `--system-prompt-file`, `--tools ""`, `--permission-mode dontAsk`, `--no-session-persistence`, `--safe-mode` with `--setting-sources ""` fallback on older CLI versions, bounded timeout & output, secret-redacted errors).
- Zero raw secret keys allowed in `bot.json` or `tools.json`; private file/dir modes (`0600`/`0700`) on Unix.
- Loopback-only daemon bind by default, CSPRNG bearer token verified in constant time, browser `Origin` CSRF guard, and bounded per-IP rate limiting.
- CUA risk guard blocks `com.apple.Passwords` / credential managers, `cmd+...+q` variants, and split dangerous terminal payloads.
- SQLite WAL (`busy_timeout = 10000` before `journal_mode = WAL`) with `BEGIN IMMEDIATE` outermost write transactions (nested `SAVEPOINT` only inside an active transaction) and sequence-fenced `stop_room`.

## Documentation

- [`docs/ROUTER.md`](./docs/ROUTER.md) · [`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)
- [`docs/CHANNELS.md`](./docs/CHANNELS.md) · [`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)
- [`docs/EVALUATION.md`](./docs/EVALUATION.md) · [`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)
- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)
- [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)
- [`docs/NPM_RELEASE.md`](./docs/NPM_RELEASE.md)
- [`CHANGELOG.md`](./CHANGELOG.md)
- [`NOTICE`](./NOTICE) · [`LICENSE`](./LICENSE)
