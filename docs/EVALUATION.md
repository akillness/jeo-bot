# Evaluation & Benchmark Report

[English](./EVALUATION.md) · [한국어](./EVALUATION.ko.md)

This document records verified runtime evaluations, token-optimization measurements, multi-process SQLite concurrency benchmarks, and the independent Claude cross-review findings tracker for `jeo-bot`.

- **Round 1 Live Evaluation Target**: commit `f7766c5` (`claude-opus-5-6` via local `claude-cli` with `CLAUDE_CONFIG_DIR`) — **FAIL**
- **Pass 1 Fix Target**: commit `e972c6c` (findings `H1`, `H2`, `M2`–`M6`, `L1`–`L9`) and commit `652910d` (standalone runtime decoupling)
- **Round 2 Independent Re-Verification**: commit `ca29437` — **FAIL** (**0 Critical / 0 High / 3 Medium / 13 Low**; all Round 1 code findings verified Fixed; Pass 2 Discord/Slack security passed)
- **Pass 2b Fix Target**: commits `8e5f2b9`, `1f5c7db`, `65ec8bb` (addressed `R2-M1`..`R2-M3` and `R2-L1`..`R2-L13`)
- **Round 3 Independent Verification**: commit `65ec8bb` — **PASS (with public-exposure condition)** (**0 Critical / 0 High / 2 Medium / 6 Low**; `M1` release drift tracked separately)
- **Pass 2c Hardening Target**: current `main` (resolves `R3-M1`, `R3-M2`, worker panic guard, `R3-L1`, `R3-L2`, `R3-L4`, `R3-L5`, `R3-L6`; `R3-L3` documented honestly)
- **Release Target (`v0.2.0`)**: bumped `main` to `0.2.0` (`release/v0.2.0` + tag `v0.2.0`), closing `M1` release drift.
- **Release Target (`v0.3.0`)**: bumped `main` to `0.3.0` (`release/v0.3.0` + tag `v0.3.0`), hardening `R1`/`R2`/`L13` alongside Smart Router & Compatible Proxy (`58` static Rattle parity checks, `rattleCompilerExecuted: false`).
- **Release Branch Target (`v0.4.0`)**: bumped `main` to `0.4.0` and cut `release/v0.4.0` (no `v0.4.0` GitHub Release / npm publish yet; npm still serves `0.3.0`), covering Stage 1 TUI/`task_fsm`, Self-Evolving Phases A–C (`jeo-bot-jev`, `jeo-bot-kg` / `kg.db` v1, `state.db` v5, gated CUA), Stage 2 + Orca 3-zone Web UI, and Multi-Provider/Multi-Account Agent Login & Model Router (`6` Rattle spec crates, `140` constant/signature checks + `36` `task_fsm` transitions, `rattleCompilerExecuted: false`).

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

## Table 1b — Round 3 Live E2E Execution (Claude `claude-opus-5-6`, commit `65ec8bb`)

| Check | Command / Scope | Result | Key Evidence |
|---|---|---|---|
| Diagnostics | `jeo-bot doctor --json` | PASS | `claude_cli_logged_in: true`, `rattle_compiler_executed: false`, zero external-orchestrator fields |
| Live single turn | `ask --provider claude-cli --json` | PASS | `dry_run: false`, model `claude-opus-5-6`, **2.62 s**, exact answer |
| Prompt budget | `PromptBudgetStats` (synthetic skill) | PASS | `3,829 → 88` tokens (**3,741 saved / 97%**), `toon_skills_used: 1` |
| Live 2-bot room | `room post` (`@mention` handoff) | PASS | **8.99 s**, 2 bot replies, 3 handoffs (2 `done`, 1 `quiet`), max hop 2; `room stop` exit 0 |
| Concurrent Slack live ingress | 3 simultaneous signed events | PASS | ACKed in **15–19 ms**; all 3 answered correctly within **6.8 s** |
| Parity / package / greps | `check-rattle-parity`, `check-package`, privacy, external-orchestrator | PASS | `48` checks (`rattleCompilerExecuted: false`), `73` files, **0** privacy hits, **0** external-orchestrator hits |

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
| `10×10` sep. / `40` same / `40×5` same (Round 3 `65ec8bb` rerun) | 100 / 40 / 200 | — | **0/100, 0/40, 0/200 (0%)** | 0 | — | **0** |

