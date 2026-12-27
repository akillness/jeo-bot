# jeo-bot

![jeo-bot Hero](./docs/assets/jeo-bot-hero.png)

**Rust SuperAgent Secretary Bot Framework + Rattle Verified Policy Core + Thin Bun/npm CLI**

[English](./README.md) · [한국어](./README.ko.md)

[Installation](#installation) · [Quick Start](#quick-start--running) · [Live UI & Walkthrough](#live-dashboard--self-evolving-walkthrough) · [Command Cheatsheet](#command-cheatsheet) · [Architecture & Features](#architecture--features) · [Benchmarks](#verified-benchmarks) · [Documentation](#documentation)

`jeo-bot` mirrors the domain structure of [`jeo-code`](https://github.com/akillness/jeo-code) while re-architecting the entire bot runtime in **zero-`unsafe` Rust 2021** (MSRV `1.87`). It pairs a lean SQLite WAL + FTS5 3-tier memory store, Smart LLM Router (`ureq` + `rustls` plus local `claude-cli`), text-only OpenAI/Anthropic compatible proxy (`jeo-bot serve`), multi-bot rooms, Discord/Slack channels, scoped MCP stdio transport, standalone native orchestration (`tmux` → `headless`), and a thin cross-platform Bun/npm launcher (`jeo-bot` / `jb`).

## Installation

### 1. Bun (Recommended / Fast)

Installs cleanly with **no `postinstall` script** and **no `--trust` / `trustedDependencies` needed**, registering both `jeo-bot` and the short `jb` alias:

```bash
# Global install (registers `jeo-bot` and `jb`)
bun add -g jeo-bot

# Run without installing globally
bunx jeo-bot --version
bunx --bun jeo-bot setup

# Upgrade / uninstall
bun update -g jeo-bot
bun remove -g jeo-bot
```

> **Bun-only hosts (without `node` on `PATH`)**: run `bunx --bun jeo-bot ...` or `bun ~/.bun/bin/jeo-bot ...` so the launcher executes under Bun's runtime directly.

### 2. npm (Node.js `>= 20`)

```bash
npm install -g jeo-bot

# Or invoke without global installation
npx -y jeo-bot setup
```

### 3. Prebuilt Standalone Binaries (GitHub Releases)

`jeo-bot` intentionally ships **no `postinstall` hook and no unverified auto-downloader** in `v0.3.0`. On a clean machine, download the matching binary from [GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest) (`jeo-bot-darwin-arm64`, `jeo-bot-darwin-x64`, `jeo-bot-linux-x64`, `jeo-bot-win32-x64.exe`), verify its SHA-256 digest against the release metadata, and place it in `~/.jeo-bot/bin/` (you can also run the standalone binary directly without Bun or Node):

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

### 4. From Source (Cargo, Rust `>= 1.87`)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot

# Install `jeo-bot` directly to ~/.cargo/bin
cargo install --path crates/jeo-bot-cli

# Or build release binary (auto-discovered by bin/jeo-bot.mjs)
cargo build --release --bin jeo-bot
```

### Binary Resolution, `JEO_BOT_BIN` Override & Health Check

The thin Bun/npm launcher (`bin/jeo-bot.mjs`, symlinks resolved via `fs.realpathSync`) checks for the native binary in this order:

1. `JEO_BOT_BIN` (explicit path override)
2. `$JEO_BOT_HOME/bin/`
3. Package `dist/` directory
4. `~/.jeo-bot/bin/`
5. `target/release/` and `target/debug/`

If no binary is found, it exits non-zero and prints exact SHA-256 verification commands for your OS. Verify your installation:

```bash
jeo-bot --version
jeo-bot doctor          # or: jb doctor
```

---

## Quick Start & Running

> **Version note (`main` vs published `v0.3.0`)**: `tui`, `ui`, `tasks`, `evolve`, `mcp call`, `serve --ui`, `--thinking`, and `--plain` are on `main` (build from source via [Installation](#installation), section 4) and are **not** included in the published `v0.3.0` Bun/npm package or prebuilt binaries. Until the next release bump, `main` still prints `jeo-bot v0.3.0` on `--version`.

### Step 1 — Guided Setup & Diagnostics (`jeo-bot setup` / `jeo-bot doctor`)

```bash
# Interactive wizard (detects local Claude CLI login & API key env presence; never prints secret values)
jeo-bot setup

# Non-interactive setup creating a default router-backed `secretary` bot
# Run from a project directory (or pass --workspace <dir>), NOT from $HOME
jeo-bot setup --non-interactive --yes --default-bot secretary

# Preview detected configuration without writing any files
jeo-bot setup --non-interactive --dry-run --json

# Check binary home, SQLite WAL DB, router routes, Claude CLI login, orch backend, and policy mirror
jeo-bot doctor
jeo-bot doctor --json
```

> `jeo-bot setup` requires an interactive TTY unless `--yes` / `--non-interactive` (or `--dry-run`) is passed, and requires `--force` to overwrite an existing `router.json`. **Run `setup --default-bot ...` from a project directory (or pass `--workspace <dir>`), NOT from `$HOME`**: `$HOME` contains `~/.jeo-bot`, so bot creation fails halfway with `overlaps protected config root` after `router.json` has already been written (requiring `--force` on retry).

![jeo-bot CLI workflow composite showing version, doctor, tasks list, evolve status, cua-status, and policy verify](./docs/assets/cli-tui-workflow.png)

*Styled composite rendered from real CLI output in an isolated home (with the home path shortened to `~/.jeo-bot`; not a raw terminal/TUI screenshot): `doctor`, `tasks list`, `evolve status`, `evolve cua-status`, and `policy verify` (honestly reporting `rattleCompilerExecuted: false` on macOS `arm64`).*

### Step 2 — Daily Chat, Full TUI & Multi-Task Queue (`jeo-bot`, `tui`, `chat`, `ask`)

Supported providers: `mock` (offline `--dry-run`), `router` (auto-routing + circuit-breaker fallback), `claude-cli` (local `claude auth login` session), `anthropic` (`ANTHROPIC_API_KEY`), `openai` (`OPENAI_API_KEY`), `gemini` (`GEMINI_API_KEY` or `GOOGLE_API_KEY`), `openrouter` (`OPENROUTER_API_KEY`), and `ollama` (`OLLAMA_HOST`, loopback only).

```bash
# Offline dry-run (no API key or login needed)
jeo-bot ask secretary "Summarize today's priorities" --dry-run

# Smart Router with profile selection (`default|fast|coding|reasoning|cheap|local`)
jeo-bot ask secretary "Refactor this Rust error handler" --provider router --profile coding

# Local Claude Code CLI login (zero copied tokens; isolated child env)
claude auth status
jeo-bot ask secretary "Introduce yourself in one line and compute 2+3=?" --provider claude-cli

# Direct API-key or local Ollama providers
jeo-bot ask secretary "Hello" --provider openai --model gpt-4o-mini
jeo-bot ask secretary "Hello" --provider anthropic
jeo-bot ask secretary "Hello" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jeo-bot ask secretary "Hello" --provider ollama

# Full ratatui TUI on interactive TTY (auto-falls back to plain REPL on non-TTY or with --plain)
# Keybindings: Ctrl+M (mode/model), Ctrl+T (ThinkingLevel), Tab (focus/autocomplete), x (cancel)
jeo-bot
jeo-bot tui --bot secretary

# Enhanced plain Secretary REPL (remembers per-bot turns; type `/new` to reset thread)
jeo-bot chat --bot secretary --live --provider router

# Headless SQLite v5 multi-task queue (`task_fsm`, MAX_CONCURRENT_TASKS = 4, atomic NeedsConfirm)
jeo-bot tasks submit secretary "Summarize release notes" --thinking high --require-confirm
jeo-bot tasks list
jeo-bot tasks confirm <task-id> 1   # 1-based: 1 = first option (Proceed); Web UI labels start at [0] (so [1] in the screenshot is "Preview dry-run first")
jeo-bot tasks cancel <task-id>
```

> `ThinkingLevel` resolves with 3-tier precedence **`session > bot > global`** (`--thinking` / `/thinking` / `Ctrl+T` > `bot.json` > `router.json`), while `bot.json` caps automatic / JEV-selected levels only. See **[`docs/TUI.md`](./docs/TUI.md)** (Korean: **[`docs/TUI.ko.md`](./docs/TUI.ko.md)**).

### Step 3 — OpenAI / Anthropic Compatible Proxy (`jeo-bot serve`)

Start the loopback daemon and compatible text-only chat proxy (`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`, `/healthz`):

```bash
jeo-bot serve --host 127.0.0.1 --port 7878
```

In another shell:

```bash
export JEO_BOT_TOKEN="$(cat ~/.jeo-bot/daemon.token)"

# OpenAI-compatible chat completions
curl -fsS http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:coding","messages":[{"role":"user","content":"Explain Result in Rust"}]}'

# Anthropic-compatible messages
curl -fsS http://127.0.0.1:7878/v1/messages \
  -H "x-api-key: $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:reasoning","max_tokens":512,"messages":[{"role":"user","content":"Compare WAL vs rollback journal"}]}'

# SDK base URLs
export OPENAI_BASE_URL=http://127.0.0.1:7878/v1
export OPENAI_API_KEY="$JEO_BOT_TOKEN"
export ANTHROPIC_BASE_URL=http://127.0.0.1:7878
export ANTHROPIC_API_KEY="$JEO_BOT_TOKEN"
```

> Text-only proxy: non-empty `tools`, `functions`, and non-text blocks fail closed with HTTP `400` (`unsupported_feature`). See **[`docs/ROUTER.md`](./docs/ROUTER.md)** (Korean: **[`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)**) for profiles, circuit breaker settings, SSE streaming, and failover details.

