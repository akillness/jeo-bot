# `JeoBts` Embedded Web UI Guide

`jbs ui` serves a zero-build, loopback-only web dashboard embedded directly inside the `JeoBts` binary (`include_str!`, no external CDN, no external fonts, no Node build step). It shares SQLite WAL `state.db` (`SCHEMA_VERSION = 6`, isolated from `kg.db` v1) with `jbs tui` and `jbs tasks`.

> **Version note (`v0.5.0`)**: Includes the Orca bright light-first framed shell (`Light`/`Dark`/`Auto`, `Framed`/`Compact`), persistent per-session bot orchestrator (`bot_sessions` + `tasks.session_id`), Discord & Slack live polling connector UI, multi-bot rooms UI, mobile bottom navigation bar & collapsible composer options, and live JEV mode toggle (`POST /api/ui/evolve/jev/mode`).

## Quick Start

```bash
# Default loopback bind (127.0.0.1:4789) with CSPRNG startup token
jbs ui

# Pin an existing bot and use an explicit token env var
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# Offline dry-run mode or read-only dashboard without TaskExecutor
jbs ui --dry-run
jbs ui --no-executor

# Also available on the daemon/proxy (default 127.0.0.1:7878) without starting a background TaskExecutor
jbs serve --ui
```

CLI signature:

```bash
jbs ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- Passing an unknown explicit `--bot <slug>` fails cleanly before binding the socket or starting `TaskExecutor`.
- Default bind is `127.0.0.1:4789`. Non-loopback binds are refused fail-closed unless **both** `--allow-non-loopback` **and** an explicit token (`>= 32` characters via `--token-env <VAR>`) are provided.
- Non-loopback binds transmit bearer tokens and the `jeo_ui_session` cookie (no `Secure` flag over local HTTP) in plaintext unless placed behind a TLS reverse proxy, and enforce exact literal `Host`/`Origin` matching fail-closed.
- `jbs serve --ui` mounts the same embedded dashboard on `serve` (default `http://127.0.0.1:7878/`, vs `http://127.0.0.1:4789/` for standalone `jbs ui`) without starting a background `TaskExecutor`, reusing the same token validation rules (`>= 16` chars loopback / `>= 32` chars non-loopback, no whitespace/control chars).

## Layout & Navigation

The dashboard uses an **Orca-inspired bright light-first framed shell** (default `Light` + `Framed`; toggle `Light`/`Dark`/`Auto` and `Framed`/`Compact` in the sidebar footer, `272px` framed / `248px` compact left sidebar, collapsible slide-over drawer `< 1024px`, fixed **5-tab mobile bottom nav** `<= 768px`, `54px` top bar, and slide-over **Task Inspector** drawer):

- **Bots Switcher & Active Sessions**: interactive bot cards (`+ Bot`, `D`/`S` channel pills, pause badge, pending dot) plus quick-jump **Active Sessions** list (1 click switches directly into any Direct, Discord, Slack, or Multi-Bot Room session).
- **Grouped Feature Menus** (keyboard shortcuts `1`–`8` outside text inputs; `Esc` closes drawers/confirm guards):
  - *Orchestrator*: **Bot Sessions** (`1`), **Discord & Slack** (`2`), **Chat & Rooms** (`3`), **Tasks & Queue** (`4`)
  - *Self-Evolving & JEV*: **Providers & JEV** (`5`), **Skills HITL** (`6`), **Knowledge & Ontology** (`7`), **Browser & CUA Gate** (`8`)
- **Mobile-first (`<= 768px`)**: bottom navigation (`Sessions`, `Channels`, `Chat`, `Tasks`, `More`), tappable `@bot` topbar pill, `16px` inputs/selects (no iOS zoom), `44px` tap targets, `env(safe-area-inset-*)` padding, single-scroll Chat thread, and collapsible composer `Options` toggle.
- **Top Bar**: mobile drawer button, active view title + bot/thinking pill, global **Needs you** jump badge (task confirmations + pending skill HITL), live SSE status pill, and Refresh.
- **Safety & UX highlights**:
  - `NeedsConfirm` choice buttons show **`1`-based labels (`[1]`, `[2]`, `[3]`)** matching CLI `tasks confirm <id> 1` and TUI `/confirm`, while `POST /api/ui/tasks/<id>/confirm` continues to accept **0-based `choice_index`**.
  - Chat composer automatically links `parent_task_id` to the latest completed turn (or explicit **Reply** target; dismiss with `×` or `/new Reset`).
  - Ontology snapshot **Rollback** requires an inline two-step confirmation before posting.
  - Inline SVG icons are built safely via `document.createElementNS("http://www.w3.org/2000/svg", ...)` with zero `innerHTML`, zero inline `<style>`, and native `<progress>` meters.

