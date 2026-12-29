<p align="center">
  <img src="./docs/assets/brand-hero.webp" alt="JeoBts wordmark beside the red crayfish coding-wizard mascot running a glowing console with four plush companion bots" width="100%" />
</p>

<h1 align="center">JeoBts</h1>

<p align="center">
  <strong>Rust SuperAgent Secretary Bot Framework + Rattle Verified Policy Core + Thin Bun/npm CLI</strong>
</p>

<p align="center">
  <a href="./README.md">English</a> · <a href="./README.ko.md">한국어</a>
</p>

<p align="center">
  <a href="#installation">Installation</a> · <a href="#quick-start--running">Quick Start</a> · <a href="#live-web-dashboard--self-evolving-workflows">Live Web Dashboard</a> · <a href="#command-cheatsheet">Command Cheatsheet</a> · <a href="#architecture--features">Architecture &amp; Features</a> · <a href="#verified-benchmarks">Benchmarks</a> · <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <img src="./docs/assets/brand-character.webp" alt="JeoBts red crayfish coding-wizard mascot holding a gold-trimmed JeoBts shield with two plush companion bots" width="320" />
</p>

> **Visual note**: The top hero banner and mascot artwork above are illustrative `JeoBts` brand character visuals (aligned with the JEO red crayfish coding-wizard identity); all Web Dashboard, CLI, and TUI GIFs below are recordings of the running app.

