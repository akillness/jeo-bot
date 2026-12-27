# `jeo-bot` Embedded Web UI Guide

`jeo-bot ui` serves a zero-build, loopback-only web dashboard embedded directly inside the `jeo-bot` binary (`include_str!`, no external CDN, no external fonts, no Node build step). It shares the same SQLite WAL `state.db` (`SCHEMA_VERSION = 5`, preserving all Stage 1 v4 task tables; isolated from `kg.db` v1) as `jeo-bot tui` and `jeo-bot tasks`.

> **Version note (`main` vs published `v0.3.0`)**: `ui`, `serve --ui`, `tui`, `tasks`, `evolve`, `mcp call`, `--thinking`, and `--plain` are on `main` (build from source with Cargo) and are **not** included in the published `v0.3.0` Bun/npm package or prebuilt binaries. Until the next release bump, `main` still prints `jeo-bot v0.3.0` on `--version`.

## Quick Start

```bash
# Default loopback bind (127.0.0.1:4789) with CSPRNG startup token
jeo-bot ui

# Pin an existing bot and use an explicit token env var
jeo-bot ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# Offline dry-run mode or read-only dashboard without TaskExecutor
jeo-bot ui --dry-run
jeo-bot ui --no-executor

# Also available on the daemon/proxy (default 127.0.0.1:7878) without starting a background TaskExecutor
jeo-bot serve --ui
```

CLI signature:

```bash
jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- Passing an unknown explicit `--bot <slug>` fails cleanly before binding the socket or starting `TaskExecutor` (matching Stage 1 N1).
- Default bind is `127.0.0.1:4789`. Non-loopback binds are refused fail-closed unless **both** `--allow-non-loopback` **and** an explicit token (`>= 32` characters via `--token-env <VAR>`) are provided.
- Non-loopback binds transmit bearer tokens and the `jeo_ui_session` cookie (no `Secure` flag over local HTTP) in plaintext unless placed behind a TLS reverse proxy, and enforce exact literal `Host`/`Origin` matching fail-closed.
- `jeo-bot serve --ui` mounts the same embedded dashboard on `serve` (default `http://127.0.0.1:7878/`, vs `http://127.0.0.1:4789/` for standalone `jeo-bot ui`) without starting a background `TaskExecutor`, reusing the same token validation rules (`>= 16` chars loopback / `>= 32` chars non-loopback, no whitespace/control chars).

## Screenshots

Captured from the real running `jeo-bot ui` server using synthetic multi-bot data in an isolated temporary home (no secrets, real tokens, or personal paths).

![jeo-bot Web UI desktop overview in dark mode](./assets/ui-overview-dark.png)

*Desktop Overview (`1440×900`, dark, EN): multi-bot queue, `NeedsConfirm` approval banner, `ThinkingLevel` / mode selectors, Conversation Thread, live SSE status, and Task Detail.*

![jeo-bot Web UI Self-Evolving tab in dark mode](./assets/ui-self-evolving-dark.png)

*Self-Evolving Tab (`1440×900`, dark, EN): Skill HITL approvals (`D3`/`rubric`/`PASS`), Ontology Drift & ring-16 snapshots, JEV Routing Trace & RTK savings, and disabled-by-default CUA gate.*

![jeo-bot Web UI Self-Evolving tab in Korean light mode](./assets/ui-self-evolving-ko-light.png)

*Self-Evolving Tab (`1440×900`, light, KO): full Korean localization and light theme across all four control-plane cards.*

<p align="center">
  <img src="./assets/ui-mobile-ko.png" alt="jeo-bot Web UI responsive mobile Korean dark mode" width="320" />
</p>

*Mobile Responsive View (`390×844` @2x, dark, KO): zero horizontal overflow with touch-ready queue filters and `NeedsConfirm` approvals.*

## Security Model

