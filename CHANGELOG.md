# Changelog

All notable changes to `jeo-bot` are documented in this file.

## [Unreleased]

## [0.4.0] - 2026-12-28

- **Stage 1 UX/UI & REPL Memory**: Added `ThinkingLevel` (`off`/`low`/`medium`/`high`/`max`), Rattle-mirrored `task_fsm` (`MAX_CONCURRENT_TASKS = 4`, atomic `NeedsConfirm`), SQLite v4 task ledger with dry-run isolation and OSC 52 terminal sanitization, full `ratatui` TUI (`Ctrl+M`, `Ctrl+T`, `Tab`, `x`, plain/non-TTY fallback), and live secretary REPL conversation memory (up to 20 exchanges or about 16,000 tokens, oldest dropped first, `/new` reset) plus install-first README and Bun CLI packaging hardening.
- **Self-Evolving Phase A (`jeo-bot-jev`)**: Added the `jeo-bot-jev` crate (optional local JEV HTTP clients, priority bulkhead, circuit breakers, RTK output compression), `Bm25SkillRouter`, Rattle `skill_lifecycle_fsm` (expanding static Rattle parity to `6` spec crates, `140` constant/signature checks + `36` `task_fsm` transitions, `rattleCompilerExecuted: false`), lease fencing epochs, and security hardening.
- **Stage 2 Embedded Web Dashboard (`jeo-bot ui`)**: Added zero-build embedded loopback Web UI (`jeo-bot ui` / `jeo-bot serve --ui`) with `HttpOnly`/`SameSite=Strict` session cookie auth, live SSE sync, non-loopback fail-closed guards, and linear `O(N)` split-secret / JWT redaction hardening.
- **Self-Evolving Phase B (`jeo-bot-kg`)**: Added the `jeo-bot-kg` crate and isolated `kg.db` v1 (`max_page_count = 65536`, trigger-only FTS), `state.db` v5 schema, hybrid lexical/vector/rerank retrieval, continuous ontology with Ring-16 snapshots and rollback, and `jeo-bot evolve` CLI subcommands.
- **Self-Evolving Phase C**: Integrated Self-Evolving Web UI panels (Skills HITL, Knowledge & Ontology, JEV Routing & RTK, Browser & CUA Gate), strict `Origin`/`Host` + per-session `X-Jeo-Csrf-Token` CSRF protection, default-off opt-in CUA risk pipeline (`100%` `Receipt v2` coverage), idle-only P2 evaluation runner, and Hangul-boundary secret forget hardening.
- **Orca 3-Zone Glass Web UI Redesign & Bilingual Docs**: Redesigned the embedded Web Dashboard with an Orca-inspired 3-zone dark/light glass shell, grouped 6-menu sidebar, global `Needs you` jump badge, `1`-based confirmation parity across Web UI / TUI / CLI, mobile drawer focus and config-save race fixes, fresh live EN/KO captures, and legacy cleanup.
- **Multi-Provider & Multi-Account Agent Login Router**: Added native multi-provider/multi-account managed login profiles (`jeo-bot account`, `jeo-bot auth` / `agents`, `jeo-bot code`) for `agy`, `claude`, `codex`, and `jeo` (including `jeo` upstream providers), optional Orca account CLI bridge, dual-role Chat/Coding agent execution, 6-view TUI parity, and CI process-spawn / Unix process-group kill / HTTP+SSE test stability hardening.

## [0.3.0] - 2026-12-26

- Added Smart Router (`task_auto`, `priority`, `cost`, `local_first`), deterministic task classifier, 6 routing profiles (`default`, `fast`, `coding`, `reasoning`, `cheap`, `local`), `0600` `router.json` persistence protected by the `router-config` write lease, SSRF host pinning and `OLLAMA_HOST` loopback guard, `router init|show|add|remove|test|status|reset-health` CLI subcommands, and `doctor` router telemetry.
- Added `SmartRouterProvider` auto-fallback engine and circuit breaker (`MAX_ROUTER_FALLBACK_HOPS = 5`, `ROUTER_CIRCUIT_BREAKER_THRESHOLD = 3`, `ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS = 60` with Rattle static parity — `58` checks, `rattleCompilerExecuted: false`), 50% per-hop timeout budget reservation, configurable `120 s` default timeout, SQLite v3 `router_health` & `router_audit` tables, pre-redaction failover classification for HTTP `401`/`402`/`403`/`404`/`408`/`429`/`5xx` and `claude-cli` quota/limit/credit errors, and multi-turn `claude-cli` stdin history with case-preserving closing-tag escaping.
- Added OpenAI & Anthropic compatible loopback proxy (`POST /v1/chat/completions`, `POST /v1/messages` with JSON & buffered SSE streaming, `GET /v1/models`, `GET /v1/router/status`), `bot:<slug>` and `profile:<name>` routing, constant-time bearer/`x-api-key` auth, CSRF `Origin` blocking, fail-closed `400 unsupported_feature` on tools/non-text blocks, and a `16`-slot completion cap scoped to `POST` completions with slot-released `1 s` bounded drain.
- Added `jeo-bot setup` interactive & `--non-interactive` (`--yes`, `--dry-run`, `--force`) wizard plus bilingual router guides (`docs/ROUTER.md`, `docs/ROUTER.ko.md`).
- Hardened router & release paths: `R1` room-post `--model` router handoff isolation via `fail_handoff` (plus upfront guard for explicit `--provider router --model`), `R2` case-insensitive `"credit balance"` failover matching, `L13` least-privilege `.github/workflows/npm-publish.yml` permissions with pinned `npm@12.2.3` and `npm/cli#9969` diagnostics, Round 1/2/3 Claude verification, and Item 60 evaluation metrics (`docs/EVALUATION.md`, `docs/EVALUATION.ko.md`).