`JeoBts` (short for **Jeo Bots**, run as `jbs`) mirrors the domain structure of [`jeo-code`](https://github.com/akillness/jeo-code) while re-architecting the entire bot runtime in **zero-`unsafe` Rust 2021** (MSRV `1.87`). It pairs a lean SQLite WAL + FTS5 3-tier memory store (`state.db` v6 + isolated `kg.db` v1), Smart LLM Router (`ureq` + `rustls` plus local `claude-cli`), text-only OpenAI/Anthropic compatible proxy (`jbs serve`), embedded Orca-inspired 3-zone Web Dashboard (`jbs ui` / `jbs serve --ui`), `ratatui` terminal UI, multi-bot rooms, Discord/Slack channels, scoped MCP stdio transport, JEV System-1 routing/RTK/gated CUA, standalone native orchestration (`tmux` → `headless`), and a thin cross-platform Bun/npm launcher (`jbs` / `jb`).

## Installation

### 1. Bun (Recommended / Fast)

Installs cleanly with **no `postinstall` script** and **no `--trust` / `trustedDependencies` needed**, registering the `jbs`, `jeobts`, and short `jb` commands:

```bash
# Global install (npm package `jeobts`; registers `jbs`, `jeobts`, and `jb`)
bun add -g jeobts
jbs --version

# Run without installing globally
bunx jeobts --version
bunx --bun jeobts setup

# Upgrade / uninstall
bun update -g jeobts
bun remove -g jeobts
```

> **Bun-only hosts (without `node` on `PATH`)**: run `bunx --bun jeobts ...` or `bun ~/.bun/bin/jbs ...` so the launcher executes under Bun's runtime directly.

### 2. npm (Node.js `>= 20`)

```bash
npm install -g jeobts
jbs --version

# Or invoke without global installation
npx -y jeobts setup
```

### 3. Prebuilt Standalone Binaries (GitHub Releases)

`JeoBts` intentionally ships **no `postinstall` hook and no unverified auto-downloader** in `v0.0.1`. On a clean machine, download the matching binary from [GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest) (`jbs-darwin-arm64`, `jbs-darwin-x64`, `jbs-linux-x64`, `jbs-win32-x64.exe`), verify its SHA-256 digest against the release metadata, and place it in `~/.jeo-bot/bin/` (you can also run the standalone binary directly without Bun or Node):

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

### 4. From Source (Cargo, Rust `>= 1.87`)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot

# Install `jbs` directly to ~/.cargo/bin
cargo install --path crates/jeo-bot-cli

# Or build release binary (auto-discovered by bin/jeobts.mjs)
cargo build --release --bin jbs
```

### Binary Resolution, `JEO_BOT_BIN` Override & Health Check

The thin Bun/npm launcher (`bin/jeobts.mjs`, symlinks resolved via `fs.realpathSync`) checks for the native binary in this order:

1. `JEO_BOT_BIN` (explicit path override)
2. `$JEO_BOT_HOME/bin/`
3. Package `dist/` directory
4. `~/.jeo-bot/bin/`
5. `target/release/` and `target/debug/`

It looks for `jbs`, then `jeobts`, then the older `jeo-bot` file names. Release `v0.4.0` and earlier only provide `jeo-bot-<platform>-<arch>` assets; `jbs-*` and `jeobts-*` ship starting with the `jeobts` `v0.0.1` series.

If no binary is found, it exits non-zero and prints exact SHA-256 verification commands for your OS. Verify your installation:

```bash
jbs --version
jbs doctor          # or: jb doctor
```

---

## Quick Start & Running

> **Version note (`jeobts v0.0.1`, monotonic `+0.0.1`)**: The npm package is now **`jeobts`** starting at `0.0.1` (bins: `jbs`, `jeobts`, `jb`), incrementing strictly by `+0.0.1` (`0.0.1` → `0.0.2` → `0.0.3` …) via `npm run bump:patch` and verified by `scripts/check-version.mjs`. Ships the Orca-inspired bright light-first Web Dashboard (`jbs ui` / `jbs serve --ui`), per-session bot orchestrator (`state.db` `SCHEMA_VERSION = 6`), Discord/Slack live polling connector UI, multi-bot rooms UI, mobile bottom-nav UX, live JEV mode switcher, `tui`, `tasks`, `evolve`, `mcp call`, `account`, `auth`, `code`, `--thinking`, and `--plain`.

### Step 1 — Guided Setup & Diagnostics (`jbs setup` / `jbs doctor`)

```bash
# Interactive wizard (auto-detects logged-in agy/claude/codex/jeo CLI agents, Orca accounts, & API key env presence; zero API keys needed when any CLI agent is signed in; never prints secret values)
jbs setup

# Non-interactive setup creating a default router-backed `secretary` bot
# Run from a project directory (or pass --workspace <dir>), NOT from $HOME
jbs setup --non-interactive --yes --default-bot secretary

# Preview detected configuration without writing any files
jbs setup --non-interactive --dry-run --json

# Check binary home, SQLite WAL DB, router routes, Claude CLI login, orch backend, and policy mirror
jbs doctor
jbs doctor --json
```

> `jbs setup` requires an interactive TTY unless `--yes` / `--non-interactive` (or `--dry-run`) is passed, and requires `--force` to overwrite an existing `router.json`. **Run `setup --default-bot ...` from a project directory (or pass `--workspace <dir>`), NOT from `$HOME`**: `$HOME` contains `~/.jeo-bot`, so bot creation fails halfway with `overlaps protected config root` after `router.json` has already been written (requiring `--force` on retry).

![JeoBts CLI recording: version, doctor, ask, tasks, evolve status, and policy verify](./docs/assets/cli-workflow.gif)

*CLI: `doctor`, `ask`, a task that needs confirmation, `evolve status`, and `policy verify` (which reports `Rattle compiler executed: false`).*

![JeoBts terminal UI recording: chat, six views, and switching to Korean](./docs/assets/tui-workflow.gif)

*Full TUI (`jbs`): chat, the six views via `Alt+1..6`, and `/lang ko`.*

### Step 2 — Daily Chat, Full TUI & Multi-Task Queue (`jbs`, `tui`, `chat`, `ask`)

Supported providers: `mock` (offline `--dry-run`), `router` (auto-routing + circuit-breaker fallback), OAuth CLI agents **`agy-cli`**, **`claude-cli`**, **`codex-cli`**, **`jeo-cli`** (+ extensible `gemini-cli`, `opencode-cli` [coding-only], `pi-cli`), API providers `openai`, `anthropic`, `gemini`, `openrouter` (via `0600` `~/.jeo-bot/credentials.json` vault or env vars), and local/OpenAI-compatible providers `ollama` (`OLLAMA_HOST`, loopback only), `llama-cpp` (`LLAMA_CPP_BASE_URL`, `LLAMA_CPP_API_KEY`), and `vllm` (`VLLM_BASE_URL`, `VLLM_API_KEY`). `llama-cpp` and `vllm` accept loopback `http://`/`https://` or public `https://` endpoints with optional API keys. `jbs setup` and `jbs router init` have zero hardcoded `claude-cli` default: when `--providers` is omitted, they auto-discover all ready OAuth and API/local providers, or print neutral guidance for both `jbs auth login <agent>` and `jbs provider set <provider> ...`.

### Unified OAuth + API Providers (`jbs login`, `jbs logout`, `jbs provider`, `0600` `credentials.json`)

API providers store optional keys in an isolated `0600` `$JEO_BOT_HOME/credentials.json` vault (strictly separate from `router.json`, `bot.json`, `state.db`, and `kg.db`; raw keys are rejected on argv and never echoed in CLI/API/SSE/log responses). Runtime API key precedence is: **(1) explicit `route.api_key_env` env var -> (2) `credentials.json` stored key -> (3) standard default env var (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, `LLAMA_CPP_API_KEY`, `VLLM_API_KEY`)**.

```bash
# Unified login / logout (API/local setup or OAuth CLI; "gemini" configures API, "gemini-cli" runs CLI OAuth)
jbs login [provider]
jbs logout <agent|provider>

# Inspect all OAuth + API/local providers, probe connectivity, and list available models
jbs provider list [--skip-local-probe] [--json]
jbs provider models [provider] [--all] [--skip-local-probe] [--json]
jbs provider test <provider> [--timeout-ms <ms>] [--json]

# Configure an API or local OpenAI-compatible provider (stdin, masked TTY prompt, env var, or keyless --local)
printf '%s\n' "$OPENAI_KEY" | jbs provider set openai --model gpt-4.1 --api-key-stdin --sync-router
jbs provider set anthropic --model claude-sonnet-4-6 --api-key-env ANTHROPIC_API_KEY --sync-router
jbs provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router
jbs provider set llama-cpp --local --model local-model --base-url http://127.0.0.1:8080/v1 --sync-router
jbs provider set vllm --local --model default --base-url http://127.0.0.1:8000/v1 --sync-router

# Select ANY ready OAuth or API/local provider/model as router primary or bot override
jbs provider select openai --model gpt-4.1
jbs provider select agy-cli --bot secretary
jbs provider unset openai --sync-router
```

### Agent Login & Model Router (`jbs account`, `jbs auth` / `agents` & `jbs code`)

`JeoBts` detects login state strictly via each tool's documented official CLI (zero scraped tokens/keychains/private files) and supports **native multi-provider, multi-account managed login profiles** under `$JEO_BOT_HOME/accounts/<agent>/<id>/` (`0700` dirs, `0600` non-secret `accounts.json`, including `jeo` upstream providers `anthropic|openai|gemini|antigravity|ollama`). It also optionally bridges Orca's official `orca account` CLI. Note: **`JeoBts` managed accounts apply directly to Chat & Coding CLI runs (`applies_to_direct_cli: true`), whereas `orca account select` applies only to Orca launches (`orca_selection_applies_to_direct_cli: false`).**

```bash
# Manage isolated JeoBts accounts per CLI provider (incl. jeo multi-provider logins)
jbs account add --agent claude --label work --select
jbs account add --agent jeo --provider anthropic --label work-claude --select
jbs account list
jbs account select --agent claude --account work
jbs account rm --agent claude --account work --confirm-owner

# Pin a managed account to a bot or single command
jbs create coder --agent codex --role coding --account work --coding-workspace "$PWD"
jbs ask secretary "Summarize priorities" --agent claude --account work
jbs code "Add unit tests for parser" --agent jeo --account work-claude --workspace "$PWD" --dry-run

# Inspect login state, Orca host accounts, and Discovered vs Catalog models (alias: `jbs agents`)
jbs auth status
jbs auth models --all
jbs auth login claude
jbs auth select --agent agy --model gemini-4-neon-high --role both
jbs auth sync-router
jbs auth logout codex

# Run a workspace-scoped coding agent task (dry-run preview first, then explicit --confirm-owner)
jbs code "Add unit tests for parser" --workspace "$PWD" --dry-run
jbs code "Add unit tests for parser" --agent agy --workspace "$PWD" --confirm-owner
```

```bash
# Offline dry-run (no API key or login needed)
jbs ask secretary "Summarize today's priorities" --dry-run

# Smart Router with profile selection (`default|fast|coding|reasoning|cheap|local`)
jbs ask secretary "Refactor this Rust error handler" --provider router --profile coding

# Local Claude Code CLI login (zero copied tokens; isolated child env)
claude auth status
jbs ask secretary "Introduce yourself in one line and compute 2+3=?" --provider claude-cli

# Direct API-key or local Ollama providers
jbs ask secretary "Hello" --provider openai --model gpt-4o-mini
jbs ask secretary "Hello" --provider anthropic
jbs ask secretary "Hello" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jbs ask secretary "Hello" --provider ollama

# Full ratatui TUI on interactive TTY (auto-falls back to plain REPL on non-TTY or with --plain)
# Keybindings: Ctrl+M (mode/model), Ctrl+T (ThinkingLevel), Tab (focus/autocomplete), x (cancel)
# Slash commands include /login, /api, /logout, and /provider config|set|unset|test
jbs
jbs tui --bot secretary

# Enhanced plain Secretary REPL (remembers per-bot turns; type `/new` to reset thread)
jbs chat --bot secretary --live --provider router

# Headless SQLite v5 multi-task queue (`task_fsm`, MAX_CONCURRENT_TASKS = 4, atomic NeedsConfirm)
jbs tasks submit secretary "Summarize release notes" --thinking high --require-confirm
jbs tasks list
jbs tasks confirm <task-id> 1   # 1-based: [1] = Proceed, matching Web UI buttons and TUI /confirm
jbs tasks cancel <task-id>
```

> `ThinkingLevel` resolves with 3-tier precedence **`session > bot > global`** (`--thinking` / `/thinking` / `Ctrl+T` > `bot.json` > `router.json`), while `bot.json` caps automatic / JEV-selected levels only. See **[`docs/TUI.md`](./docs/TUI.md)** (Korean: **[`docs/TUI.ko.md`](./docs/TUI.ko.md)**).

### Step 3 — OpenAI / Anthropic Compatible Proxy (`jbs serve`)

Start the loopback daemon and compatible text-only chat proxy (`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`, `/healthz`):

```bash
jbs serve --host 127.0.0.1 --port 7878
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
jbs create Reviewer --slug reviewer --workspace "$PWD" --access readonly --provider router
ROOM_ID=$(jbs room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# Dry-run @mention handoff with NO_REPLY quiet suppression
jbs room post "$ROOM_ID" "Draft checklist @secretary" \
  --dry-run --mock-reply "secretary=Review @reviewer" --mock-reply "reviewer=NO_REPLY"

# Sequence-fenced stop
jbs room stop "$ROOM_ID"

# 3-tier memory (Core MEMORY.md / Recall FTS5 / Archival + 14-day SHA-256 tombstones)
jbs memory add secretary "Prefer concise morning briefs" --tags schedule
jbs memory search morning --bot secretary
jbs memory stats secretary
jbs memory compact secretary --keep 20
jbs memory forget <memory-id>
```

### Step 5 — Discord & Slack Channels

Store **env-var names only** (never raw tokens or webhook URLs). Full setup, SSRF host pinning, HMAC-SHA256 / Ed25519 signed webhook ingress, and polling details live in **[`docs/CHANNELS.md`](./docs/CHANNELS.md)** (Korean: **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)**).

