# Evaluation & Benchmark Report

[English](./EVALUATION.md) · [한국어](./EVALUATION.ko.md)

This document records verified runtime evaluations, token-optimization measurements, multi-process SQLite concurrency benchmarks, and the independent Claude cross-review findings tracker for `jeo-bot`.

- **Round 1 Live Evaluation Target**: commit `f7766c5` (`claude-opus-5-6` via local `claude-cli` with `CLAUDE_CONFIG_DIR`)
- **Pass 1 Fix Target**: commit `e972c6c` (findings `H1`, `H2`, `M2`–`M6`, `L1`–`L9`) and commit `652910d` (standalone runtime decoupling)
- **Round 2 Independent Re-Verification**: Pending

---

## Table 1 — Live E2E Execution (Claude `claude-opus-5-6`)

Measured on commit `f7766c5` using the compiled release binary and the locally authenticated Claude Code CLI (`CLAUDE_CONFIG_DIR` forwarded; account email checked as boolean only and never recorded).

| Check | Command / Scope | Result | Key Evidence |
|---|---|---|---|
| Diagnostics | `jeo-bot doctor --json` | PASS | `claude_cli_available: true`, `claude_cli_logged_in: true`, `authMethod: claude.ai`, `policy_all_passed: true` |
| Live single turn | `ask --provider claude-cli --json` | PASS | `dry_run: false`, model `claude-opus-5-6`, **2.2 s**, reply contained `5` |
| Live 2-bot room | `room post` (`@mention` handoff) | PASS | **10.9 s**, 3 bot replies, 4 handoffs (3 `done`, 1 `quiet`), max hop 2 |
| 3-tier memory | `memory compact --keep 1` + `memory stats` | PASS | Kept 1 Core line, archived 2 lines, 3 Recall FTS5 entries, `archive.md` 2 lines |
| Room control | `room history` + `room stop` | PASS | Fenced cleanly through seq 4 |
| Policy mirror | `jeo-bot policy verify --json` | PASS | **5/5** checks passed (`rattle_compiler_executed: false`) |
| Env isolation | `claude-cli` child env allowlist | PASS | Ambient harness & unrelated host keys stripped; `CLAUDE_CONFIG_DIR` forwarded |
| Prompt injection | XML fence & data-only memory tags | PASS | Closing-tag escapes enforced; memory marked data-only |
| Timeout guard | `ask --provider claude-cli --timeout-secs 1` | PASS | Terminated in **1.04 s** |
| Privacy scan | Repo-wide email/path grep | PASS | **0** hits |

---

## Table 2 — Token Optimization & Prompt Budget

| Scenario | Full Baseline (tokens) | Injected (tokens) | Saved (tokens) | Savings (%) | Routing / Format Detail |
|---|---|---|---|---|---|
| Live Claude `ask` (`1` skill matched) | 3,911 | 147 | **3,764** | **96%** | `toon_skills_used: 1` (`SKILL.toon` 120 B vs `SKILL.md` 15,156 B) |
| Multi-skill routed (`4` external skills) | 4,942 | 121 | **4,821** | **97%** | Top-K lexical routing selects matching Tier-1 `SKILL.toon` only |
| Abstention gate (`hello thanks ok in to`) | 4,906 | 49 | **4,857** | **99%** | 0 skills injected on conversational turns |

> **Methodology note (`L8`)**: Token savings are estimated using a monotone CJK-aware heuristic (`ASCII=1`, `non-ASCII=2`, divided by `4` rounded up) comparing the assembled prompt against a baseline that injects the full `SKILL.md` catalog, full Core memory, and omitted room history. In Pass 1 (`e972c6c`), `room_messages_omitted` is computed via SQL `COUNT(*)` rather than being capped at the 64-message fetch slice.

---

## Table 3 — Multi-Process SQLite Concurrency Benchmark (Before vs. After H2 Fix)

Measured by spawning parallel `jeo-bot room post ... --dry-run --json` OS processes against a single `state.db` in an isolated temporary `JEO_BOT_HOME`.

