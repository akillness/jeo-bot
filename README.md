<p align="center">
  <img src="./docs/assets/jeobts-hero.webp" alt="The eight JeoBts bots, cute round characters in pastel colours, next to the word JeoBts. Jeo, a small red crayfish with round glasses, waves" width="100%" />
</p>

<h1 align="center">JeoBts</h1>

<p align="center">
  <strong>A team of AI bots that runs on your own computer. Use it in the browser, on your phone and in the terminal.</strong>
</p>

<p align="center">
  <a href="./README.md">English</a> · <a href="./README.ko.md">한국어</a>
</p>

<p align="center">
  <a href="#a-team-of-bots">Bot Team</a> · <a href="#installation">Installation</a> · <a href="#quick-start--running">Quick Start</a> · <a href="#use-it-from-your-phone-or-another-computer">Phone</a> · <a href="#live-web-dashboard--self-evolving-workflows">Live Web Dashboard</a> · <a href="#command-cheatsheet">Command Cheatsheet</a> · <a href="#architecture--features">Architecture &amp; Features</a> · <a href="#verified-benchmarks">Benchmarks</a> · <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <img src="./docs/assets/jeobts-phone.webp" alt="Jeo the crayfish leans out of a phone and waves; a dotted line with a heart joins the phone to a laptop" width="560" />
</p>

`JeoBts` (short for **Jeo Bots**, command `jbs`) runs AI bots on your own computer. Each bot has its own personality, memory and access rights. One bot can lead the others as a team.

- **Talk to your bots** in the browser (`jbs ui`), in the terminal (`jbs`), or through Discord and Slack.
- **Use the AI you already have**: a signed-in command-line agent such as `claude`, `codex` or `agy`, an API key, or a local model such as Ollama. The router can switch to another one when the first does not answer.
- **Keep your data at home**: bots, settings, memory and chat history stay in `~/.jeo-bot`. Only what a bot needs for its answer, such as your message and fitting memories, goes to the model you choose.
- **Stay in charge**: new bots are read-only, and coding tasks ask you before they start. Only a bot that you give full access in the terminal may skip that question there.

New in `0.0.4`: the bot team, use from your phone, and installers for macOS, Windows and Linux. [`CHANGELOG.md`](./CHANGELOG.md) has the full list.