```bash
jbs channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jbs channel listen ops-slack --once --interval-secs 5 --dry-run
```

### Step 6 — Scoped MCP Tools & Final Checks

```bash
# List, validate, and invoke allowlisted per-bot MCP stdio tools (guarded by policy gate & optional JEV P0 gate-tool)
jbs mcp list secretary
jbs mcp check secretary
jbs mcp call secretary <server> <tool> --args-json '{}'
# Add --confirm-owner when a sensitive tool requires explicit HITL approval

# Health, router circuit-breaker, and pure-Rust policy mirror checks
jbs doctor --json
jbs router status
jbs policy verify
```

---

## Live Web Dashboard & Self-Evolving Workflows

### Local Embedded Web Dashboard (`jbs ui`)

Start the zero-build loopback dashboard embedded directly inside the `JeoBts` binary (`include_str!`, no external CDN or fonts; shares SQLite WAL `state.db` v6 with `jbs tui` and `jbs tasks`, isolated from `kg.db` v1):

```bash
# Default loopback bind (127.0.0.1:4789) with one-time CSPRNG token printed to stderr
jbs ui

# Pin an existing bot and supply token via env var (or add --dry-run / --no-executor)
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# Also available on the daemon/proxy (default http://127.0.0.1:7878/) without starting a background TaskExecutor
jbs serve --ui
```