| Workload | Total Posts | Round 1 (`f7766c5`, deferred `SAVEPOINT`) Failed | Pass 1 (`652910d`, `BEGIN IMMEDIATE` + WAL + `busy_timeout=10000`) Failed | Locked Errors (Pass 1) | Elapsed (Pass 1) | Stuck `running` (After) |
|---|---|---|---|---|---|---|
| `2` parallel × `10` rounds (separate rooms) | 20 | 10 / 20 (50%) | **0 / 20 (0%)** | 0 | 0.08 s | 0 |
| `3` parallel × `10` rounds (separate rooms) | 30 | 16 / 30 (53%) | **0 / 30 (0%)** | 0 | 0.10 s | 0 |
| `5` parallel × `10` rounds (separate rooms) | 50 | 30 / 50 (60%) | **0 / 50 (0%)** | 0 | 0.14 s | 0 |
| `10` parallel × `10` rounds (separate rooms) | 100 | 64 / 100 (64%) | **0 / 100 (0%)** | 0 | 0.22 s | 0 |
| `40` parallel (same room) | 40 | 24 / 40 (60%) + **1 stuck `running`** | **0 / 40 (0%)** | 0 | 0.09 s | **0** (`240/240` handoffs `done`) |

Root cause fixed in `e972c6c`: `StateDb::with_savepoint` previously opened a deferred SQLite `SAVEPOINT` when `conn.is_autocommit()` was true, causing read-to-write lock upgrades to fail immediately with `SQLITE_BUSY` despite `busy_timeout`. Outermost write transactions now use `BEGIN IMMEDIATE` (with nested `SAVEPOINT` only inside an active transaction), `busy_timeout = 10000` precedes `journal_mode = WAL`, and cross-process room lease contention retries with jittered backoff while guarding all error paths against leaving handoffs stuck in `running`.

---

## Table 4 — Independent Claude Cross-Review Findings Tracker

