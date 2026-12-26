# Evaluation & Benchmark Report

[English](./EVALUATION.md) · [한국어](./EVALUATION.ko.md)

This document records verified runtime evaluations, token-optimization measurements, multi-process SQLite concurrency benchmarks, and the independent Claude cross-review findings tracker for `jeo-bot`.

- **Round 1 Live Evaluation Target**: commit `f7766c5` (`claude-opus-5-6` via local `claude-cli` with `CLAUDE_CONFIG_DIR`)
- **Pass 1 Fix Target**: commit `e972c6c` (findings `H1`, `H2`, `M2`–`M6`, `L1`–`L9`) and commit `652910d` (standalone runtime decoupling)
- **Round 2 Independent Re-Verification**: commit `ca29437` — **0 Critical / 0 High / 3 Medium / 13 Low** (all Round 1 code findings verified Fixed; Pass 2 Discord/Slack security, SSRF, HMAC/Ed25519, env isolation, and `40×5` concurrency passed; `M1` release drift remains open pending owner approval)
- **Pass 2b Fix Target**: current `main` (addresses `R2-M1`..`R2-M3` and `R2-L1`..`R2-L13`; **Round 3 pending**)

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
| `40` parallel × `5` rounds (same room, Round 2 `ca29437`) | 200 | — | **0 / 200 (0%)** | 0 | 0.76 s | **0** |
| `40` parallel × `5` rounds (separate rooms, Round 2 `ca29437`) | 200 | — | **0 / 200 (0%)** | 0 | 0.47 s | **0** |

> **Round 2 live Claude (`ca29437`, `claude-opus-5-6`)**: `ask` completed in **2.68 s** (`dry_run: false`, exact answer `2 + 3 = 5`); `PromptBudgetStats` recorded `3829 → 88` tokens (**3741 saved, 97%**, `toon_skills_used: 1`, synthetic skill); 2-bot `room post` completed in **7.77 s** (2 replies, 3 handoffs: 2 `done`, 1 `quiet`, max hop 2); `20` parallel `init` calls succeeded 5/5 times; external-orchestrator & tracked privacy greps returned **0 hits**.

Root cause fixed in `e972c6c`: `StateDb::with_savepoint` previously opened a deferred SQLite `SAVEPOINT` when `conn.is_autocommit()` was true, causing read-to-write lock upgrades to fail immediately with `SQLITE_BUSY` despite `busy_timeout`. Outermost write transactions now use `BEGIN IMMEDIATE` (with nested `SAVEPOINT` only inside an active transaction), `busy_timeout = 10000` precedes `journal_mode = WAL`, and cross-process room lease contention retries with jittered backoff while guarding all error paths against leaving handoffs stuck in `running`.

---

## Table 4 — Independent Claude Cross-Review Findings Tracker