Open `http://127.0.0.1:4789/` for standalone `jbs ui` (or `http://127.0.0.1:7878/` for `jbs serve --ui`) and exchange the token for an `HttpOnly; SameSite=Strict` `jeo_ui_session` cookie (never stored in `localStorage`; every mutating `POST /api/ui/*` requires `X-Jeo-Csrf-Token`).

The **Orca-inspired bright light-first framed shell** (default `Light` + `Framed`; toggle `Light`/`Dark`/`Auto` and `Framed`/`Compact` in the sidebar footer) provides a monogram **Bots Switcher** (`+ Bot`), **Active Sessions** quick-jump list, **8 grouped sidebar menus** (shortcuts `1`–`8` outside text inputs; `Esc` closes drawers/guards), a sticky top bar with the **Needs you** jump pill and live SSE indicator (`/api/ui/events?bot=<slug>`), a fixed **5-tab mobile bottom nav** (`<= 768px`), and a slide-over **Task Inspector**:

- **Orchestrator**: **Bot Sessions** (`1`), **Discord & Slack** (`2`), **Chat & Rooms** (`3`), **Tasks & Queue** (`4`)
- **Self-Evolving & JEV**: **Providers & JEV** (`5`), **Skills HITL** (`6`), **Knowledge & Ontology** (`7`), **Browser & CUA Gate** (`8`)

