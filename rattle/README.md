# `jeo-bot` Rattle Verified Policy Core

> **Honest verification status**: These Rattle crates were authored on Apple
> Silicon (`arm64`) macOS and **have NOT been compiled or machine-checked by
> the `rattle` or `antt` compilers**. Parity against `crates/jeo-bot-policy` is
> checked statically by `node scripts/check-rattle-parity.mjs` and at runtime
> by `cargo test --workspace` and `jeo-bot policy verify`.

## Upstream Provenance & Boundaries

- **Upstream repository**: <https://github.com/anthropics/rattle>
- **Pinned commit**: `3237c1496bb7566637d2bacf51c67d8c984d4e56`
- **License**: Apache-2.0 (`Copyright 2026 Anthropic PBC`; see root `NOTICE`)
- **Boundary**: Research preview, unmaintained, and **not security audited**.
  Do not treat Rattle as a production security certification, and never run
  `x86-run` on untrusted binaries outside a VM.

## Crates

| Rattle Crate | Rust Mirror | Core Invariants |
|---|---|---|
| `crates/policy_gate` | `crates/jeo-bot-policy/src/policy_gate.rs` | `READONLY_TOOL_COUNT = 5`, `SKILL_TOON_MAX_BYTES = 1536`, `DEFAULT_SKILL_TOP_K = 3`, `DEFAULT_RECALL_TOP_K = 6`, `DEFAULT_*_BUDGET_CHARS`, `DEFAULT_ROOM_WINDOW_MESSAGES = 16`, `DEFAULT_ROOM_WINDOW_MAX_CHARS = 16384`, `readonly` tool gate, paused/readonly MCP gate |
| `crates/room_fsm` | `crates/jeo-bot-policy/src/room_fsm.rs` | `DEFAULT_ROOM_MAX_HOPS = 4`, `DEFAULT_ROOM_MAX_TURNS = 12`, monotonic `stop_room` cutoff, sequence fencing |
| `crates/env_filter` | `crates/jeo-bot-policy/src/env_filter.rs` | `LD_` ASCII byte prefix `[76, 68, 95]` strip, strict allowlist-only env class policy |
| `crates/scheduler_fsm` | `crates/jeo-bot-policy/src/scheduler_fsm.rs` | Minute-bucket dedupe, `pending_due` preservation, concurrency slot clamp, `DEFAULT_MAX_CONSECUTIVE_FAILURES = 5` |
| `crates/task_fsm` | `crates/jeo-bot-policy/src/task_fsm.rs` | `MAX_CONCURRENT_TASKS = 4`, `MAX_TASK_QUEUE_DEPTH = 64`, `MAX_TASK_TITLE_CHARS = 120`, `MAX_CONFIRM_OPTIONS = 6`, strict task transition graph & confirm option bounds |

## Checking Proofs on x86-64 Linux

See [`docs/RATTLE_VERIFICATION.md`](../docs/RATTLE_VERIFICATION.md) for the exact
bootstrap and Bazel verification commands (`bazel build //crates/policy_gate:policy_gate`, etc.).
