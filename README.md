<p align="center">
  <img src="./docs/assets/jeobts-hero.webp" alt="The eight JeoBts bots, cute round characters in pastel colours, next to the word JeoBts. Jeo, a small red crayfish with round glasses, waves" width="100%" />
</p>

<h1 align="center">JeoBts</h1>

<p align="center">
  <strong>A team of AI bots that runs on your own computer. Use it in the browser, in the native app, on your phone and in the terminal.</strong>
</p>

<p align="center">
  <a href="./README.md">English</a> · <a href="./README.ko.md">한국어</a>
</p>

<p align="center">
  <a href="#what-it-is">What it is</a> · <a href="#one-screen">One screen</a> · <a href="#on-your-phone">On your phone</a> · <a href="#native-app">Native app</a> · <a href="#installation">Installation</a> · <a href="#the-bot-team">The bot team</a> · <a href="#safety">Safety</a> · <a href="#commands">Commands</a> · <a href="#how-it-is-built">How it is built</a> · <a href="#documentation">Documentation</a>
</p>

## What it is

JeoBts (short for **Jeo Bots**, command `jbs`) is a local agent orchestrator that runs AI bots on your own computer. Each bot has its own personality, memory and rights. One bot can lead the others as a team.

- **Both router and worker**: JeoBts acts as both the **router** (choosing the right AI, model and bot for each task, with automatic fallback) and the **worker** (executing tasks directly through signed-in CLIs, API keys or local models).
- **Specialize by team and workspace**: configure teams and manage bots per workspace so each project has tailored roles, permissions, skills and memory.
- **Visual monitoring as a live control plane**: trace logs, action history and issues visually, and apply fixes or configuration changes directly from the monitoring view.
- **Write to your bots like in a messenger**: in the browser, in the native Flutter app, on your phone, in the terminal, or through Slack and Discord.
- **Use the AI you already have**: a program you are signed in to, such as `claude`, `codex` or `agy`, an API key, or a model on your computer, such as Ollama. If the first one does not answer, JeoBts can go on with another.
- **Keep your data at home**: bots, settings, memory and conversations stay in the folder `~/.jeobts`. The AI you choose gets only what a bot needs for its answer, such as your message and related memories.
- **Stay in charge**: new bots can only read. Before a bot changes files, it asks you.

**New in `0.0.6`**: integrates Stages 1–4d (opt-in browser CDP CUA driver disabled by default, `jeo-bot-plugins` crate, cross-OS sandbox, 3-tier orchestration with bitemporal central ontology `kg.db` v2, verified skill distillation, pull-only PC Companion Link, L0–L3 progressive trust ladder and mascot UX, `state.db` v18), read-only Orca parity **Workspace Inspector**, durable P2 eval queue, standardized `~/.jeobts` and `akillness/jeoBts` naming, the 4-platform native Flutter app (`app/`), and `work-brench`/Jev contributor workflow rules. [`CHANGELOG.md`](./CHANGELOG.md) has the full release history.

## One screen

Start JeoBts with `jbs ui` and open the address it prints in your browser. You see one screen: the list **Chats** on the left and the conversation beside it. Everything else opens on top of the conversation, and Back leads you back to it.

![Writing to a bot in JeoBts 0.0.6 with the companion mascot, receiving the answer, and opening the + menu with its info bubble](./docs/assets/ui-chat.gif)

*In the recordings here, a stand-in program wrote the answers. Answers of a real AI look different.*

- **Write** in the field at the bottom and press `Enter`. On a phone, the arrow sends.
- **Answer a question** right at its message. When a bot needs your OK, choose **Go ahead** or **Cancel this task**. Most questions also offer **Only test it, change nothing**.
- **Press `+` beside the field** to choose the model, the thinking time or a project folder. There you also find **Ask me before it starts** and **Test only**.
- **Press `+` above the list** for a **New group**, to **Add a bot** or to **Connect Slack or Discord**.
- **At the foot of the list** are **Activity** (all work, and what waits for you), **Use on your phone** and **Settings**.
- **Press a small "i"** when you want to know more. The explanation opens as a speech bubble.