All confirmation buttons use **`1`-based labels (`[1]`/`[2]`/`[3]`)** matching CLI `tasks confirm <id> 1` and TUI `/confirm`, while REST `choice_index` remains 0-based. Switch **Light/Dark/Auto**, **Framed/Compact**, and **EN/KO** in the sidebar footer.

> **Capture note**: All Web UI GIFs below were recorded live against a real local `jbs ui` instance (no `--dry-run`, no mock provider, no synthetic data) using real logged-in CLI agents (`agy-cli` / `claude-cli`), the live local JEV gateway (`advisory` mode), real `tmux` backend detection, and real `jbs evolve cua-eval` receipts in an isolated temporary home. The pointer dot marks clicks.

![JeoBts Sessions and Bot Orchestrator: live tmux backend, per-session Direct/Discord/Slack/Room management](./docs/assets/ui-orchestrator.gif)

*Sessions & Orchestrator: live `tmux` backend strip, Direct/Discord/Slack/Room session filters, inline model/thinking controls, and workspace switcher.*

![JeoBts Discord and Slack Channels: dynamic webhook ingress, env readiness matrix, live polling controls](./docs/assets/ui-channels.gif)

*Discord & Slack: dynamic HMAC-SHA256/Ed25519 webhook ingress URLs, env-var readiness matrix, cursor-preserving edit, live polling controls, and real `Test`.*

![JeoBts web dashboard: sending a live prompt, approving a confirmation-gated task, and switching to a multi-bot room](./docs/assets/ui-chat.gif)

*Chat & Rooms: live prompt & SSE reply, a **Require confirm** task pausing for `[1]` approval and running live, and switching to a multi-bot room.*

![JeoBts Tasks and Queue: inspecting a live task and opening the Task Inspector](./docs/assets/ui-tasks.gif)

