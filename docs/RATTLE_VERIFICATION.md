# Rattle Verification Guide & Parity Matrix

## Honest Status

- **Upstream repository**: <https://github.com/anthropics/rattle>
- **Pinned commit**: `3237c1496bb7566637d2bacf51c67d8c984d4e56`
- **License**: Apache-2.0 (`Copyright 2026 Anthropic PBC`; see [`NOTICE`](../NOTICE))
- **Research-preview boundary**: Upstream Rattle is unmaintained and **not security audited**. Do not treat it as a production security audit, and isolate `x86-run` inside a VM if ever running untrusted binaries.
- **Executed on this host?**: **NO.** On Apple Silicon (`arm64`) macOS (~19 GiB free disk, 16 GiB RAM), neither `rattle` nor `antt` proof checking was executed. Only static parity (`scripts/check-rattle-parity.mjs`) and Rust mirror unit/runtime tests (`cargo test --workspace`, `jeo-bot policy verify`) were executed.

## Contract Parity Matrix

| Rattle Crate | `.rt` Function / Constant | `.antt` Spec | Rust Mirror | Unit / Runtime Check |
|---|---|---|---|---|
| `rattle/crates/policy_gate` | `READONLY_TOOL_COUNT = 5`, `SKILL_TOON_MAX_BYTES = 1536`, `DEFAULT_SKILL_TOP_K = 3`, `DEFAULT_RECALL_TOP_K = 6`, `DEFAULT_CORE_MEMORY_BUDGET_CHARS = 4096`, `DEFAULT_RECALL_MEMORY_BUDGET_CHARS = 3072`, `DEFAULT_SKILLS_BUDGET_CHARS = 6144`, `DEFAULT_ROOM_WINDOW_MESSAGES = 16`, `DEFAULT_ROOM_WINDOW_MAX_CHARS = 16384` | `PolicyGate.*` | `crates/jeo-bot-policy/src/policy_gate.rs` | `policy_gate::tests::readonly_tool_gate_intersects_strictly` |
| `rattle/crates/policy_gate` | `is_readonly_tool`, `is_tool_allowed`, `is_mcp_allowed` | `PolicyGate.*_spec` | `crates/jeo-bot-policy/src/policy_gate.rs` | `policy_gate::tests::mcp_gate_blocks_paused_and_default_readonly` |
| `rattle/crates/room_fsm` | `DEFAULT_ROOM_MAX_HOPS = 4`, `DEFAULT_ROOM_MAX_TURNS = 12` | `RoomFsm.default_room_max_*` | `crates/jeo-bot-policy/src/room_fsm.rs` | `room_fsm::tests::handoff_decision_enforces_fence_hops_and_turns` |
| `rattle/crates/room_fsm` | `compute_stop_cutoff`, `is_seq_fenced`, `decide_handoff` | `RoomFsm.max_cutoff`, `seq_fenced_spec`, `decide_handoff_spec` | `crates/jeo-bot-policy/src/room_fsm.rs` | `room_fsm::tests::stop_cutoff_monotonic_and_fence_escape` |
| `rattle/crates/env_filter` | `LD_B0..B2 = [76, 68, 95]` | `EnvFilter.has_ld_prefix_spec` | `crates/jeo-bot-policy/src/env_filter.rs` | `env_filter::tests::build_bot_child_env_strips_ambient_harness_extra_and_host_secrets` |
| `rattle/crates/env_filter` | `is_env_class_allowed` | `EnvFilter.is_env_class_allowed_spec` | `crates/jeo-bot-policy/src/env_filter.rs` | `env_filter::tests::build_bot_child_env_strips_ambient_harness_extra_and_host_secrets` |
| `rattle/crates/scheduler_fsm` | `DEFAULT_MAX_CONSECUTIVE_FAILURES = 5`, `DEFAULT_SCHEDULER_MAX_CONCURRENT = 2`, `CATCHUP_WINDOW_SECS = 300` | `SchedulerFsm.*` | `crates/jeo-bot-policy/src/scheduler_fsm.rs` | `scheduler_fsm::tests::scheduler_dedupe_pending_due_and_failure_streak` |
| `rattle/crates/scheduler_fsm` | `is_minute_bucket_fresh`, `available_slots`, `effective_due_timestamp`, `next_failure_state` | `SchedulerFsm.*_spec` | `crates/jeo-bot-policy/src/scheduler_fsm.rs` | `scheduler_fsm::tests::scheduler_dedupe_pending_due_and_failure_streak` |
| `rattle/crates/task_fsm` | `MAX_CONCURRENT_TASKS = 4`, `MAX_TASK_QUEUE_DEPTH = 64`, `MAX_TASK_TITLE_CHARS = 120`, `MAX_CONFIRM_OPTIONS = 6` | `TaskFsm.*` | `crates/jeo-bot-policy/src/task_fsm.rs` | `task_fsm::tests::terminal_states_and_bounds` |
| `rattle/crates/task_fsm` | `is_terminal_state`, `can_transition`, `check_transition`, `can_enqueue`, `available_task_slots`, `is_valid_confirm_choice` | `TaskFsm.*_spec` | `crates/jeo-bot-policy/src/task_fsm.rs` | `task_fsm::tests::all_36_transition_pairs_match_spec` |
| `rattle/crates/skill_lifecycle_fsm` | `MIN_OBSERVE_EVIDENCE = 3`, `MAX_CONCURRENT_DRAFTS = 8`, `MAX_DRAFT_REVISIONS = 3`, `OVERLAP_WARN_BPS = 5000`, `OVERLAP_HARD_REJECT_BPS = 7500`, `MAX_SKILL_MD_BYTES = 65536`, `SKILL_TOON_CAP_BYTES = 1536`, `MIN_EVAL_CASES = 3`, `MAX_EVAL_CASES = 20`, `MIN_EVAL_RUBRIC_BPS = 8000`, `MIN_COMPARATIVE_DELTA_BPS = 500`, `FULL_ROUTING_PRESERVED_BPS = 10000`, `STALE_IDLE_DAYS = 30`, `STALE_TO_QUARANTINE_DAYS = 7`, `DECAY_HALF_LIFE_DAYS = 14`, `STALE_DECAY_THRESHOLD_MILLI = 500`, `MIN_FAILURE_SAMPLE = 5`, `HIGH_FAILURE_RATE_BPS = 6000`, `MIN_QUARANTINE_GRACE_DAYS = 14`, `DEFAULT_QUARANTINE_GRACE_DAYS = 21`, `MAX_QUARANTINE_GRACE_DAYS = 30`, `REJECTED_COOLDOWN_DAYS = 14` | `SkillLifecycleFsm.*` | `crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs` | `skill_lifecycle_fsm::tests::skill_lifecycle_blocks_injection_draft_shadowing_and_direct_activation` |
| `rattle/crates/skill_lifecycle_fsm` | `clamp_quarantine_grace_days`, `decide_draft_admission`, `decide_lint_gate`, `decide_eval_gate`, `can_activate_from_confirm`, `can_mark_stale`, `can_propose_retire`, `can_permanently_retire` | `SkillLifecycleFsm.*_spec` | `crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs` | `skill_lifecycle_fsm::tests::skill_fsm_protects_pinned_human_skills_and_ignores_infra_503` |