## Recordings

These GIFs were recorded live from `./target/release/jbs ui` (no `--dry-run`, no mock provider, no synthetic data) using real logged-in CLI agents (`agy-cli` / `claude-cli`), the live local JEV gateway (`advisory` mode), real `tmux` backend detection, and real `jbs evolve cua-eval` receipts in an isolated temporary home. The pointer dot marks clicks.

![JeoBts Sessions and Bot Orchestrator](./assets/ui-orchestrator.gif)

*Sessions & Orchestrator: live `tmux` backend strip, Direct/Discord/Slack/Room filters, inline model/thinking overrides, and workspace switcher.*

![JeoBts Discord and Slack Channels](./assets/ui-channels.gif)

*Discord & Slack: dynamic HMAC-SHA256/Ed25519 webhook ingress URLs, env-var readiness matrix, cursor-preserving edit, live polling controls, and real `Test`.*

![JeoBts Chat and Multi-Bot Rooms](./assets/ui-chat.gif)

*Chat & Rooms: live prompt & SSE reply, a **Require confirm** task pausing for `[1]` approval and running live, and switching to a multi-bot room.*

![JeoBts Tasks and Queue](./assets/ui-tasks.gif)

*Tasks & Queue: KPI filters, search, live status badges, and **Inspect** opening the Task Inspector.*

![JeoBts Skills HITL](./assets/ui-skills.gif)

*Skills HITL: real empty state (zero mock data) ready for owner-gated promotion and quarantine restore.*

![JeoBts Providers and live JEV Routing in Korean bright Orca mode](./assets/ui-jev-ko-light.gif)

*Providers & JEV (bright Orca, KO): live logged-in OAuth CLI, API/local provider cards, and live local JEV `advisory` mode switcher & telemetry.*

![JeoBts Knowledge and Ontology](./assets/ui-ontology.gif)

*Knowledge & Ontology: real `kg.db` capacity meter, invariant checks, and drift monitoring (zero mock data).*

![JeoBts Browser and CUA Gate](./assets/ui-cua.gif)

*Browser & CUA Gate: disabled by default, with real `100%` `Receipt v2` coverage (`2/2`) from `jbs evolve cua-eval` and both attempts `BLOCKED`.*

<p align="center">
  <img src="./assets/ui-mobile-ko.gif" alt="JeoBts mobile web UI in Korean bright mode" width="320" />
</p>

*Mobile (`390×844`, KO, bright Orca mode): bottom nav bar, tappable `@secretary` pill, collapsible `옵션` composer controls, and slide-over drawer.*

## Security Model

| Layer | Enforcement |
|---|---|
| Connection budgets | Dedicated `MAX_SSE_CONNS = 16` budget, separate from `MAX_CONNS = 32` and `MAX_PROXY_CONNS = 16`, released via RAII drop guard on disconnect, error, or panic. |
| Host, Origin & CSRF | Strict `Host` validation (DNS-rebinding protection), exact loopback `Origin` (`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`), `Sec-Fetch-Site` check, and constant-time per-session `X-Jeo-Csrf-Token` header verification on every mutating `POST /api/ui/*` route (except `POST /api/ui/auth`). External/lookalike/wrong-port `Origin` and missing/mismatched CSRF return HTTP `403`. Mutating routes reject `GET` with HTTP `405`. Zero wildcard `*` CORS. |
| Auth & session cookie | CSPRNG token (`getrandom`) printed once on startup or read from `--token-env <VAR>` (never persisted to disk or SQLite; compared in constant time). Accepts `Authorization: Bearer <token>` (invalid `Authorization` fails closed without falling back to cookie) or the `jeo_ui_session` cookie (`HttpOnly; SameSite=Strict; Path=/`) issued by `POST /api/ui/auth` so browser `EventSource` authenticates without URL tokens. Query-string `token`, `auth`, `api_key`, `api-key`, `x-api-key`, `apikey`, `access_token`, `authorization`, `bearer`, `jeo_ui_session`, `session`, and `key` are rejected with HTTP `400`. |
| Response headers | Applied to static, UI API, UI error, and SSE responses: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (Malformed transport-level requests rejected before UI routing return minimal JSON errors.) |
| Asset & payload safety | Embedded assets via `include_str!` (no external CDN/fonts/Node build), `textContent`-only DOM updates + `createElementNS` SVG icons (zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/inline JS/inline styles), ANSI / C1 / invisible & zero-width / BiDi (`is_invisible_or_bidi_char`) / OSC 52 stripping **before** `redact_secrets` (plus `redact_secrets_and_pii` on all self-evolving REST/SSE payloads while preserving exact 64-hex hash fields unless matching the active token), newline-split secret and active UI token redaction across REST and SSE, and rejection of active UI tokens before persisting config/task fields into `bot.json` or `state.db`. |