*Tasks & Queue: KPI filters, search, live status badges, and **Inspect** opening the Task Inspector.*

<p align="center">
  <img src="./docs/assets/ui-mobile-ko.gif" alt="JeoBts mobile web UI in Korean bright mode: bottom navigation, Discord/Slack channels, collapsible chat options, and drawer" width="320" />
</p>

*Mobile (`390×844`, KO, bright Orca mode): bottom nav bar, tappable `@secretary` pill, collapsible `옵션` composer controls, and slide-over drawer.*

### Self-Evolving & JEV Control Views (`jbs evolve`)

Inspect and govern skill HITL promotions/quarantines, `kg.db` ontology drift & ring-16 snapshots, JEV routing traces & RTK compression savings, and the opt-in CUA policy gate from either the CLI or the 4 dedicated sidebar views (`3`–`6`):

```bash
# Integrated overview & CUA gate status
jbs evolve status --bot secretary
jbs evolve cua-status --bot secretary

# Skill HITL promotion/retirement (explicit --confirm-owner required; verifies on-disk SHA-256)
jbs evolve skill list --bot secretary
jbs evolve skill approve secretary release-brief --confirm-owner
jbs evolve skill quarantine secretary legacy-notes --reason "superseded by release-brief"
jbs evolve skill restore secretary --batch <batch-id>

# Ontology drift & atomic ring-16 rollback
jbs evolve kg ontology secretary
jbs evolve kg rollback secretary --version 1

# Optional JEV System-1 status & shadow comparison report
jbs evolve jev status
jbs evolve jev shadow-report
```

![JeoBts Skills HITL: real empty state with owner-gated promotion controls](./docs/assets/ui-skills.gif)

*Skills HITL: real unpopulated state (zero mock data) ready for owner-gated promotion/restore.*

![JeoBts provider and live JEV routing view in Korean bright Orca mode](./docs/assets/ui-jev-ko-light.gif)

*Providers & JEV (bright Orca, KO): live logged-in OAuth CLI, API/local cards, and live local JEV `advisory` mode switcher & telemetry.*

![JeoBts Knowledge and Ontology: real kg.db capacity and drift overview](./docs/assets/ui-ontology.gif)

*Knowledge & Ontology: real `kg.db` capacity meter, invariant checks, and drift monitoring (zero mock data).*

![JeoBts Browser and CUA Gate: disabled by default with real Receipt v2 evaluations](./docs/assets/ui-cua.gif)

*Browser & CUA Gate: disabled by default, with real `100%` `Receipt v2` coverage (`2/2`) from `jbs evolve cua-eval` and both attempts `BLOCKED`.*

> **Safety & honesty note**: Browser / CUA execution is **disabled by default** (`cua.enabled = false` in `~/.jeo-bot/jev.json`) and **no external OS GUI driver or OS GUI injection ships yet** — only the fail-closed policy/risk/`Receipt v2` gate pipeline (`jbs evolve cua-eval` & `/rpc` `cua.evaluate`) is wired. Formal Rattle/AnTT proof compilation requires x86-64 Linux + Bazel (`rattleCompilerExecuted: false` on macOS `arm64`).