## Verifying Proofs on x86-64 Linux

Prerequisites: x86-64 Linux with AVX2, Bazelisk (`bazel`), `gcc`, ~100 GB free disk, and 32 GiB RAM for `./bootstrap.sh` (4–6 hours).

```bash
# 1. Clone and pin upstream Rattle as a sibling directory (outside git)
mkdir -p third_party
git clone https://github.com/anthropics/rattle.git third_party/rattle
git -C third_party/rattle checkout 3237c1496bb7566637d2bacf51c67d8c984d4e56

# 2. Bootstrap Rattle compiler (only if third_party/rattle/rattle/build/rattle is absent)
(cd third_party/rattle/antt && rustup target add x86_64-unknown-linux-musl)
(cd third_party/rattle/rattle && ./bootstrap.sh)

# 3. Check Bazel outside-module wiring
cd rattle
bazel build --nobuild //crates/policy_gate:policy_gate

# 4. Run incremental dev loops, then full proof-checked builds (exit 0 = verified)
bazel build //crates/policy_gate:policy_gate
bazel build //crates/room_fsm:room_fsm
bazel build //crates/env_filter:env_filter
bazel build //crates/scheduler_fsm:scheduler_fsm
bazel build //crates/task_fsm:task_fsm
bazel build //crates/skill_lifecycle_fsm:skill_lifecycle_fsm
```

Never pass `proved = False`, `unproved`, `axioms`, or `rattle build --unproved` as verified.
