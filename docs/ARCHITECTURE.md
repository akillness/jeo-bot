# `JeoBts` Architecture

`JeoBts` is a standalone Rust workspace mirroring `jeo-code`'s bot,
room, memory, scheduler, MCP, orchestration, and CUA security domains with zero external orchestrator coupling.

## Crate Graph (11 Crates)

1. `jeo-bot-types`: pure data contracts (`BotConfig`, `AccessMode`, `ThinkingLevel` (`auto|off|low|medium|high|max`), `ExecutionMode` (`router:<profile>`, `agent:<kind>[/<model>]`, vs `pinned:<provider>/<model>`), `CliAgentKind`, `AgentRole`, `AuthSource`, `ModelSource`, `AgentModelInfo`, `OrcaAccountSummary`, `AgentAuthStatus`, `LoginRouterSnapshot`, `CodingExecutionPlan`, `CodingRunResult`, `RoomState`, `ScheduleRule`, `AuditEvent`, `MemoryEntry`, `CuaRiskDecision`, `McpToolsFile`, `OrchBackendKind`, `ChannelConfig`, `ChannelKind`, `ChannelSummary`, `ChannelSendResult`, `ChannelListenReport`, `RouterConfig` (incl. `default_thinking`), `RouterProfile`, `ProviderRouteEntry`, `RoutingStrategy`, `RouteDecision`, `RouterExecutionTrace`, `TaskState`, `TaskRecord`, `TaskEventRecord`, `TaskCounts`, `TaskProgressSignal`, `TaskActivityEvent`, `JevConfigFile`, `JevRuntimeMode`, `EmbeddingProvider`, `RerankClient`, `PromptBudgetStats` incl. `kg_hits`, `RequestOrigin`, and the team types `TeamConfigFile`, `TeamWorker`, `WorkerPool`, `RoutingRule`, `DelegationRun`, `DelegationItem`, `RouteReason` and `GateDecision`).
2. `jeo-bot-policy`: 1:1 Rust mirror of `rattle/crates/*` (incl. `task_fsm` and `skill_lifecycle_fsm` with `MAX_CONCURRENT_TASKS = 4`, `MIN_QUARANTINE_GRACE_DAYS = 14`, `MAX_ONTOLOGY_CLASSES = 512`, `MAX_ONTOLOGY_PREDICATES = 128`, `MAX_ONTOLOGY_DEPTH = 8`) plus `agent_login` validators (agent/model/Orca-selector/coding-workspace protected-root enforcement and confirmation gate), channel security policy, smart router policy, JEV URL pinning & receipt v2 hashing, CUA risk policy, `redact_secrets_and_pii`, and the validators of `team.json` and `hosting.json` (these two have no Rattle spec). Zero `unsafe`.
3. `jeo-bot-jev`: blocking `ureq` JEV (System-1) decision client (`qev-gateway:8017` single-flight priority bulkhead), hysteresis circuit breaker, L1 LRU cache, `LocalBgeM3Http` (`:18018`, `-np 2` semaphore, head-65%/tail-35% compression, HTTP 400 single retry, pre-redaction), `LocalBgeRerankerClient` (`:18019`, logit sigmoid + negative polarity filter), `OutputCompressor`, and `route-model` / `route-worker` / `evaluate-run` / `gate-tool` / `decide-action` ops. Zero SQLite dependency.
4. `jeo-bot-kg`: isolated `~/.jeo-bot/kg.db` WAL `v1` engine (`rusqlite` bundled ONLY, zero `ureq`, `max_page_count = 65536` / 256 MiB hard cap, `journal_size_limit = 8 MiB`, `secure_delete = ON`, `auto_vacuum = INCREMENTAL`, 80% LRU eviction of low-confidence `model_inferred` rows): bi-temporal KG, trigger-only FTS5 (`kg_fts`, `episodic_fts`, `code_chunks_fts`, `skill_catalog_fts`), `int8_sym` quantized vectors + `OfflineDeterministicHash` (`256`-d), 6-stage RRF hybrid retrieval, continuous ontology engine (3-color DFS cycles/depth, Horn 4-valued conservative check, drift halt, ring-16 snapshots, rollback, Turtle export), `LocalCodeIndex` (`semble`-style chunker + RRF + boosts/penalties/saturation), skill telemetry/ledger (14-day fixed-point decay, `quality_failed` vs `infra_failed`), atomic `.quarantine/` with `0600` write-ahead manifest, L2 `jev_cache`, `jev_shadow_log`, `tool_output_recall`, and fenced `kg_leases`.
5. `jeo-bot-store`: `BotHome` registry (`~/.jeo-bot/bots/<slug>/...`, `router.json`, `jev.json`, `team.json`, `hosting.json`, `accounts.json` [`0600` non-secret managed-account metadata], `accounts/<agent>/<id>/` [`0700` isolated CLI profile dirs], `kg.db` path) and SQLite WAL `state.db` schema v11 (`tasks`, `task_events`, `options_json`, `bot_leases.lease_epoch`, `state_meta.pending_wal_scrub`, `bot_audit_events.task_id`, `tasks.kg_episode_id`, chat sessions, team runs, paired devices; see [Database Schema](#database-schema-statedb-v11)), startup stale-`Running` recovery, and FTS5 memory search.
6. `jeo-bot-ai`: lean HTTP LLM router (`ureq` + `rustls`, zero redirects) with `SmartRouterProvider` supporting optional `JevRouter` (`route-model` when `--profile` is omitted), `ThinkingLevel` capping, per-account `profile_dir` resolution, and multi-account Chat failover alongside circuit breaker and deadline-bounded fallback, plus `cli_agents` (`AgentLoginManager`, `CliAgentAdapter` for `agy`/`claude`/`codex`/`jeo` and extensible `gemini`/`opencode`/`pi`, sanctioned-only login probing with `build_cli_agent_env_with_profile`, dynamic model discovery vs catalog tagging, and dual-role chat/coding runners) and `orca_bridge` (`OrcaAccountBridge` wrapping official `orca account` CLI with honest `applies_to_direct_cli: false` semantics). `toolless` keeps prompts from outside away from agents that have tools; see [Origins of Requests](#origins-of-requests).
7. `jeo-bot-mcp`: per-bot `tools.json` validation, SSRF host/IP/`::ffff:` blocking, stripped stdio env, JSON-RPC 2.0 stdio and HTTP `tools/list` + `tools/call` with `method`-absent reply matching, timeouts, schema SHA-256 rug-pull pinning, and optional disabled-by-default `OpenOntologiesBridge` (`onto_lint`, `onto_shacl`, `onto_dl_check`, `onto_conservative_check`, `onto_drift`, `onto_rollback`).
8. `jeo-bot-agent`: static-to-dynamic prompt assembler (`<bot-persona>` → `<bot-memory tier="core">` → `<bot-skills>` → `<bot-memory tier="kg">` → `<bot-memory tier="recall">` → `<group-room>`), `Bm25SkillRouter`, `worker_router` (picks the bot for a team request; pure functions without I/O or model calls), `TurnRuntimeGuard` (`LoopGuard` + `ToolGate` with optional JEV gating after hard checks), `HookPipeline` (`EpisodicTurnHook`, `SkillOutcomeHook`, `AutoCompactMemoryHook`), and workspace code search helper.
9. `jeo-bot-bots`: high-level orchestrator wiring `TurnRuntimeGuard`, 6-stage KG hybrid retrieval, `HookPipeline` (`EpisodicTurnHook`, `SkillOutcomeHook` on registered/loaded local skills, `AutoCompactMemoryHook`), `memory_add` → `kg.db` mirroring (`UserDirect`/`LocalWorkspace`), fail-closed cross-tier `memory_forget` (fenced lease + durable `state_meta` pending marker + `kg.db` + `.quarantine/` scrub + `state.db` + `.forgotten.json` + `MEMORY.md` + `memory/*.md`), `JevRuntimeMode::Shadow` passive comparison logging (`jev_shadow_log`), `session > bot > global` thinking precedence (bot `thinking` caps `auto`/JEV only), `agent_auth` (`auth_status`/`models`/`login`/`logout`/`select`/`sync_router` and `run_coding_agent_task` with `AgentBinaryOverrides` forwarding and HITL confirmation reconstruction), `TaskExecutor` with optional `evaluate-run`, the team (`orchestrate`, `team_run`, `team_routing`, `team_coordinator`, `team_jev`), rooms, channels, and scheduler.
10. `jeo-bot-orch`: standalone native backend resolver, stdlib `TcpListener` loopback daemon, OpenAI/Anthropic compatible text-only proxy, and the embedded web page (`jbs ui` / `jbs serve --ui`) with SSE live sync, cookie/CSRF auth, self-evolving REST views, sanitized Agent Login Router & Managed Accounts endpoints (`/api/ui/agents`, `/refresh`, `/select`, `/sync-router`, `GET /api/ui/accounts`, CSRF `POST /api/ui/accounts/select`), HITL-gated Coding Agent runner (`POST /api/ui/code`), Team endpoints (`/api/ui/team`), paired devices with a limited list of allowed actions, phone access through Tailscale (`tailscale`, `ui/phone`, `qr`), installable PWA files, and the proxy-only key (`proxy_key`). See [The Web Page](#the-web-page) and [Phone Access](#phone-access).
11. `jeo-bot-cli`: the program `jbs` with full 6-view `ratatui` TUI (`Chat`, `Activity`, `Skills`, `Memory` with a way back in two steps, `AI accounts`, `Screen control`, EN/KO `/lang`, privacy masking), REPL fallback, `team`, `service` (launchd, systemd user unit, Windows scheduled task), `mobile`, `proxy-key`, `account` (`add|list|select|rm`), `auth`/`agents` (`status|login|logout|models|select|sync-router`), `code`, `ui`, `serve --ui`, `tasks`, `setup` (zero-API-key CLI agent auto-detection), `router`, `channel`, `mcp list|check|call`, and `evolve status|cua-status|cua-eval|kg|skill|jev|code` subcommands (HITL `--confirm-owner` required for `skill approve` and `skill retire`; `approve` verifies live on-disk `content_sha256` and `retire` computes elapsed days from DB `quarantined_at`).

See [`docs/SELF_EVOLVING.md`](./SELF_EVOLVING.md) and [`docs/SELF_EVOLVING.ko.md`](./SELF_EVOLVING.ko.md) for self-evolving runtime configuration, wired-vs-library status, security invariants, and `rattleCompilerExecuted: false` status.

## The Bot Team

The [team guide](./TEAM.md) explains how to use the team. This section is about how it is built. The host bot is called the *host* and every other member a *worker*. In the code, one request is a *delegation run* and its parts are *items*.

![How a request goes from the host bot through the gate, your rules and a worker bot to one final answer](./assets/diagram-team-flow.svg)

| Step | Code | What it does |
|---|---|---|
| Entry | `BotOrchestrator::submit_chat_or_team` | Used by the Web UI and TUI chat (the plain REPL uses `offer_to_team`). Starts a run, or lets the host answer as a normal task. A problem with the team never costs an answer |
| Filter | `team_jev`, op `route-worker` | Optional JEV call with a 300 ms limit. The word rules never wait longer than that |
| Gate | `worker_router::plan_gate`, `finish_gate` | Host alone, one bot, or a plan for the team |
| Plan | `team_run` | One chat task of the host. Its reply is parsed as JSON and checked. A bad plan is asked for once more, then the whole request becomes one item |
| Pick | `worker_router`, `team_router` | Mention, then owner rules, then the group, then the best fitting worker that is available |
| Work | `TaskExecutor` | Each item is a normal task of that worker, with its own persona, skills and access |
| Result | `team_items`, `team_text` | Stores the outcome, retries a chat item on another worker, asks the owner when the outcome of a coding item is unknown |
| Answer | `team_run`, `team_text` | A run with a single item passes its answer on unchanged. Several items get one more host task. The lists of unfinished parts and notes are added by code, not by a model |

### Coordinator

- `TaskExecutor` starts one coordinator thread (`team_coordinator`). It looks for work every 500 ms while runs move, and every 2 s otherwise.
- All progress is in `state.db`. Every step is a compare-and-swap inside a transaction, guarded by a lease for the run. A run therefore continues after a restart, and two processes cannot do the same step twice.
- `jbs ui`, the TUI, and `jbs team run` or `show --wait` run a `TaskExecutor`. `jbs serve` and `jbs ui --no-executor` only show runs.
- At most 5 runs are open and at most 3 team tasks are live at a time, so one of the 4 task slots stays free for direct chat.

### File Changes

An item runs as a coding task only if the worker has `allow_coding` and the access of the bot is not `readonly`. Such a task always starts in `NeedsConfirm`. The rights are checked again right before it runs. A coding task is never retried automatically.

## Origins of Requests

Every prompt carries a `RequestOrigin`. It says who wrote it, and it decides which chat agents the prompt may reach.

| Origin | Who | Chat agents and providers |
|---|---|---|
| `local_owner` | You in the CLI or TUI, and your own schedules | All |
| `owner_web_ui` | You in the signed-in Web UI, also on a paired device | All |
| `api_token` | A program that sends the token or the proxy key | All |
| `unauthenticated_http` | An HTTP caller that was not proven to be the owner | Only without tools |
| `channel` | A Discord or Slack user, or a signed channel webhook | Only without tools |

"Only without tools" means `claude`, `pi`, `jeo` and API or local providers. `codex`, `agy`, `gemini` and `opencode` have only a read-only or plan mode and could still read files on the computer. The check runs in `jeo-bot-ai` before a process starts. The smart router skips routes that are not allowed. A bot that is fixed to such an agent refuses the message.

Channel messages go to the bot of the channel and never start a team run.

## The Web Page

The page is one screen: the conversation, with the list beside it. Everything else is a page of one popup that opens on top. On a small screen, the list is a layer of its own.

| Part | Where | What it does |
|---|---|---|
| Frame | `crates/jeo-bot-orch/assets/index.html` | The list, the conversation and the empty popup |
| Script | `assets/app/*.js` | Cut into parts by topic. `src/ui/page_files.rs` lists them and joins them into one file when JeoBts is built |
| Look | `assets/css/*.css` | The same, for the style sheet |
| Popup | `assets/app/400-popup.js` | Keeps the pages in `PAGES`. Every part registers its own: title, what to load, what to draw, what a paired device may do there. Each layer is one step in the history of the browser, so Back closes it |
| Speech bubbles | `assets/app/410-bubble.js` | The small "i" next to a title or a switch |
| Texts | Blocks named `..._I18N` in each part | English and Korean side by side |
| Live | `GET /api/ui/events` (SSE), `assets/app/960-live.js` | Changes arrive without a reload. After a break the page connects again |

Everything is part of the program file. The page loads nothing from the internet.

## Phone Access

The [hosting guide](./HOSTING.md#use-on-your-phone) explains how to use it. The page and `jbs mobile` use the same three routes, and only the owner on this computer reaches them. `jbs mobile off` also works while JeoBts is not running:

| Route | What it does |
|---|---|
| `GET /api/ui/hosting/phone` | The state: one word such as `ready`, `on` or `https_off`, and what is needed to explain it |
| `POST /api/ui/hosting/phone/start` | Makes the address, or repairs it |
| `POST /api/ui/hosting/phone/stop` | Shuts everybody out, then removes the entry |

- `src/tailscale.rs` runs the `tailscale` program with a full path and only four commands: `status --json`, `serve status --json`, `serve --bg --https=<port> http://127.0.0.1:<port>` and `serve --https=<port> --set-path=/ off`. Funnel is never used. An entry that JeoBts did not make is never changed or removed.
- `src/ui/phone.rs` does one job at a time and remembers how the last one ended.
- The block `phone` in `hosting.json` holds the address, the ports and a hash of the Tailscale account. Every request from outside is compared with it, except the signed webhooks. Whoever comes through Funnel gets `403`, and so does a visitor with another account while **Only my Tailscale account** is on.
- `src/qr.rs` makes the QR code. The code in it is a normal [pairing code](./HOSTING.md#connect-a-phone).

## Database Schema (`state.db` v11)

`PRAGMA user_version` is `11`. JeoBts upgrades an older database when it opens it. It refuses a database from a newer version, so an older `jbs` cannot open it afterwards.

| Version | Added |
|---|---|
| 1 to 5 | Rooms, schedules, memories, audit events, leases, channels, router health and audit, tasks and task events, `state_meta` |
| 6 | `bot_sessions`, `tasks.session_id` |
| 7 | Indexes |
| 8 | `dead_letter_events` |
| 9 | `delegations`, `delegation_items`, `paired_devices`, `tasks.delegation_id` |
| 10 | `delegation_attempts`, and more columns in `delegations` and `delegation_items` |
| 11 | The chat before a team run, `delegation_items.owner_retry` |

| Table | Content |
|---|---|
| `delegations` | One row per team run: host, session, origin, request, state, a copy of the team settings, the gate decision, the work time used so far, the final answer |
| `delegation_items` | One row per part: title, prompt, needed skills, dependencies, the chosen worker with the reason, checks, result, an open question to the owner, your correction of the pick |
| `delegation_attempts` | One row per try: worker, outcome (`ok`, `bad_result`, `unavailable`, `owner` or `uncertain`) and until when the worker rests |
| `paired_devices` | Label, expiry and the SHA-256 of the device secret, never the secret itself |

The newest 200 finished runs are kept. `team.json` and `hosting.json` are files next to the database with mode `0600`. They are saved under a lease and only if nobody else changed them in the meantime (`updated_at` compare-and-swap).

## CLI Agent Transport, Roles & Process Isolation

| Adapter | Chat Role | Coding Role | Prompt Transport | Notes |
| --- | --- | --- | --- | --- |
| `agy` | Yes (`--mode plan --sandbox`) | Yes (`--mode accept-edits --add-dir`) | argv (`-p=<prompt>`) | `agy 1.6.4` requires all option flags before `-p=<prompt>`; empty `-p ""` fails |
| `claude` | Yes (`--permission-mode plan --tools ""`) | Yes (`--permission-mode acceptEdits`) | stdin | Private `0600` system-prompt file when supported |
| `codex` | Yes (`--sandbox read-only`) | Yes (`--sandbox workspace-write`) | stdin (`-`) | Private `0600` `-o` output file |
| `jeo` | Yes (`jeo chat`, no tools) | Yes (`jeo launch --worktree`) | Chat: stdin / Coding: argv | `jeo status --json` checks provider readiness per prefix |
| `gemini` | Yes (`--approval-mode plan`) | Yes (`--approval-mode auto_edit`) | argv (`-p`) | No non-interactive auth status command |
| `opencode` | **No** (`supports_chat: false`) | Yes (`opencode run --format json --auto`) | argv (`-- <prompt>`) | Coding-only: lacks verified read-only/no-shell chat flag; NDJSON output parser |
| `pi` | Yes (`--no-tools`) | Yes (`-p --mode json --no-session`) | stdin | NDJSON output parser; no non-interactive auth status command |

- **Process-group timeouts under `#![forbid(unsafe_code)]`**: Unix child CLIs spawn with safe `CommandExt::process_group(0)` and terminate the entire process group via `/bin/kill -s TERM -<pgid>` (brief wait) followed by `/bin/kill -s KILL -<pgid>` and `child.kill()`/`wait()` on timeout. Timed-out coding runs never fail over to a second agent in the same workspace.
- **HTTP coding HITL invariant**: All HTTP-origin coding runs (`/api/ui/code` and `/api/ui/tasks` with `role=coding`) require HITL confirmation unless `dry_run: true`, and setting `role=coding` on `AccessMode::Full` bots over HTTP returns `403`. Cli-origin `Full` + `Coding` autonomy is confined strictly to the bot's stored `coding_workspace`.
- **Workspace & PII redaction**: `validate_coding_workspace_path` blocks `$HOME`, any first-component dot-directory under `$HOME`, `~/Library` (case-insensitive), `/opt`, `/Applications`, `/Volumes`, and system roots. REST/SSE task payloads and `bot_audit_events` redact host workspace paths (preserving canonical paths only internally in `state.db`), and emails are masked before display or `router.json` persistence.

## Disk & Dependency Discipline

To run comfortably on constrained machines (including ~19 GiB free disk hosts),
`JeoBts` intentionally omits `tokio`, `reqwest`, `hyper`/`axum`, and `clap`.
All networking uses blocking `ureq` (`rustls`) and `std::net::TcpListener`,
SQLite uses `rusqlite` with `bundled` (including FTS5), and the TUI uses only
`ratatui 0.29` + `crossterm 0.28.1` with `std::thread` + `std::sync::mpsc`
(pinned to MSRV `1.87.0`).