See **[`docs/WEB_UI.md`](./docs/WEB_UI.md)** (Korean: **[`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)**) and **[`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)** (Korean: **[`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md)**).

---

## Command Cheatsheet

Every command works with `jbs`, `jeobts`, or the short alias `jb`.

| Command | Purpose |
|---|---|
| `jbs auth\|agents status\|login\|logout\|models\|select\|sync-router` | Sanctioned-only CLI agent login router (`agy`/`claude`/`codex`/`jeo`) & Orca account bridge |
| `jbs account add\|list\|select\|rm` | Isolated `0700` multi-provider/multi-account managed CLI profiles (incl. `jeo --provider`) |
| `jbs code "<prompt>" [--agent <id>] [--model <id>] [--workspace <dir>] [--dry-run] [--confirm-owner]` | Workspace-scoped coding agent run gated by protected-root checks, `ToolGate`, and `Receipt v2` |
| `jbs setup` | Guided wizard (or `--non-interactive --yes`) for Smart Router, zero-API-key CLI agent auto-detection, default `ThinkingLevel`, & default bot |
| `jbs doctor [--json]` | Inspect binary home, DB, router routes, CLI agent logins (`agy`/`claude`/`codex`/`jeo` + Orca), orch backend, policy mirror |
| `jbs [--plain\|--no-tui]` / `jbs tui` | Full `ratatui` + `crossterm` terminal UI on TTY (auto-falls back to plain REPL on non-TTY); `Ctrl+M`/`/mode`, `/agents`, `/role`, `/code`, `Ctrl+T` thinking, `NeedsConfirm` inbox |
| `jbs ui [--bot <slug>] [--host 127.0.0.1] [--port 4789]` | Loopback embedded Orca bright UI dashboard (Per-Session Bot Orchestrator, Discord/Slack live polling UI, Multi-Bot Rooms, mobile bottom nav, SSE sync, `state.db` v6; also `jbs serve --ui`) |
| `jbs tasks list\|show\|submit\|cancel\|confirm` | Persistent SQLite v5 multi-task queue & atomic `NeedsConfirm` inbox (`MAX_CONCURRENT_TASKS = 4`) |
| `jbs ask <bot> <prompt>` | Single turn (`--provider`, `--agent`, `--role`, `--workspace`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jbs chat [--bot <slug>] [--live]` | Enhanced plain Secretary REPL (`/model /thinking /profile /tasks /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jbs router init\|show\|add\|remove\|test\|status\|reset-health` | Manage Smart Router routes & circuit-breaker health |
| `jbs serve [--host 127.0.0.1] [--port 7878] [--ui]` | Loopback HTTP/JSON-RPC daemon, OpenAI/Anthropic proxy, signed channel ingress, and optional embedded UI |
| `jbs create\|list\|show\|edit\|rm` | Bot persona registry (`0700`/`0600`, readonly by default) |
| `jbs room create\|list\|post\|history\|stop` | Atomic WAL `@mention` handoff rooms with `NO_REPLY` and sequence-fenced stop |
| `jbs memory add\|list\|search\|stats\|compact\|forget` | 3-tier Core / FTS5 Recall / Archival memory with 14-day tombstones |
| `jbs channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack webhooks, Bot/Web API, and local polling bridge |
| `jbs schedule add\|list\|tick\|remove` | Cron / interval / once scheduler (optional Discord/Slack delivery) |
| `jbs mcp list\|check\|call` | Per-bot MCP `tools.json` validation, allowlist check, and policy-gated stdio invocation |
| `jbs evolve status\|cua-status\|cua-eval\|kg\|skill\|jev\|code` | Self-evolving overview, CUA gate status/eval, KG/ontology snapshots, skill HITL ledger, JEV status, and code index |
| `jbs orch status\|backends [--json]` | Standalone native orchestration backends (`tmux` → `headless`) |
| `JeoBts import [--source <dir>] [--dry-run]` | Portable secret-redacted bot directory import (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jbs policy verify [--json]` | Run pure-Rust policy mirror self-checks |

---

## Architecture & Features

![JeoBts architecture: user surfaces, Rust core crates, policy layer, and SQLite stores](./docs/assets/diagram-architecture.svg)

- **Lean 11-Crate Zero-`unsafe` Rust 2021 Workspace** (MSRV `1.87`): `#![forbid(unsafe_code)]` enforced across all 11 crates, zero heavy async stacks (no `tokio`, `reqwest`, `hyper`, or `clap`), SQLite WAL (`state.db` v6 + isolated `kg.db` v1, `busy_timeout = 10000` before `journal_mode = WAL`) with `BEGIN IMMEDIATE` outermost write transactions.
- **Token Optimization & 3-Tier Memory (`jeo-skills`-Inspired)**: Tier-1 `SKILL.toon` (`1536 B` cap) preferred over `SKILL.md`, Top-`3` lexical routing (`6144` chars) with conversational abstention (`0` skills injected), static-to-dynamic prompt-cache ordering (`persona → core → skills → recall → group-room`), and `PromptBudgetStats` telemetry in `ask --json`.
- **Security Highlights**: Strict `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` gate; `build_bot_child_env` allowlist stripping messaging tokens, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, and host secrets; `claude-cli` invoked via explicit argv + `0600` RAII `--system-prompt-file`; env-var-only secrets (`0600`/`0700`); SSRF host pinning; loopback daemon constant-time bearer/`x-api-key` auth, CSRF `Origin` + per-session `X-Jeo-Csrf-Token` checks, and rate limiting; gated opt-in CUA risk pipeline (`enabled = false` default) with `100%` `Receipt v2` coverage under `P0 enforce`.
- **Honest Rattle Policy Parity**: `rattle/` contains 6 specification crates (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`) pinned to [`anthropics/rattle`](https://github.com/anthropics/rattle) commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (`Apache-2.0`, research preview). Because upstream Rattle requires **x86-64 Linux, AVX2, 32 GiB RAM, and Bazel**, the `rattle`/`antt` proof-checking compilers were **NOT executed** on Apple Silicon (`arm64`) macOS (`rattleCompilerExecuted: false`). This repo verifies `182` constants/signatures + `36` `task_fsm` transitions + `9` `room_fsm` `SessionStatus` transitions + `61` `.antt` spec constants (`node scripts/check-rattle-parity.mjs`) plus Rust mirror tests (`cargo test --workspace`, `jbs policy verify`). See [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>Crate & <code>jeo-code</code> structural mapping</summary>

| `jeo-code` Source | `JeoBts` Crate | Responsibility |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | Shared domain types (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | Pure-Rust, zero-`unsafe` mirror of `rattle/crates/*`: tool gates, room `@mention` FSM, strict env allowlist, secret redactor, cron FSM, skill lifecycle FSM, CUA risk policy, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL + FTS5 memory, 14-day SHA-256 tombstones, `BEGIN IMMEDIATE` transactions, bot registry (`0700`/`0600`), audit ledger |
| — (Self-Evolving / JEV) | `crates/jeo-bot-jev` | Optional local JEV HTTP clients (`qev-gateway`, `bge-m3`, `bge-reranker-v2-m3`), priority bulkhead, circuit breakers, RTK compressor, idle-only P2 eval runner (zero `rusqlite`) |
| — (Self-Evolving / JEV) | `crates/jeo-bot-kg` | Isolated `kg.db` v1 (`max_page_count = 65536`), continuous ontology & ring-16 snapshots, skill HITL lifecycle ledger, code index, recall/shadow tables (zero `ureq`, trigger-only FTS) |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | Lean `ureq` + `rustls` router (Anthropic, OpenAI, Gemini, OpenRouter, Ollama), isolated `claude-cli` adapter, offline mock mode |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | Per-bot `tools.json` validation, JSON-RPC 2.0 stdio/HTTP transport, allowlist filter, optional `open-ontologies` bridge |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md` + FTS5 Recall + `SKILL.toon`/`SKILL.md` routing, fence escaping, loop guard, tool/CUA gate |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, `TaskExecutor`, atomic WAL room handoffs, isolated child env, scheduler tick loop, Discord/Slack channels, self-evolving hub, secret-redacted `import` |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | Standalone native backend resolver (`tmux` → `headless`), loopback HTTP/JSON-RPC daemon, compatible proxy, and embedded Orca 3-zone Web Dashboard + SSE live sync |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `JeoBts` binary + `ratatui`/`crossterm` TUI (`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` inbox) + plain/non-TTY REPL fallback + `ui` / `evolve` / `tasks` / `mcp call` |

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
| Smart Router & Compatible Proxy (`v0.3.0`) | Live `ask --provider router` **2.3 s**, OpenAI/Anthropic 2-turn proxy **2.3 s**, hung primary failover **3.0 s** (HTTP) / **5.2 s** (`claude-cli`) |
| Current `main` / `v0.5.1` static Rattle parity | `6` Rattle crates, **`182` constants/signatures + `36` `task_fsm` transitions + `9` `room_fsm` `SessionStatus` transitions + `61` `.antt` spec constants** (`rattleCompilerExecuted: false`) |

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
