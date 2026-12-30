# Self-Evolving Architecture

> **Formal Verification Honesty**: `rattleCompilerExecuted: false`. Static parity between `rattle/crates/*` and `crates/jeo-bot-policy` is checked by `node scripts/check-rattle-parity.mjs`, while formal `rattle`/`antt` compilation requires x86-64 Linux + Bazel.

## Storage Isolation (`state.db` v10 + `kg.db` v1)

- `~/.jeo-bot/state.db` (`user_version = 10`) stores tasks and queue events (`tasks`, `task_events`, `options_json`) alongside `bot_leases.lease_epoch`, `state_meta.pending_wal_scrub`, `bot_audit_events.task_id`, `tasks.kg_episode_id`, chat sessions, team runs and paired devices. Older databases are upgraded when JeoBts opens them. See [Architecture](./ARCHITECTURE.md) for the team tables.
- `~/.jeo-bot/kg.db` (`user_version = 1`) is physically isolated with strict pragma ordering (`busy_timeout = 10000` before `journal_mode = WAL`, `synchronous = NORMAL`, `foreign_keys = ON`, `secure_delete = ON`, `auto_vacuum = INCREMENTAL`, `wal_autocheckpoint = 1000`, `journal_size_limit = 8388608`, `max_page_count = 65536` / 256 MiB hard cap).
- All FTS5 indexes (`kg_fts`, `episodic_fts`, `code_chunks_fts`, `skill_catalog_fts`) are synchronized exclusively by SQLite triggers (`AFTER INSERT/UPDATE/DELETE`) with zero direct `DELETE FROM <fts>` statements in Rust.
- `jeo-bot-kg` depends only on `rusqlite` (bundled) and has zero `ureq` dependency; embedding and reranking are injected via `EmbeddingProvider` and `RerankClient` traits.

## Optional Local Daemon Assumptions

The model router, tool gates and retrieval make no JEV calls by default (`~/.jeo-bot/jev.json`, `mode: "off"`). [The bot team](./TEAM.md) has its own switch: when you turn the team on, it asks `qev-gateway` which bot fits, unless you run `jbs team jev off`. Everything degrades cleanly offline:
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
- `route-worker` asks JEV which team bot fits a request or a part of it, and whether a request holds several jobs. It has a 300 ms limit, reads the address from `qev_gateway_url` in `jev.json` and accepts loopback addresses only. Without an answer, the word rules of the team decide. The mode belongs to the team (`jbs team jev off|watch|assist|strict`), not to `jev.json`. Comparisons go into `jev_shadow_log` without the text of the request; `jbs team report` reads them.
- Thinking precedence preserves `session > bot > global` (`--thinking max` overrides bot `low`); bot `thinking` caps automatic / JEV-selected thinking levels only.
- Corrupt `jev.json` surfaces an error in `ask`, `complete_chat` (router path), and `authorize_tool_guarded` instead of silently degrading to `off`.
- `jbs evolve kg|skill|jev|code` commands validate bot existence; `skill approve` verifies live on-disk `content_sha256` (fail-closed if missing); `skill retire` computes quarantine days strictly from DB `quarantined_at`.