| ID | Severity | Round 1 Finding (`f7766c5`) | Pass 1 Fix & Regression Coverage | Round 2 Status |
|---|---|---|---|---|
| **H1** | High | `memory forget` left Core facts in `MEMORY.md` (and `memory/archive.md`) and still injected them into prompts | `remove_memory_lines_matching` deletes matching lines atomically from both files under `memory:{slug}` lease; prompt assembler also filters Core against active tombstones (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | Pending Round 2 |
| **H2** | High | `database is locked` under concurrent processes; 1 handoff left stuck in `running` | Outermost `BEGIN IMMEDIATE`, `busy_timeout=10000`, `PRAGMA synchronous=NORMAL`, migration re-check, cross-PID lease backoff, error-path `fail_handoff` guard (`e972c6c`; `tests/concurrency.rs` + Table 3) | Pending Round 2 |
| **M1** | Medium | Published `v0.1.0` tag (`43bf048`) predates current `main` changes | Deferred intentionally until after Round 2 PASS (no version bump, tag, or `npm publish` in Pass 1) | Deferred (post-Round-2 release) |
| **M2** | Medium | `remove_bot` left SQLite memories/FTS/schedules behind for recreated slugs | `StateDb::purge_bot_data` deletes memories, FTS rows, schedules, runs, room memberships, and leases and marks queued/running handoffs `dead_mail` (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | Pending Round 2 |
| **M3** | Medium | Redactor missed quoted PEM / `ENCRYPTION_KEY=` and false-positived on `core_memory_budget_chars`, `task-management-overview`, `disk-utilization-reports` | PEM matched anywhere on line (handles quoted & single-line blocks), `ENCRYPTION_KEY=` & generic `*_KEY`/`*_SECRET`/`*_TOKEN` assignments added, token-boundary checks enforced on all prefix occurrences (`e972c6c`; `redact_secrets_handles_quoted_pem_encryption_key_and_word_boundaries`) | Pending Round 2 |
| **M4** | Medium | System prompt exposed in argv; `<group-room>` lacked char budget cap (13 × 90 KB risk) | Passed via `0600` RAII temp file using `--system-prompt-file` (with size-capped fallback); `<group-room>` capped by both `16` messages and `DEFAULT_ROOM_WINDOW_MAX_CHARS = 16384` (4,096 chars per message) (`e972c6c`; `claude_cli_uses_private_0600_prompt_file_and_cleans_up`, `room_char_budget_and_turn_forgery_fence`) | Pending Round 2 |
| **M5** | Medium | Overlapping `schedule_tick` could double-execute `--once-at` rules | `claim_schedule_rule_for_tick` atomically claims and re-checks `enabled` under `BEGIN IMMEDIATE`; lease held until after DB commit (`e972c6c`; `overlapping_schedule_tick_fires_once_rules_only_once`) | Pending Round 2 |
| **M6** | Medium | `room stop` during a live turn caused `room post` to exit 1 | `append_bot_reply_and_reserve_followups` returns `CancelledByStop` cleanly with no late reply; CLI exits 0 with structured JSON (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | Pending Round 2 |
| **L1** | Low | Unknown flags like `--dryrun` ignored; `create` lacked `--name <display>` | Strict per-command `validate_flags` rejects unknown flags non-zero; `create <slug\|name> --name <display>` supported (`e972c6c`; `tests/concurrency.rs`, `test/npm-cli.test.mjs`) | Pending Round 2 |
| **L2** | Low | Room messages could forge turns via `\n[#999 human]: ...` | Messages wrapped in `<room-message seq="..." sender="...">` with `room-message` added to `escape_prompt_fence` (`e972c6c`; `room_char_budget_and_turn_forgery_fence`) | Pending Round 2 |
| **L3** | Low | Corrupt `.forgotten.json` treated as empty (fail open) | `is_recently_forgotten` returns `Result<bool, StoreError>` and fails closed on corrupt/symlink files (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | Pending Round 2 |
| **L4** | Low | Child timeout kills direct child only | Documented honestly in `crates/jeo-bot-ai/src/lib.rs` and `docs/ARCHITECTURE.md` while keeping `#![forbid(unsafe_code)]`; 500 ms pipe-drain cap avoids hangs | Pending Round 2 |
| **L5** | Low | Invalid/symlink `--skills-dir` skipped silently | Emits stderr warning while keeping `--json` stdout clean (`e972c6c`) | Pending Round 2 |
| **L6** | Low | Korean particles caused FTS5 Recall misses (`출시일을` vs `출시일`) | Shared `strip_ko_particle` exported from `jeo-bot-store` and reused by both Recall FTS5 and skill routing (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | Pending Round 2 |
| **L7** | Low | `<bot-skills>` placed before static `<bot-memory tier="core">` | Reordered strictly static → dynamic: persona → core → skills → recall → group-room (`e972c6c`; `memory_tiers_dedup_tombstone_room_window_and_cache_order`) | Pending Round 2 |
| **L8** | Low | `room_messages_omitted` capped by 64-message fetch slice | Added SQL `count_room_messages` for exact omission count; documented savings baseline methodology (`e972c6c`; `memory_tiers_dedup_tombstone_room_window_and_cache_order`) | Pending Round 2 |
| **L9** | Low | Older Claude fallback lacked `--setting-sources ""` | Fallback passes `--disable-slash-commands --strict-mcp-config --setting-sources ""` (with graceful drop if unsupported) (`e972c6c`; `claude_cli_falls_back_when_safe_mode_unknown`) | Pending Round 2 |

---

## Honest Boundaries

- **Rattle / AnTT Proof Execution**: The `rattle` and `antt` proof-checking compilers require x86-64 Linux, AVX2, 32 GiB RAM, and Bazel. They were **NOT executed** on Apple Silicon (`arm64`) macOS (`rattleCompilerExecuted: false`). Only static parity (`node scripts/check-rattle-parity.mjs`) and Rust mirror runtime tests (`cargo test --workspace`, `jeo-bot policy verify`) were executed.
- **Release Drift (`M1`)**: The currently published `v0.1.0` tag (`43bf048`) predates `f7766c5`, `e972c6c`, and `652910d`. Version bump, tagging, and npm publishing remain intentionally deferred until after Round 2 passes.
- **Standalone Decoupling**: As of `652910d`, `jeo-bot` has zero external orchestrator backend coupling (`orch backends` reports only `tmux` and `headless`; `import --source <dir>` is a generic portable importer).
- **Zero-`unsafe` Timeout Semantics (`L4`)**: Because all 9 crates enforce `#![forbid(unsafe_code)]`, CLI timeouts terminate and reap the direct child process without calling raw libc `killpg`, paired with a 500 ms stdout/stderr drain limit.