`JeoBts` is written in zero-`unsafe` Rust 2021 and follows the domain structure of [`jeo-code`](https://github.com/akillness/jeo-code).

> **About the pictures**: the mascot and the bot team are illustrations. The GIFs further down are recordings of the running app. In the ones with the bot team, a stand-in program answers instead of a real model, so real answers look different.

## A team of bots

![The eight bots in a row, from left to right: Pixel, Nubi, Dalkak, Tok, Jeo on a small podium, Kkom, Jaekkak and Memo](./docs/assets/jeobts-team.webp)

You write to one bot, the host. It answers small things itself, passes a single job to the bot that fits best, or splits a bigger request into parts. The bots work at the same time where they can, and you get one final answer.

[Install JeoBts](#installation), run `jbs setup` once to connect a model, and then:

```bash
jbs team templates install --all   # add the eight starter bots; Jeo leads them
jbs team enable                    # turn the team on
jbs team run "Help us move to a new notes app:
1. Compare three note apps for a small team
2. Plan the switch for next week
3. Write a friendly email to the team about it" --dry-run
```

`--dry-run` is a test without a model. It shows who gets which part, and the answer is only sample text:

```text
  1. Compare three note apps for a small team - Nubi (@nubi): done
  2. Plan the switch for next week - Jaekkak (@jaekkak): done
  3. Write a friendly email to the team about it - Tok (@tok): done
```

Leave out `--dry-run` for the real work. Jeo writes the plan, Nubi compares the apps, Jaekkak turns the switch into dates and steps, and Tok drafts the email. Jeo then puts the three results into one answer. In a real run Jeo decides how to split the request, so the parts can differ from the test.

**In the browser**: start `jbs ui`, open the address it prints and sign in with the token below it. **Get started** on the first page leads you through three steps: connect an AI, add the starter bots on the **Team** page (key `9`, then switch on **Use the team** and save), and talk to Jeo.

From then on you can simply write to Jeo, in the browser, with `jbs tui --bot jeo` or with `jbs chat --bot jeo`.

![Chat with Jeo in the browser: a request with three jobs goes to Nubi, Tok and Kkom, each part shows its state, and one final answer follows](./docs/assets/ui-team.gif)

*One request, three bots, one answer. A stand-in program wrote the answers for this recording, not a real model.*

| Bot | Korean name | Job | Give it |
|---|---|---|---|
| Jeo | 제오 | Head secretary, leads the team | Requests that mix several jobs |
| Nubi | 누비 | Researcher | Facts, comparisons, sources |
| Dalkak | 달칵 | Coder | Code to read, explain or fix |
| Kkom | 꼼 | Reviewer | Finished work that needs a check |
| Tok | 톡 | Messenger | Emails, replies, announcements |
| Jaekkak | 재깍 | Scheduler | Plans, dates, next steps |
| Memo | 메모 | Note keeper | Summaries and meeting notes |
| Pixel | 픽셀 | Designer | Screens and the words on them |

- They are normal bots. You can change, pause or remove them, and add your own to the team. If you remove a bot that has led the team, the team runs it led and their answers are deleted too, even if another bot leads now. `jbs rm` and the page say so first.
- They are read-only at first. If you allow a bot to change files, every such part still waits for your OK.
- Word rules and your own rules decide who gets a part. If you run [JEV](./docs/SELF_EVOLVING.md), an optional local helper, it is asked first and helps to choose. Without it, the rules decide alone.

[`docs/TEAM.md`](./docs/TEAM.md) explains rules, groups, confirmations and all settings.

---

## Installation

Choose one way. Each gives you the commands `jbs`, `jb` and `jeobts`.

### Installer

| System | Download |
|---|---|
| macOS (Apple Silicon and Intel) | [jeobts-macos.pkg](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-macos.pkg) |
| Windows (x64 and ARM64) | [jeobts-windows-setup.exe](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-windows-setup.exe) |
| Debian, Ubuntu | [x64 .deb](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-x64.deb) or [arm64 .deb](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-arm64.deb) |
| Other Linux (glibc 2.35 or newer) | [x64 .tar.gz](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-x64.tar.gz) or [arm64 .tar.gz](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-arm64.tar.gz) |

The installers are not signed yet, so the system asks before the first start:

- **macOS**: System Settings > Privacy & Security > "Open Anyway".
- **Windows**: "More info" > "Run anyway".

### Script

macOS and Linux:

```bash
curl -fsSL https://github.com/akillness/jeo-bot/releases/latest/download/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://github.com/akillness/jeo-bot/releases/latest/download/install.ps1 | iex
```

The script checks the SHA-256 of the download, installs to `~/.jeo-bot/bin` and prints the line that adds it to PATH. It needs neither Bun nor Node.js.

### Bun or npm

```bash
bun add -g https://github.com/akillness/jeo-bot/releases/download/v0.0.4/jeobts-0.0.4.tgz
jbs
```

The package has no `postinstall` script. The first `jbs` downloads the program for your system once and checks its SHA-256.

With Node.js 20 or newer, `npm install -g` and the same URL work too.

**macOS or Linux without Node.js:** `jbs` stops with "node: No such file or directory" until you run this once. Run it again after each update. The two options keep Bun from loading `.env` and `bunfig.toml` from the current directory.

```bash
bun --env-file=/dev/null --config=/dev/null ~/.bun/bin/jbs --version
```

**Windows without Node.js:** use the installer or the script instead. There, Bun would load these two files from every directory in which you start `jbs`.

### From source (Cargo, Rust 1.87 or newer)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot
cargo install --path crates/jeo-bot-cli   # installs jbs to ~/.cargo/bin
```

### Update and uninstall

| Installed with | Update | Uninstall |
|---|---|---|
| macOS installer | Install the new `.pkg` over it | `sudo rm /usr/local/bin/{jbs,jb,jeobts}` and `sudo pkgutil --forget io.github.akillness.jeobts` |
| Windows installer | Run the new installer | Settings > Apps > Installed apps > JeoBts |
| `.deb` | Install the new `.deb` | `sudo apt remove jeobts` |
| `.tar.gz` | Replace the files | Delete the files |
| Script | Run the script again | Delete `jbs`, `jb` and `jeobts` in `~/.jeo-bot/bin`, and the PATH line |
| Bun | `bun remove -g jeobts`, then `bun add -g` with the URL of the new version | `bun remove -g jeobts` |
| npm | `npm install -g` with the URL of the new version | `npm uninstall -g jeobts` |

The URLs are on the [releases page](https://github.com/akillness/jeo-bot/releases).

None of this deletes `~/.jeo-bot`, which holds your bots, settings and memory. With Bun or npm, each version also leaves its program in `~/.jeo-bot/bin/<version>/`. You can delete the folders of old versions.

### Which program runs

The installers and the script install the program itself. With Bun or npm, `jbs` is a small launcher that takes the first of these:

1. `JEO_BOT_BIN`, if you set it: this file and nothing else.
2. The program of its own version in `~/.jeo-bot/bin/<version>/`. If it is missing, the launcher downloads it from the GitHub release and keeps it only if size and SHA-256 are right.

With `JEO_BOT_NO_DOWNLOAD=1`, and in a source checkout, the launcher never downloads. If the program from step 2 is missing, it looks for one that you installed or built yourself: in `$JEO_BOT_HOME/bin/`, `dist/`, `~/.jeo-bot/bin/`, `target/release/` and `target/debug/`. If there is none, it stops and prints what to do.

`JEO_BOT_HOME` replaces `~/.jeo-bot`. [docs/NPM_RELEASE.md](./docs/NPM_RELEASE.md) lists the other settings.

Check your installation:

```bash
jbs --version
jbs doctor
```

---

## Quick Start & Running

### Step 1 — Guided Setup & Diagnostics (`jbs setup` / `jbs doctor`)

```bash
# Nothing signed in yet? Sign in to an agent first, or add an API key: jbs provider set openai
# (--no-sync leaves router.json to setup, which does not overwrite an existing one)
jbs auth login claude --no-sync

# Interactive wizard. It finds signed-in CLI agents, Orca accounts and API keys in the environment.
# With a signed-in CLI agent you need no API key. Secret values are never printed.
# Press Enter to take what it suggests: a bot `secretary`, which the examples below use.
# A bot needs a project folder, so run this in one or type its path when you are asked.
jbs setup

# Or, instead of the wizard, the same without questions. Creates a `secretary` bot that uses the router.
# Run it in a project directory (or pass --workspace <dir>), NOT in $HOME
jbs setup --non-interactive --yes --default-bot secretary

# Show what setup finds without writing any files
jbs setup --non-interactive --dry-run --json

# Check the installation: database, router, sign-ins, orchestration backend and policy mirror
jbs doctor
jbs doctor --json
```

> `jbs setup` needs an interactive terminal unless you pass `--yes`, `--non-interactive` or `--dry-run`. It needs `--force` to overwrite an existing `router.json`. **A new bot needs a project folder, and `$HOME` cannot be one**, because it contains `~/.jeo-bot`. Run setup in a project directory or pass `--workspace <dir>`. If the folder cannot be used, setup says why. The wizard then asks again; with `--yes` it stops and saves nothing.

> Without a connected AI, bots do not answer. You get the error "no AI is connected". Run `jbs login` to sign in, add an API key or use a local model. `jbs provider list` shows what is ready. If an AI is connected but the router does not use it, the error names the command that changes this. Only `--dry-run`, and bots whose provider is set to `mock`, give sample text that starts with `[dry-run:`.

![JeoBts CLI recording: version, doctor, ask, tasks, evolve status, and policy verify](./docs/assets/cli-workflow.gif)

*CLI: `doctor`, `ask`, a task that needs confirmation, `evolve status`, and `policy verify` (which reports `Rattle compiler executed: false`).*

![JeoBts terminal UI recording: chat, six views, and switching to Korean](./docs/assets/tui-workflow.gif)

*Full TUI (`jbs`): chat, the six views via `Alt+1..6`, and `/lang ko`.*

### Step 2 — Daily Chat, Full TUI & Multi-Task Queue (`jbs`, `tui`, `chat`, `ask`)

```bash
# Offline test (no API key or login needed)
jbs ask secretary "Summarize today's priorities" --dry-run

# Router with a profile (`default|fast|coding|reasoning|cheap|local`)
jbs ask secretary "Refactor this Rust error handler" --provider router --profile coding

# Local Claude Code CLI login (no copied tokens; isolated child environment)
claude auth status
jbs ask secretary "Introduce yourself in one line and compute 2+3=?" --provider claude-cli

# Direct API-key or local Ollama providers
jbs ask secretary "Hello" --provider openai --model gpt-4o-mini
jbs ask secretary "Hello" --provider anthropic
jbs ask secretary "Hello" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jbs ask secretary "Hello" --provider ollama

# Full terminal UI (falls back to plain chat without a TTY or with --plain)
# `jbs` alone opens the host of your team, else the bot `secretary`, else your first bot; --bot opens another one
# Keys: Ctrl+M (mode/model), Ctrl+T (ThinkingLevel), Tab (focus/autocomplete), x (cancel)
# Slash commands include /login, /api, /logout, and /provider config|set|unset|test
jbs
jbs tui --bot secretary

# Plain chat (remembers the turns of each bot; type `/new` to start over)
jbs chat --bot secretary --provider router

# Task queue, shared by the terminal and the browser; up to 4 tasks run at once
jbs tasks submit secretary "Summarize release notes" --thinking high --require-confirm
jbs tasks list
# 1-based: [1] = Proceed, matching Web UI buttons and TUI /confirm. The task then runs while `jbs` or `jbs ui` is open.
jbs tasks confirm <task-id> 1
jbs tasks cancel <task-id>
```

> The thinking level is taken from **`session > bot > global`** (`--thinking` / `/thinking` / `Ctrl+T` > `bot.json` > `router.json`). A level in `bot.json` also caps levels that are chosen automatically or by JEV. See **[`docs/TUI.md`](./docs/TUI.md)** (Korean: **[`docs/TUI.ko.md`](./docs/TUI.ko.md)**).

### Providers and API Keys (`jbs login`, `jbs logout`, `jbs provider`)

| Kind | Names | What you need |
|---|---|---|
| Signed-in CLI agents | `agy-cli`, `claude-cli`, `codex-cli`, `jeo-cli`, `gemini-cli`, `pi-cli`, `opencode-cli` (coding only) | `jbs auth login <agent>` |
| API | `openai`, `anthropic`, `gemini`, `openrouter` | An API key |
| Local or OpenAI-compatible server | `ollama` (`OLLAMA_HOST`, loopback only), `llama-cpp` (`LLAMA_CPP_BASE_URL`), `vllm` (`VLLM_BASE_URL`) | A running server. `llama-cpp` and `vllm` also accept public `https://` addresses |
| `router` | Picks one of the above and tries the next one when it fails | `jbs setup` or `jbs router init` |
| `mock` | Offline sample text | Nothing (`--dry-run`) |

`jbs setup` and `jbs router init` use every provider that is ready when you leave out `--providers`. None is preferred.

Stored keys live in `$JEO_BOT_HOME/credentials.json` (`0600`), apart from all other settings. Keys are not accepted as command arguments and are never shown again. A key is looked up in this order: **(1) the variable named in `route.api_key_env`, (2) the key in `credentials.json`, (3) the usual variable** (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, `LLAMA_CPP_API_KEY`, `VLLM_API_KEY`).

```bash
# Sign in or out of any provider ("gemini" sets up the API, "gemini-cli" signs in to the CLI)
jbs login [provider]
jbs logout <agent|provider>

# List all providers, test a connection, and list the available models
jbs provider list [--skip-local-probe] [--json]
jbs provider models [provider] [--all] [--skip-local-probe] [--json]
jbs provider test <provider> [--timeout-ms <ms>] [--json]

# Set up an API or local provider (key from stdin, a hidden prompt or a variable; --local needs none)
printf '%s\n' "$OPENAI_KEY" | jbs provider set openai --model gpt-4.1 --api-key-stdin --sync-router
jbs provider set anthropic --model claude-sonnet-4-6 --api-key-env ANTHROPIC_API_KEY --sync-router
jbs provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router
jbs provider set llama-cpp --local --model local-model --base-url http://127.0.0.1:8080/v1 --sync-router
jbs provider set vllm --local --model default --base-url http://127.0.0.1:8000/v1 --sync-router

# Choose any ready provider or model as the first one of the router, or for one bot
jbs provider select openai --model gpt-4.1
jbs provider select agy-cli --bot secretary
jbs provider unset openai --sync-router
```

### Agent Logins, Accounts & Coding (`jbs auth`, `jbs account`, `jbs code`)

`JeoBts` asks each tool's own command whether you are signed in. It never reads tokens, keychains or private files of other tools. You can also keep several accounts per tool, each in its own folder under `$JEO_BOT_HOME/accounts/<agent>/<id>/` (`0700`). For `jeo` this includes the upstream providers `anthropic|openai|gemini|antigravity|ollama`. Orca accounts can be used through the official `orca account` command.

**Accounts made with `jbs account` apply directly to chat and coding runs (`applies_to_direct_cli: true`). `orca account select` applies only to programs that Orca starts (`orca_selection_applies_to_direct_cli: false`).**

```bash
# Keep separate accounts per CLI agent
jbs account add --agent claude --label work --select
jbs account add --agent jeo --provider anthropic --label work-claude --select
jbs account list
jbs account select --agent claude --account work

# Use an account for one bot or for one command
jbs create coder --agent claude --role coding --account work --coding-workspace "$PWD"
jbs ask secretary "Summarize priorities" --agent claude --account work
jbs code "Add unit tests for parser" --agent jeo --account work-claude --workspace "$PWD" --dry-run

# Remove an account and its folder
jbs account rm --agent claude --account work --confirm-owner

# Show sign-ins, Orca accounts and models (alias: `jbs agents`)
jbs auth status
jbs auth models --all
jbs auth login claude
jbs auth select --agent agy --model gemini-4-neon-high --role both
jbs auth sync-router
jbs auth logout codex

# Let a coding agent work in one folder: preview first, then confirm with --confirm-owner
jbs code "Add unit tests for parser" --workspace "$PWD" --dry-run
jbs code "Add unit tests for parser" --agent agy --workspace "$PWD" --confirm-owner
```

### Step 3 — OpenAI / Anthropic Compatible Proxy (`jbs serve`)

Other programs can use your router like the OpenAI or Anthropic API. Start the local server (`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`, `/healthz`):

```bash
jbs serve --host 127.0.0.1 --port 7878
```

In another shell:

```bash
export JEO_BOT_TOKEN="$(jbs proxy-key show)"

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

> **Give other programs the proxy key, not your sign-in token.** The key opens only `/v1/models`, `/v1/chat/completions` and `/v1/messages` of `jbs serve`. `jbs proxy-key rotate` replaces it, and the old key stops working. Give it only to programs you trust: they can use every agent and bot you have set up, and agents such as `codex` can read files on this computer while they answer.

> The proxy handles text only. Requests with `tools`, `functions` or other content are refused with HTTP `400` (`unsupported_feature`). See **[`docs/ROUTER.md`](./docs/ROUTER.md)** (Korean: **[`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)**) for profiles, circuit breaker settings, SSE streaming, and failover details.

### Step 4 — Multi-Bot Rooms & 3-Tier Memory

```bash
# Create readonly bots & a multi-bot room
jbs create Reviewer --slug reviewer --workspace "$PWD" --access readonly --provider router
ROOM_ID=$(jbs room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# Dry-run @mention handoff with NO_REPLY quiet suppression
jbs room post "$ROOM_ID" "Draft checklist @secretary" \
  --dry-run --mock-reply "secretary=Review @reviewer" --mock-reply "reviewer=NO_REPLY"

# Stop the room
jbs room stop "$ROOM_ID"

# 3-tier memory (Core MEMORY.md / Recall FTS5 / Archival + 14-day SHA-256 tombstones)
jbs memory add secretary "Prefer concise morning briefs" --tags schedule
jbs memory search morning --bot secretary
jbs memory stats secretary
jbs memory compact secretary --keep 20
jbs memory forget <memory-id>
```

### Step 5 — Discord & Slack Channels

JeoBts stores the **names of environment variables only**, never raw tokens or webhook URLs. **[`docs/CHANNELS.md`](./docs/CHANNELS.md)** (Korean: **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)**) has the full setup, including signed webhooks (HMAC-SHA256 / Ed25519) and polling.