## REST API

All `/api/ui/*` routes enforce Host/Origin/CSRF checks and authentication (except initial token exchange via `POST /api/ui/auth`).

| Endpoint | Purpose |
|---|---|
| `POST /api/ui/auth` | Exchanges the startup/`--token-env` token for an `HttpOnly; SameSite=Strict; Path=/` `jeo_ui_session` cookie. |
| `POST /api/ui/logout` | Clears the `jeo_ui_session` cookie / session. |
| `GET /api/ui/state` | Current dashboard snapshot (active bots, defaults, queue summary, runtime flags). |
| `GET /api/ui/tasks` | Lists tasks with optional `?bot=<slug>&state=<state>&limit=<n>` filters. |
| `GET /api/ui/tasks/<id>` | Fetches task detail and correlated event history. |
| `POST /api/ui/tasks` | Enqueues a new task; honors `MAX_TASK_QUEUE_DEPTH = 64`, dry-run floor, router `--model` rejection, and confirmation risk gate. |
| `POST /api/ui/tasks/<id>/confirm` | Executes an atomic `BEGIN IMMEDIATE` confirmation choice (`choice_index` is 0-based on the REST wire; Web UI buttons, CLI `tasks confirm`, and TUI `/confirm` all display 1-based `[1]`/`[2]`/`[3]` labels). |
| `POST /api/ui/tasks/<id>/cancel` | Cancels a non-terminal task. |
| `POST /api/ui/bots/<slug>/config` | Updates model/provider and `ThinkingLevel` (enforces router `--model` rejection and maps `#[serde(alias = "xhigh")]` to `max`). |
| `POST /api/ui/bots/<slug>/reset-chat` | Advances the process-local UI display watermark (`/new` thread cutoff; `state.db` v6 schema remains untouched). Requires `X-Jeo-Csrf-Token`. |
| `GET /api/ui/evolve/overview` | Aggregated self-evolving snapshot (JEV routing trace, bulkhead/circuit-breakers, RTK savings, idle P2 eval, ontology drift & ring-16 snapshots, `kg.db` vs `256 MiB`, `NeedsConfirm`/quarantined skills, CUA gate). Optional `?bot=<slug>`. |
| `POST /api/ui/evolve/jev/mode` | CSRF-protected live JEV mode toggle (`off\|shadow\|advisory\|enforce`) updating `jev.json` and emitting SSE `evolve_update`. |
| `GET /api/ui/orch` | Combined orchestrator bootstrap (`orch`, `backends`, `sessions`, `channels`, `rooms`, `ingress_paths`). |
| `POST /api/ui/bots` | Creates a bot (`readonly` or `worktree-write`; `full` over HTTP returns `403`). |
| `POST /api/ui/bots/<slug>/pause` · `/remove` | Pauses/resumes or removes a bot (`409` if referenced by channels or sessions). |
| `GET\|POST /api/ui/sessions` | Lists or creates persistent `bot_sessions` (`direct\|room\|discord\|slack`). |
| `POST /api/ui/sessions/<id>/update` · `/delete` · `/dispatch` | Updates, deletes, or dispatches a prompt (`direct` task, async `room` post, or Discord/Slack `send`/`ask_and_send`/`poll_once`). |
| `GET\|POST /api/ui/channels` | Lists (with env readiness, cursor, audit, live listener state) or adds Discord/Slack channels (env-var names only). |
| `POST /api/ui/channels/<name>/update` · `/remove` · `/test` · `/send` · `/reset-cursor` | Cursor-preserving in-place update, remove, probe test, outbound send, and cursor reset. |
| `POST /api/ui/channels/<name>/listen/start` · `/listen/stop` | Starts or stops a cancellable background `channel_listen_with_stop` polling thread. |
| `GET\|POST /api/ui/rooms` · `GET /api/ui/rooms/<id>` | Lists, creates, and inspects multi-bot rooms (`room`, `messages`, `handoffs`). |
| `POST /api/ui/rooms/<id>/post` · `/stop` · `/remove` | Async per-room FIFO post (`202`), atomic sequence-fenced stop, and guarded removal (`409` if bound to a channel). |
| `GET /api/ui/evolve/jev` | JEV routing decisions, bulkhead/breaker state, `Receipt v2` audit entries, RTK compression summary, and idle-only P2 eval counters. |
| `GET /api/ui/evolve/ontology` | Ontology type/predicate/entity/edge counts, drift ratio, `drift_halted` status, invariant violations, `kg.db` size vs `256 MiB`, and ring-16 snapshots. |
| `GET /api/ui/evolve/skills` | Pending `NeedsConfirm` promotion/retirement cards (`content_sha256`, lint findings, eval metrics, grace days) and `.quarantine/` entries. |
| `GET /api/ui/evolve/cua` | Gated CUA opt-in state (`enabled = false` default), `Receipt v2` coverage (`null` when `evaluated_count = 0`), recent receipts, and denial log. Optional `?bot=<slug>&limit=<n>`. |
| `POST /api/ui/evolve/ontology/rollback` | CSRF-protected atomic ontology snapshot rollback (`{bot?, version}` with `version > 0`; `GET` returns `405`). Emits SSE `evolve_update`. |
| `POST /api/ui/evolve/skills/decision` | CSRF-protected HITL skill decision (`approve\|reject\|defer`). Requires `owner_confirmed: true` and matching `expected_content_sha256`; routed through `jeo-bot-policy::skill_lifecycle_fsm` and `jeo-bot-kg`. Emits SSE `evolve_update`. |
| `POST /api/ui/evolve/skills/restore` | CSRF-protected `.quarantine/` restore requiring `owner_confirmed: true` and matching `expected_content_sha256`. Emits SSE `evolve_update`. |
| `GET /api/ui/agents` | Sanitized `LoginRouterSnapshot` (`?refresh=1` optional) listing `agy`, `claude`, `codex`, `jeo` (+ extensible adapters), `Discovered` vs `Catalog` vs locked models, masked Orca account summaries (raw emails omitted), `orca_selection_applies_to_direct_cli: false`, safe CLI `login_hint` commands, and ready router profiles. |
| `GET /api/ui/providers` | Unified OAuth + API/local provider status (`?refresh=1` optional), returning `oauth_providers`, `api_providers` (`has_stored_key`, `auth_source`, `api_key_env`, `default_model`, `base_url`, `supports_api_key`, `supports_keyless_local`, zero raw keys), ready counts, and `router` summary. |
| `POST /api/ui/providers/configure` | CSRF-protected API/local provider configuration (`provider`, `model`, `auth_source`, optional `api_key` saved to `0600` `credentials.json` OR `api_key_env`, optional SSRF-validated `base_url`, `sync_router`). Supports `local` (keyless), `stored_key`, and `env_var` for `llama-cpp` and `vllm`. Never echoes `api_key`. |
| `POST /api/ui/providers/test` | CSRF-protected live probe/connectivity test for an API/local provider (`provider`, optional `timeout_ms`). Never echoes `api_key`. |
| `POST /api/ui/providers/remove` | CSRF-protected removal of an API/local provider entry from `credentials.json` (and optional route removal when `sync_router: true`). |
| `POST /api/ui/providers/select` | CSRF-protected selection of any ready OAuth or API/local provider + model for a specific `bot` or as the primary router route (`sync_router: true`). Preserves custom model IDs. |
| `POST /api/ui/agents/refresh` | CSRF-protected re-probe of installed CLI agents, official login statuses, and discovered models. Never spawns interactive TTY logins. |
| `POST /api/ui/agents/select` | CSRF-protected selection of an Orca account and/or default model/role (`chat\|coding\|both`) in `router.json` with strict policy validation. |
| `POST /api/ui/agents/sync-router` | CSRF-protected non-destructive sync of logged-in CLI agents and models into `router.json` (`default` and `coding` profiles). |
| `POST /api/ui/code` | CSRF-protected Coding Agent runner (`bot`, `prompt`, optional `agent`, `model`, `workspace`, `thinking`, `dry_run`, `parent_task_id`). Enforces `validate_coding_workspace_path`, `ToolGate`, and `Receipt v2`; always ignores client-supplied `confirm_owner` and requires HITL confirmation (`NeedsConfirm` `[1]`/`[2]`/`[3]`) on **every** HTTP-origin non-dry-run coding run (even on `full` bots; setting `role=coding` on `full` bots over HTTP is forbidden with `403`). Raw host workspace paths are redacted in REST/SSE responses and `bot_audit_events`. |