| ID | Severity | Round 1 Finding (`f7766c5`) | Pass 1 Fix & Regression Coverage | Round 2 Status |
|---|---|---|---|---|
| **H1** | High | `memory forget` left Core facts in `MEMORY.md` (and `memory/archive.md`) and still injected them into prompts | `remove_memory_lines_matching` deletes matching lines via two per-file atomic temp+rename writes under the per-bot `memory:{slug}` lease; prompt assembler also filters Core against active tombstones (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | **Fixed** (Pass 2b adds SHA-256 tombstones + `secure_delete`) |
| **H2** | High | `database is locked` under concurrent processes; 1 handoff left stuck in `running` | Outermost `BEGIN IMMEDIATE`, `busy_timeout=10000`, `PRAGMA synchronous=NORMAL`, migration re-check, cross-PID lease backoff, error-path `fail_handoff` guard (`e972c6c`; `tests/concurrency.rs` + Table 3) | **Fixed** (`40×5` = `0/200`; threaded `serve` tracked as `R2-M1`) |
| **M1** | Medium | Published `v0.1.0` tag (`43bf048`) predates current `main` changes | Deferred intentionally until after Round 3 PASS + owner approval (no version bump, tag, or `npm publish`) | Open (pending owner approval) |
| **M2** | Medium | `remove_bot` left SQLite memories/FTS/schedules behind for recreated slugs | `StateDb::purge_bot_data` deletes memories, FTS rows, schedules, runs, room memberships, and leases and marks queued/running handoffs `dead_mail` (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | **Fixed** |
| **M3** | Medium | Redactor missed quoted PEM / `ENCRYPTION_KEY=` and false-positived on `core_memory_budget_chars`, `task-management-overview`, `disk-utilization-reports` | PEM matched anywhere on line (handles quoted & single-line blocks), `ENCRYPTION_KEY=` & generic `*_KEY`/`*_SECRET`/`*_TOKEN` assignments added, token-boundary checks enforced on all prefix occurrences (`e972c6c`; `redact_secrets_handles_quoted_pem_encryption_key_and_word_boundaries`) | **Fixed** |
| **M4** | Medium | System prompt exposed in argv; `<group-room>` lacked char budget cap (13 × 90 KB risk) | Passed via `0600` RAII temp file using `--system-prompt-file` (with size-capped fallback); `<group-room>` capped by both `16` messages and `DEFAULT_ROOM_WINDOW_MAX_CHARS = 16384` (4,096 chars per message) (`e972c6c`; `claude_cli_uses_private_0600_prompt_file_and_cleans_up`, `room_char_budget_and_turn_forgery_fence`) | **Fixed** (interrupted temp cleanup tracked as `R2-L1`) |
| **M5** | Medium | Overlapping `schedule_tick` could double-execute `--once-at` rules | `claim_schedule_rule_for_tick` atomically claims and re-checks `enabled` under `BEGIN IMMEDIATE`; lease held until after DB commit (`e972c6c`; `overlapping_schedule_tick_fires_once_rules_only_once`) | **Fixed** (`8` overlapping runs: each fired once) |
| **M6** | Medium | `room stop` during a live turn caused `room post` to exit 1 | `append_bot_reply_and_reserve_followups` returns `CancelledByStop` cleanly with no late reply; CLI exits 0 with structured JSON (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | **Fixed** (`3/3` live stops) |
| **L1** | Low | Unknown flags like `--dryrun` ignored; `create` lacked `--name <display>` | Strict per-command `validate_flags` rejects unknown flags non-zero; `create <slug\|name> --name <display>` supported (`e972c6c`; `tests/concurrency.rs`, `test/npm-cli.test.mjs`) | **Fixed** |
| **L2** | Low | Room messages could forge turns via `\n[#999 human]: ...` | Messages wrapped in `<room-message seq="..." sender="...">` with `room-message` added to `escape_prompt_fence` (`e972c6c`; `room_char_budget_and_turn_forgery_fence`) | **Fixed** |
| **L3** | Low | Corrupt `.forgotten.json` treated as empty (fail open) | `is_recently_forgotten` returns `Result<bool, StoreError>` and fails closed on corrupt/symlink files (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | **Fixed** |
| **L4** | Low | Child timeout kills direct child only | Documented honestly in `crates/jeo-bot-ai/src/lib.rs` and `docs/ARCHITECTURE.md` while keeping `#![forbid(unsafe_code)]`; 500 ms pipe-drain cap avoids hangs | Documented (not retested) |
| **L5** | Low | Invalid/symlink `--skills-dir` skipped silently | Emits stderr warning while keeping `--json` stdout clean (`e972c6c`) | **Fixed** |
| **L6** | Low | Korean particles caused FTS5 Recall misses (`출시일을` vs `출시일`) | Shared `strip_ko_particle` exported from `jeo-bot-store` and reused by both Recall FTS5 and skill routing (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | **Fixed** |
| **L7** | Low | `<bot-skills>` placed before static `<bot-memory tier="core">` | Reordered strictly static → dynamic: persona → core → skills → recall → group-room (`e972c6c`; `memory_tiers_dedup_tombstone_room_window_and_cache_order`) | **Fixed** |
| **L8** | Low | `room_messages_omitted` capped by 64-message fetch slice | Added SQL `count_room_messages` for exact omission count; documented savings baseline methodology (`e972c6c`; `memory_tiers_dedup_tombstone_room_window_and_cache_order`) | **Fixed** |
| **L9** | Low | Older Claude fallback lacked `--setting-sources ""` | Fallback passes `--disable-slash-commands --strict-mcp-config --setting-sources ""` (with graceful drop if unsupported) (`e972c6c`; `claude_cli_falls_back_when_safe_mode_unknown`) | **Fixed** |

---

## Table 5 — Round 2 Findings & Pass 2b Remediation Tracker (Round 3 Pending)

| ID | Severity | Round 2 Finding (`ca29437`) | Pass 2b Fix | Status |
|---|---|---|---|---|
| **R2-M1** | Medium (blocking) | Concurrent room-bound channel events on `serve` failed with `bot_busy_lease_held` and stayed deduped | Per-thread `in_proc_leases` ownership with bounded jittered wait in `room_post`, handoff error propagation in `dispatch_channel_prompt`, and `delete_channel_events` release on failure + multi-threaded `serve` test | Fixed in Pass 2b (Round 3 pending) |
| **R2-M2** | Medium (blocking) | Discord `type: 2` missed 3 s deadline; Slack did synchronous turn before ACK | Bounded worker pool (`8` workers, queue `64`); Discord validates `application_id`/`token` (`400`), immediately returns `type: 5`, delivers `PATCH @original` + overflow `POST` / `DELETE` (`NO_REPLY`); Slack immediately returns `{"ok":true,"accepted":true}` and posts in-thread asynchronously | Fixed in Pass 2b (Round 3 pending) |
| **R2-M3** | Medium | Shared rate-limit bucket & missing total read deadline allowed unsigned DoS | Separate `unauth`/`verified` rate-limit buckets; `DeadlineReader` enforces `10 s` total read deadline across headers + body (`408`) | Fixed in Pass 2b (Round 3 pending) |
| **R2-L1** | Low | Interrupted `ask` left `0600` temp prompt files in `$JEO_BOT_HOME/tmp` | PID-tagged `prompt-<pid>-<nonce>.txt` + dead-PID / >1 h stale sweep on creation (preserving `0700`/`0600` & RAII `Drop`) | Fixed in Pass 2b (Round 3 pending) |
| **R2-L2** | Low | Discord & Slack webhook URLs not redacted | `has_webhook_secret_url` redacts `discord(app).com/api/webhooks/...` and `hooks.slack.com/services/...` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L3** | Low | Slack `<!subteam^...>` mentions not neutralized | Escapes `<!subteam^...>` and `<!group>` alongside `<!everyone>`, `<!channel>`, `<!here>` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L4** | Low | Discord emitted literal `NO_REPLY` | Quiet/empty replies call `DELETE .../messages/@original` instead of sending text | Fixed in Pass 2b (Round 3 pending) |
| **R2-L5** | Low | `--channel-id` alone fell back to first channel config | `select_verified_channel` enforces `allowed_channels` or `channel_id` and fails closed (`channel_not_allowed`) | Fixed in Pass 2b (Round 3 pending) |
| **R2-L6** | Low | Slack `app_mention` + `message` ran twice for same `(channel, ts)` | Atomic dual-key dedupe on `event_id` AND `slack_msg:{channel}:{ts}` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L7** | Low | Unconfigured live ingress replied `[dry-run:np] acknowledged: ...` | `validate_channel_live_provider` + `fail_on_unconfigured_provider` fail closed with `503 no_provider_configured` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L8** | Low | Unread body on `413` could trigger TCP RST | `write_http_json_and_close` flushes, `shutdown(Shutdown::Write)`, and drains bounded buffer (512 KiB / 100 ms) on `413`/`501` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L9** | Low | Env-var validation echoed rejected alphanumeric secrets | Removed `value` field from `ChannelPolicyError::InvalidEnvVarName` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L10** | Low | `schedule add --delivery discord\|slack` accepted missing target | Rejected in both `StateDb::add_schedule_rule` and `BotOrchestrator::schedule_add` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L11** | Low | Forgotten fact plaintext remained in `.forgotten.json` and raw `state.db` bytes | SHA-256 hashed tombstones (with legacy plaintext read compatibility + migration), `PRAGMA secure_delete = ON`, FTS5 `optimize`, and post-commit WAL truncate checkpoint | Fixed in Pass 2b (Round 3 pending) |
| **R2-L12** | Low | `channel listen` backfilled history, exited on transient errors, mutated state on `--dry-run` | Initial poll seeds cursor without replying; multi-poll warns/sleeps/retries (`--once` returns error); `--dry-run` never mutates `channel_cursors` or `channel_events` | Fixed in Pass 2b (Round 3 pending) |
| **R2-L13** | Low | README diagram said `SAVEPOINT`; `EVALUATION.md` overstated `forget` atomicity | README Mermaid diagrams updated to `BEGIN IMMEDIATE`; `H1` wording clarified to two per-file atomic temp+rename writes under `memory:{slug}` lease; Round 2 metrics added | Fixed in Pass 2b (Round 3 pending) |

---

## Honest Boundaries

- **Rattle / AnTT Proof Execution**: The `rattle` and `antt` proof-checking compilers require x86-64 Linux, AVX2, 32 GiB RAM, and Bazel. They were **NOT executed** on Apple Silicon (`arm64`) macOS (`rattleCompilerExecuted: false`). Only static parity (`node scripts/check-rattle-parity.mjs`) and Rust mirror runtime tests (`cargo test --workspace`, `jeo-bot policy verify`) were executed.
- **Release Drift (`M1`)**: The currently published `v0.1.0` tag (`43bf048`) predates `f7766c5`, `e972c6c`, and `652910d`. Version bump, tagging, and npm publishing remain intentionally deferred until after Round 3 passes and owner approves.
- **Standalone Decoupling**: As of `652910d`, `jeo-bot` has zero external orchestrator backend coupling (`orch backends` reports only `tmux` and `headless`; `import --source <dir>` is a generic portable importer).
- **Zero-`unsafe` Timeout Semantics (`L4`)**: Because all 9 crates enforce `#![forbid(unsafe_code)]`, CLI timeouts terminate and reap the direct child process without calling raw libc `killpg`, paired with a 500 ms stdout/stderr drain limit.
