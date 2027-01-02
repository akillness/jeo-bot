# `JeoBts` Rattle Verified Policy Core

> **Honest verification status**: These Rattle crates were authored on Apple
> Silicon (`arm64`) macOS and **have NOT been compiled or machine-checked by
> the `rattle` or `antt` compilers**. Parity against `crates/jeo-bot-policy` is
> checked statically by `node scripts/check-rattle-parity.mjs` and at runtime
> by `cargo test --workspace` and `jbs policy verify`.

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
| `crates/policy_gate` | `crates/jeo-bot-policy/src/policy_gate.rs` | `READONLY_TOOL_COUNT = 5`, `SKILL_TOON_MAX_BYTES = 1536`, `DEFAULT_SKILL_TOP_K = 3`, `DEFAULT_RECALL_TOP_K = 6`, `DEFAULT_*_BUDGET_CHARS`, `DEFAULT_ROOM_WINDOW_MESSAGES = 16`, `DEFAULT_ROOM_WINDOW_MAX_CHARS = 16384`, `CHANNEL_POLL_MIN_INTERVAL_SECS = 5`, `CHANNEL_POLL_MAX_INTERVAL_SECS = 3600`, `CHANNEL_POLL_MAX_BACKOFF_SECS = 300`, `MAX_CHANNEL_LISTENERS = 16`, `MAX_ROUTER_COOLDOWN_SECS = 86400`, `clamp_fallback_hops`, `should_trip_circuit_breaker`, `clamp_router_cooldown_secs`, `is_valid_channel_poll_interval`, `next_channel_poll_backoff_secs`, `is_within_replay_window`, `readonly` tool gate, paused/readonly MCP gate |
| `crates/room_fsm` | `crates/jeo-bot-policy/src/room_fsm.rs` | `DEFAULT_ROOM_MAX_HOPS = 4`, `DEFAULT_ROOM_MAX_TURNS = 12`, `MAX_ROOM_HOPS_LIMIT = 20`, `MAX_ROOM_TURNS_LIMIT = 64`, `MAX_SESSION_TITLE_CHARS = 120`, `clamp_max_hops`, `clamp_max_turns`, `SessionStatus` 9-pair `can_session_transition`, `can_dispatch_in_session`, monotonic `stop_room` cutoff, sequence fencing |
| `crates/env_filter` | `crates/jeo-bot-policy/src/env_filter.rs` | `LD_` ASCII byte prefix `[76, 68, 95]` strip, strict allowlist-only env class policy |
| `crates/scheduler_fsm` | `crates/jeo-bot-policy/src/scheduler_fsm.rs` | Minute-bucket dedupe, `pending_due` preservation, concurrency slot clamp, `DEFAULT_MAX_CONSECUTIVE_FAILURES = 5`, `MIN_INTERVAL_MS = 1000`, `FailureAction`, `next_failure_state` |
| `crates/task_fsm` | `crates/jeo-bot-policy/src/task_fsm.rs` | `MAX_CONCURRENT_TASKS = 4`, `MAX_TASK_QUEUE_DEPTH = 64`, `MAX_TASK_TITLE_CHARS = 120`, `MAX_CONFIRM_OPTIONS = 6`, strict task transition graph & confirm option bounds |
| `crates/skill_lifecycle_fsm` | `crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs` | Draft/lint/eval/confirm/stale/retire gates, `can_quarantine_skill` protection guard, `resolve_quarantine_restore_state` anti-promotion invariant, quarantine grace bounds (`14..=30` days) |
| `crates/plugin_lifecycle_fsm` | `crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs` | `PLUGIN_MANIFEST_VERSION = 2`, `MAX_PLUGIN_CAPABILITIES = 4`, `MAX_PLUGIN_MANIFEST_BYTES = 65536`, `MAX_PLUGIN_FILE_BYTES = 262144`, `MAX_PLUGIN_FILES = 64`, 36-pair `can_plugin_transition` matrix, terminal `Revoked`, activation gate |
| `crates/agent_steer_fsm` | `crates/jeo-bot-policy/src/agent_steer_fsm.rs` | `MAX_STEER_RETRIES = 5`, `MAX_STEER_SKIP_STEPS = 8`, `MAX_STEER_REROUTES = 3`, `MAX_AGENT_STEPS_PER_RUN = 32`, 72-pair `can_steer_run` matrix, terminal `Completed`/`Cancelled` guard |
| `crates/sandbox_mode_fsm` | `crates/jeo-bot-policy/src/sandbox_mode_fsm.rs` | `SANDBOX_DEFAULT_TIMEOUT_SECS = 60`, `SANDBOX_MAX_TIMEOUT_SECS = 600`, `SANDBOX_MAX_OUTPUT_BYTES = 65536`, `SANDBOX_SECRET_SCAN_MAX_DEPTH = 4`, `decide_sandbox_execution` (`Observe` fallback vs `Enforce` fail-closed), `clamp_sandbox_timeout_secs` |
| `crates/promotion_gate_fsm` | `crates/jeo-bot-policy/src/promotion_gate.rs`, `capability_token.rs` | `MIN_PROMOTION_SESSIONS = 2`, `MIN_PROMOTION_BOTS = 2`, `MIN_PROMOTION_CONFIDENCE_BPS = 8000`, `DEFAULT_SUBAGENT_STEP_BUDGET = 16`, `MAX_SUBAGENT_STEP_BUDGET = 32`, `MAX_CONCURRENT_SUBAGENTS_PER_BOT = 4`, `DEFAULT_EPHEMERAL_TRACE_TTL_DAYS = 7`, `MAX_CAPABILITY_TOKEN_TTL_SECS = 900`, `MAX_CAPABILITY_ACTIONS = 32`, `MAX_CAPABILITY_PATHS = 32`, 36-pair `can_subagent_transition`, TTL & `lease_epoch` fencing |
| `crates/verified_skill_fsm` | `crates/jeo-bot-policy/src/verified_skill_contract.rs` | `MIN_BOT_LOCAL_ACTIVE_TURNS = 5`, `MAX_BOT_LOCAL_QUALITY_FAILURE_BPS = 1500`, `MIN_CONTRACT_EVAL_CASES = 3`, `MAX_CONTRACT_DRAFT_REVISIONS = 3`, `CONTRACT_OVERLAP_WARN_BPS = 5000`, `CONTRACT_OVERLAP_HARD_REJECT_BPS = 7500`, `CONTRACT_STALE_IDLE_DAYS = 30`, `CONTRACT_STALE_DECAY_MILLI = 500`, `CONTRACT_HIGH_FAILURE_RATE_BPS = 6000`, `MIN_DEBT_FAILURE_SAMPLE = 5`, `CONTRACT_COOLDOWN_DAYS = 14`, 49-pair `can_verified_skill_transition`, central promotion & debt pruning gates |
| `crates/pc_link_fsm` | `crates/jeo-bot-policy/src/pc_boundary.rs` | `PAIR_CODE_LEN = 8`, `PAIR_CODE_TTL_SECS = 600`, `MAX_PAIR_ATTEMPTS = 5`, `MAX_PARTED_DEVICES = 200`, `POLL_HOLD_MAX_SECS = 25`, `MAX_PENDING_JOBS_PER_DEVICE = 16`, `MAX_COMPANION_URL_LEN = 120`, 16-pair `can_pc_device_transition`, 25-pair `can_pc_job_transition`, strict fail-closed `PcPermissions` & URL/folder boundary guards |
| `crates/trust_ladder_fsm` | `crates/jeo-bot-policy/src/trust_ladder.rs` | `MIN_CONSECUTIVE_CLEAN_APPROVALS = 5`, `MIN_APPROVAL_GUARD_MS = 400`, `HIGH_BLAST_APPROVAL_GUARD_MS = 1200`, `MAX_TRUST_PROFILE_SCOPE_CHARS = 120`, `MAX_CALLSIGN_CHARS = 40`, 16-pair `can_trust_level_transition`, permanent `L3HardGate`, immediate `L0` demotion |

## Checking Proofs on x86-64 Linux

See [`docs/RATTLE_VERIFICATION.md`](../docs/RATTLE_VERIFICATION.md) for the exact
bootstrap and Bazel verification commands (`bazel build //crates/policy_gate:policy_gate`, etc.).