All mutating `POST /api/ui/*` routes except `POST /api/ui/auth` require the per-session `X-Jeo-Csrf-Token` header returned by `POST /api/ui/auth` and `GET /api/ui/state` (kept only in JS memory, never in browser storage).

## SSE Live Stream

`GET /api/ui/events` (optional validated `?bot=<slug>` query scoping `snapshot.evolve` and `evolve_update` to the selected bot; invalid slug returns `400`, unknown bot returns `404`) streams server-sent events with automatic exponential-backoff reconnection in the browser:

- Event types: `snapshot` (includes `evolve`, `orch`, `backends`, `sessions`, `channels`, `rooms`, `ingress_paths`), `task_update`, `needs_confirm`, `bot_update`, `orch_update`, `evolve_update` (includes `bot`), `ping`.
- Switching bots in the SPA closes the prior `EventSource`, reconnects `/api/ui/events?bot=<slug>`, and ignores any `evolve_update` whose `payload.bot !== state.selectedBot`.
- Uses short SQLite WAL reads only (`state.db` and `kg.db` handles are dropped strictly before writing frames or sleeping).
- Checks session validity before every emitted frame (including `evolve_update`) so logout immediately closes active cookie SSE streams.
- Performs non-blocking disconnect detection so closed tabs promptly release their `MAX_SSE_CONNS` slot.