The page is in English and Korean, light and dark. [`docs/WEB_UI.md`](./docs/WEB_UI.md) explains every part of it.

### Workspace Inspector (read-only Orca parity)

Inspect a bot's repository right from the web page without leaving your conversation. The read-only **Workspace Inspector** covers **Workspace & Worktrees**, **Files**, **Diff** (unstaged and staged), **PR**, and **Orca** surface status. See [`docs/ORCA_PARITY.md`](./docs/ORCA_PARITY.md) for the API contract and explicit read-only exclusions.

![JeoBts read-only Workspace Inspector cycling through workspace metadata, worktrees, file browser, diffs, pull request details, and Orca surface status](./docs/assets/ui-workspace.gif)

### Control plane (Stages 2–4d)

Manage the L0–L3 **Trust Ladder**, installed **Plugins**, cross-OS **Sandbox** mode, and paired **Companion PCs** from one control plane alongside verified skills, subagents, memory blocks, and the bitemporal central ontology.

![JeoBts Stage 2–4d control plane showing the Trust Ladder, Plugins, Sandbox mode, and paired Companion PCs](./docs/assets/ui-superagent.gif)

## On your phone

<p align="center">
  <img src="./docs/assets/jeobts-phone.webp" alt="Jeo the crayfish leans out of a phone and waves; a dotted line with a heart joins the phone to a laptop" width="560" />
</p>