**Web Dashboard, Gated CUA & Idle P2 Evaluation:**
- Embedded `jbs ui` Orca 3-zone Web Dashboard featuring 4 dedicated Self-Evolving & JEV views (`Skills HITL`, `Knowledge & Ontology`, `JEV Routing & RTK`, `Browser & CUA Gate`), REST endpoints (`/api/ui/evolve/{overview,jev,ontology,skills,cua}` + CSRF-protected POST `ontology/rollback`, `skills/decision`, `skills/restore`), bot-scoped short-WAL-read SSE (`GET /api/ui/events?bot=<slug>` emitting `snapshot.evolve` / `evolve_update`), `X-Jeo-Csrf-Token` enforced on every mutating `POST /api/ui/*` route, hash-bound confirmation checkboxes, `sanitize_for_storage_and_display` write-boundary & display scrubbing, and `textContent`-only EN/KO dark/light cards.
- Live-wired `route-model` (P1) and `gate-tool` (P0) `Receipt v2` audit + router snapshot recording through shared per-endpoint `Arc<JevRouter>` instances (preserving circuit-breaker failure counts across turns). `route-model` runs in `bots/src/router.rs` and `orch/src/proxy.rs`. `gate-tool` runs in `jbs mcp call`, `/rpc` `mcp.call` & `tool.gate`, `BotOrchestrator::call_open_ontologies_op`, and CUA `ToolGate` whenever `gate_tool != off` (and `cua.enabled = true`). `JevRuntimeMode::Shadow` never alters routing or gate outcomes.
- Live-wired gated Browser / CUA policy gate (`jbs evolve cua-eval`, `/rpc` `cua.evaluate`, and `BotOrchestrator::authorize_cua_action`; disabled by default with `cua.enabled = false`) executing in strict fail-closed order: Opt-in -> hardened `CuaRiskEvaluator` (universal `type` scan, sticky dangerous-command & unmodeled terminal key-edit taints) -> live-wired `ToolGate` (per-bot rate budget & risk/taint buffers shared across sessions) -> per-session `LoopGuard` (live config reload) -> Jev `P0 enforce` inspecting every overlapping chunk (`<= 5` chunks, `3584` chars + `512` overlap up to `16_384` hard cap, even when `owner_confirmed: true`) and binding full canonical action payloads into `Receipt v2` (fail closed on shed/timeout/oversized/persistence failure). Honest coverage reports `null` (`0/0 (n/a)`) when `evaluated_count == 0`. **No external OS GUI driver or OS GUI injection is shipped** — only the policy/receipt gate pipeline is wired.
- Idle-only P2 background evaluation runner with a bounded deferred retry queue (`P2_EVAL_QUEUE_CAP = 64`), draining on idle task-executor polls and yielding to both in-process `InteractiveTurnGuard` (`tasks.rs`, `ask`, `POST /v1/bots`, `proxy.rs`, `channels.rs`, CLI `ask`/`chat`, `mcp call`) and cross-process lockfiles under `$JEO_BOT_HOME/runtime/active-turns/` (never reaps live-PID lockfiles regardless of age; reaps dead-PID or malformed files only; zero SQLite schema bump).
- Token-boundary Hangul handling: Hangul immediately preceding an ASCII alphanumeric key is treated as a left token boundary in `contains_normalized_key_on_token_boundary` (e.g. `비번GIRAFFE77`, `암호는GIRAFFE77입니다` forgotten across all 5 stores while `XGIRAFFE77`, `GIRAFFE778`, and `tea` -> `steak`/`Team`/`# Team`/`Instead` stay intact).
- Non-echoing forget counts: `jbs memory forget` reports `removed_count` / `additional_removed` for extra matching `state.db` facts without echoing secret plaintext.

**Library-ready (follow-ups — no automatic runtime caller yet):**
- `JevOperation::Moderate` (`P0 moderate`): policy/enum reservation only — no live runtime caller is wired in shipped CLI/server execution yet.
- Automatic `tool_output_recall` capture during live tool execution (library API `put_tool_output_recall` and `compress_and_record_tool_output` are tested and ready).
- Automated skill drafting and sandboxed promotion-proposal generator.
- Automatic external `open-ontologies` MCP bridge invocation (adapter is implemented and disabled by default).

## CLI (`jbs evolve`)

- `jbs evolve status [--bot <slug>] [--json]`
- `jbs evolve cua-status [--bot <slug>] [--limit <n>] [--json]`
- `jbs evolve cua-eval <bot> [--action <act> ... | --input-json <json>] [--json]`
- `jbs evolve kg stats [--bot <slug>] [--json]`
- `jbs evolve kg search <bot> <query> [--budget <chars>] [--json]`
- `jbs evolve kg ontology <bot> [--json]`
- `jbs evolve kg rollback <bot> --version <n> [--json]`
- `jbs evolve kg export-turtle <bot>`
- `jbs evolve skill list [--bot <slug>] [--json]`
- `jbs evolve skill quarantine <bot> <skill> [--reason <text>] [--json]`
- `jbs evolve skill restore <bot> --batch <id> [--json]`
- `jbs evolve skill approve <bot> <skill> --confirm-owner [--json]`
- `jbs evolve skill retire <bot> <skill> --confirm-owner [--json]`
- `jbs evolve jev status [--json]`
- `jbs evolve jev shadow-report [--json]` (for the picks of the team, use `jbs team report [--json]`)
- `jbs evolve code index <bot> [--json]`
- `jbs evolve code search <bot> <query> [--limit <n>] [--json]`

`skill approve` and `skill retire` fail closed without explicit `--confirm-owner`.