## Dedicated Self-Evolving & JEV Views (EN/KO, Dark/Light)

Each control-plane surface owns a dedicated full-width view in the left sidebar (`3`–`6`), built with `textContent`-only bilingual DOM updates, native `<progress>` meters, and clickable truncated SHA-256 / receipt hash pills:
1. **Skills HITL (`3`)**: `NeedsConfirm` promotion/retirement cards with explicit `owner_confirmed` checkbox (keyed by `decision:<bot>:<skill>:<content_sha256>` / `restore:<bot>:<batch>:<content_sha256>` so hash changes reset confirmation), `content_sha256` & on-disk hash mismatch warning, lint findings, visual eval progress bars (`d3_stage2_preserved_bps`, `rubric_score_bps`, `comparative_delta_bps`, `passed`, `jev_receipt_sha256`), quarantine grace days, `can_approve_promote`/`can_approve_retire` gating, Approve/Reject/Defer buttons, `.quarantine/` Restore cards, and registered skills inventory table.
2. **Knowledge & Ontology (`4`)**: `drift_halted` alert banner, KPI stat cards (types, predicates, entities, edges, drift score), `kg.db` capacity `<progress>` bar vs `256 MiB` (`max_page_count = 65536`), invariant violations, and Ring-16 snapshots with **inline two-step Rollback confirmation** before firing CSRF POST rollback.
3. **JEV Routing & RTK (`5`)**: includes the **OAuth & API Providers / Models** top panel combining both **OAuth CLI Providers** (`[OAuth]` badges, managed account switcher [`applies_to_direct_cli: true`], separate masked Orca host selector [`applies_to_direct_cli: false`], `Refresh Providers` / `Sync to Router`) and **API & Local Providers** (`openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp`, `vllm` glass cards with curated+custom model ID input, 3-option auth selector `Local (keyless)` / `Stored API Key` / `Env Var` for `llama-cpp` and `vllm`, Stored API Key `0600` password field OR env-var name, SSRF-validated base URL, `Save` / `Test` / `Use for Bot` / `Set Primary` / `Remove`; raw API keys are never echoed or stored in browser storage), plus runtime mode hero, RTK compression savings hero, bulkhead & idle-only P2 eval cards, per-backend circuit-breaker pills, Recent Routing Decisions table, and `Receipt v2` audit entries.
4. **Browser & CUA Gate (`6`)**: disabled-by-default opt-in safety hero for live-wired policy/gate evaluation (`jbs evolve cua-eval` & `/rpc` `cua.evaluate`; no external OS GUI driver is shipped), honest `Receipt v2` coverage (`0/0` when unevaluated), allowed/denied/`needs_confirm` KPI cards, guardrails summary, and recent denial log.