JeoBts stays on your computer. Your phone opens the same page through [Tailscale](https://tailscale.com/), a private connection between your own devices.

1. Install [Tailscale](https://tailscale.com/download) on this computer and on your phone. Sign in with the same account on both.
2. On the JeoBts page press **Use on your phone**, then **Connect my phone**. If something is still missing in Tailscale, the page says what to do. While JeoBts is running, `jbs mobile` in the terminal does the same.
3. Scan the QR code with the camera of your phone. On an iPhone you first choose between **Put it on the home screen** and **Just open it here**.

![Connecting a phone: one button makes a QR code, and after the scan the phone appears in the list of devices](./docs/assets/ui-phone.gif)

- **The code works once and for 5 minutes.** After that a new one appears. Your phone then stays signed in for 30 days.
- **What your phone may do**: read all your chats, start and stop work, and confirm it, **including changes to files**. It cannot post to Slack or Discord or change settings, bots or logins. It can use only folders that a bot already has.
- **The name of your computer becomes public**: a name such as `my-mac.example.ts.net` goes into a public list, like the name of every secure website. It cannot be taken back. Nobody can open JeoBts with it.
- **Your computer has to be on.** `jbs service install` keeps JeoBts running after you close the terminal window, and starts it at every login.

[`docs/HOSTING.md`](./docs/HOSTING.md) has every step, other ways to connect, and help when something does not work.

## Native app

The Flutter companion app in [`app/`](./app/) targets **macOS, iOS, Windows, and Android** from one codebase (see [`app/README.md`](./app/README.md)).

![JeoBts native Flutter app running across macOS, iOS, Windows, and Android layouts](./docs/assets/ui-app-4platform.gif)

- **Offline Demo Mode**: explore the interface, bots, and sample chats immediately without connecting a running `jbs` daemon.
- **Local or Tailscale `#pair=` pairing**: point the app at your local host or private Tailnet URL (for example `https://my-mac.ts.net/#pair=ABCDE-FGHIJ`) or paste a `#pair=` link to pair with your own JeoBts instance.
- **Builds & store status**: [`.github/workflows/app-builds.yml`](./.github/workflows/app-builds.yml) builds release artifacts on every push touching `app/**` — currently **unsigned/local CI artifacts** for Android (APK/AAB), Windows (x64 zip), macOS (`.app` zip), and iOS (`--no-codesign`). Signed store distribution via App Store Connect **TestFlight** (requiring `ASC_ISSUER_ID`, `ASC_KEY_ID`, `ASC_PRIVATE_KEY_P8` secrets) and **Google Play Store** (Play App Signing, `assetlinks.json`, upload keystore) is prepared but requires developer account activation.

See [`docs/MOBILE_RELEASE.md`](./docs/MOBILE_RELEASE.md) for the 4-platform release checklist and [`mobile/README.md`](./mobile/README.md) for PWA / thin-wrapper templates.

## Installation

Choose one way. Each gives you the commands `jbs`, `jb` and `jeobts`.

### Installer

| System | Download |
|---|---|
| macOS (Apple Silicon and Intel) | [jeobts-macos.pkg](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-macos.pkg) |
| Windows (x64 and ARM64) | [jeobts-windows-setup.exe](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-windows-setup.exe) |
| Debian, Ubuntu | [x64 .deb](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-x64.deb) or [arm64 .deb](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-arm64.deb) |
| Other Linux (glibc 2.35 or newer) | [x64 .tar.gz](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-x64.tar.gz) or [arm64 .tar.gz](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-arm64.tar.gz) |

The installers are not signed yet, so the system asks before the first start:

- **macOS**: System Settings > Privacy & Security > "Open Anyway".
- **Windows**: "More info" > "Run anyway".

### Script

macOS and Linux:

```bash
curl -fsSL https://github.com/akillness/jeoBts/releases/latest/download/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://github.com/akillness/jeoBts/releases/latest/download/install.ps1 | iex
```

The script checks the SHA-256 of the download, installs to `~/.jeobts/bin` and prints the line that adds it to PATH. It needs neither Bun nor Node.js.

### Bun or npm

```bash
bun add -g https://github.com/akillness/jeoBts/releases/download/v0.0.6/jeobts-0.0.6.tgz
```

The first `jbs` downloads the program for your system once and checks its SHA-256. The package has no `postinstall` script. With Node.js 20 or newer, `npm install -g` and the same URL work too.

**macOS or Linux without Node.js:** `jbs` stops with "node: No such file or directory" until you run this once. Run it again after each update. The two options keep Bun from loading `.env` and `bunfig.toml` from the current folder.

```bash
bun --env-file=/dev/null --config=/dev/null ~/.bun/bin/jbs --version
```

**Windows without Node.js:** use the installer or the script instead. There, Bun would load these two files from every folder in which you start `jbs`.

### From source

You need Rust 1.87 or newer.

```bash
git clone https://github.com/akillness/jeoBts.git
cd jeoBts
cargo install --path crates/jeo-bot-cli   # installs jbs to ~/.cargo/bin
```

[Update and uninstall](./docs/CLI.md#update-and-uninstall) has the steps for each way. Your bots, settings and memory in `~/.jeobts` stay.

### First start

```bash
jbs ui
```

Open the address it prints and sign in with the token below it. **Get started** then leads you through three steps:

1. **Connect an AI**: press **Choose an AI**, open one of them and follow its steps.
2. **Add the starter bots**: press **Choose bots**, then **Add the chosen bots (8)**. The page **Team** opens: switch on **Use the team** and press **Save**.
3. **Talk to Jeo**: press **Open the chat** and write what you need.

Bots cannot answer before an AI is connected. `jbs doctor` shows what is ready. If you prefer the terminal, follow [First start in the terminal](./docs/CLI.md#first-start-in-the-terminal).

## The bot team

![The eight bots in a row, from left to right: Pixel, Nubi, Dalkak, Tok, Jeo on a small podium, Kkom, Jaekkak and Memo](./docs/assets/jeobts-team.webp)

You write to one bot, the host. It answers small things itself, passes a single job to the bot that fits best, or splits a bigger request into parts. The bots work at the same time where they can, and you get one final answer.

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

For example, write to Jeo:

```text
Help us move to a new notes app:
1. Compare three note apps for a small team
2. Plan the switch for next week
3. Write a friendly email to the team about it
```

Nubi compares the apps, Jaekkak turns the switch into dates and steps, and Tok drafts the email. Jeo puts the three results into one answer. The line **3 bots helped** below it opens how it was done. Jeo decides how to split a request, so the parts can differ from this example.

![Jeo splits one request between three bots and gives a single answer, and How it was done shows what each bot did](./docs/assets/ui-team.gif)

- They are normal bots. You can change, pause or remove them, and add your own to the team.
- They can only read at first. If you allow a bot to change files, every such part still waits for your OK.
- Word rules and your own rules decide who gets a part. [JEV](./docs/SELF_EVOLVING.md), an optional helper on your computer, can help to choose.

[`docs/TEAM.md`](./docs/TEAM.md) explains rules, groups and all settings.

## Safety

- **Only you get in.** The page answers only on this computer until you connect a phone or a tunnel, and everybody has to sign in.
- **Rights in steps.** A new bot can only read. If you allow it to change files, it does so only in the folder you choose, and it asks before it starts. Only a bot that you give full access in the terminal may skip that question there.
- **You see what you confirm.** The question shows the whole task. In the terminal the answers have numbers: `jbs tasks confirm <id> 1` ([1] = Proceed as requested).
- **Strangers get no tools.** Bots answer people in Slack and Discord only through an AI that cannot use tools.
- **A text gives no rights.** Whatever a bot, a stranger or a document writes, it cannot allow a bot to do more.
- **Keys stay here.** They are stored only on this computer and never shown again. For Slack and Discord, JeoBts stores only the names of environment variables, and the agents that your bots start do not get those tokens.
- **Browser CDP CUA driver (opt-in, off by default).** Browser automation is switched off unless you explicitly enable it. The CDP driver isolates browser profiles, denies downloads, enforces SSRF checks on `Fetch.requestPaused` events, and runs hardened **R7-H1** prompt-injection screening and **R7-L1** secret scrubbing before actions or skills proceed.
- **Cross-OS sandbox (`Off` / `Observe` / `Enforce`).** Commands and plugins can run under sandbox profiles (`deny`, `loopback_only`, or `allow` egress) with explicit workspace scoping and timeouts via `jbs sandbox`.
- **Pull-only PC Companion Link.** Linked PCs pull work outbound only — there is no inbound listener opened on remote hosts. Every paired PC enforces strict per-device folder and browser boundaries configurable via `jbs link permissions`.
- **L0–L3 progressive trust ladder.** Actions are evaluated against a bot's trust level with delta approval cards highlighting what changes and **1-click Undo** receipts (`jbs trust undo --id <receipt_id>`) for reversible actions.
- **Read-only Workspace Inspector.** The Orca parity inspector never mutates workspaces and explicitly blocks **`browser eval` / `browser exec` / `browser cookie`**, **`terminal send`**, and **`plugin test` / `plugin check` / `plugin install`**.

## Commands

The page needs only `jbs ui`. These commands are used most:

| Command | What it does |
|---|---|
| `jbs ui` | Start JeoBts and print the address of the page |
| `jbs mobile` | Connect a phone with a QR code. `jbs mobile off` shuts it out |
| `jbs service install` / `jbs status` | Keep JeoBts running in the background and check its service status |
| `jbs` | Chat in the terminal, with the tasks beside it |
| `jbs ask <bot> "<text>"` | One question, one answer. `--dry-run` tries it without an AI |
| `jbs login` | Connect an AI: sign in, enter a key or use a local model |
| `jbs provider list` | Show which AIs are ready |
| `jbs doctor` | Check what is installed and connected |
| `jbs list`, `jbs create`, `jbs edit`, `jbs rm` | See, make, change and remove bots |
| `jbs team run "<text>"` | Give a request to the team |
| `jbs tasks list`, `jbs tasks confirm <id> 1`, `jbs tasks cancel <id>` | See work, answer a question, stop work |
| `jbs code "<text>"` | Let a coding agent work in the current folder. It starts only with `--confirm-owner` |
| `jbs schedule add` | Let a bot do something at fixed times |
| `jbs channel add` | Connect Slack or Discord |
| `jbs serve` | Let other programs use your AIs like the OpenAI or Anthropic API |
| `jbs plugin` (`list\|install\|verify\|enable\|disable\|remove`) | Manage sandboxed plugins with manifest linting and SHA-256 verification |
| `jbs sandbox` (`status\|check\|run`) | Check sandbox backends and run commands under `off\|observe\|enforce` |
| `jbs connector` (`list\|offer\|configure\|assign\|ingest`) | Manage superagent connectors and ingest streams |
| `jbs skill` (`list\|install\|toggle\|rm`) | Install, toggle and remove workspace skills |
| `jbs verified-skills` (`list\|distill\|replay\|confirm\|promote\|prune\|central`) | Distill, replay-verify, promote and prune closed-loop verified skills |
| `jbs milestone` (`list\|create\|update\|link\|rm`) | Track project milestones and link tasks or work |
| `jbs workspace` (`add\|list\|ps\|assign-bot\|rm`) | Manage workspaces and assign bots to them |
| `jbs safety` (`screen`) | Run the R7-H1 prompt-injection screen on text |
| `jbs subagents` (`list\|show`) | Inspect subagent runs under 3-tier orchestration |
| `jbs memory-blocks` (`list\|set`) | View and edit bot memory blocks |
| `jbs central` (`list\|promotions`) | Inspect the bitemporal central ontology and promotions |
| `jbs link` (`pair\|daemon\|status\|permissions\|leave\|scheme-install`) | Pair and configure pull-only remote PC Companion Links |
| `jbs trust` (`list\|eval\|undo`) | Inspect L0–L3 trust state, evaluate actions and undo reversible receipts |
| `jbs companion` (`show\|set\|reset`) | Configure the companion mascot UX settings |

`jbs --help` lists all commands. [`docs/CLI.md`](./docs/CLI.md) explains them with their options, sorted by task.

## How it is built

![How JeoBts is built: terminal, web page, channels and other programs use the Rust core, every action passes the rules, and the data stays in two local databases](./docs/assets/diagram-architecture.svg)

JeoBts is one program, written in Rust without `unsafe` code (`#![forbid(unsafe_code)]` across all 12 crates), paired with the Flutter companion client in [`app/`](./app/). The web page is embedded in the binary and loads nothing from other servers. The page, the terminal and the background service share the same data: `state.db` (**v18**) holds conversations, tasks, plugins, verified skills, companion links and trust receipts; `kg.db` (**v2**) holds the bitemporal central ontology, learned facts and code index. [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md) describes the crate structure.

<details>
<summary>JeoBts follows the structure of <code>jeo-code</code>: which part belongs to which crate (12 crates)</summary>

| [`jeo-code`](https://github.com/akillness/jeo-code) | Crate | What it is for |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | Shared data types |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | Rust mirror of `rattle/crates/*`: rights, groups, secrets, schedules, skills, screen control, sandbox, trust ladder |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | `state.db` v18, memory, bot folders, log |
| (new) | `crates/jeo-bot-jev` | Client for the optional helper JEV |
| (new) | `crates/jeo-bot-kg` | `kg.db` v2: bitemporal central ontology, learned facts, versions, skills, code index |
| (new) | `crates/jeo-bot-plugins` | Plugin manifests, static security linting, SHA-256 integrity, and verified-skill projection |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | AI providers, sign-ins, router |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | MCP tools of a bot |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | Prompts, CDP CUA driver, skill distiller, team routing, limits |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | Tasks, team, groups, schedules, Slack and Discord |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | Web page, Workspace Inspector, devices, API for other programs, background service |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | The command `jbs` and the screen in the terminal |

</details>

**About Rattle**: the rules are also written down in [Rattle](https://github.com/anthropics/rattle), a language for proofs, in **13 crates**: `policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`, `plugin_lifecycle_fsm`, `agent_steer_fsm`, `sandbox_mode_fsm`, `promotion_gate_fsm`, `verified_skill_fsm`, `pc_link_fsm`, and `trust_ladder_fsm`. Their proofs were **not** checked by the Rattle compiler, which needs x86-64 Linux + Bazel (`rattleCompilerExecuted: false` on macOS `arm64`). Instead, `node scripts/check-rattle-parity.mjs` compares static parity with the Rust code: `constantChecks: 336`, `anttSpecChecks: 107`, `bodyParityChecks: 25`, `task: 36`, `session: 9`, `plugin: 36`, `agentSteer: 72`, `subagent: 36`, `verifiedSkill: 49`, `pcDevice: 16`, `pcJob: 25`, and `trustLadder: 16`, and Rust tests run the same rules. See [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

**Measured numbers**: one question to a real Claude account took 2.2 s. For one request, short skill files made the prompt about 96% smaller, estimated from the length of the text. 40 processes that wrote to one group at the same time, in a test without an AI, had no failure. These are single tests of earlier versions. [`docs/EVALUATION.md`](./docs/EVALUATION.md) says how they were done and what they do not show.

For contributors: active development follows the `work-brench` and Jev review workflow described in [`AGENTS.md`](./AGENTS.md) and [`.agents/rules/jeo-branch-workflow.md`](./.agents/rules/jeo-branch-workflow.md).

## Documentation

| Guide | What it explains |
|---|---|
| [WEB_UI](./docs/WEB_UI.md) ([한국어](./docs/WEB_UI.ko.md)) | The page, part by part |
| [HOSTING](./docs/HOSTING.md) ([한국어](./docs/HOSTING.ko.md)) | Phone, other computers and the background service |
| [MOBILE_RELEASE](./docs/MOBILE_RELEASE.md) ([한국어](./docs/MOBILE_RELEASE.ko.md)) | 4-platform release checklist (macOS, Windows, iOS, Android) |
| [CLOUD_HYBRID](./docs/CLOUD_HYBRID.md) ([한국어](./docs/CLOUD_HYBRID.ko.md)) | Cloud / hybrid architecture design and security contract |
| [ORCA_PARITY](./docs/ORCA_PARITY.md) (English only) | Read-only Orca parity matrix, API endpoints and exclusions |
| [TEAM](./docs/TEAM.md) ([한국어](./docs/TEAM.ko.md)) | The bot team, its rules and settings |
| [CLI](./docs/CLI.md) ([한국어](./docs/CLI.ko.md)) | All commands, sorted by task |
| [TUI](./docs/TUI.md) ([한국어](./docs/TUI.ko.md)) | The screen in the terminal, its keys and commands |
| [CHANNELS](./docs/CHANNELS.md) ([한국어](./docs/CHANNELS.ko.md)) | Slack and Discord |
| [ROUTER](./docs/ROUTER.md) ([한국어](./docs/ROUTER.ko.md)) | How JeoBts chooses an AI, and the API for other programs |
| [SELF_EVOLVING](./docs/SELF_EVOLVING.md) ([한국어](./docs/SELF_EVOLVING.ko.md)) | Skills, learned facts, JEV and the rules for screen control |
| [EVALUATION](./docs/EVALUATION.md) ([한국어](./docs/EVALUATION.ko.md)) | Measurements and their limits |
| [app/README.md](./app/README.md), [mobile/README.md](./mobile/README.md) | Flutter native client and PWA/wrapper packaging templates |
| [ARCHITECTURE](./docs/ARCHITECTURE.md), [RATTLE_VERIFICATION](./docs/RATTLE_VERIFICATION.md), [NPM_RELEASE](./docs/NPM_RELEASE.md) | For developers |

Changes: [`CHANGELOG.md`](./CHANGELOG.md). License: [`LICENSE`](./LICENSE) and [`NOTICE`](./NOTICE).
