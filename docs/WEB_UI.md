# `jeo-bot` Embedded Web UI Guide

`jeo-bot ui` serves a zero-build, loopback-only web dashboard embedded directly inside the `jeo-bot` binary (`include_str!`, no external CDN, no external fonts, no Node build step). It shares the same SQLite WAL `state.db` (`SCHEMA_VERSION = 5`, preserving all Stage 1 v4 task tables; isolated from `kg.db` v1) as `jeo-bot tui` and `jeo-bot tasks`.

## Quick Start

```bash
# Default loopback bind (127.0.0.1:4789) with CSPRNG startup token
jeo-bot ui

# Pin an existing bot and use an explicit token env var
jeo-bot ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# Offline dry-run mode or read-only dashboard without TaskExecutor
jeo-bot ui --dry-run
jeo-bot ui --no-executor

# Also available on the daemon/proxy without starting a background TaskExecutor
jeo-bot serve --ui
```

CLI signature:

```bash
jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- Passing an unknown explicit `--bot <slug>` fails cleanly before binding the socket or starting `TaskExecutor` (matching Stage 1 N1).
- Default bind is `127.0.0.1:4789`. Non-loopback binds are refused fail-closed unless **both** `--allow-non-loopback` **and** an explicit token (`>= 32` characters via `--token-env <VAR>`) are provided.
- Non-loopback binds transmit bearer tokens and the `jeo_ui_session` cookie (no `Secure` flag over local HTTP) in plaintext unless placed behind a TLS reverse proxy, and enforce exact literal `Host`/`Origin` matching fail-closed.
- `jeo-bot serve --ui` mounts the same embedded dashboard on `serve` without starting a background `TaskExecutor`, reusing the same token validation rules (`>= 16` chars loopback / `>= 32` chars non-loopback, no whitespace/control chars).

## Security Model

| Layer | Enforcement |
|---|---|
| Connection budgets | Dedicated `MAX_SSE_CONNS = 16` budget, separate from `MAX_CONNS = 32` and `MAX_PROXY_CONNS = 16`, released via RAII drop guard on disconnect, error, or panic. |
| Host, Origin & CSRF | Strict `Host` validation (DNS-rebinding protection), exact loopback `Origin` (`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`), and `Sec-Fetch-Site` CSRF guard on all `/api/ui/*` and SSE routes. External `Origin` returns HTTP `403`. Zero wildcard `*` CORS (no `Access-Control-Allow-Origin` header). |
| Auth & session cookie | CSPRNG token (`getrandom`) printed once on startup or read from `--token-env <VAR>` (never persisted to disk or SQLite; compared in constant time). Accepts `Authorization: Bearer <token>` (invalid `Authorization` fails closed without falling back to cookie) or the `jeo_ui_session` cookie (`HttpOnly; SameSite=Strict; Path=/`) issued by `POST /api/ui/auth` so browser `EventSource` authenticates without URL tokens. Query-string `token`, `auth`, `api_key`, `api-key`, `x-api-key`, `apikey`, `access_token`, `authorization`, `bearer`, `jeo_ui_session`, `session`, and `key` are rejected with HTTP `400`. |
| Response headers | Applied to static, UI API, UI error, and SSE responses: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (Malformed transport-level requests rejected before UI routing return minimal JSON errors.) |
| Asset & payload safety | Embedded assets via `include_str!` (no external CDN/fonts/Node build), `textContent`-only DOM updates (zero `innerHTML`), ANSI / C1 / invisible & zero-width / BiDi (`is_invisible_or_bidi_char`) / OSC 52 stripping **before** `redact_secrets`, newline-split secret and active UI token redaction across REST and SSE, and rejection of active UI tokens before persisting config/task fields into `bot.json` or `state.db`. |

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
| `POST /api/ui/tasks/<id>/confirm` | Executes an atomic `BEGIN IMMEDIATE` confirmation choice for a `NeedsConfirm` task. |
| `POST /api/ui/tasks/<id>/cancel` | Cancels a non-terminal task. |
| `POST /api/ui/bots/<slug>/config` | Updates model/provider and `ThinkingLevel` (enforces N1 router rejection and maps `#[serde(alias = "xhigh")]` to `max`). |
| `POST /api/ui/bots/<slug>/reset-chat` | Advances the process-local UI display watermark (`/new` thread cutoff; `state.db` v5 schema remains untouched). |

## SSE Live Stream

`GET /api/ui/events` streams server-sent events with automatic exponential-backoff reconnection in the browser:

- Event types: `snapshot`, `task_update`, `needs_confirm`, `bot_update`, `ping`.
- Uses short SQLite WAL reads only (never holds an open read transaction while streaming).
- Performs non-blocking disconnect detection so closed tabs promptly release their `MAX_SSE_CONNS` slot.

## Live Sync with `jeo-bot tui` & `state.db` v5

`jeo-bot ui` and `jeo-bot tui` share SQLite WAL `state.db` at `SCHEMA_VERSION = 5` (preserving all Stage 1 v4 `tasks`/`task_events`/`options_json` columns; isolated from `kg.db` v1) for live cross-surface visibility and execution:

- **N1 (`only_dry_run` isolation)**: a `--dry-run` executor claims only tasks persisted with `--dry-run`, leaving live queued tasks untouched in `queued`.
- **M2 (atomic claim + lease)**: task claims and leases are acquired atomically inside SQLite `BEGIN IMMEDIATE` transactions.
- **N6 (scoped shutdown & periodic stale-task recovery)**: under `#![forbid(unsafe_code)]` and zero-new-dependency constraints, `jeo-bot ui` does not install a custom POSIX `SIGINT`/`SIGTERM` signal handler. Programmatic shutdown drains only this process's in-flight tasks without cancelling work owned by another executor; abrupt `Ctrl-C`/`SIGTERM` exits immediately, and periodic dead-PID / expired-lease recovery inside running `TaskExecutor` loops automatically cleans up stranded `running` tasks.
- **Bidirectional TUI sync**: a running `jeo-bot tui` polls `latest_task_event_id` (~500 ms) via short SQLite WAL reads and refreshes tasks plus the `NeedsConfirm` inbox when the watermark advances, so tasks and confirmation requests created in the Web UI appear automatically without manual `/tasks` refresh.
- Note: per-bot router profile overrides selected in the UI and `/new` `reset_after_task_id` display watermarks are process-local UI state (not persisted in `state.db` v5).

> Note: Task state/queue bounds mirrored with `rattle/crates/task_fsm` are verified via static parity checks and Rust tests; `rattleCompilerExecuted: false` on macOS `arm64`.