### Table 3b — Ingress Burst & Rejection Resilience (Round 3 `65ec8bb`)

| Probe | Outcome | Evidence |
|---|---|---|
| Worker pool `84` simultaneous burst | PASS | `72` accepted (`8` running + `64` queued) + `12` `503`; slowest response **151 ms**; **`12/12`** retries succeeded |
| `413` reception (`256 KiB + 1 B` and `1 MiB`) | PASS | **`10/10`** received cleanly on both Slack and Discord routes (`0/10` at `3 MiB`, beyond `512 KiB` drain cap; still rejected) |
| Rate-limit isolation (`80` unsigned -> signed) | PASS | `60` `401` + `20` `429` unsigned; subsequent signed Slack & Discord webhooks returned **`200`** |
| `32` slow chunked `501` clients | Fixed in Pass 2c (`R3-M1`) | Round 3 reproduced `/healthz` `503` starvation; Pass 2c releases `MAX_CONNS` slot before draining + enforces `1 s` total drain deadline |
| `8`-message burst to one room (6 s turns) | Fixed in Pass 2c (`R3-M2`) | Round 3 lost `3/8` after `200` ACK; Pass 2c adds per-room FIFO queue + sanitized failure notice |

> **Round 2 live Claude (`ca29437`, `claude-opus-5-6`)**: `ask` completed in **2.68 s** (`dry_run: false`, exact answer `2 + 3 = 5`); `PromptBudgetStats` recorded `3829 → 88` tokens (**3741 saved, 97%**, `toon_skills_used: 1`, synthetic skill); 2-bot `room post` completed in **7.77 s** (2 replies, 3 handoffs: 2 `done`, 1 `quiet`, max hop 2); `20` parallel `init` calls succeeded 5/5 times; external-orchestrator & tracked privacy greps returned **0 hits**.

Root cause fixed in `e972c6c`: `StateDb::with_savepoint` previously opened a deferred SQLite `SAVEPOINT` when `conn.is_autocommit()` was true, causing read-to-write lock upgrades to fail immediately with `SQLITE_BUSY` despite `busy_timeout`. Outermost write transactions now use `BEGIN IMMEDIATE` (with nested `SAVEPOINT` only inside an active transaction), `busy_timeout = 10000` precedes `journal_mode = WAL`, and cross-process room lease contention retries with jittered backoff while guarding all error paths against leaving handoffs stuck in `running`.

---

## Table 4 — Independent Claude Cross-Review Findings Tracker