### Step 4 — Multi-Bot Rooms & 3-Tier Memory

```bash
# Create readonly bots & a multi-bot room
jeo-bot create Reviewer --slug reviewer --workspace "$PWD" --access readonly --provider router
ROOM_ID=$(jeo-bot room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# Dry-run @mention handoff with NO_REPLY quiet suppression
jeo-bot room post "$ROOM_ID" "Draft checklist @secretary" \
  --dry-run --mock-reply "secretary=Review @reviewer" --mock-reply "reviewer=NO_REPLY"

# Sequence-fenced stop
jeo-bot room stop "$ROOM_ID"

# 3-tier memory (Core MEMORY.md / Recall FTS5 / Archival + 14-day SHA-256 tombstones)
jeo-bot memory add secretary "Prefer concise morning briefs" --tags schedule
jeo-bot memory search morning --bot secretary
jeo-bot memory stats secretary
jeo-bot memory compact secretary --keep 20
jeo-bot memory forget <memory-id>
```

### Step 5 — Discord & Slack Channels

Store **env-var names only** (never raw tokens or webhook URLs). Full setup, SSRF host pinning, HMAC-SHA256 / Ed25519 signed webhook ingress, and polling details live in **[`docs/CHANNELS.md`](./docs/CHANNELS.md)** (Korean: **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)**).