### Dynamic OAuth & API Model Picker & Coding Agent Composer

- **Mode / Model Picker**: dynamically populated from `GET /api/ui/providers` alongside router profiles (`router:*`), grouping logged-in CLI models as **`OAuth Models [OAuth]`** (`agent:<kind>/<model>`) and configured API/local provider models (default + custom + curated) as **`API & Local Models [API/Local]`** (`pinned:<provider>/<model>`), plus configured routes and `Custom pinned…`. Signed-out agents remain visibly locked and are excluded from live selection. `opencode` is **Coding-role only** (`supports_chat: false`) because it exposes no verified read-only/no-shell chat flag.
- **Chat ↔ Coding Agent Role Switch**: toggle the composer between **Chat** (`POST /api/ui/tasks`) and **Coding Agent** (`POST /api/ui/code`) with a workspace path input and `Dry-run` toggle. Dry-run renders the planned command preview and `Receipt v2` hash inline; write-capable runs surface a `NeedsConfirm` `[1]`/`[2]`/`[3]` HITL confirmation card (naming the exact `agent`, `model`, and redacted workspace) over SSE.
- **CLI Prompt Transport (stdin vs argv)**: `claude`, `codex`, `pi`, and `jeo chat` pass prompts via **stdin**; adapters whose installed CLIs do not support stdin in headless mode pass prompts in **argv** (`agy` via `-p=<prompt>`, `jeo launch`, `gemini -p`, `opencode run -- <prompt>`), so avoid placing raw secrets in prompts passed to argv-based CLIs (visible in local `ps`).

## Live Sync with `jbs tui` & `state.db` v6

`jbs ui` and `jbs tui` share SQLite WAL `state.db` at `SCHEMA_VERSION = 6` (`bot_sessions`, `tasks`/`task_events`/`options_json`/`session_id`; isolated from `kg.db` v1) for live cross-surface visibility and execution:

- **Dry-run isolation (`only_dry_run`)**: a `--dry-run` executor claims only tasks persisted with `--dry-run`, leaving live queued tasks untouched in `queued`.
- **Atomic claim + lease**: task claims and leases are acquired atomically inside SQLite `BEGIN IMMEDIATE` transactions.
- **Scoped shutdown & periodic stale-task recovery**: under `#![forbid(unsafe_code)]` and zero-new-dependency constraints, `jbs ui` does not install a custom POSIX `SIGINT`/`SIGTERM` signal handler. Programmatic shutdown drains only this process's in-flight tasks without cancelling work owned by another executor; abrupt `Ctrl-C`/`SIGTERM` exits immediately, and periodic dead-PID / expired-lease recovery inside running `TaskExecutor` loops automatically cleans up stranded `running` tasks.
- **Bidirectional TUI sync**: a running `jbs tui` polls `latest_task_event_id` (~500 ms) via short SQLite WAL reads and refreshes tasks plus the `NeedsConfirm` inbox when the watermark advances, so tasks and confirmation requests created in the Web UI appear automatically without manual `/tasks` refresh.
- Note: per-bot router profile overrides selected in the UI and `/new` `reset_after_task_id` display watermarks are process-local UI state (not persisted in `state.db` v6).

> Note: Task state/queue bounds mirrored with `rattle/crates/task_fsm` are verified via static parity checks and Rust tests; `rattleCompilerExecuted: false` on macOS `arm64`.
