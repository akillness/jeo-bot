# Changelog

All notable changes to `jeo-bot` are documented in this file.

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