| Layer | Enforcement |
|---|---|
| Connection budgets | Dedicated `MAX_SSE_CONNS = 16` budget, separate from `MAX_CONNS = 32` and `MAX_PROXY_CONNS = 16`, released via RAII drop guard on disconnect, error, or panic. |
| Host, Origin & CSRF | Strict `Host` validation (DNS-rebinding protection), exact loopback `Origin` (`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`), `Sec-Fetch-Site` check, and constant-time per-session `X-Jeo-Csrf-Token` header verification on every mutating `POST /api/ui/*` route (except `POST /api/ui/auth`). External/lookalike/wrong-port `Origin` and missing/mismatched CSRF return HTTP `403`. Mutating routes reject `GET` with HTTP `405`. Zero wildcard `*` CORS. |
| Auth & session cookie | CSPRNG token (`getrandom`) printed once on startup or read from `--token-env <VAR>` (never persisted to disk or SQLite; compared in constant time). Accepts `Authorization: Bearer <token>` (invalid `Authorization` fails closed without falling back to cookie) or the `jeo_ui_session` cookie (`HttpOnly; SameSite=Strict; Path=/`) issued by `POST /api/ui/auth` so browser `EventSource` authenticates without URL tokens. Query-string `token`, `auth`, `api_key`, `api-key`, `x-api-key`, `apikey`, `access_token`, `authorization`, `bearer`, `jeo_ui_session`, `session`, and `key` are rejected with HTTP `400`. |
| Response headers | Applied to static, UI API, UI error, and SSE responses: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (Malformed transport-level requests rejected before UI routing return minimal JSON errors.) |
| Asset & payload safety | Embedded assets via `include_str!` (no external CDN/fonts/Node build), `textContent`-only DOM updates (zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/inline JS), ANSI / C1 / invisible & zero-width / BiDi (`is_invisible_or_bidi_char`) / OSC 52 stripping **before** `redact_secrets` (plus `redact_secrets_and_pii` on all Phase C evolve REST/SSE payloads while preserving exact 64-hex hash fields unless matching the active token), newline-split secret and active UI token redaction across REST and SSE, and rejection of active UI tokens before persisting config/task fields into `bot.json` or `state.db`. |

## REST API

All `/api/ui/*` routes enforce Host/Origin/CSRF checks and authentication (except initial token exchange via `POST /api/ui/auth`).

| Endpoint | Purpose |
|---|---|
| `POST /api/ui/auth` | Exchanges the startup/`--token-env` token for an `HttpOnly; SameSite=Strict; Path=/` `jeo_ui_session` cookie. |
| `POST /api/ui/logout` | Clears the `jeo_ui_session` cookie / session. |
| `GET /api/ui/state` | Current dashboard snapshot (active bots, defaults, queue summary, runtime flags). |
| `GET /api/ui/tasks` | Lists tasks with optional `?bot=<slug>&state=<state>&limit=<n>` filters. |
| `GET /api/ui/tasks/<id>` | Fetches task detail and correlated event history. |
| `POST /api/ui/tasks` | Enqueues a new task; honors `MAX_TASK_QUEUE_DEPTH = 64`, dry-run floor, N1 router rejection, and confirmation risk gate. |
| `POST /api/ui/tasks/<id>/confirm` | Executes an atomic `BEGIN IMMEDIATE` confirmation choice (`choice_index` is 0-based, matching UI `[0]`-based labels; CLI `tasks confirm` and TUI `/confirm` are 1-based). |
| `POST /api/ui/tasks/<id>/cancel` | Cancels a non-terminal task. |
| `POST /api/ui/bots/<slug>/config` | Updates model/provider and `ThinkingLevel` (enforces N1 router rejection and maps `#[serde(alias = "xhigh")]` to `max`). |
| `POST /api/ui/bots/<slug>/reset-chat` | Advances the process-local UI display watermark (`/new` thread cutoff; `state.db` v5 schema remains untouched). Requires `X-Jeo-Csrf-Token`. |
| `GET /api/ui/evolve/overview` | Aggregated Phase C Self-Evolving snapshot (JEV routing trace, bulkhead/circuit-breakers, RTK savings, idle P2 eval, ontology drift & ring-16 snapshots, `kg.db` vs `256 MiB`, `NeedsConfirm`/quarantined skills, CUA gate). Optional `?bot=<slug>`. |
| `GET /api/ui/evolve/jev` | JEV routing decisions, bulkhead/breaker state, `Receipt v2` audit entries, RTK compression summary, and idle-only P2 eval counters. |
| `GET /api/ui/evolve/ontology` | Ontology type/predicate/entity/edge counts, drift ratio, `drift_halted` status, invariant violations, `kg.db` size vs `256 MiB`, and ring-16 snapshots. |
| `GET /api/ui/evolve/skills` | Pending `NeedsConfirm` promotion/retirement cards (`content_sha256`, lint findings, eval metrics, grace days) and `.quarantine/` entries. |
| `GET /api/ui/evolve/cua` | Gated CUA opt-in state (`enabled = false` default), `Receipt v2` coverage (`null` when `evaluated_count = 0`), recent receipts, and denial log. Optional `?bot=<slug>&limit=<n>`. |
| `POST /api/ui/evolve/ontology/rollback` | CSRF-protected atomic ontology snapshot rollback (`{bot?, version}` with `version > 0`; `GET` returns `405`). Emits SSE `evolve_update`. |
| `POST /api/ui/evolve/skills/decision` | CSRF-protected HITL skill decision (`approve\|reject\|defer`). Requires `owner_confirmed: true` and matching `expected_content_sha256`; routed through `jeo-bot-policy::skill_lifecycle_fsm` and `jeo-bot-kg`. Emits SSE `evolve_update`. |
| `POST /api/ui/evolve/skills/restore` | CSRF-protected `.quarantine/` restore requiring `owner_confirmed: true` and matching `expected_content_sha256`. Emits SSE `evolve_update`. |

