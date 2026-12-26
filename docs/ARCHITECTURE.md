# `jeo-bot` Architecture

`jeo-bot` is a standalone, Orca-free Rust workspace mirroring `jeo-code`'s bot,
room, memory, scheduler, MCP, orchestration, and CUA security domains.

## Crate Graph

1. `jeo-bot-types` — pure data contracts (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `MemoryEntry`, `CuaRiskDecision`, `McpToolsFile`, `OrchBackendKind`).
2. `jeo-bot-policy` — 1:1 Rust mirror of `rattle/crates/*` plus CUA risk policy, SHA-256/HMAC-SHA256, constant-time comparison, and secret redaction. Zero `unsafe`.
3. `jeo-bot-store` — `BotHome` registry (`~/.jeo-bot/bots/<slug>/...` with `0700`/`0600` modes) and SQLite WAL database (`busy_timeout = 5000` before `journal_mode = WAL`) with `SAVEPOINT` helpers and FTS5 memory search.
4. `jeo-bot-ai` — lean HTTP LLM router (`ureq` + `rustls`, zero redirects, 30s timeout, key scrubbing on errors) supporting Anthropic, OpenAI/Codex-compatible, Gemini (`x-goog-api-key` header), Ollama, and deterministic offline `mock` mode.
5. `jeo-bot-mcp` — per-bot `tools.json` validation, URL/secret checks, stripped stdio child environment, JSON-RPC 2.0 NDJSON & `Content-Length` framing, and `mcp__<server>__<tool>` allowlist filtering.
6. `jeo-bot-agent` — prompt assembler (`SOUL.md` + last 200 non-empty `MEMORY.md` lines + `skills/*.md`), closing-tag fence escaping, step/repeat `LoopGuard`, and `ToolGate` (integrating `CuaRiskEvaluator`).
7. `jeo-bot-bots` — high-level orchestrator managing CRUD, `ask`, atomic WAL `room` `@mention` handoffs (`max_hops = 4`, `max_turns = 12`, `NO_REPLY`, sequence-fenced `stop`), cron/interval/once scheduler ticks (`pending_due_at`, `matched_due_at`, failure streak pause, `on_change` SHA-256 dedupe), HTTPS/loopback webhooks, and opt-in secret-redacted `import`.
8. `jeo-bot-orch` — Orca-free backend resolver (`tmux` → `headless`; `orca` strictly opt-in) and stdlib `TcpListener` loopback HTTP/JSON-RPC daemon (`/healthz`, CSPRNG bearer token, `Origin` CSRF block, bounded per-IP rate limiter).
9. `jeo-bot-cli` — `jeo-bot` binary and interactive Secretary REPL.

## Disk & Dependency Discipline

To run comfortably on constrained machines (including ~19 GiB free disk hosts),
`jeo-bot` intentionally omits `tokio`, `reqwest`, `hyper`/`axum`, and `clap`.
All networking uses blocking `ureq` (`rustls`) and `std::net::TcpListener`, and
SQLite uses `rusqlite` with `bundled` (including FTS5).
