# `jeo-bot` Architecture

`jeo-bot` is a standalone Rust workspace mirroring `jeo-code`'s bot,
room, memory, scheduler, MCP, orchestration, and CUA security domains with zero external orchestrator coupling.

## Crate Graph (11 Crates)

1. `jeo-bot-types` — pure data contracts (`BotConfig`, `AccessMode`, `ThinkingLevel` (`auto|off|low|medium|high|max`), `ExecutionMode` (`router:<profile>` vs `pinned:<provider>/<model>`), `RoomState`, `ScheduleRule`, `AuditEvent`, `MemoryEntry`, `CuaRiskDecision`, `McpToolsFile`, `OrchBackendKind`, `ChannelConfig`, `ChannelKind`, `ChannelSummary`, `ChannelSendResult`, `ChannelListenReport`, `RouterConfig` (incl. `default_thinking`), `RouterProfile`, `ProviderRouteEntry`, `RoutingStrategy`, `RouteDecision`, `RouterExecutionTrace`, `TaskState`, `TaskRecord`, `TaskEventRecord`, `TaskCounts`, `TaskProgressSignal`, `TaskActivityEvent`, `JevConfigFile`, `JevRuntimeMode`, `EmbeddingProvider`, `RerankClient`, and `PromptBudgetStats` incl. `kg_hits`).
2. `jeo-bot-policy` — 1:1 Rust mirror of `rattle/crates/*` (incl. `task_fsm` and `skill_lifecycle_fsm` with `MAX_CONCURRENT_TASKS = 4`, `MIN_QUARANTINE_GRACE_DAYS = 14`, `MAX_ONTOLOGY_CLASSES = 512`, `MAX_ONTOLOGY_PREDICATES = 128`, `MAX_ONTOLOGY_DEPTH = 8`) plus channel security policy, smart router policy, JEV URL pinning & receipt v2 hashing, CUA risk policy, and `redact_secrets_and_pii`. Zero `unsafe`.
3. `jeo-bot-jev` — blocking `ureq` JEV (System-1) decision client (`qev-gateway:8017` single-flight priority bulkhead), hysteresis circuit breaker, L1 LRU cache, `LocalBgeM3Http` (`:18018`, `-np 2` semaphore, head-65%/tail-35% compression, HTTP 400 single retry, pre-redaction), `LocalBgeRerankerClient` (`:18019`, logit sigmoid + negative polarity filter), `OutputCompressor`, and `route-model` / `evaluate-run` / `gate-tool` / `decide-action` ops. Zero SQLite dependency.
4. `jeo-bot-kg` — isolated `~/.jeo-bot/kg.db` WAL `v1` engine (`rusqlite` bundled ONLY, zero `ureq`, `max_page_count = 65536` / 256 MiB hard cap, `journal_size_limit = 8 MiB`, `secure_delete = ON`, `auto_vacuum = INCREMENTAL`, 80% LRU eviction of low-confidence `model_inferred` rows): bi-temporal KG, trigger-only FTS5 (`kg_fts`, `episodic_fts`, `code_chunks_fts`, `skill_catalog_fts`), `int8_sym` quantized vectors + `OfflineDeterministicHash` (`256`-d), 6-stage RRF hybrid retrieval, continuous ontology engine (3-color DFS cycles/depth, Horn 4-valued conservative check, drift halt, ring-16 snapshots, rollback, Turtle export), `LocalCodeIndex` (`semble`-style chunker + RRF + boosts/penalties/saturation), skill telemetry/ledger (14-day fixed-point decay, `quality_failed` vs `infra_failed`), atomic `.quarantine/` with `0600` write-ahead manifest, L2 `jev_cache`, `jev_shadow_log`, `tool_output_recall`, and fenced `kg_leases`.
5. `jeo-bot-store` — `BotHome` registry (`~/.jeo-bot/bots/<slug>/...`, `router.json`, `jev.json`, `kg.db` path) and SQLite WAL `state.db` schema v5 (`bot_leases.lease_epoch`, `state_meta.pending_wal_scrub`, `bot_audit_events.task_id`, `tasks.kg_episode_id`, preserving all Stage 1 v4 `tasks`/`task_events`/`options_json`), startup stale-`Running` recovery, and FTS5 memory search.
6. `jeo-bot-ai` — lean HTTP LLM router (`ureq` + `rustls`, zero redirects) with `SmartRouterProvider` supporting optional `JevRouter` (`route-model` when `--profile` is omitted) and `ThinkingLevel` capping alongside circuit breaker and deadline-bounded fallback.
7. `jeo-bot-mcp` — per-bot `tools.json` validation, SSRF host/IP/`::ffff:` blocking, stripped stdio env, JSON-RPC 2.0 stdio and HTTP `tools/list` + `tools/call` with `method`-absent reply matching, timeouts, schema SHA-256 rug-pull pinning, and optional disabled-by-default `OpenOntologiesBridge` (`onto_lint`, `onto_shacl`, `onto_dl_check`, `onto_conservative_check`, `onto_drift`, `onto_rollback`).
8. `jeo-bot-agent` — static-to-dynamic prompt assembler (`<bot-persona>` → `<bot-memory tier="core">` → `<bot-skills>` → `<bot-memory tier="kg">` → `<bot-memory tier="recall">` → `<group-room>`), `Bm25SkillRouter`, `TurnRuntimeGuard` (`LoopGuard` + `ToolGate` with optional JEV gating after hard checks), `HookPipeline` (`EpisodicTurnHook`, `SkillOutcomeHook`, `AutoCompactMemoryHook`), and workspace code search helper.
9. `jeo-bot-bots` — high-level orchestrator wiring `TurnRuntimeGuard`, 6-stage KG hybrid retrieval, `HookPipeline`, cross-tier `memory_forget` (fenced lease + `state.db` + `.forgotten.json` + `MEMORY.md` + `memory/*.md` + `kg.db` + derived Draft skill quarantine), `TaskExecutor` with optional `evaluate-run` + bounded 1-step `ThinkingLevel` escalation, rooms, channels, and scheduler.
10. `jeo-bot-orch` — standalone native backend resolver and stdlib `TcpListener` loopback daemon (isolated from Phase B changes).
11. `jeo-bot-cli` — `jeo-bot` binary with `ratatui` TUI, REPL fallback, `tasks`, `setup`, `router`, `channel`, and `evolve kg|skill|jev|code` subcommands (HITL `--confirm-owner` required for `skill approve` and `skill retire`).

See [`docs/SELF_EVOLVING.md`](./SELF_EVOLVING.md) and [`docs/SELF_EVOLVING.ko.md`](./SELF_EVOLVING.ko.md) for Phase B runtime configuration, security invariants, and `rattleCompilerExecuted: false` status.

## Disk & Dependency Discipline

To run comfortably on constrained machines (including ~19 GiB free disk hosts),
`jeo-bot` intentionally omits `tokio`, `reqwest`, `hyper`/`axum`, and `clap`.
All networking uses blocking `ureq` (`rustls`) and `std::net::TcpListener`,
SQLite uses `rusqlite` with `bundled` (including FTS5), and the TUI uses only
`ratatui 0.29` + `crossterm 0.28.1` with `std::thread` + `std::sync::mpsc`
(pinned to MSRV `1.87.0`).