## [0.2.0] - 2026-12-26

- Added `claude-cli` provider forwarding `CLAUDE_CONFIG_DIR` with strict allowlist child-env isolation, `0600` RAII `--system-prompt-file` temp files (shared `~/.jeo-bot/tmp` stale-file sweep), `--safe-mode` with `--setting-sources ""` fallback, and bounded timeouts.
- Added `jeo-skills`-inspired Tier-1 `SKILL.toon` routing with Top-K lexical scoring, conversational abstention gate, static-to-dynamic prompt-cache ordering, `PromptBudgetStats` telemetry, 3-tier memory (`Core` / `Recall FTS5` with Korean particle stripping / `Archival` via `memory stats` & `memory compact`), and SHA-256 tombstones + `PRAGMA secure_delete = ON` + FTS5 optimize & WAL truncate.
- Hardened SQLite WAL concurrency with outermost `BEGIN IMMEDIATE` transactions (`0/200` parallel failures, `0` stuck `running`), atomic `claim_schedule_rule_for_tick`, sequence-fenced `CancelledByStop`, `purge_bot_data` on `rm`, and strict per-command CLI flag validation.
- Completed standalone decoupling with zero external orchestrator dependency (native `tmux` → `headless` backend resolver and generic portable `import --source <dir>`).
- Added Discord & Slack channels (`channel add|list|show|remove|test|send|listen`): Webhook + Bot/Web API outbound, Ed25519/HMAC-SHA256 pre-parse signed HTTP ingress with Discord `type: 5` flush-first deferred ACK and Slack immediate ACK, bounded worker pool with per-room FIFO queue & `catch_unwind` panic guard, slot-released `1 s` reject-drain deadline & isolated rate-limit buckets, local NAT-friendly polling bridge with empty-channel sentinel & failed-turn retry, SSRF host pinning, Discord (`discord.com`/`discordapp.com`/`ptb`/`canary`/versioned) & Slack webhook/secret redaction, and broadcast/subteam mention neutralization.
- Added dedicated Claude independent cross-review evaluation reports (`docs/EVALUATION.md`, `docs/EVALUATION.ko.md`) and channel guides (`docs/CHANNELS.md`, `docs/CHANNELS.ko.md`); resolves `M1` release drift.

## 0.1.0 — 2026-12-26

- Initial release of `jeo-bot` Rust 2021 workspace (9 crates, MSRV `1.87`, `#![forbid(unsafe_code)]`).
- Added `crates/jeo-bot-policy` 1:1 mirror of `rattle/crates/*` (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`), CUA risk policy, SHA-256/HMAC-SHA256, and secret redactor.
- Added SQLite WAL store with `SAVEPOINT` transactions, bot registry (`0700`/`0600`), FTS5 memory, 14-day forget guard, and audit ledger.
- Added lean `ureq` + `rustls` LLM router (Anthropic, OpenAI, Gemini, Ollama, deterministic `--dry-run` mock mode).
- Added scoped MCP `tools.json` validator & JSON-RPC 2.0 stdio probe/allowlist.
- Added multi-bot rooms (`@mention` filtering, `NO_REPLY`, 4-hop/12-turn caps, sequence-fenced `stop_room`), cron/interval/once scheduler ticks, webhook hook, and opt-in secret-redacted `import`.
- Added Orca-free orchestration backend resolver (`tmux` → `headless`; `orca` opt-in only) and loopback HTTP/JSON-RPC daemon (`serve`).
- Added `rattle/` specification crates pinned to `anthropics/rattle` commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (static parity checked; compiler not run on macOS arm64).
- Added thin cross-platform npm package (`jeo-bot` / `jb`), parity/package checks, zero-Orca E2E tests, README/README.ko Mermaid docs, and GitHub Actions CI + OIDC publishing workflows.
