# Changelog

All notable changes to `jeo-bot` are documented in this file.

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