```bash
jeo-bot channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jeo-bot channel listen ops-slack --once --interval-secs 5 --dry-run
```

### Step 6 — Scoped MCP Tools & Final Checks

```bash
# List, validate, and invoke allowlisted per-bot MCP stdio tools (guarded by policy gate & optional JEV P0 gate-tool)
jeo-bot mcp list secretary
jeo-bot mcp check secretary
jeo-bot mcp call secretary <server> <tool> --args-json '{}'
# Add --confirm-owner when a sensitive tool requires explicit HITL approval

# Health, router circuit-breaker, and pure-Rust policy mirror checks
jeo-bot doctor --json
jeo-bot router status
jeo-bot policy verify
```

---

## Live Dashboard & Self-Evolving Walkthrough

> **Version note (`main` vs published `v0.3.0`)**: `ui`, `serve --ui`, `evolve`, `tui`, `tasks`, `mcp call`, `--thinking`, and `--plain` are on `main` (build from source via [Installation](#installation), section 4) and are **not** included in the published `v0.3.0` Bun/npm package or prebuilt binaries. Until the next release bump, `main` still prints `jeo-bot v0.3.0` on `--version`.

### Local Web Dashboard (`jeo-bot ui`)

Start the zero-build loopback dashboard embedded directly inside the `jeo-bot` binary (shares SQLite WAL `state.db` v5 with `jeo-bot tui` and `jeo-bot tasks`; isolated from `kg.db` v1):

```bash
# Default loopback bind (127.0.0.1:4789) with one-time CSPRNG token printed to stderr
jeo-bot ui

# Pin an existing bot and supply token via env var (or run offline with --dry-run)
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jeo-bot ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# Also available on the daemon/proxy (default http://127.0.0.1:7878/) without starting a background TaskExecutor
jeo-bot serve --ui
```

Open `http://127.0.0.1:4789/` for standalone `jeo-bot ui` (or `http://127.0.0.1:7878/` for `jeo-bot serve --ui`), sign in with the token (exchanged for an `HttpOnly; SameSite=Strict` `jeo_ui_session` cookie — never stored in `localStorage`, and every mutating `POST /api/ui/*` requires the per-session `X-Jeo-Csrf-Token` header), and toggle **EN/KO** or **Dark/Light** in the top bar. Task updates, `NeedsConfirm` approvals (note: Web UI buttons label choices starting at `[0]`, whereas CLI `tasks confirm` uses 1-based numbering), and bot switches stream live over SSE (`/api/ui/events?bot=<slug>`) and stay synchronized with running `jeo-bot tui` sessions.

![jeo-bot Web UI desktop overview in dark mode showing Tasks & Queue, NeedsConfirm approvals, Conversation Thread, and Task Detail](./docs/assets/ui-overview-dark.png)

*Desktop Web Dashboard (`1440×900`, dark, EN): multi-bot `@secretary` / `@release-helper` queue (`Q:1 · RUN:1 · CONFIRM:1 · DONE:3`), active `NeedsConfirm` approval card (`[0]`-based labels; `[1]` is "Preview dry-run first"), `ThinkingLevel` & mode selectors, live SSE badge, and Task Detail event metadata.*

<p align="center">
  <img src="./docs/assets/ui-mobile-ko.png" alt="jeo-bot Web UI mobile responsive Korean layout in dark mode" width="320" />
</p>

*Responsive mobile Web Dashboard (`390×844` @2x, dark, KO): zero horizontal overflow, Korean queue stats/filters, and touch-ready `승인 요청 (NeedsConfirm)` approval card.*

### Self-Evolving Workflows (`jeo-bot evolve`)

Inspect and govern JEV routing traces, RTK output compression savings, `kg.db` ontology drift & ring-16 snapshots, declarative skill HITL promotions/quarantines, and the opt-in CUA policy gate from either the CLI or the Web UI **Self-Evolving** tab:

```bash
# Integrated overview & CUA gate status
jeo-bot evolve status --bot secretary
jeo-bot evolve cua-status --bot secretary

# Skill HITL promotion/retirement (explicit --confirm-owner required; verifies on-disk SHA-256)
jeo-bot evolve skill list --bot secretary
jeo-bot evolve skill approve secretary release-brief --confirm-owner
jeo-bot evolve skill quarantine release-helper legacy-notes --reason "superseded"
jeo-bot evolve skill restore release-helper --batch <batch-id>

# Ontology drift & atomic ring-16 rollback
jeo-bot evolve kg ontology secretary
jeo-bot evolve kg rollback secretary --version 1

# Optional JEV System-1 status & shadow comparison report
jeo-bot evolve jev status
jeo-bot evolve jev shadow-report
```

> **Safety & honesty note**: Browser / CUA execution is **disabled by default** (`cua.enabled = false` in `~/.jeo-bot/jev.json`) and **no external OS GUI driver or OS GUI injection ships yet** — only the fail-closed policy/risk/`Receipt v2` gate pipeline (`jeo-bot evolve cua-eval` & `/rpc` `cua.evaluate`) is wired. Formal Rattle/AnTT proof compilation requires x86-64 Linux + Bazel (`rattleCompilerExecuted: false` on macOS `arm64`).

![jeo-bot Web UI Self-Evolving tab in dark mode showing Skill HITL approval card, Ontology Drift & Snapshots, JEV Routing Trace & RTK, and disabled CUA Gate](./docs/assets/ui-self-evolving-dark.png)

*Self-Evolving tab (`1440×900`, dark, EN): `release-brief` `NeedsConfirm` card (`D3=9850bps`, `rubric=9400bps`, `PASS`, owner-confirmation gate), ontology drift (`0.082`, `kg.db` `256 MiB` cap, ring-16 snapshots with Rollback), JEV advisory mode (`local_qev_gateway:closed(0)`, `48.8 KiB` RTK saved), and disabled-by-default CUA gate (`100%` receipt coverage on `1/1` evaluation).*

![jeo-bot Web UI Self-Evolving tab in light mode with Korean localization](./docs/assets/ui-self-evolving-ko-light.png)

*Self-Evolving tab (`1440×900`, light, KO): full bilingual localization across skill HITL (`승인`/`거절`/`보류`), ontology snapshots (`롤백`), JEV/RTK metrics, and CUA denial log (`비활성`).*

See **[`docs/WEB_UI.md`](./docs/WEB_UI.md)** (Korean: **[`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)**) and **[`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)** (Korean: **[`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md)**).

---

## Command Cheatsheet

Every command works with either `jeo-bot` or the short alias `jb`.

| Command | Purpose |
|---|---|
| `jeo-bot setup` | Guided wizard (or `--non-interactive --yes`) for Smart Router, default `ThinkingLevel`, & default bot |
| `jeo-bot doctor [--json]` | Inspect binary home, DB, router routes, Claude CLI login (`--effort`), orch backend, policy mirror |
| `jeo-bot [--plain\|--no-tui]` / `jeo-bot tui` | Full `ratatui` + `crossterm` terminal UI on TTY (auto-falls back to plain REPL on non-TTY); `Ctrl+M` mode, `Ctrl+T` thinking, `NeedsConfirm` inbox |
| `jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789]` | Loopback embedded web dashboard (SSE live sync, cookie/bearer auth, shared `state.db` v5; also `jeo-bot serve --ui`) |
| `jeo-bot tasks list\|show\|submit\|cancel\|confirm` | Persistent SQLite v5 multi-task queue & atomic `NeedsConfirm` inbox (`MAX_CONCURRENT_TASKS = 4`) |
| `jeo-bot ask <bot> <prompt>` | Single turn (`--provider`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jeo-bot chat [--bot <slug>] [--live]` | Enhanced plain Secretary REPL (`/model /thinking /profile /tasks /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jeo-bot router init\|show\|add\|remove\|test\|status\|reset-health` | Manage Smart Router routes & circuit-breaker health |
| `jeo-bot serve [--host 127.0.0.1] [--port 7878]` | Loopback HTTP/JSON-RPC daemon, OpenAI/Anthropic proxy, and signed channel ingress |
| `jeo-bot create\|list\|show\|edit\|rm` | Bot persona registry (`0700`/`0600`, readonly by default) |
| `jeo-bot room create\|list\|post\|history\|stop` | Atomic WAL `@mention` handoff rooms with `NO_REPLY` and sequence-fenced stop |
| `jeo-bot memory add\|list\|search\|stats\|compact\|forget` | 3-tier Core / FTS5 Recall / Archival memory with 14-day tombstones |
| `jeo-bot channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack webhooks, Bot/Web API, and local polling bridge |
| `jeo-bot schedule add\|list\|tick\|remove` | Cron / interval / once scheduler (optional Discord/Slack delivery) |
| `jeo-bot mcp list\|check\|call` | Per-bot MCP `tools.json` validation, allowlist check, and policy-gated stdio invocation |
| `jeo-bot evolve status\|cua-status\|kg\|skill\|jev\|code` | Self-evolving overview, gated CUA status, KG/ontology snapshots, skill HITL ledger, JEV status, and code index |
| `jeo-bot orch status\|backends [--json]` | Standalone native orchestration backends (`tmux` → `headless`) |
| `jeo-bot import [--source <dir>] [--dry-run]` | Portable secret-redacted bot directory import (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jeo-bot policy verify [--json]` | Run pure-Rust policy mirror self-checks |

---

## Architecture & Features

![jeo-bot Architecture](./docs/assets/jeo-bot-architecture.png)

- **Lean 11-Crate Zero-`unsafe` Rust 2021 Workspace** (MSRV `1.87`): `#![forbid(unsafe_code)]` enforced across all 11 crates, zero heavy async stacks (no `tokio`, `reqwest`, `hyper`, or `clap`), SQLite WAL (`state.db` v5 + isolated `kg.db` v1, `busy_timeout = 10000` before `journal_mode = WAL`) with `BEGIN IMMEDIATE` outermost write transactions.
- **Token Optimization & 3-Tier Memory (`jeo-skills`-Inspired)**: Tier-1 `SKILL.toon` (`1536 B` cap) preferred over `SKILL.md`, Top-`3` lexical routing (`6144` chars) with conversational abstention (`0` skills injected), static-to-dynamic prompt-cache ordering (`persona → core → skills → recall → group-room`), and `PromptBudgetStats` telemetry in `ask --json`.
- **Security Highlights**: Strict `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` gate; `build_bot_child_env` allowlist stripping messaging tokens, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, and host secrets; `claude-cli` invoked via explicit argv + `0600` RAII `--system-prompt-file`; env-var-only secrets (`0600`/`0700`); SSRF host pinning; loopback daemon constant-time bearer/`x-api-key` auth, CSRF `Origin` + per-session `X-Jeo-Csrf-Token` checks, and rate limiting; gated opt-in CUA risk pipeline (`enabled = false` default) with `100%` `Receipt v2` coverage under `P0 enforce`.
- **Honest Rattle Policy Parity**: `rattle/` contains 6 specification crates (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`) pinned to [`anthropics/rattle`](https://github.com/anthropics/rattle) commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (`Apache-2.0`, research preview). Because upstream Rattle requires **x86-64 Linux, AVX2, 32 GiB RAM, and Bazel**, the `rattle`/`antt` proof-checking compilers were **NOT executed** on Apple Silicon (`arm64`) macOS (`rattleCompilerExecuted: false`). This repo verifies `140` constants/signatures + `36` transitions (`node scripts/check-rattle-parity.mjs`) plus Rust mirror tests (`cargo test --workspace`, `jeo-bot policy verify`). See [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>Crate & <code>jeo-code</code> structural mapping</summary>

| `jeo-code` Source | `jeo-bot` Crate | Responsibility |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | Shared domain types (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | Pure-Rust, zero-`unsafe` mirror of `rattle/crates/*`: tool gates, room `@mention` FSM, strict env allowlist, secret redactor, cron FSM, CUA risk policy, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL + FTS5 memory, 14-day SHA-256 tombstones, `BEGIN IMMEDIATE` transactions, bot registry (`0700`/`0600`), audit ledger |
| — (Phase B/C) | `crates/jeo-bot-jev` | Optional local JEV HTTP clients (`qev-gateway`, `bge-m3`, `bge-reranker-v2-m3`), priority bulkhead, circuit breakers, RTK compressor, idle-only P2 eval runner (zero `rusqlite`) |
| — (Phase B/C) | `crates/jeo-bot-kg` | Isolated `kg.db` v1 (`max_page_count = 65536`), continuous ontology & ring-16 snapshots, skill HITL lifecycle ledger, code index, recall/shadow tables (zero `ureq`, trigger-only FTS) |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | Lean `ureq` + `rustls` router (Anthropic, OpenAI, Gemini, OpenRouter, Ollama), isolated `claude-cli` adapter, offline mock mode |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | Per-bot `tools.json` validation, JSON-RPC 2.0 stdio transport (NDJSON + `Content-Length`), allowlist filter |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md` + FTS5 Recall + `SKILL.toon`/`SKILL.md` routing, fence escaping, loop guard, tool/CUA gate |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, atomic WAL room handoffs, isolated child env, scheduler tick loop, Discord/Slack channels, secret-redacted `import` |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | Standalone native backend resolver (`tmux` → `headless`) + loopback HTTP/JSON-RPC daemon & compatible proxy |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` binary + `ratatui`/`crossterm` TUI (`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` inbox) + plain/non-TTY REPL fallback |

</details>

---

## Verified Benchmarks

Full structured tables, methodology notes, and finding-by-finding cross-review trackers live in **[`docs/EVALUATION.md`](./docs/EVALUATION.md)** (Korean: **[`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)**).

| Metric | Verified Result |
|---|---|
| Live Claude `ask` (`claude-opus-5-6`) | **2.2 s**, `dry_run: false`, exact answer verified |
| Live 2-bot `room post` (`@mention` handoff) | **10.9 s**, 3 replies, 4 handoffs (3 `done`, 1 `quiet`), max hop 2 |
| Token savings (`SKILL.toon` + Top-K + abstention) | **96%** live (`3,911 → 147`), **97%** multi-skill (`4,942 → 121`), **99%** abstention (`4,906 → 49`) |
| Multi-process SQLite concurrency (`40p` same room) | **`0/40` failed, 0 stuck `running`** (down from `24/40` failed) |
| Multi-process SQLite concurrency (`10p × 10` sep. rooms) | **`0/100` failed, 0 locked** (down from `64/100` failed) |
| Round 3 verification & Pass 2c | **PASS** (`0C / 0H`); live Claude `ask` **2.62 s** (**97%** savings), Slack ACK **15–19 ms** / answered **6.8 s**, `84` burst (`72` accepted + `12` `503`), `40×5` **`0/200`**; `M1` **Closed in `v0.2.0`** |
| Smart Router & Compatible Proxy (`v0.3.0`) | Live `ask --provider router` **2.3 s**, OpenAI/Anthropic 2-turn proxy **2.3 s**, hung primary failover **3.0 s** (HTTP) / **5.2 s** (`claude-cli`), `58` Rattle static parity checks (`rattleCompilerExecuted: false`) |

---

## Documentation

- [`docs/TUI.md`](./docs/TUI.md) · [`docs/TUI.ko.md`](./docs/TUI.ko.md)
- [`docs/WEB_UI.md`](./docs/WEB_UI.md) · [`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)
- [`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md) · [`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md)
- [`docs/ROUTER.md`](./docs/ROUTER.md) · [`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)
- [`docs/CHANNELS.md`](./docs/CHANNELS.md) · [`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)
- [`docs/EVALUATION.md`](./docs/EVALUATION.md) · [`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)
- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)
- [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)
- [`docs/NPM_RELEASE.md`](./docs/NPM_RELEASE.md)
- [`CHANGELOG.md`](./CHANGELOG.md)
- [`NOTICE`](./NOTICE) · [`LICENSE`](./LICENSE)
