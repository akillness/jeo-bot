# Self-Evolving Architecture (Phase B)

> **Formal Verification Honesty**: `rattleCompilerExecuted: false`. Static parity between `rattle/crates/*` and `crates/jeo-bot-policy` is checked by `node scripts/check-rattle-parity.mjs`, while formal `rattle`/`antt` compilation requires x86-64 Linux + Bazel.

## Storage Isolation (`state.db` v5 + `kg.db` v1)

- `~/.jeo-bot/state.db` (`user_version = 5`) preserves all Stage 1 v4 tables (`tasks`, `task_events`, `options_json`) and adds `bot_leases.lease_epoch`, `state_meta.pending_wal_scrub`, `bot_audit_events.task_id`, and `tasks.kg_episode_id`.
- `~/.jeo-bot/kg.db` (`user_version = 1`) is physically isolated with strict pragma ordering (`busy_timeout = 10000` before `journal_mode = WAL`, `synchronous = NORMAL`, `foreign_keys = ON`, `secure_delete = ON`, `auto_vacuum = INCREMENTAL`, `wal_autocheckpoint = 1000`, `journal_size_limit = 8388608`, `max_page_count = 65536` / 256 MiB hard cap).
- All FTS5 indexes (`kg_fts`, `episodic_fts`, `code_chunks_fts`, `skill_catalog_fts`) are synchronized exclusively by SQLite triggers (`AFTER INSERT/UPDATE/DELETE`) with zero direct `DELETE FROM <fts>` statements in Rust.
- `jeo-bot-kg` depends only on `rusqlite` (bundled) and has zero `ureq` dependency; embedding and reranking are injected via `EmbeddingProvider` and `RerankClient` traits.

## Optional Local Daemon Assumptions

All network calls are disabled by default (`~/.jeo-bot/jev.json`, `mode: "off"`) and degrade cleanly offline:
- `qev-gateway`: `http://127.0.0.1:8017/v1/systemone` (`--concurrency 1`, guarded by single-flight priority bulkhead)
- `bge-m3-embed`: `http://127.0.0.1:18018/v1/embeddings` (`-np 2` semaphore, head-65%/tail-35% compression, HTTP 400 single half-budget retry)
- `bge-reranker-v2-m3`: `http://127.0.0.1:18019/v1/rerank` (logit sigmoid calibration + deterministic negative-polarity filter)
- Optional `open-ontologies` MCP bridge: disabled by default; returns `McpError::Unavailable` when unconfigured.

## CLI (`jeo-bot evolve`)

- `jeo-bot evolve kg stats [--bot <slug>] [--json]`
- `jeo-bot evolve kg search <bot> <query> [--json]`
- `jeo-bot evolve kg ontology <bot> [--json]`
- `jeo-bot evolve kg rollback <bot> --version <n> [--json]`
- `jeo-bot evolve kg export-turtle <bot>`
- `jeo-bot evolve skill list [--bot <slug>] [--json]`
- `jeo-bot evolve skill quarantine <bot> <skill> [--reason <text>] [--json]`
- `jeo-bot evolve skill restore <bot> --batch <id> [--json]`
- `jeo-bot evolve skill approve <bot> <skill> --confirm-owner [--json]`
- `jeo-bot evolve skill retire <bot> <skill> --confirm-owner --quarantine-days <n> [--json]`
- `jeo-bot evolve jev status [--json]`
- `jeo-bot evolve jev shadow-report [--json]`
- `jeo-bot evolve code index <bot> [--json]`
- `jeo-bot evolve code search <bot> <query> [--limit <n>] [--json]`

`skill approve` and `skill retire` fail closed without explicit `--confirm-owner`.
