<p align="center">
  <img src="./docs/assets/brand-hero.webp" alt="jeo-bot red crayfish coding-wizard mascot orchestrating plush companion bots at a 3-zone command console with a bronze gear and verified shield" width="100%" />
</p>

<h1 align="center">jeo-bot</h1>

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
  <img src="./docs/assets/brand-character.webp" alt="jeo-bot red crayfish coding-wizard mascot holding a verified shield-gear crest alongside a holographic checklist and plush companion bots" width="320" />
</p>

> **Visual note**: The top hero banner and mascot artwork above are illustrative `jeo-bot` brand character visuals (aligned with the JEO red crayfish coding-wizard identity); all Web Dashboard and CLI screenshots below are real live captures.

`jeo-bot` mirrors the domain structure of [`jeo-code`](https://github.com/akillness/jeo-code) while re-architecting the entire bot runtime in **zero-`unsafe` Rust 2021** (MSRV `1.87`). It pairs a lean SQLite WAL + FTS5 3-tier memory store (`state.db` v5 + isolated `kg.db` v1), Smart LLM Router (`ureq` + `rustls` plus local `claude-cli`), text-only OpenAI/Anthropic compatible proxy (`jeo-bot serve`), embedded Orca-inspired 3-zone Web Dashboard (`jeo-bot ui` / `jeo-bot serve --ui`), `ratatui` terminal UI, multi-bot rooms, Discord/Slack channels, scoped MCP stdio transport, JEV System-1 routing/RTK/gated CUA, standalone native orchestration (`tmux` → `headless`), and a thin cross-platform Bun/npm launcher (`jeo-bot` / `jb`).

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

`jeo-bot` intentionally ships **no `postinstall` hook and no unverified auto-downloader** in `v0.4.0`. On a clean machine, download the matching binary from [GitHub Releases](https://github.com/akillness/jeo-bot/releases/latest) (`jeo-bot-darwin-arm64`, `jeo-bot-darwin-x64`, `jeo-bot-linux-x64`, `jeo-bot-win32-x64.exe`), verify its SHA-256 digest against the release metadata, and place it in `~/.jeo-bot/bin/` (you can also run the standalone binary directly without Bun or Node):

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

> **Version note (`main` / `release/v0.4.0` vs published npm `v0.3.0`)**: `ui`, `serve --ui`, `tui`, `tasks`, `evolve`, `mcp call`, `account`, `auth`, `code`, `--thinking`, and `--plain` live on `main` and `release/v0.4.0` (`jeo-bot v0.4.0` on `--version`; build from source via [Installation](#installation), section 4). The published npm registry package (`bunx jeo-bot` / `npx jeo-bot`) and prebuilt GitHub Release binaries still serve `v0.3.0` until a `v0.4.0` GitHub Release / npm publish is run.

### Step 1 — Guided Setup & Diagnostics (`jeo-bot setup` / `jeo-bot doctor`)

```bash
# Interactive wizard (auto-detects logged-in agy/claude/codex/jeo CLI agents, Orca accounts, & API key env presence; zero API keys needed when any CLI agent is signed in; never prints secret values)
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

![jeo-bot CLI workflow composite showing live stdout from bde35cd7: version, doctor, tasks list, evolve status, cua-status, and policy verify](./docs/assets/cli-tui-workflow.png)

*Styled composite rendered from live `bde35cd7` CLI stdout in an isolated synthetic `JEO_BOT_HOME` (home path shortened to `~/.jeo-bot`; not a raw terminal/TUI screenshot): `doctor`, `tasks list`, `evolve status`, `evolve cua-status`, and `policy verify` (honestly reporting `rattleCompilerExecuted: false` on macOS `arm64`).*

### Step 2 — Daily Chat, Full TUI & Multi-Task Queue (`jeo-bot`, `tui`, `chat`, `ask`)

Supported providers: `mock` (offline `--dry-run`), `router` (auto-routing + circuit-breaker fallback), OAuth CLI agents **`agy-cli`**, **`claude-cli`**, **`codex-cli`**, **`jeo-cli`** (+ extensible `gemini-cli`, `opencode-cli` [coding-only], `pi-cli`), API providers `openai`, `anthropic`, `gemini`, `openrouter` (via `0600` `~/.jeo-bot/credentials.json` vault or env vars), and local `ollama` (`OLLAMA_HOST`, loopback only). `jeo-bot setup` and `jeo-bot router init` have zero hardcoded `claude-cli` default: when `--providers` is omitted, they auto-discover all ready OAuth and API/local providers, or print neutral guidance for both `jeo-bot auth login <agent>` and `jeo-bot provider set <provider> ...`.

### Unified OAuth + API Providers (`jeo-bot provider`, `0600` `credentials.json`)

API providers store optional keys in an isolated `0600` `$JEO_BOT_HOME/credentials.json` vault (strictly separate from `router.json`, `bot.json`, `state.db`, and `kg.db`; raw keys are rejected on argv and never echoed in CLI/API/SSE/log responses). Runtime API key precedence is: **(1) explicit `route.api_key_env` env var -> (2) `credentials.json` stored key -> (3) standard default env var (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENROUTER_API_KEY`)**.

```bash
# Inspect all OAuth + API/local providers and available models
jeo-bot provider list [--json]
jeo-bot provider models [provider] [--all] [--json]

# Configure an API provider using stdin (or interactive masked TTY prompt) or an env var name
printf '%s\n' "$OPENAI_KEY" | jeo-bot provider set openai --model gpt-4.1 --api-key-stdin --sync-router
jeo-bot provider set anthropic --model claude-sonnet-4-6 --api-key-env ANTHROPIC_API_KEY --sync-router
jeo-bot provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router

# Select ANY ready OAuth or API/local provider/model as router primary or bot override
jeo-bot provider select openai --model gpt-4.1
jeo-bot provider select agy-cli --bot secretary
jeo-bot provider unset openai --sync-router
```

### Agent Login & Model Router (`jeo-bot account`, `jeo-bot auth` / `agents` & `jeo-bot code`)

`jeo-bot` detects login state strictly via each tool's documented official CLI (zero scraped tokens/keychains/private files) and supports **native multi-provider, multi-account managed login profiles** under `$JEO_BOT_HOME/accounts/<agent>/<id>/` (`0700` dirs, `0600` non-secret `accounts.json`, including `jeo` upstream providers `anthropic|openai|gemini|antigravity|ollama`). It also optionally bridges Orca's official `orca account` CLI. Note: **`jeo-bot` managed accounts apply directly to Chat & Coding CLI runs (`applies_to_direct_cli: true`), whereas `orca account select` applies only to Orca launches (`orca_selection_applies_to_direct_cli: false`).**

```bash
# Manage isolated jeo-bot accounts per CLI provider (incl. jeo multi-provider logins)
jeo-bot account add --agent claude --label work --select
jeo-bot account add --agent jeo --provider anthropic --label work-claude --select
jeo-bot account list
jeo-bot account select --agent claude --account work
jeo-bot account rm --agent claude --account work --confirm-owner

# Pin a managed account to a bot or single command
jeo-bot create coder --agent codex --role coding --account work --coding-workspace "$PWD"
jeo-bot ask secretary "Summarize priorities" --agent claude --account work
jeo-bot code "Add unit tests for parser" --agent jeo --account work-claude --workspace "$PWD" --dry-run

# Inspect login state, Orca host accounts, and Discovered vs Catalog models (alias: `jeo-bot agents`)
jeo-bot auth status
jeo-bot auth models --all
jeo-bot auth login claude
jeo-bot auth select --agent agy --model gemini-4-neon-high --role both
jeo-bot auth sync-router
jeo-bot auth logout codex

# Run a workspace-scoped coding agent task (dry-run preview first, then explicit --confirm-owner)
jeo-bot code "Add unit tests for parser" --workspace "$PWD" --dry-run
jeo-bot code "Add unit tests for parser" --agent agy --workspace "$PWD" --confirm-owner
```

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
jeo-bot tasks confirm <task-id> 1   # 1-based: [1] = Proceed, matching Web UI buttons and TUI /confirm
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

## Live Web Dashboard & Self-Evolving Workflows

### Local Embedded Web Dashboard (`jeo-bot ui`)

Start the zero-build loopback dashboard embedded directly inside the `jeo-bot` binary (`include_str!`, no external CDN or fonts; shares SQLite WAL `state.db` v5 with `jeo-bot tui` and `jeo-bot tasks`, isolated from `kg.db` v1):

```bash
# Default loopback bind (127.0.0.1:4789) with one-time CSPRNG token printed to stderr
jeo-bot ui

# Pin an existing bot and supply token via env var (or add --dry-run / --no-executor)
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jeo-bot ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# Also available on the daemon/proxy (default http://127.0.0.1:7878/) without starting a background TaskExecutor
jeo-bot serve --ui
```

Open `http://127.0.0.1:4789/` for standalone `jeo-bot ui` (or `http://127.0.0.1:7878/` for `jeo-bot serve --ui`) and exchange the token for an `HttpOnly; SameSite=Strict` `jeo_ui_session` cookie (never stored in `localStorage`; every mutating `POST /api/ui/*` requires `X-Jeo-Csrf-Token`).

The **Orca-inspired 3-zone glass shell** provides a monogram **Bots Switcher**, **6 grouped sidebar menus** (shortcuts `1`–`6` outside text inputs; `Esc` closes drawers/guards), a sticky top bar with the **Needs you** jump pill and live SSE indicator (`/api/ui/events?bot=<slug>`), and a slide-over **Task Inspector**:

- **Workspace**: **Chat** (`1`), **Tasks & Queue** (`2`)
- **Self-Evolving & JEV**: **Skills HITL** (`3`), **Knowledge & Ontology** (`4`), **JEV Routing & RTK** (`5`), **Browser & CUA Gate** (`6`)

All confirmation buttons use **`1`-based labels (`[1]`/`[2]`/`[3]`)** matching CLI `tasks confirm <id> 1` and TUI `/confirm`, while REST `choice_index` remains 0-based. Toggle **EN/KO** and **Dark/Light** in the sidebar footer.

> **Capture note**: The Web UI screenshots below were captured from the live `main` (`bde35cd7`) binary using 100% synthetic multi-bot data in an isolated temporary home alongside live local `qev-gateway` telemetry (zero secrets, real tokens, or personal paths).

![jeo-bot Live Web Dashboard — Orca 3-zone dark glass shell with bot switcher, grouped 6-menu sidebar, Needs you approval banner, and active chat thread](./docs/assets/ui-chat-dark.png)

*Chat Workspace (`1440×900`, dark, EN): Orca-inspired 3-zone dark glass shell with monogram bot switcher, grouped 6-menu sidebar, Needs you approval jump pill, and live active chat thread.*

![jeo-bot Tasks and Queue view with 1-based HITL confirmation buttons and slide-over Task Inspector](./docs/assets/ui-tasks-hitl-dark.png)

*Tasks & Queue + Task Inspector (`1440×900`, dark, EN): slide-over inspector displaying `#4 NEEDS CONFIRM` metadata (`router:default -> mock/mock-v1`, `medium`, `PARENT TASK #3`), `[1] Proceed` / `[2] Preview diff first` / `[3] Cancel`, and prompt details.*

<p align="center">
  <img src="./docs/assets/ui-mobile-ko.png" alt="jeo-bot Web UI mobile responsive Korean layout in dark mode" width="320" />
</p>

*Responsive mobile Web Dashboard (`390×844` @2x, dark, KO): zero horizontal overflow, collapsible slide-over navigation drawer, unclipped `[1]`/`[2]`/`[3]` approval buttons, and Korean composer (`이전 턴에서 이어감 #3`).*

### Self-Evolving & JEV Control Views (`jeo-bot evolve`)

Inspect and govern skill HITL promotions/quarantines, `kg.db` ontology drift & ring-16 snapshots, JEV routing traces & RTK compression savings, and the opt-in CUA policy gate from either the CLI or the 4 dedicated sidebar views (`3`–`6`):

```bash
# Integrated overview & CUA gate status
jeo-bot evolve status --bot secretary
jeo-bot evolve cua-status --bot secretary

# Skill HITL promotion/retirement (explicit --confirm-owner required; verifies on-disk SHA-256)
jeo-bot evolve skill list --bot secretary
jeo-bot evolve skill approve secretary release-brief --confirm-owner
jeo-bot evolve skill quarantine secretary legacy-notes --reason "superseded by release-brief"
jeo-bot evolve skill restore secretary --batch <batch-id>

# Ontology drift & atomic ring-16 rollback
jeo-bot evolve kg ontology secretary
jeo-bot evolve kg rollback secretary --version 1

# Optional JEV System-1 status & shadow comparison report
jeo-bot evolve jev status
jeo-bot evolve jev shadow-report
```

![jeo-bot Skills HITL approval cards in dark mode with SHA-256 verification and quarantine recovery](./docs/assets/ui-skills-hitl-dark.png)

*Skills HITL (`1440×900`, dark, EN): `release-brief` owner-gated approval card (`D3 Stage-2 100.0% (10000 bps)`, `Rubric 94.0%`, `+620 bps`, `PASS`, verified on-disk `SHA-256` & receipt pills, `Approve`/`Reject`/`Defer`) and quarantined `legacy-notes` recovery card.*

![jeo-bot JEV Routing and RTK telemetry view in Korean light mode](./docs/assets/ui-jev-routing-ko-light.png)

*JEV Routing & RTK (`1440×900`, light, KO): alabaster Light theme showing live `ADVISORY` mode against local `qev-gateway` (`qev-0.8b-text-Q8_0`), RTK savings (`48.8 KiB` / `~12,500` est. tokens / `80%`), idle P2 eval (`3 완료`), non-wrapping circuit breaker pills (`local_qev_gateway: closed`, `offline_fallback: closed`), live routing decisions (`132ms`–`233ms`), and `Receipt v2` audit.*

![jeo-bot Knowledge and Ontology view in dark mode showing kg.db capacity and Ring-16 snapshots](./docs/assets/ui-ontology-dark.png)

*Knowledge & Ontology (`1440×900`, dark, EN): `5` types (`+1 cand`), `4` predicates, `15` entities, `9` edges, `0.085` drift score (`Threshold 0.25`), `kg.db` capacity (`344.1 KiB / 256.00 MiB`), zero invariant violations, and Ring-16 snapshots with inline two-step `Rollback` confirmation.*

![jeo-bot Browser and CUA Gate view in dark mode showing disabled-by-default fail-closed safety and 100% Receipt v2 coverage](./docs/assets/ui-cua-gate-dark.png)

*Browser & CUA Gate (`1440×900`, dark, EN): `DISABLED (Opt-in Required)` fail-closed hero (`cua.enabled = false`), guardrails (`30/min · steps 16 · repeat 3`), `100%` `Receipt v2` coverage (`2/2`), and recent `opt_in BLOCKED` denial log.*

> **Safety & honesty note**: Browser / CUA execution is **disabled by default** (`cua.enabled = false` in `~/.jeo-bot/jev.json`) and **no external OS GUI driver or OS GUI injection ships yet** — only the fail-closed policy/risk/`Receipt v2` gate pipeline (`jeo-bot evolve cua-eval` & `/rpc` `cua.evaluate`) is wired. Formal Rattle/AnTT proof compilation requires x86-64 Linux + Bazel (`rattleCompilerExecuted: false` on macOS `arm64`).

See **[`docs/WEB_UI.md`](./docs/WEB_UI.md)** (Korean: **[`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)**) and **[`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)** (Korean: **[`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md)**).

---

## Command Cheatsheet

Every command works with either `jeo-bot` or the short alias `jb`.

| Command | Purpose |
|---|---|
| `jeo-bot auth\|agents status\|login\|logout\|models\|select\|sync-router\|capabilities` | 18 CLI/ACP agents (7 core + 11 ACP: `grok`, `cursor`, `copilot`, `kimi`, `kiro`, `goose`, `hermes`, `qwen-code`, `cline`, `droid`, `devin`) & Orca account bridge |
| `jeo-bot provider list\|set\|unset\|select\|models` | Unified OAuth + cloud/local API providers (`openai`, `anthropic`, `gemini`, `openrouter`, `deepseek`, `ollama`, `lmstudio`, `llama-cpp`, `vllm`, `openai-compat`) with origin-bound `0600` vault |
| `jeo-bot account add\|list\|select\|rm\|clear-cooldown` | Isolated `0700` multi-provider/multi-account CLI profiles (incl. `jeo --provider`), auto-switch cooldown rotation, and cooldown reset |
| `jeo-bot code "<prompt>" [--agent <id>] [--model <id>] [--workspace <dir>] [--dry-run] [--confirm-owner]` | Workspace-scoped coding agent run gated by protected-root checks, `ToolGate`, and `Receipt v2` |
| `jeo-bot setup` | Guided wizard (or `--non-interactive --yes`) for Smart Router, zero-API-key CLI agent auto-detection, default `ThinkingLevel`, & default bot |
| `jeo-bot doctor [--json]` | Inspect binary home, DB, router routes, CLI agent logins (`agy`/`claude`/`codex`/`jeo` + Orca), orch backend, policy mirror |
| `jeo-bot [--plain\|--no-tui]` / `jeo-bot tui` | Full `ratatui` + `crossterm` terminal UI on TTY (auto-falls back to plain REPL on non-TTY); `Ctrl+M`/`/mode`, `/agents`, `/role`, `/code`, `Ctrl+T` thinking, `NeedsConfirm` inbox |
| `jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789]` | Loopback embedded Orca 3-zone web dashboard (Agents Login Router, Coding Agent composer toggle, SSE live sync, cookie/CSRF auth, `state.db` v5; also `jeo-bot serve --ui`) |
| `jeo-bot tasks list\|show\|submit\|cancel\|confirm` | Persistent SQLite v5 multi-task queue & atomic `NeedsConfirm` inbox (`MAX_CONCURRENT_TASKS = 4`) |
| `jeo-bot ask <bot> <prompt>` | Single turn (`--provider`, `--agent`, `--role`, `--workspace`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jeo-bot chat [--bot <slug>] [--live]` | Enhanced plain Secretary REPL (`/model /thinking /profile /tasks /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jeo-bot router init\|show\|add\|remove\|test\|status\|reset-health` | Manage Smart Router routes & circuit-breaker health |
| `jeo-bot serve [--host 127.0.0.1] [--port 7878] [--ui]` | Loopback HTTP/JSON-RPC daemon, OpenAI/Anthropic proxy, signed channel ingress, and optional embedded UI |
| `jeo-bot create\|list\|show\|edit\|rm` | Bot persona registry (`0700`/`0600`, readonly by default) |
| `jeo-bot room create\|list\|post\|history\|stop` | Atomic WAL `@mention` handoff rooms with `NO_REPLY` and sequence-fenced stop |
| `jeo-bot memory add\|list\|search\|stats\|compact\|forget` | 3-tier Core / FTS5 Recall / Archival memory with 14-day tombstones |
| `jeo-bot channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack webhooks, Bot/Web API, and local polling bridge |
| `jeo-bot schedule add\|list\|tick\|remove` | Cron / interval / once scheduler (optional Discord/Slack delivery) |
| `jeo-bot mcp list\|check\|call\|serve` | Per-bot MCP `tools.json` validation, allowlist/pin check, stdio/HTTP server mode (`--allow-writes`) |
| `jeo-bot bot tools list\|add\|rm\|connect\|revoke` | Dynamic per-bot MCP servers with SHA-256 rug-pull pinning and Keychain secret relay |
| `jeo-bot bot set-provider <bot> --provider <p>` | Independent per-bot CLI/ACP/API/local provider targeting |
| `jeo-bot plugin list\|install\|inspect\|reverify\|enable\|disable\|revoke\|remove\|doctor\|extensions\|killlist` | Plugins v2 engine with SHA-256 lockfile, 6h kill-list, sandboxed UI cards, and 8 lifecycle hooks |
| `jeo-bot skills list\|get\|sync\|unsync` | Standalone skills registry (`SKILL.toon <= 1536 B`) and digest-verified fan-out |
| `jeo-bot session list\|start\|send\|show\|resume\|fork\|compact\|stop` | Persistent multi-turn provider sessions with native resume, fork, and pinned-rule compaction |
| `jeo-bot evolve status\|cua-status\|cua-eval\|kg\|skill\|jev [status\|set-backend\|trace]\|code` | Self-evolving overview, CUA gate status/eval, KG/ontology snapshots, skill HITL ledger, JEV multi-backend config/traces (`RouteSkills`/`PruneContext`/`Review`), and code index |
| `jeo-bot orch status\|backends [--json]` | Standalone native orchestration backends (`tmux` → `headless`) |
| `jeo-bot import [--source <dir>] [--dry-run]` | Portable secret-redacted bot directory import (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jeo-bot policy verify [--json]` | Run pure-Rust policy mirror self-checks |

---

## Architecture & Features

```mermaid
flowchart TD
    subgraph Surfaces["User & Integration Surfaces"]
        CLI["CLI & ratatui TUI (jeo-bot / jb)"]
        WebUI["Orca 3-Zone Web Dashboard (jeo-bot ui / serve --ui)"]
        Proxy["OpenAI & Anthropic Text Proxy (jeo-bot serve)"]
        Channels["Discord & Slack Channels (Ed25519 / HMAC-SHA256)"]
    end

    subgraph Runtime["Zero-Unsafe Rust 2021 Core (11 Crates, MSRV 1.87)"]
        Orch["jeo-bot-orch (HTTP / SSE / RPC Daemon)"]
        Bots["jeo-bot-bots (TaskExecutor, Rooms, Scheduler, Evolve)"]
        Agent["jeo-bot-agent (Prompts, Skills, LoopGuard, ToolGate)"]
        AI["jeo-bot-ai (Smart Router, ureq + rustls, claude-cli)"]
        MCP["jeo-bot-mcp (Scoped Stdio & HTTP JSON-RPC 2.0)"]
    end

    subgraph Governance["Policy & Optional System-1 Layer"]
        Policy["jeo-bot-policy (1:1 Rattle Mirror: 6 crates)"]
        JEV["jeo-bot-jev (qev-gateway, BGE-M3, RTK, Bulkhead)"]
        CUA["Gated CUA Policy Pipeline (enabled=false default)"]
    end

    subgraph Storage["Isolated SQLite WAL Stores"]
        StateDB["state.db v5 (Tasks, Rooms, Memory, Audits)"]
        KgDB["kg.db v1 (Ontology, Ring-16, Skill HITL, Code Index)"]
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

- **Lean 11-Crate Zero-`unsafe` Rust 2021 Workspace** (MSRV `1.87`): `#![forbid(unsafe_code)]` enforced across all 11 crates, zero heavy async stacks (no `tokio`, `reqwest`, `hyper`, or `clap`), SQLite WAL (`state.db` v5 + isolated `kg.db` v1, `busy_timeout = 10000` before `journal_mode = WAL`) with `BEGIN IMMEDIATE` outermost write transactions.
- **Token Optimization & 3-Tier Memory (`jeo-skills`-Inspired)**: Tier-1 `SKILL.toon` (`1536 B` cap) preferred over `SKILL.md`, Top-`3` lexical routing (`6144` chars) with conversational abstention (`0` skills injected), static-to-dynamic prompt-cache ordering (`persona → core → skills → recall → group-room`), and `PromptBudgetStats` telemetry in `ask --json`.
- **Security Highlights**: Strict `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` gate; `build_bot_child_env` allowlist stripping messaging tokens, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, and host secrets; `claude-cli` invoked via explicit argv + `0600` RAII `--system-prompt-file`; env-var-only secrets (`0600`/`0700`); SSRF host pinning; loopback daemon constant-time bearer/`x-api-key` auth, CSRF `Origin` + per-session `X-Jeo-Csrf-Token` checks, and rate limiting; gated opt-in CUA risk pipeline (`enabled = false` default) with `100%` `Receipt v2` coverage under `P0 enforce`.
- **Honest Rattle Policy Parity**: `rattle/` contains 6 specification crates (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`) pinned to [`anthropics/rattle`](https://github.com/anthropics/rattle) commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (`Apache-2.0`, research preview). Because upstream Rattle requires **x86-64 Linux, AVX2, 32 GiB RAM, and Bazel**, the `rattle`/`antt` proof-checking compilers were **NOT executed** on Apple Silicon (`arm64`) macOS (`rattleCompilerExecuted: false`). This repo verifies `140` constants/signatures + `36` `task_fsm` transitions (`node scripts/check-rattle-parity.mjs`) plus Rust mirror tests (`cargo test --workspace`, `jeo-bot policy verify`). See [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>Crate & <code>jeo-code</code> structural mapping</summary>

| `jeo-code` Source | `jeo-bot` Crate | Responsibility |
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
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jeo-bot` binary + `ratatui`/`crossterm` TUI (`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` inbox) + plain/non-TTY REPL fallback + `ui` / `evolve` / `tasks` / `mcp call` |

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
| Current `main` / `release/v0.4.0` static Rattle parity | `6` Rattle crates, **`140` constants/signatures + `36` `task_fsm` transitions** (`rattleCompilerExecuted: false`) |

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

## Wave 4 Overview (Standalone Connectors, Signed Webhooks, Look-Around, Tidy-Up & Rich UX)

- **Additive SQLite Schema v8**: Adds `connector_bindings`, `external_conversation_links`, `connector_reply_outbox`, `webhook_hooks`, `webhook_calls`, `webhook_replay_dedup`, `active_turn_journals`, `bot_suggestions`, `bot_home_chats`, `bot_memory_ops_log`, `bot_memory_history`, and `agent_mail.chat_id` while keeping v5–v7 rows intact.
- **Connectors & Auto Skill Binding**: `jeo-bot connector list|add|remove|status|test|sync-skills|drain-outbox|check-access` across `github`, `slack`, `discord`, `telegram`, `linear`, `google`, and `webhook`. Enabling a connector surfaces its standalone `connector-*` skill with SHA-256 managed-content checks so user-written or edited skills are never overwritten or deleted; `connector status` is read-only. Enforces workspace-isolated fail-closed `Who can ask` (Slack `team_id` via event/`auth.test` / Discord `guild_id` via event/`GET /channels/{id}`), identity split, `"asked by <name> via <Bot>"` attribution (never Slack), TTL-bounded server-journal `leave-thread` (propagating `workspace_id`), mute/unmute, `slack post --workspace`, `telegram updates` with persisted `offset` routing through `connector_handle_inbound`, and durable outbox delivery with atomic row claiming, Slack Block Kit `blocks`, Slack HTTP 200 `ok: false` detection, and GitHub `/repos/{owner}/{repo}/issues/{number}/comments`.
- **Signed Webhooks + `webhook_ledger_fsm`**: `jeo-bot webhooks list|create|update|rotate|reveal|drain|pause|resume|delete|calls|check` with 6 constant-time HMAC-SHA256 adapters, signed-material replay fingerprinting + vendor delivery ID dedup (rolled back on 500 dispatch failure), per-hook `--hourly-cap` enforced by start time, internal/relay `X-Jeo-Webhook-Epoch` fencing (not vendor-signed; rejects stale and future epochs), secret purging and resume rejection on deleted hooks, post-HMAC per-hook rate limiting, `--secret-env`/`--secret-stdin` + one-time `reveal`, uniform `401` on invalid/corrupt state, and Rattle static parity (`rattleCompilerExecuted: false` on macOS `arm64`).
- **Look-Around & Memory Tidy-Up**: Scheduled read-only Look-Around (`jeo-bot bot look-around show|set|run`) with code-enforced command/arg allowlist, global `--no-optional-locks` before git subcommands, effective repo/worktree/include/subdir key discovery via `git config --list --name-only -z` neutralized through `GIT_CONFIG_COUNT`, 10s timeout, and process-group cleanup with bounded output collection; tool-free `reply-only` nightly Memory Tidy-Up (`jeo-bot bot memory tidy-up|tidy-up-config|history|undo|forget|journal` and Web UI cadence selector via `GET/POST /api/ui/memory/tidy-up-config`) with `MEMORY.md` file lock, turn-end reconciliation, bounded `forget --fact`, and 90-day expiry-enforced external undo history.
- **TUI Signal Constraint**: Under `#![forbid(unsafe_code)]` and zero new dependencies (`Cargo.lock` unchanged), `jeo-bot tui` does not install POSIX `SIGTERM`/`SIGHUP` signal handlers (`Ctrl-C` and `/quit` restore terminal state cleanly).
- **Rich Bot UX**: Caller-scoped Home Chats (`bot new-chat|chats`, `orch send --chat`), canonical IPv4/IPv6 SSRF-hardened Slack structured cards (`--card-file`), theme-synced `<iframe sandbox="" srcdoc>` inline visuals, Plain REPL slash parity, 4 new Web UI views (`EN == KO`), and 16-tab `80x24` TUI.
- **Guardrail Separation**: Enforced in code/SQLite (`Who can ask`, identity double-post refusal, server-journal `leave-thread`, HMAC/replay/epoch/cap gates, read-only allowlist, `reply-only` tidy-up, SSRF filter, `sandbox=""` iframe) vs prompt-instructed (`SOUL.md ## Never`, draft-first etiquette, fenced untrusted text). Event automations and webhooks carry a separate blast radius from `Who can ask`.
