# `jeo-bot` Architecture

`jeo-bot` is a standalone Rust workspace mirroring `jeo-code`'s bot,
room, memory, scheduler, MCP, orchestration, and CUA security domains with zero external orchestrator coupling.

## Crate Graph

1. `jeo-bot-types` — pure data contracts (`BotConfig`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `MemoryEntry`, `CuaRiskDecision`, `McpToolsFile`, `OrchBackendKind`, `ChannelConfig`, `ChannelKind`, `ChannelSummary`, `ChannelSendResult`, `ChannelListenReport`, `RouterConfig`, `RouterProfile`, `ProviderRouteEntry`, `RoutingStrategy`, `RouteDecision`, `RouterExecutionTrace`).
2. `jeo-bot-policy` — 1:1 Rust mirror of `rattle/crates/*` plus channel security policy (env-var-only validation, SSRF host pinning, Slack HMAC-SHA256 + `ct_eq`, Discord Ed25519 via `ed25519-dalek` v2, UTF-8 chunking, mention neutralization), smart router policy (zero-LLM task classifier, provider `base_url` SSRF host pinning, hop/circuit-breaker constants), CUA risk policy, and secret redaction. Zero `unsafe`.
3. `jeo-bot-store` — `BotHome` registry (`~/.jeo-bot/bots/<slug>/...` and atomic `0600` `router.json` with `0700`/`0600` modes) and SQLite WAL database (`busy_timeout = 10000` before `journal_mode = WAL`, `BEGIN IMMEDIATE` outermost write transactions with nested `SAVEPOINT` support, `PRAGMA secure_delete = ON`, schema v3 `channels` / `channel_events` / `channel_cursors` / `router_health` / `router_audit` tables, fail-closed `remove_bot` channel reference guard, and FTS5 memory search with shared Korean particle stripping).
4. `jeo-bot-ai` — lean HTTP LLM router (`ureq` + `rustls`, zero redirects, 30s timeout, key scrubbing on errors) supporting Anthropic, OpenAI/Codex-compatible, Gemini (`x-goog-api-key` header), OpenRouter, Ollama, local authenticated `claude-cli` subprocess, deterministic offline `mock` mode, and `SmartRouterProvider` (task classification, strategy ranking, circuit breaker, deadline-bounded auto-fallback up to `MAX_ROUTER_FALLBACK_HOPS = 5`).
5. `jeo-bot-mcp` — per-bot `tools.json` validation, URL/secret checks, stripped stdio child environment, JSON-RPC 2.0 NDJSON & `Content-Length` framing, and `mcp__<server>__<tool>` allowlist filtering.
6. `jeo-bot-agent` — `jeo-skills`-inspired prompt assembler ordered strictly from static to dynamic (`<bot-persona>` → bounded tombstone-filtered Core `MEMORY.md` → top-K routed Tier-1 `SKILL.toon` skills with abstention & optional read-only `--skills-dir` → deduped/tombstone-checked FTS5 Recall hits → `<group-room>` bounded by both `16` messages and `16384` chars in `<room-message>` tags), closing-tag fence escaping, `PromptBudgetStats` telemetry (SQL-backed `room_messages_omitted`), step/repeat `LoopGuard`, and `ToolGate` (integrating `CuaRiskEvaluator`).
7. `jeo-bot-bots` — high-level orchestrator managing CRUD, `ask` (with Recall FTS5 + `PromptBudgetStats` + `router_trace`), atomic WAL `room` `@mention` handoffs (`max_hops = 4`, `max_turns = 12`, `NO_REPLY`, sequence-fenced `stop`), Discord & Slack outbound senders, local polling bridge (`channel listen`), smart router setup detection & management helpers, 3-tier memory (`memory stats` / atomic `memory compact`), cron/interval/once scheduler ticks (`DeliveryMode::Discord` / `DeliveryMode::Slack`), SSRF-pinned webhooks, and opt-in secret-redacted `import`.
8. `jeo-bot-orch` — standalone native backend resolver (`tmux` → `headless`) and stdlib `TcpListener` loopback HTTP/JSON-RPC daemon (`/healthz`, CSPRNG bearer token, `Origin` CSRF block, bounded per-IP rate limiter), signed Discord/Slack HTTP ingress routes (`POST /v1/channels/slack/events`, `POST /v1/channels/discord/interactions`), and OpenAI/Anthropic compatible proxy (`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`). See [`docs/CHANNELS.md`](./CHANNELS.md), [`docs/CHANNELS.ko.md`](./CHANNELS.ko.md), [`docs/ROUTER.md`](./ROUTER.md), and [`docs/ROUTER.ko.md`](./ROUTER.ko.md).
9. `jeo-bot-cli` — `jeo-bot` binary (including `setup`, `router init|show|add|remove|test|status|reset-health`, and `channel add|list|show|remove|test|send|listen`) and interactive Secretary REPL.

## Disk & Dependency Discipline

To run comfortably on constrained machines (including ~19 GiB free disk hosts),
`jeo-bot` intentionally omits `tokio`, `reqwest`, `hyper`/`axum`, and `clap`.
All networking uses blocking `ureq` (`rustls`) and `std::net::TcpListener`, and
SQLite uses `rusqlite` with `bundled` (including FTS5).