All mutating `POST /api/ui/*` routes except `POST /api/ui/auth` require the per-session `X-Jeo-Csrf-Token` header returned by `POST /api/ui/auth` and `GET /api/ui/state` (kept only in JS memory, never in browser storage).

## SSE Live Stream

`GET /api/ui/events` (optional validated `?bot=<slug>` query scoping `snapshot.evolve` and `evolve_update` to the selected bot; invalid slug returns `400`, unknown bot returns `404`) streams server-sent events with automatic exponential-backoff reconnection in the browser:

- Event types: `snapshot` (includes `evolve`), `task_update`, `needs_confirm`, `bot_update`, `evolve_update` (includes `bot`), `ping`.
- Switching bots in the SPA closes the prior `EventSource`, reconnects `/api/ui/events?bot=<slug>`, and ignores any `evolve_update` whose `payload.bot !== state.selectedBot`.
- Uses short SQLite WAL reads only (`state.db` and `kg.db` handles are dropped strictly before writing frames or sleeping).
- Checks session validity before every emitted frame (including `evolve_update`) so logout immediately closes active cookie SSE streams.
- Performs non-blocking disconnect detection so closed tabs promptly release their `MAX_SSE_CONNS` slot.

## Self-Evolving Tab (EN/KO, Dark/Light)

The embedded `Self-Evolving` tab renders 4 `textContent`-only bilingual cards with full dark/light theme support:
1. **Skill HITL Approvals**: `NeedsConfirm` promotion/retirement cards with explicit `owner_confirmed` checkbox (keyed by `decision:<bot>:<skill>:<content_sha256>` / `restore:<bot>:<batch>:<content_sha256>` so hash changes reset confirmation), `content_sha256` & on-disk hash mismatch warning, lint findings, eval metrics (`d3_stage2_preserved_bps`, `rubric_score_bps`, `comparative_delta_bps`, `passed`, `jev_receipt_sha256`), quarantine grace days, Approve/Reject/Defer buttons, and `.quarantine/` Restore cards.
2. **Ontology Drift & Snapshots**: `drift_halted` alert banner, counts, `kg.db` usage bar vs `256 MiB` (`max_page_count = 65536`), violations, and ring-16 snapshots with CSRF POST Rollback buttons.
3. **JEV Routing Trace & RTK**: runtime mode, bulkhead & per-backend circuit-breaker state (`closed`/`open`/`half_open` + failure count), idle-only P2 eval counters (`ok`, `yield`, `def`), RTK bytes/tokens saved, recent routing decisions (`op`, `lane`, `backend`, `verdict`), and `Receipt v2` entries.
4. **Browser / CUA Gate**: disabled-by-default opt-in status for live-wired policy/gate evaluation (`jeo-bot evolve cua-eval` & `/rpc` `cua.evaluate`; no external OS GUI driver is shipped), honest `Receipt v2` coverage (`0/0 (n/a)` when unevaluated), allowed/denied/`needs_confirm` counters, and recent denial log.

## Live Sync with `jeo-bot tui` & `state.db` v5

`jeo-bot ui` and `jeo-bot tui` share SQLite WAL `state.db` at `SCHEMA_VERSION = 5` (preserving all Stage 1 v4 `tasks`/`task_events`/`options_json` columns; isolated from `kg.db` v1) for live cross-surface visibility and execution:

- **N1 (`only_dry_run` isolation)**: a `--dry-run` executor claims only tasks persisted with `--dry-run`, leaving live queued tasks untouched in `queued`.
- **M2 (atomic claim + lease)**: task claims and leases are acquired atomically inside SQLite `BEGIN IMMEDIATE` transactions.
- **N6 (scoped shutdown & periodic stale-task recovery)**: under `#![forbid(unsafe_code)]` and zero-new-dependency constraints, `jeo-bot ui` does not install a custom POSIX `SIGINT`/`SIGTERM` signal handler. Programmatic shutdown drains only this process's in-flight tasks without cancelling work owned by another executor; abrupt `Ctrl-C`/`SIGTERM` exits immediately, and periodic dead-PID / expired-lease recovery inside running `TaskExecutor` loops automatically cleans up stranded `running` tasks.
- **Bidirectional TUI sync**: a running `jeo-bot tui` polls `latest_task_event_id` (~500 ms) via short SQLite WAL reads and refreshes tasks plus the `NeedsConfirm` inbox when the watermark advances, so tasks and confirmation requests created in the Web UI appear automatically without manual `/tasks` refresh.
- Note: per-bot router profile overrides selected in the UI and `/new` `reset_after_task_id` display watermarks are process-local UI state (not persisted in `state.db` v5).

> Note: Task state/queue bounds mirrored with `rattle/crates/task_fsm` are verified via static parity checks and Rust tests; `rattleCompilerExecuted: false` on macOS `arm64`.
