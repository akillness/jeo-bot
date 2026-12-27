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

## Wired Runtime vs Library-Ready APIs (Honest Status)

**Wired in shipped CLI / runtime today:**
- `memory add` mirrors facts into `kg.db` (`kg_episodes`, `kg_entities`, `kg_vectors` with `hash-ngram-v1`).
- `ask` runs `drain_pending_kg_forgets` (best-effort), 6-stage KG hybrid retrieval (without conflating `state.db` memory IDs with KG entity IDs), lazily registers loaded local skills for `SkillOutcomeHook` telemetry, records `EpisodicTurnHook` (`kg.db` `episodic_turns`, tombstone-checked and bot-scoped), and records `kg_episodes` (`ModelInferred`).
- `memory compact` triggers `AutoCompactMemoryHook` (`PostCompact`).
- `memory forget` is fail-closed with a durable `pending_kg_forget:*` marker in `state.db` `state_meta`: it scrubs `kg.db` (strictly bot-scoped, exact matching without LIKE wildcard bugs, including ontology types/predicates/snapshots, `tool_output_recall.cmd`, `kg_episodes.source_ref`, and `.quarantine/` files) BEFORE removing `state.db` rows, and propagates errors on lock/IO failure.
- `JevRuntimeMode::Shadow` logs comparisons into `jev_shadow_log` only and NEVER alters routing, thinking level, tool gates, or `evaluate-run` retry behavior.
- Thinking precedence preserves `session > bot > global` (`--thinking max` overrides bot `low`); bot `thinking` caps automatic / JEV-selected thinking levels only.
- Corrupt `jev.json` surfaces an error in `ask`, `complete_chat` (router path), and `authorize_tool_guarded` instead of silently degrading to `off`.
- `jeo-bot evolve kg|skill|jev|code` commands validate bot existence; `skill approve` verifies live on-disk `content_sha256` (fail-closed if missing); `skill retire` computes quarantine days strictly from DB `quarantined_at`.

**Library-ready (Phase C follow-ups — no automatic runtime caller yet):**
- Automatic `tool_output_recall` capture during live tool execution (library API `put_tool_output_recall` is tested and ready).
- Automated skill drafting, sandboxed evaluation, and promotion-proposal pipeline (`skill_eval_runs` / `Drafted -> NeedsConfirm`).
- Automatic external `open-ontologies` MCP bridge invocation (adapter is implemented and disabled by default).

## CLI (`jeo-bot evolve`)

- `jeo-bot evolve kg stats [--bot <slug>] [--json]`
- `jeo-bot evolve kg search <bot> <query> [--budget <chars>] [--json]`
- `jeo-bot evolve kg ontology <bot> [--json]`
- `jeo-bot evolve kg rollback <bot> --version <n> [--json]`
- `jeo-bot evolve kg export-turtle <bot>`
- `jeo-bot evolve skill list [--bot <slug>] [--json]`
- `jeo-bot evolve skill quarantine <bot> <skill> [--reason <text>] [--json]`
- `jeo-bot evolve skill restore <bot> --batch <id> [--json]`
- `jeo-bot evolve skill approve <bot> <skill> --confirm-owner [--json]`
- `jeo-bot evolve skill retire <bot> <skill> --confirm-owner [--json]`
- `jeo-bot evolve jev status [--json]`
- `jeo-bot evolve jev shadow-report [--json]`
- `jeo-bot evolve code index <bot> [--json]`
- `jeo-bot evolve code search <bot> <query> [--limit <n>] [--json]`

`skill approve` and `skill retire` fail closed without explicit `--confirm-owner`.