| ID | Severity | Round 1 Finding (`f7766c5`) | Pass 1 Fix & Regression Coverage | Round 2 Status |
|---|---|---|---|---|
| **H1** | High | `memory forget` left Core facts in `MEMORY.md` (and `memory/archive.md`) and still injected them into prompts | `remove_memory_lines_matching` deletes matching lines via two per-file atomic temp+rename writes under the per-bot `memory:{slug}` lease; prompt assembler also filters Core against active tombstones (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | **Fixed** (Pass 2b adds SHA-256 tombstones + `secure_delete`) |
| **H2** | High | `database is locked` under concurrent processes; 1 handoff left stuck in `running` | Outermost `BEGIN IMMEDIATE`, `busy_timeout=10000`, `PRAGMA synchronous=NORMAL`, migration re-check, cross-PID lease backoff, error-path `fail_handoff` guard (`e972c6c`; `tests/concurrency.rs` + Table 3) | **Fixed** (`40×5` = `0/200`; threaded `serve` tracked as `R2-M1`) |
| **M1** | Medium | Published `v0.1.0` tag (`43bf048`) predates current `main` changes | Resolved in `v0.2.0` (bumped `main` to `0.2.0`, cut `release/v0.2.0` + tag `v0.2.0`, attached 4-OS GitHub Release binaries, published `jeo-bot@0.2.0` to npm) | **Closed in `v0.2.0`** |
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

## Table 5 — Round 2 Findings & Round 3 Verification (`65ec8bb`)

| ID | Severity | Round 2 Finding (`ca29437`) | Pass 2b Fix | Round 3 Result (`65ec8bb`) |
|---|---|---|---|---|
| **R2-M1** | Medium (blocking) | Concurrent room-bound channel events on `serve` failed with `bot_busy_lease_held` and stayed deduped | Per-thread `in_proc_leases` ownership with bounded jittered wait, `DeadMail` error propagation, and `delete_channel_events` release | **Fixed** for reported case (`4+4` = `8/8` ok; larger bursts fixed as `R3-M2`) |
| **R2-M2** | Medium (blocking) | Discord `type: 2` missed 3 s deadline; Slack did synchronous turn before ACK | Bounded worker pool (`8`/`64`); Discord `type: 5` + `PATCH`/`POST`/`DELETE`; Slack `accepted: true` + async `chat.postMessage` | **Fixed** (`type: 5` 5–20 ms; Slack 6–8 ms; 6/6 malformed got `400`) |
| **R2-M3** | Medium | Shared rate-limit bucket & missing total read deadline allowed unsigned DoS | Separate `unauth`/`verified` buckets; `DeadlineReader` `10 s` total read deadline (`408`) | **Partly fixed** (bypass fixed as `R3-M1`) |
| **R2-L1** | Low | Interrupted `ask` left `0600` temp prompt files in `$JEO_BOT_HOME/tmp` | PID-tagged `prompt-<pid>-<nonce>.txt` + dead-PID / >1 h sweep | **Partly fixed** (`JEO_BOT_HOME` unset fixed as `R3-L1`) |
| **R2-L2** | Low | Discord & Slack webhook URLs not redacted | `has_webhook_secret_url` | **Fixed** for standard URLs (variants fixed as `R3-L2`) |
| **R2-L3** | Low | Slack `<!subteam^...>` mentions not neutralized | Escapes `<!subteam^...>` and `<!group>` alongside broadcast mentions | **Fixed** |
| **R2-L4** | Low | Discord emitted literal `NO_REPLY` | Quiet/empty replies call `DELETE .../messages/@original` | **Fixed** (flush ordering hardened as `R3-L4`) |
| **R2-L5** | Low | `--channel-id` alone fell back to first channel config | `select_verified_channel` enforces `allowed_channels` or `channel_id` fail-closed | **Fixed** |
| **R2-L6** | Low | Slack `app_mention` + `message` ran twice for same `(channel, ts)` | Atomic dual-key dedupe on `event_id` AND `slack_msg:{channel}:{ts}` | **Fixed** |
| **R2-L7** | Low | Unconfigured live ingress replied `[dry-run:np] acknowledged: ...` | `validate_channel_live_provider` + `fail_on_unconfigured_provider` (`503`) | **Fixed** |
| **R2-L8** | Low | Unread body on `413` could trigger TCP RST | Drain + `shutdown(Shutdown::Write)` on `413`/`501` | **Fixed** (`10/10` at `256 KiB+1` & `1 MiB`) |
| **R2-L9** | Low | Env-var validation echoed rejected alphanumeric secrets | Removed `value` field from `ChannelPolicyError::InvalidEnvVarName` | **Fixed** |
| **R2-L10** | Low | `schedule add --delivery discord\|slack` accepted missing target | Rejected in both `StateDb::add_schedule_rule` and `BotOrchestrator::schedule_add` | **Fixed** |
| **R2-L11** | Low | Forgotten fact plaintext remained in `.forgotten.json` and raw `state.db` bytes | SHA-256 tombstones + `PRAGMA secure_delete = ON` + FTS5 `optimize` + WAL truncate | **Fixed** |
| **R2-L12** | Low | `channel listen` backfilled history, exited on transient errors, mutated state on `--dry-run` | Initial cursor seed, retry loop, read-only `--dry-run` | **Fixed** (empty channel & failed-turn retry fixed as `R3-L5`) |
| **R2-L13** | Low | README diagram said `SAVEPOINT`; `EVALUATION.md` overstated `forget` atomicity | Updated diagrams & `H1` wording (EN + KO) | **Fixed** (`CHANNELS.md` wording fixed as `R3-L6`) |

---

## Table 6 — Round 3 Conditions & Pass 2c Closure Tracker

| ID | Severity | Round 3 Finding (`65ec8bb`) | Pass 2c Resolution & Regression Coverage | Status |
|---|---|---|---|---|
| **R3-M1** | Medium (public exposure) | Post-rejection `413`/`501` drain had no total deadline and held `MAX_CONNS` slot (32 slow chunked `501` starved `/healthz`) | `write_http_json_reject_and_drain` releases `ActiveConnGuard` **before** draining and enforces a strict **`1 s` total drain deadline** (max `512 KiB`, per-read timeout capped at remaining / `100 ms`) (`slow_chunked_501_connections_release_slot_and_drain_deadline_never_starves_healthz`) | **Fixed in Pass 2c** |
| **R3-M2** | Medium | 8-message burst to one room lost `3/8` after `200` ACK (`30 s` lease timeout, no user-facing error) | Per-room FIFO queue inside `ChannelWorkerPool` (serialized per `room_id`, deadlock-free lock ordering) + short sanitized failure notice posted to Discord (`PATCH @original`) or Slack (`chat.postMessage`) (`room_burst_eight_messages_serializes_in_order_and_worker_pool_survives_panic`) | **Fixed in Pass 2c** |
| **Worker panic guard** | Hardening (Round 3 §3) | Worker threads lacked `catch_unwind`, so a panic would kill a pool thread permanently | Wrapped job execution in `std::panic::catch_unwind(AssertUnwindSafe(...))` with redacted stderr logging and RAII `RoomCompletionGuard` release (`room_burst_eight_messages_serializes_in_order_and_worker_pool_survives_panic`) | **Fixed in Pass 2c** |
| **R3-L1** | Low | Default unset `JEO_BOT_HOME` used `jeo-bot-tmp-<pid>`, defeating stale prompt cleanup across runs | `resolve_prompt_tmp_dir` uses shared `~/.jeo-bot/tmp` (or `<temp_dir>/jeo-bot-tmp` when `HOME` unset) with symlink check & `0700` mode (`unset_jeo_bot_home_uses_shared_tmp_dir_and_sweeps_stale_files`, `test/npm-cli.test.mjs`) | **Fixed in Pass 2c** |
| **R3-L2** | Low | Redactor missed `ptb`/`canary` Discord webhook hosts and `/api/v10/webhooks/...` paths | Extended `has_webhook_secret_url` across `discord.com`, `discordapp.com`, `ptb.*`, `canary.*`, and optional `/api/v<N>/` prefixes (`redact_secrets_redacts_discord_and_slack_webhook_urls`, `test/npm-cli.test.mjs`) | **Fixed in Pass 2c** |
| **R3-L3** | Low | Abrupt server stop during an acknowledged in-flight turn loses that turn and keeps its event deduplicated | Intentionally kept simple without durable background job replay; documented honestly in `docs/CHANNELS.md`, `docs/CHANNELS.ko.md`, and Honest Boundaries below | Documented (known limit) |
| **R3-L4** | Low | Immediate Discord failure or `NO_REPLY` could send `DELETE`/`PATCH` before `type: 5` flushed | Write & flush HTTP `200` ACK (`type: 5` / `accepted: true`) **before** releasing the worker start gate (`discord_type5_flushes_before_immediate_failure_or_quiet_callback`) | **Fixed in Pass 2c** |
| **R3-L5** | Low | `channel listen` skipped the first message in an empty channel and did not retry failed turns | Empty initial poll persists sentinel `"0"` / `"0.0"`; event record & cursor advance occur only after turn + outbound reply succeed (`polling_empty_channel_seeds_sentinel_and_answers_first_message`, `polling_failed_turn_does_not_advance_cursor_and_retries_on_next_poll`) | **Fixed in Pass 2c** |
| **R3-L6** | Low | `CHANNELS.md` overstated `10 s` deadline coverage and post-ACK platform retries | Updated `docs/CHANNELS.md` and `docs/CHANNELS.ko.md` with `10 s` read + `1 s` slot-released drain deadlines, per-room FIFO serialization, sanitized post-ACK failure notices, and `R3-L3` shutdown note | **Fixed in Pass 2c** |

---

## Table 7 — Smart Router & Compatible Proxy Evaluation (Item 60)

Measured during Round 2 independent verification on commit `b969aa2` using the compiled release binary (`sha256: 4622ba64bb85a1d6398d5a6c862df7d297b486aac98ef02a607b4f2878874cd9`) and the locally authenticated `claude-cli` session (account checked as boolean only; zero emails or tokens recorded).

| Check | Endpoint / Scenario | Result | Elapsed / Evidence |
|---|---|---|---|
| Live `ask --provider router` | `17*23` → `391` | PASS | **2.3 s** (`latency_ms: 2034`), `dry_run: false`, `49/49` budget tokens, `claude-cli` / `claude-sonnet-5-6`, `0` fallbacks |
| OpenAI proxy single-turn | `POST /v1/chat/completions` (`12*12` → `144`) | PASS | **2.3 s**, `0` fallbacks |
| OpenAI proxy two-turn | `POST /v1/chat/completions` (`ZEBRA-42`) | PASS | **2.3 s**, `Your codename is ZEBRA-42.` |
| Anthropic proxy single-turn | `POST /v1/messages` (`x-api-key`, `15*15` → `225`) | PASS | **2.3 s**, `0` fallbacks |
| Anthropic proxy two-turn | `POST /v1/messages` (`ZEBRA-42`) | PASS | **2.3 s**, `Your codename is **ZEBRA-42**.` |
| Bot proxy two-turn | `model: "bot:assistant"` (`ZEBRA-42`) | PASS | **2.3 s**, `Your codename is ZEBRA-42.` |
| Hung HTTP primary failover | `6 s` limit + instant fallback | PASS | **3.0 s** on call 1 (before breaker trip) |
| Hung `claude-cli` primary failover | `8 s` limit + `2 s` fallback | PASS | **5.2 s** on call 1 |
| Parity / package / greps | `check-rattle-parity`, `check-package`, privacy, external-orchestrator | PASS | `58` checks (`rattleCompilerExecuted: false`), `79` files, **0** privacy hits, **0** external-orchestrator hits |

### Round 1 (`ebac791`) → Round 2 (`b969aa2`) → Pass 1c Closure Tracker

| ID | Round 1 / 2 Summary | Resolution | Status |
|---|---|---|---|
| **H1** | `claude-cli` dropped prior conversation turns | Serialized `req.messages` onto stdin with case-preserving closing-tag escaping (`</turn>`, `</conversation-history>`) | **Fixed (verified Round 2)** |
| **M1** | Hung primary consumed full deadline | 50% per-hop timeout budget reservation (`compute_hop_budget`) | **Fixed (verified Round 2)** |
| **M2** | Hard `30 s` router/proxy timeout | Raised default to `120 s` + `router.json` `default_timeout_secs` + `JEO_BOT_ROUTER_TIMEOUT_SECS` | **Fixed (verified Round 2)** |
| **M3** | Claude limit/credit/API errors skipped failover | Expanded retryable CLI patterns (JSON + stderr, curly apostrophe) | **Fixed (verified Round 2)** |
| **M4** | Tools & non-text blocks silently discarded (`200`) | Fail closed with `400 unsupported_feature`; docs updated to text-only proxy | **Fixed (verified Round 2)** |
| **L1–L12** | Echo, pre-redaction classify, `402`/`404`, `OLLAMA_HOST`, `setup` guards, blank bot skip, `router-config` lease, explicit route health, `--model` guard, SDK envelopes/roles, buffered SSE docs, 16-slot proxy cap | All 12 fixed and verified in Round 2 (`L13` fixed in `v0.3.0`) | **Fixed (verified Round 2)** |
| **N1** | Legacy `bot.json` saved `model` caused router bots to fail on every call | Reject explicit `--provider router --model <m>` in `create`/`edit`/`ask`; auto-clear saved model on `edit --provider router`; clear saved `bot.model` before calling router in `jeo-bot-bots` & `proxy.rs` (no error inside `router.rs`) | **Fixed in Pass 1c** |
| **N2** | Additional Claude limit strings (`session limit`, `usage limit`, `monthly spend limit`, `out of usage credits`, `limit reached`) | Added to `is_retryable_cli_error_raw` with unit + shim failover tests | **Fixed in Pass 1c** |
| **N3** | `900 KB` proxy body got TCP RST instead of `503` when 16 slots were full | `503` path uses slot-released `1 s` bounded drain (`DRAIN_REJECT_MAX_BYTES = 1 MiB`) + `shutdown(Shutdown::Write)` | **Fixed in Pass 1c** |
| **N4** | Read-only `GET /v1/models` and `GET /v1/router/status` blocked by 16 completion slots | Slot cap scoped strictly to `POST /v1/chat/completions` and `POST /v1/messages` | **Fixed in Pass 1c** |
| **R1** | `room post --model <m>` returned early inside the handoff loop on a router-provider bot, leaving handoffs stuck in `running`/`queued` | Upfront guard for explicit `--provider router --model`; per-handoff `fail_handoff` (`DeadMail`) when a room contains a router-provider bot so subsequent mentioned bots still execute (`room_post_model_with_router_bot_fails_handoff_cleanly_and_runs_subsequent_bots`) | **Fixed in `v0.3.0`** |
| **R2** | `claude-cli` `"Credit balance too low"` (without `"is"`) missed failover classification | Broadened `is_retryable_cli_error_raw` to match `"credit balance"` case-insensitively (`is_retryable_cli_error_raw_matches_credit_balance_variants`) | **Fixed in `v0.3.0`** |
| **L13** | Top-level `id-token: write` in `npm-publish.yml`, unpinned `npm@latest`, and missing `npm/cli#9969` failure guidance | Scoped `id-token: write` strictly to `publish` job, pinned `npm@12.2.3`, and documented `npm/cli#9969` + local 2FA fallback in failure output | **Fixed in `v0.3.0`** |

---

## Honest Boundaries

- **Rattle / AnTT Proof Execution**: The `rattle` and `antt` proof-checking compilers require x86-64 Linux, AVX2, 32 GiB RAM, and Bazel. They were **NOT executed** on Apple Silicon (`arm64`) macOS (`rattleCompilerExecuted: false`). Only static parity (`node scripts/check-rattle-parity.mjs`) and Rust mirror runtime tests (`cargo test --workspace`, `jeo-bot policy verify`) were executed.
- **Mock-Server vs. Live External Discord/Slack API Delivery**: Round 3 and Pass 2c verified signed HTTP ingress, outbound chunking/redaction/neutralization, and deferred `PATCH`/`POST`/`DELETE` flows against local loopback mock HTTP servers (and live `claude-cli` turns without external posting). No requests were sent to real external Discord or Slack servers.
- **Abrupt Server Shutdown (`R3-L3`)**: Stopping `jeo-bot serve` abruptly while an already-acknowledged (`200`) background turn is executing drops that turn, and its `channel_events` entry remains recorded across restarts so resending the same event is treated as a duplicate.
- **Release Drift (`M1`) — Closed in `v0.2.0`**: Resolved by releasing `v0.2.0` (`release/v0.2.0`, tag `v0.2.0`, 4-OS GitHub Release binaries, and live `jeo-bot@0.2.0` on npm), replacing the stale `v0.1.0` (`43bf048`) release.
- **Standalone Decoupling**: As of `652910d`, `jeo-bot` has zero external orchestrator backend coupling (`orch backends` reports only `tmux` and `headless`; `import --source <dir>` is a generic portable importer).
- **Zero-`unsafe` Timeout Semantics (`L4`)**: Because all 11 crates enforce `#![forbid(unsafe_code)]`, CLI timeouts terminate and reap the direct child process without calling raw libc `killpg`, paired with a 500 ms stdout/stderr drain limit.