```bash
jbs channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jbs channel listen ops-slack --once --interval-secs 5 --dry-run
```

> People who write in a channel never chat with an agent that has tools. There, bots answer through `claude`, `pi`, `jeo` or an API provider, all of them without tools. If a bot is fixed to another agent, JeoBts refuses the message and says what to change. A coding bot only puts a task in your queue, and nothing starts until you confirm it.

### Step 6 — Scoped MCP Tools & Final Checks

```bash
# List, check and call the MCP tools you allowed for a bot (policy gate, optional JEV check)
jbs mcp list secretary
jbs mcp check secretary
jbs mcp call secretary <server> <tool> --args-json '{}'
# Add --confirm-owner when a sensitive tool needs your approval

# Health, router circuit breaker, and pure-Rust policy mirror checks
jbs doctor --json
jbs router status
jbs policy verify
```

---

## Use it from your phone or another computer

JeoBts keeps running on your computer. Your phone, tablet or laptop opens the same page through a private tunnel such as [Tailscale](https://tailscale.com/).

1. Keep JeoBts running. This starts it now and at every login (launchd on macOS, a systemd user unit on Linux, a scheduled task on Windows). The command prints the address and the file with your sign-in token:

   ```bash
   jbs service install
   ```

2. Start a tunnel on the same computer. With Tailscale:

   ```bash
   tailscale serve --bg 4789
   ```

3. Open `http://127.0.0.1:4789/` on that computer and sign in. Under **Providers & JEV** > **Devices & hosting**, save the `https` address of the tunnel and create a pairing code.
4. Connect the device:
   - **Android or another computer:** scan the QR code, or open the address and type the code. You can then install the page and use it like an app.
   - **iPhone or iPad:** open the address in Safari and add the page to the home screen first. Then type the code in the new app, because it does not share the sign-in with Safari.

A code works once and for 5 minutes.

A paired device can read all your chats, start and stop work, and confirm it, **including changes to files**. It cannot post to Discord or Slack or change settings, bots or logins, and it can only use folders that you have already given to a bot. You can remove a device at any time.

[`docs/HOSTING.md`](./docs/HOSTING.md) has the steps for each system and explains what to do when something does not work.

---

## Live Web Dashboard & Self-Evolving Workflows

### Local Embedded Web Dashboard (`jbs ui`)

The dashboard is part of the `jbs` program and loads nothing from other servers. It uses the same database as `jbs tui` and `jbs tasks`, so all of them show the same work:

```bash
# Opens on this computer only (127.0.0.1:4789) and prints a new sign-in token at every start
jbs ui

# Fix the bot and bring your own token (--dry-run and --no-executor are also possible)
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# The same pages on the proxy server (default http://127.0.0.1:7878/); it runs no background tasks
jbs serve --ui
```

Open `http://127.0.0.1:4789/` for `jbs ui` (or `http://127.0.0.1:7878/` for `jbs serve --ui`) and sign in with the token. The browser then keeps an `HttpOnly; SameSite=Strict` cookie, not the token, and every change needs an extra `X-Jeo-Csrf-Token`. `jbs service install` keeps the dashboard running in the background, and other devices sign in with a [pairing code](#use-it-from-your-phone-or-another-computer).

The sidebar has a bot switcher (`+ Bot`), your active sessions and **9 menus**. Press `1` to `9` outside text fields to open them, and `Esc` to close drawers. The top bar shows **Needs you** when something waits for your answer. On phones the menu moves to the bottom of the screen.

- **Orchestrator**: **Bot Sessions** (`1`), **Discord & Slack** (`2`), **Chat & Rooms** (`3`), **Tasks & Queue** (`4`), **Team** (`9`)
- **Self-Evolving & JEV**: **Providers & JEV** (`5`), **Skills HITL** (`6`), **Knowledge & Ontology** (`7`), **Browser & CUA Gate** (`8`)

**Devices & hosting** is part of **Providers & JEV**. Confirmation buttons count from `[1]`, like `jbs tasks confirm <id> 1` and `/confirm` in the TUI. Only the REST field `choice_index` counts from 0. Switch **Light/Dark/Auto**, **Framed/Compact** and **EN/KO** at the bottom of the sidebar.

> **About these recordings**: they show the real page. The answers come from a stand-in program for the `codex` command, not from a real model, and nothing was sent to Slack.

![Bot Sessions page: a new session is created, the list is filtered by rooms, and the bots and rooms follow below](./docs/assets/ui-orchestrator.gif)

*Bot Sessions: your chats, rooms and channel sessions as cards. Create one, filter the list, or write from the card.*

![Discord and Slack page: a Slack channel is connected, and its card says that the bot cannot answer there yet and what to do](./docs/assets/ui-channels.gif)

*Discord & Slack: connect a channel with the names of environment variables. If its bot may not answer strangers, the card says why and leads you to the right setting.*

![Chat page: a question gets an answer, a second task waits for a confirmation, and then a room with several bots opens](./docs/assets/ui-chat.gif)

*Chat & Rooms: ask, confirm a task with **Require confirm** by pressing `[1]`, and switch to a room with several bots.*

![Tasks page: a search narrows the list, and Inspect opens the details of a task](./docs/assets/ui-tasks.gif)

*Tasks & Queue: what waits for you comes first. Search, filter, and open **Inspect** for the details.*

<p align="center">
  <img src="./docs/assets/ui-mobile-ko.gif" alt="JeoBts on a phone in Korean: a request in the chat with Jeo goes to three bots, and the final answer follows" width="320" />
</p>

*On a phone, in Korean: the same request to the team. Here, too, a stand-in program answers.*

### Self-Evolving & JEV Control Views (`jbs evolve`)

Inspect and govern skill HITL promotions/quarantines, `kg.db` ontology drift & ring-16 snapshots, JEV routing traces & RTK compression savings, and the opt-in CUA policy gate from either the CLI or the 4 sidebar views `5`–`8`:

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

> **About these recordings**: these four are older. They were made before the Team page was added, with real signed-in agents and a local JEV gateway. Your menu shows one entry more, and **Providers & JEV** now starts with **Connect an AI**. The pointer dot marks clicks.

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

Every command works with `jbs`, `jeobts`, or the short alias `jb`. `jbs <command> --help` shows the options of one command. A request may start with a dash, such as a pasted list. `--` ends the options.

| Command | Purpose |
|---|---|
| `jbs setup` | Guided wizard (or `--non-interactive --yes`) for the router, the thinking level and a first bot |
| `jbs doctor [--json]` | Check home folder, database, router, sign-ins, orchestration backend and policy mirror |
| `jbs [--plain\|--no-tui]` / `jbs tui` | Full terminal UI (falls back to plain chat without a TTY): `Ctrl+M`/`/mode`, `/agents`, `/role`, `/code`, `Ctrl+T` thinking, `/team`, `NeedsConfirm` inbox |
| `jbs ui [--bot <slug>] [--port 4789] [--token-file <path>] [--public-origin https://<host>]` | Web dashboard with sessions, chat, tasks, team, channels and settings |
| `jbs team [status]` / `jbs team enable\|disable\|host\|add\|remove\|templates\|jev` | Show and set up the bot team |
| `jbs team route\|run\|runs\|show\|why\|approve\|resolve\|cancel\|correct\|report\|eval` | Try, start, follow and check team work |
| `jbs service install\|uninstall\|start\|stop\|status\|logs [--dry-run] [--port 4789]` | Run the dashboard in the background and at every login |
| `jbs proxy-key [show\|rotate]` | Key for other programs that use the proxy of `jbs serve` |
| `jbs login [provider]` / `jbs logout <agent\|provider>` | Sign in or out of a CLI agent, or set up an API or local provider |
| `jbs provider list\|set\|unset\|select\|models\|test` | Manage providers and stored API keys |
| `jbs auth\|agents status\|login\|logout\|models\|select\|sync-router` | Sign-ins of CLI agents (`agy`, `claude`, `codex`, `jeo`, `gemini`, `opencode`, `pi`) & Orca account bridge |
| `jbs account add\|list\|select\|rm` | Isolated `0700` multi-provider/multi-account managed CLI profiles (incl. `jeo --provider`) |
| `jbs code "<prompt>" [--agent <id>] [--model <id>] [--workspace <dir>] [--dry-run] [--confirm-owner]` | Workspace-scoped coding agent run gated by protected-root checks, `ToolGate`, and `Receipt v2` |
| `jbs tasks list\|show\|submit\|cancel\|confirm` | Task queue and `NeedsConfirm` inbox (up to 4 tasks at once) |
| `jbs ask <bot> <prompt>` | Single turn (`--provider`, `--agent`, `--role`, `--workspace`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jbs chat [--bot <slug>] [--dry-run]` | Chat line by line, with commands (`/model /thinking /profile /tasks /team /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jbs router init\|show\|add\|remove\|test\|status\|reset-health` | Manage Smart Router routes & circuit-breaker health |
| `jbs serve [--host 127.0.0.1] [--port 7878] [--ui] [--public-origin https://<host>]` | Loopback HTTP/JSON-RPC daemon, OpenAI/Anthropic proxy, signed channel ingress, and optional embedded UI |
| `jbs create\|list\|show\|edit\|rm` | Create, change and remove bots, including `--avatar` and `--soul-file` (readonly by default). `rm` asks first if team runs would be deleted, and `--yes` skips the question |
| `jbs room create\|list\|post\|history\|stop` | Atomic WAL `@mention` handoff rooms with `NO_REPLY` and sequence-fenced stop |
| `jbs memory add\|list\|search\|stats\|compact\|forget` | 3-tier Core / FTS5 Recall / Archival memory with 14-day tombstones |
| `jbs channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack webhooks, Bot/Web API, and local polling bridge |
| `jbs schedule add\|list\|show\|tick\|remove` | Cron / interval / once scheduler (optional Discord/Slack delivery). `list` shows the last run of each job, `show <id>` its whole answer |
| `jbs mcp list\|check\|call` | Per-bot MCP `tools.json` validation, allowlist check, and policy-gated stdio invocation |
| `jbs evolve status\|cua-status\|cua-eval\|kg\|skill\|jev\|code` | Self-evolving overview, CUA gate status/eval, KG/ontology snapshots, skill HITL ledger, JEV status, and code index |
| `jbs orch status\|backends [--json]` | Standalone native orchestration backends (`tmux` → `headless`) |
| `jbs import [--source <dir>] [--dry-run]` | Portable secret-redacted bot directory import (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jbs policy verify [--json]` | Run pure-Rust policy mirror self-checks |

---

## Architecture & Features

![How JeoBts is built: terminal, web page, channels and other programs use the Rust core, every action passes the rules, and the data stays in two local databases](./docs/assets/diagram-architecture.svg)

- **Lean 11-Crate Zero-`unsafe` Rust 2021 Workspace** (MSRV `1.87`): `#![forbid(unsafe_code)]` enforced across all 11 crates, zero heavy async stacks (no `tokio`, `reqwest`, `hyper`, or `clap`), SQLite WAL (`state.db` v11 + isolated `kg.db` v1, `busy_timeout = 10000` before `journal_mode = WAL`) with `BEGIN IMMEDIATE` outermost write transactions.
- **Bot Team**: Rust code picks the bots, checks their rights and keeps every step in the database, so a run goes on after a restart. The plan and the bots' answers are treated as untrusted text and cannot grant rights. At most 3 team tasks run at once over all runs, and one of the 4 task slots stays free for direct chat.
- **Token Optimization & 3-Tier Memory (`jeo-skills`-Inspired)**: Tier-1 `SKILL.toon` (`1536 B` cap) preferred over `SKILL.md`, Top-`3` lexical routing (`6144` chars) with conversational abstention (`0` skills injected), static-to-dynamic prompt-cache ordering (`persona → core → skills → recall → group-room`), and `PromptBudgetStats` telemetry in `ask --json`.
- **Security Highlights**: Strict `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` gate; `build_bot_child_env` allowlist stripping messaging tokens, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, and host secrets; `claude-cli` invoked via explicit argv + `0600` RAII `--system-prompt-file`; env-var-only secrets (`0600`/`0700`); SSRF host pinning; people in channels never chat with an agent that has tools; a proxy key that opens only the model routes; paired devices with a fixed list of allowed actions; loopback daemon constant-time bearer/`x-api-key` auth, CSRF `Origin` + per-session `X-Jeo-Csrf-Token` checks, and rate limiting; gated opt-in CUA risk pipeline (`enabled = false` default) with `100%` `Receipt v2` coverage under `P0 enforce`.
- **Honest Rattle Policy Parity**: `rattle/` contains 6 specification crates (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`) pinned to [`anthropics/rattle`](https://github.com/anthropics/rattle) commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (`Apache-2.0`, research preview). Because upstream Rattle requires **x86-64 Linux, AVX2, 32 GiB RAM, and Bazel**, the `rattle`/`antt` proof-checking compilers were **NOT executed** on Apple Silicon (`arm64`) macOS (`rattleCompilerExecuted: false`). This repo verifies `182` constants/signatures + `36` `task_fsm` transitions + `9` `room_fsm` `SessionStatus` transitions + `61` `.antt` spec constants (`node scripts/check-rattle-parity.mjs`) plus Rust mirror tests (`cargo test --workspace`, `jbs policy verify`). See [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>Crate & <code>jeo-code</code> structural mapping</summary>

| `jeo-code` Source | `JeoBts` Crate | Responsibility |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | Shared domain types (`BotConfig`, `TeamConfigFile`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | Pure-Rust, zero-`unsafe` mirror of `rattle/crates/*`: tool gates, room `@mention` FSM, strict env allowlist, secret redactor, cron FSM, skill lifecycle FSM, CUA risk policy, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL + FTS5 memory, 14-day SHA-256 tombstones, `BEGIN IMMEDIATE` transactions, bot registry (`0700`/`0600`), audit ledger |
| — (Self-Evolving / JEV) | `crates/jeo-bot-jev` | Optional local JEV HTTP clients (`qev-gateway`, `bge-m3`, `bge-reranker-v2-m3`), priority bulkhead, circuit breakers, RTK compressor, idle-only P2 eval runner (zero `rusqlite`) |
| — (Self-Evolving / JEV) | `crates/jeo-bot-kg` | Isolated `kg.db` v1 (`max_page_count = 65536`), continuous ontology & ring-16 snapshots, skill HITL lifecycle ledger, code index, recall/shadow tables (zero `ureq`, trigger-only FTS) |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | Lean `ureq` + `rustls` router (Anthropic, OpenAI, Gemini, OpenRouter, Ollama, llama.cpp, vLLM), isolated CLI agent adapters, offline mock mode |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | Per-bot `tools.json` validation, JSON-RPC 2.0 stdio/HTTP transport, allowlist filter, optional `open-ontologies` bridge |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md` + FTS5 Recall + `SKILL.toon`/`SKILL.md` routing, choice of the team bot, fence escaping, loop guard, tool/CUA gate |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, `TaskExecutor`, team runs, atomic WAL room handoffs, isolated child env, scheduler tick loop, Discord/Slack channels, self-evolving hub, secret-redacted `import` |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | Standalone native backend resolver (`tmux` → `headless`), loopback HTTP/JSON-RPC daemon, compatible proxy, embedded Web Dashboard + SSE live sync, paired devices, and background service files |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jbs` binary + `ratatui`/`crossterm` TUI (`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` inbox) + plain/non-TTY REPL fallback + `team` / `ui` / `service` / `evolve` / `tasks` / `mcp call` |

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
| Static Rattle parity check in `0.0.4` (no proofs were run) | `6` Rattle crates, **`182` constants/signatures + `36` `task_fsm` transitions + `9` `room_fsm` `SessionStatus` transitions + `61` `.antt` spec constants** (`rattleCompilerExecuted: false`) |

---

## Documentation

- [`docs/TEAM.md`](./docs/TEAM.md) · [`docs/TEAM.ko.md`](./docs/TEAM.ko.md)
- [`docs/HOSTING.md`](./docs/HOSTING.md) · [`docs/HOSTING.ko.md`](./docs/HOSTING.ko.md)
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
