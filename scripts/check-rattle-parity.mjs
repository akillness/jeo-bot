#!/usr/bin/env node
/**
 * Static parity verifier between `rattle/crates/*` specs and `crates/jeo-bot-policy`.
 *
 * NOTE: This checks syntactic presence, constant parity, `#![forbid(unsafe_code)]`,
 * and absence of unproved/axiom bypasses. It does NOT invoke the `rattle` or `antt`
 * proof-checking compilers (which require x86-64 Linux + Bazel).
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const errors = [];

const EXPECTED_COMMIT = "3237c1496bb7566637d2bacf51c67d8c984d4e56";
const RATTLE_CRATES = [
  "policy_gate",
  "room_fsm",
  "env_filter",
  "scheduler_fsm",
  "task_fsm",
  "skill_lifecycle_fsm",
  "plugin_lifecycle_fsm",
  "agent_steer_fsm",
  "sandbox_mode_fsm",
  "promotion_gate_fsm",
  "verified_skill_fsm",
  "pc_link_fsm",
  "trust_ladder_fsm",
];

function read(rel) {
  return fs.readFileSync(path.join(root, rel), "utf8");
}

function assertIncludes(rel, needle, label) {
  const text = read(rel);
  if (!text.includes(needle)) {
    errors.push(`${rel}: missing ${label} (${JSON.stringify(needle)})`);
  }
}

function listFilesRecursive(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...listFilesRecursive(full));
    else out.push(full);
  }
  return out;
}

// 1. Pinned commit check across MODULE.bazel, Rust policy crate, and docs
assertIncludes("rattle/MODULE.bazel", EXPECTED_COMMIT, "pinned upstream Rattle commit");
assertIncludes("crates/jeo-bot-policy/src/lib.rs", EXPECTED_COMMIT, "pinned upstream Rattle commit");
assertIncludes("NOTICE", EXPECTED_COMMIT, "pinned upstream Rattle commit");

// 2. All Rattle crates have required files and clean proofs/
for (const crate of RATTLE_CRATES) {
  const base = `rattle/crates/${crate}`;
  for (const req of ["BUILD.bazel", "src/lib.rt", "specs/Lib.antt", "proofs/Lib.antt"]) {
    const full = path.join(root, base, req);
    if (!fs.existsSync(full)) errors.push(`missing ${base}/${req}`);
  }
  const proofsDir = path.join(root, base, "proofs");
  if (fs.existsSync(proofsDir)) {
    for (const entry of fs.readdirSync(proofsDir, { withFileTypes: true })) {
      if (entry.isDirectory() || !entry.name.endsWith(".antt")) {
        errors.push(`${base}/proofs/${entry.name}: proofs/ must contain only .antt files`);
      }
    }
  }
  const rtSrc = read(`${base}/src/lib.rt`);
  if (!rtSrc.includes("#![targets(\"x86_64-linux\")]")) {
    errors.push(`${base}/src/lib.rt: missing #![targets("x86_64-linux")]`);
  }
  const buildFile = read(`${base}/BUILD.bazel`);
  if (/\bproved\s*=\s*False\b|\bunproved\b|\baxioms\s*=/.test(buildFile)) {
    errors.push(`${base}/BUILD.bazel: contains forbidden unproved/axiom bypass`);
  }
}

// 3. Exact constant parity between Rattle and Rust mirror
const constantChecks = [
  ["rattle/crates/policy_gate/src/lib.rt", "READONLY_TOOL_COUNT: u32 = 5;", "READONLY_TOOL_COUNT"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "READONLY_TOOL_COUNT: u32 = 5;", "READONLY_TOOL_COUNT"],
  ["rattle/crates/policy_gate/src/lib.rt", "SKILL_TOON_MAX_BYTES: u32 = 1536;", "SKILL_TOON_MAX_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "SKILL_TOON_MAX_BYTES: u32 = 1536;", "SKILL_TOON_MAX_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "DEFAULT_SKILL_TOP_K: u32 = 3;", "DEFAULT_SKILL_TOP_K"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DEFAULT_SKILL_TOP_K: u32 = 3;", "DEFAULT_SKILL_TOP_K"],
  ["rattle/crates/policy_gate/src/lib.rt", "DEFAULT_RECALL_TOP_K: u32 = 6;", "DEFAULT_RECALL_TOP_K"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DEFAULT_RECALL_TOP_K: u32 = 6;", "DEFAULT_RECALL_TOP_K"],
  ["rattle/crates/policy_gate/src/lib.rt", "DEFAULT_CORE_MEMORY_BUDGET_CHARS: u32 = 4096;", "DEFAULT_CORE_MEMORY_BUDGET_CHARS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DEFAULT_CORE_MEMORY_BUDGET_CHARS: u32 = 4096;", "DEFAULT_CORE_MEMORY_BUDGET_CHARS"],
  ["rattle/crates/policy_gate/src/lib.rt", "DEFAULT_RECALL_MEMORY_BUDGET_CHARS: u32 = 3072;", "DEFAULT_RECALL_MEMORY_BUDGET_CHARS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DEFAULT_RECALL_MEMORY_BUDGET_CHARS: u32 = 3072;", "DEFAULT_RECALL_MEMORY_BUDGET_CHARS"],
  ["rattle/crates/policy_gate/src/lib.rt", "DEFAULT_SKILLS_BUDGET_CHARS: u32 = 6144;", "DEFAULT_SKILLS_BUDGET_CHARS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DEFAULT_SKILLS_BUDGET_CHARS: u32 = 6144;", "DEFAULT_SKILLS_BUDGET_CHARS"],
  ["rattle/crates/policy_gate/src/lib.rt", "DEFAULT_ROOM_WINDOW_MESSAGES: u32 = 16;", "DEFAULT_ROOM_WINDOW_MESSAGES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DEFAULT_ROOM_WINDOW_MESSAGES: u32 = 16;", "DEFAULT_ROOM_WINDOW_MESSAGES"],
  ["rattle/crates/policy_gate/src/lib.rt", "DEFAULT_ROOM_WINDOW_MAX_CHARS: u32 = 16384;", "DEFAULT_ROOM_WINDOW_MAX_CHARS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DEFAULT_ROOM_WINDOW_MAX_CHARS: u32 = 16384;", "DEFAULT_ROOM_WINDOW_MAX_CHARS"],
  ["rattle/crates/policy_gate/src/lib.rt", "DISCORD_MAX_MESSAGE_CHARS: u32 = 2000;", "DISCORD_MAX_MESSAGE_CHARS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "DISCORD_MAX_MESSAGE_CHARS: u32 = 2000;", "DISCORD_MAX_MESSAGE_CHARS"],
  ["rattle/crates/policy_gate/src/lib.rt", "SLACK_MAX_MESSAGE_CHARS: u32 = 3500;", "SLACK_MAX_MESSAGE_CHARS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "SLACK_MAX_MESSAGE_CHARS: u32 = 3500;", "SLACK_MAX_MESSAGE_CHARS"],
  ["rattle/crates/policy_gate/src/lib.rt", "WEBHOOK_REPLAY_WINDOW_SECS: u64 = 300;", "WEBHOOK_REPLAY_WINDOW_SECS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "WEBHOOK_REPLAY_WINDOW_SECS: u64 = 300;", "WEBHOOK_REPLAY_WINDOW_SECS"],
  ["rattle/crates/policy_gate/src/lib.rt", "CHANNEL_POLL_MIN_INTERVAL_SECS: u64 = 5;", "CHANNEL_POLL_MIN_INTERVAL_SECS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "CHANNEL_POLL_MIN_INTERVAL_SECS: u64 = 5;", "CHANNEL_POLL_MIN_INTERVAL_SECS"],
  ["rattle/crates/policy_gate/src/lib.rt", "CHANNEL_POLL_MAX_INTERVAL_SECS: u64 = 3600;", "CHANNEL_POLL_MAX_INTERVAL_SECS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "CHANNEL_POLL_MAX_INTERVAL_SECS: u64 = 3600;", "CHANNEL_POLL_MAX_INTERVAL_SECS"],
  ["rattle/crates/policy_gate/src/lib.rt", "CHANNEL_POLL_MAX_BACKOFF_SECS: u64 = 300;", "CHANNEL_POLL_MAX_BACKOFF_SECS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "CHANNEL_POLL_MAX_BACKOFF_SECS: u64 = 300;", "CHANNEL_POLL_MAX_BACKOFF_SECS"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_CHANNEL_LISTENERS: u32 = 16;", "MAX_CHANNEL_LISTENERS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_CHANNEL_LISTENERS: u32 = 16;", "MAX_CHANNEL_LISTENERS"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_CHANNEL_WEBHOOK_BODY_BYTES: u32 = 262144;", "MAX_CHANNEL_WEBHOOK_BODY_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_CHANNEL_WEBHOOK_BODY_BYTES: u32 = 262144;", "MAX_CHANNEL_WEBHOOK_BODY_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_ROUTER_FALLBACK_HOPS: u32 = 5;", "MAX_ROUTER_FALLBACK_HOPS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_ROUTER_FALLBACK_HOPS: u32 = 5;", "MAX_ROUTER_FALLBACK_HOPS"],
  ["rattle/crates/policy_gate/src/lib.rt", "ROUTER_CIRCUIT_BREAKER_THRESHOLD: u32 = 3;", "ROUTER_CIRCUIT_BREAKER_THRESHOLD"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "ROUTER_CIRCUIT_BREAKER_THRESHOLD: u32 = 3;", "ROUTER_CIRCUIT_BREAKER_THRESHOLD"],
  ["rattle/crates/policy_gate/src/lib.rt", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS: u64 = 60;", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS: u64 = 60;", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_ROUTER_COOLDOWN_SECS: u64 = 86400;", "MAX_ROUTER_COOLDOWN_SECS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_ROUTER_COOLDOWN_SECS: u64 = 86400;", "MAX_ROUTER_COOLDOWN_SECS"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_REQUEST_BODY_BYTES: u32 = 1048576;", "MAX_PROXY_REQUEST_BODY_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_REQUEST_BODY_BYTES: u32 = 1048576;", "MAX_PROXY_REQUEST_BODY_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_MESSAGES: u32 = 128;", "MAX_PROXY_MESSAGES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_MESSAGES: u32 = 128;", "MAX_PROXY_MESSAGES"],
  ["rattle/crates/policy_gate/src/lib.rt", "pub fn clamp_fallback_hops(hops: u32) -> u32", "clamp_fallback_hops"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "pub fn clamp_fallback_hops(hops: u32) -> u32", "clamp_fallback_hops"],
  ["rattle/crates/policy_gate/src/lib.rt", "pub fn should_trip_circuit_breaker(consecutive_failures: u32) -> bool", "should_trip_circuit_breaker"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "pub fn should_trip_circuit_breaker(consecutive_failures: u32) -> bool", "should_trip_circuit_breaker"],
  ["rattle/crates/policy_gate/src/lib.rt", "pub fn clamp_router_cooldown_secs(secs: u64) -> u64", "clamp_router_cooldown_secs"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "pub fn clamp_router_cooldown_secs(secs: u64) -> u64", "clamp_router_cooldown_secs"],
  ["rattle/crates/policy_gate/src/lib.rt", "pub fn is_valid_channel_poll_interval(secs: u64) -> bool", "is_valid_channel_poll_interval"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "pub fn is_valid_channel_poll_interval(secs: u64) -> bool", "is_valid_channel_poll_interval"],
  ["rattle/crates/policy_gate/src/lib.rt", "pub fn next_channel_poll_backoff_secs(base_interval: u64, consecutive_errors: u32) -> u64", "next_channel_poll_backoff_secs"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "pub fn next_channel_poll_backoff_secs(base_interval: u64, consecutive_errors: u32) -> u64", "next_channel_poll_backoff_secs"],
  ["rattle/crates/policy_gate/src/lib.rt", "pub fn is_within_replay_window(delta_secs: u64) -> bool", "is_within_replay_window"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "pub fn is_within_replay_window(delta_secs: u64) -> bool", "is_within_replay_window"],
  ["crates/jeo-bot-policy/src/env_filter.rs", '"CLAUDE_CONFIG_DIR"', "CLAUDE_CONFIG_DIR allowlist"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", '["read", "find", "search", "ls", "jeox"]', "READONLY_BOT_TOOLS"],
  ["rattle/crates/room_fsm/src/lib.rt", "DEFAULT_ROOM_MAX_HOPS: u32 = 4;", "DEFAULT_ROOM_MAX_HOPS"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "DEFAULT_ROOM_MAX_HOPS: u32 = 4;", "DEFAULT_ROOM_MAX_HOPS"],
  ["rattle/crates/room_fsm/src/lib.rt", "DEFAULT_ROOM_MAX_TURNS: u32 = 12;", "DEFAULT_ROOM_MAX_TURNS"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "DEFAULT_ROOM_MAX_TURNS: u32 = 12;", "DEFAULT_ROOM_MAX_TURNS"],
  ["rattle/crates/room_fsm/src/lib.rt", "MAX_ROOM_HOPS_LIMIT: u32 = 20;", "MAX_ROOM_HOPS_LIMIT"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "MAX_ROOM_HOPS_LIMIT: u32 = 20;", "MAX_ROOM_HOPS_LIMIT"],
  ["rattle/crates/room_fsm/src/lib.rt", "MAX_ROOM_TURNS_LIMIT: u32 = 64;", "MAX_ROOM_TURNS_LIMIT"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "MAX_ROOM_TURNS_LIMIT: u32 = 64;", "MAX_ROOM_TURNS_LIMIT"],
  ["rattle/crates/room_fsm/src/lib.rt", "MAX_SESSION_TITLE_CHARS: u32 = 120;", "MAX_SESSION_TITLE_CHARS"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "MAX_SESSION_TITLE_CHARS: u32 = 120;", "MAX_SESSION_TITLE_CHARS"],
  ["rattle/crates/room_fsm/src/lib.rt", "pub enum SessionStatus", "SessionStatus enum"],
  ["crates/jeo-bot-types/src/lib.rs", "pub enum SessionStatus", "SessionStatus enum"],
  ["rattle/crates/room_fsm/src/lib.rt", "pub fn clamp_max_hops(requested: u32) -> u32", "clamp_max_hops"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "pub fn clamp_max_hops(requested: u32) -> u32", "clamp_max_hops"],
  ["rattle/crates/room_fsm/src/lib.rt", "pub fn clamp_max_turns(requested: u32) -> u32", "clamp_max_turns"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "pub fn clamp_max_turns(requested: u32) -> u32", "clamp_max_turns"],
  ["rattle/crates/room_fsm/src/lib.rt", "pub fn can_session_transition(from: SessionStatus, to: SessionStatus) -> bool", "can_session_transition"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "pub fn can_session_transition(from: SessionStatus, to: SessionStatus) -> bool", "can_session_transition"],
  ["rattle/crates/room_fsm/src/lib.rt", "pub fn can_dispatch_in_session(status: SessionStatus) -> bool", "can_dispatch_in_session"],
  ["crates/jeo-bot-policy/src/room_fsm.rs", "pub fn can_dispatch_in_session(status: SessionStatus) -> bool", "can_dispatch_in_session"],
  ["rattle/crates/env_filter/src/lib.rt", "LD_B0: u8 = 76;", "LD_ byte 0"],
  ["rattle/crates/env_filter/src/lib.rt", "LD_B1: u8 = 68;", "LD_ byte 1"],
  ["rattle/crates/env_filter/src/lib.rt", "LD_B2: u8 = 95;", "LD_ byte 2"],
  ["crates/jeo-bot-policy/src/env_filter.rs", "LINKER_PREFIX_BYTES: [u8; 3] = [76, 68, 95];", "LINKER_PREFIX_BYTES"],
  ["rattle/crates/scheduler_fsm/src/lib.rt", "DEFAULT_MAX_CONSECUTIVE_FAILURES: u32 = 5;", "DEFAULT_MAX_CONSECUTIVE_FAILURES"],
  ["crates/jeo-bot-policy/src/scheduler_fsm.rs", "DEFAULT_MAX_CONSECUTIVE_FAILURES: u32 = 5;", "DEFAULT_MAX_CONSECUTIVE_FAILURES"],
  ["rattle/crates/scheduler_fsm/src/lib.rt", "DEFAULT_SCHEDULER_MAX_CONCURRENT: u32 = 2;", "DEFAULT_SCHEDULER_MAX_CONCURRENT"],
  ["crates/jeo-bot-policy/src/scheduler_fsm.rs", "DEFAULT_SCHEDULER_MAX_CONCURRENT: u32 = 2;", "DEFAULT_SCHEDULER_MAX_CONCURRENT"],
  ["rattle/crates/scheduler_fsm/src/lib.rt", "CATCHUP_WINDOW_SECS: u64 = 300;", "CATCHUP_WINDOW_SECS"],
  ["crates/jeo-bot-policy/src/scheduler_fsm.rs", "CATCHUP_WINDOW_SECS: u64 = 300;", "CATCHUP_WINDOW_SECS"],
  ["rattle/crates/scheduler_fsm/src/lib.rt", "MIN_INTERVAL_MS: u64 = 1000;", "MIN_INTERVAL_MS"],
  ["crates/jeo-bot-policy/src/scheduler_fsm.rs", "MIN_INTERVAL_MS: u64 = 1000;", "MIN_INTERVAL_MS"],
  ["rattle/crates/scheduler_fsm/src/lib.rt", "pub enum FailureAction", "FailureAction enum"],
  ["crates/jeo-bot-policy/src/scheduler_fsm.rs", "pub enum FailureAction", "FailureAction enum"],
  ["rattle/crates/scheduler_fsm/src/lib.rt", "pub fn next_failure_state(current_failures: u32, max_failures: u32) -> FailureAction", "next_failure_state"],
  ["crates/jeo-bot-policy/src/scheduler_fsm.rs", "pub fn next_failure_state(current_failures: u32, max_failures: u32) -> FailureAction", "next_failure_state"],
  ["rattle/crates/task_fsm/src/lib.rt", "MAX_CONCURRENT_TASKS: u32 = 4;", "MAX_CONCURRENT_TASKS"],
  ["crates/jeo-bot-policy/src/task_fsm.rs", "MAX_CONCURRENT_TASKS: u32 = 4;", "MAX_CONCURRENT_TASKS"],
  ["rattle/crates/task_fsm/src/lib.rt", "MAX_TASK_QUEUE_DEPTH: u32 = 64;", "MAX_TASK_QUEUE_DEPTH"],
  ["crates/jeo-bot-policy/src/task_fsm.rs", "MAX_TASK_QUEUE_DEPTH: u32 = 64;", "MAX_TASK_QUEUE_DEPTH"],
  ["rattle/crates/task_fsm/src/lib.rt", "MAX_TASK_TITLE_CHARS: u32 = 120;", "MAX_TASK_TITLE_CHARS"],
  ["crates/jeo-bot-policy/src/task_fsm.rs", "MAX_TASK_TITLE_CHARS: u32 = 120;", "MAX_TASK_TITLE_CHARS"],
  ["rattle/crates/task_fsm/src/lib.rt", "MAX_CONFIRM_OPTIONS: u32 = 6;", "MAX_CONFIRM_OPTIONS"],
  ["crates/jeo-bot-policy/src/task_fsm.rs", "MAX_CONFIRM_OPTIONS: u32 = 6;", "MAX_CONFIRM_OPTIONS"],
  ["rattle/crates/task_fsm/src/lib.rt", "pub fn can_transition(from: TaskState, to: TaskState) -> bool", "can_transition"],
  ["crates/jeo-bot-policy/src/task_fsm.rs", "pub fn can_transition(from: TaskState, to: TaskState) -> bool", "can_transition"],
  ["rattle/crates/task_fsm/src/lib.rt", "pub fn is_terminal_state(state: TaskState) -> bool", "is_terminal_state"],
  ["crates/jeo-bot-policy/src/task_fsm.rs", "pub fn is_terminal_state(state: TaskState) -> bool", "is_terminal_state"],
  ["rattle/crates/task_fsm/src/lib.rt", "pub fn is_valid_confirm_choice(choice_index: u32, option_count: u32) -> bool", "is_valid_confirm_choice"],
  ["crates/jeo-bot-policy/src/task_fsm.rs", "pub fn is_valid_confirm_choice(choice_index: u32, option_count: u32) -> bool", "is_valid_confirm_choice"],
  ["rattle/crates/task_fsm/src/lib.rt", "pub enum TaskState", "TaskState enum"],
  ["crates/jeo-bot-types/src/lib.rs", "pub enum TaskState", "TaskState enum"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MIN_OBSERVE_EVIDENCE: u32 = 3;", "MIN_OBSERVE_EVIDENCE"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MIN_OBSERVE_EVIDENCE: u32 = 3;", "MIN_OBSERVE_EVIDENCE"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MAX_CONCURRENT_DRAFTS: u32 = 8;", "MAX_CONCURRENT_DRAFTS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MAX_CONCURRENT_DRAFTS: u32 = 8;", "MAX_CONCURRENT_DRAFTS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MAX_DRAFT_REVISIONS: u32 = 3;", "MAX_DRAFT_REVISIONS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MAX_DRAFT_REVISIONS: u32 = 3;", "MAX_DRAFT_REVISIONS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "OVERLAP_WARN_BPS: u32 = 5000;", "OVERLAP_WARN_BPS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "OVERLAP_WARN_BPS: u32 = 5000;", "OVERLAP_WARN_BPS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "OVERLAP_HARD_REJECT_BPS: u32 = 7500;", "OVERLAP_HARD_REJECT_BPS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "OVERLAP_HARD_REJECT_BPS: u32 = 7500;", "OVERLAP_HARD_REJECT_BPS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MAX_SKILL_MD_BYTES: u32 = 65536;", "MAX_SKILL_MD_BYTES"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MAX_SKILL_MD_BYTES: u32 = 65536;", "MAX_SKILL_MD_BYTES"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "SKILL_TOON_CAP_BYTES: u32 = 1536;", "SKILL_TOON_CAP_BYTES"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "SKILL_TOON_CAP_BYTES: u32 = 1536;", "SKILL_TOON_CAP_BYTES"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MIN_EVAL_CASES: u32 = 3;", "MIN_EVAL_CASES"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MIN_EVAL_CASES: u32 = 3;", "MIN_EVAL_CASES"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MAX_EVAL_CASES: u32 = 20;", "MAX_EVAL_CASES"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MAX_EVAL_CASES: u32 = 20;", "MAX_EVAL_CASES"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MIN_EVAL_RUBRIC_BPS: u32 = 8000;", "MIN_EVAL_RUBRIC_BPS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MIN_EVAL_RUBRIC_BPS: u32 = 8000;", "MIN_EVAL_RUBRIC_BPS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MIN_COMPARATIVE_DELTA_BPS: u32 = 500;", "MIN_COMPARATIVE_DELTA_BPS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MIN_COMPARATIVE_DELTA_BPS: u32 = 500;", "MIN_COMPARATIVE_DELTA_BPS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "FULL_ROUTING_PRESERVED_BPS: u32 = 10000;", "FULL_ROUTING_PRESERVED_BPS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "FULL_ROUTING_PRESERVED_BPS: u32 = 10000;", "FULL_ROUTING_PRESERVED_BPS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "STALE_IDLE_DAYS: u32 = 30;", "STALE_IDLE_DAYS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "STALE_IDLE_DAYS: u32 = 30;", "STALE_IDLE_DAYS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "STALE_TO_QUARANTINE_DAYS: u32 = 7;", "STALE_TO_QUARANTINE_DAYS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "STALE_TO_QUARANTINE_DAYS: u32 = 7;", "STALE_TO_QUARANTINE_DAYS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "DECAY_HALF_LIFE_DAYS: u32 = 14;", "DECAY_HALF_LIFE_DAYS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "DECAY_HALF_LIFE_DAYS: u32 = 14;", "DECAY_HALF_LIFE_DAYS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "STALE_DECAY_THRESHOLD_MILLI: u32 = 500;", "STALE_DECAY_THRESHOLD_MILLI"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "STALE_DECAY_THRESHOLD_MILLI: u32 = 500;", "STALE_DECAY_THRESHOLD_MILLI"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MIN_FAILURE_SAMPLE: u32 = 5;", "MIN_FAILURE_SAMPLE"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MIN_FAILURE_SAMPLE: u32 = 5;", "MIN_FAILURE_SAMPLE"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "HIGH_FAILURE_RATE_BPS: u32 = 6000;", "HIGH_FAILURE_RATE_BPS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "HIGH_FAILURE_RATE_BPS: u32 = 6000;", "HIGH_FAILURE_RATE_BPS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MIN_QUARANTINE_GRACE_DAYS: u32 = 14;", "MIN_QUARANTINE_GRACE_DAYS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MIN_QUARANTINE_GRACE_DAYS: u32 = 14;", "MIN_QUARANTINE_GRACE_DAYS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "DEFAULT_QUARANTINE_GRACE_DAYS: u32 = 21;", "DEFAULT_QUARANTINE_GRACE_DAYS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "DEFAULT_QUARANTINE_GRACE_DAYS: u32 = 21;", "DEFAULT_QUARANTINE_GRACE_DAYS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "MAX_QUARANTINE_GRACE_DAYS: u32 = 30;", "MAX_QUARANTINE_GRACE_DAYS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "MAX_QUARANTINE_GRACE_DAYS: u32 = 30;", "MAX_QUARANTINE_GRACE_DAYS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "REJECTED_COOLDOWN_DAYS: u32 = 14;", "REJECTED_COOLDOWN_DAYS"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "REJECTED_COOLDOWN_DAYS: u32 = 14;", "REJECTED_COOLDOWN_DAYS"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub enum SkillState", "SkillState enum"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub enum SkillState", "SkillState enum"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub enum ConfirmIntent", "ConfirmIntent enum"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub enum ConfirmIntent", "ConfirmIntent enum"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub enum GateDecision", "GateDecision enum"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub enum GateDecision", "GateDecision enum"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn clamp_quarantine_grace_days(requested: u32) -> u32", "clamp_quarantine_grace_days"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn clamp_quarantine_grace_days(requested: u32) -> u32", "clamp_quarantine_grace_days"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn decide_draft_admission(", "decide_draft_admission"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn decide_draft_admission(", "decide_draft_admission"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn decide_lint_gate(", "decide_lint_gate"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn decide_lint_gate(", "decide_lint_gate"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn decide_eval_gate(", "decide_eval_gate"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn decide_eval_gate(", "decide_eval_gate"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn can_activate_from_confirm(", "can_activate_from_confirm"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn can_activate_from_confirm(", "can_activate_from_confirm"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn can_mark_stale(", "can_mark_stale"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn can_mark_stale(", "can_mark_stale"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn can_propose_retire(", "can_propose_retire"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn can_propose_retire(", "can_propose_retire"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn can_permanently_retire(", "can_permanently_retire"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn can_permanently_retire(", "can_permanently_retire"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn can_quarantine_skill(", "can_quarantine_skill"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn can_quarantine_skill(", "can_quarantine_skill"],
  ["rattle/crates/skill_lifecycle_fsm/src/lib.rt", "pub fn resolve_quarantine_restore_state(", "resolve_quarantine_restore_state"],
  ["crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "pub fn resolve_quarantine_restore_state(", "resolve_quarantine_restore_state"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "PLUGIN_MANIFEST_VERSION: u32 = 2;", "PLUGIN_MANIFEST_VERSION"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "PLUGIN_MANIFEST_VERSION: u32 = 2;", "PLUGIN_MANIFEST_VERSION"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "MAX_PLUGIN_CAPABILITIES: u32 = 4;", "MAX_PLUGIN_CAPABILITIES"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "MAX_PLUGIN_CAPABILITIES: u32 = 4;", "MAX_PLUGIN_CAPABILITIES"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "MAX_PLUGIN_MANIFEST_BYTES: u32 = 65536;", "MAX_PLUGIN_MANIFEST_BYTES"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "MAX_PLUGIN_MANIFEST_BYTES: u32 = 65536;", "MAX_PLUGIN_MANIFEST_BYTES"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "MAX_PLUGIN_FILE_BYTES: u32 = 262144;", "MAX_PLUGIN_FILE_BYTES"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "MAX_PLUGIN_FILE_BYTES: u32 = 262144;", "MAX_PLUGIN_FILE_BYTES"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "MAX_PLUGIN_FILES: u32 = 64;", "MAX_PLUGIN_FILES"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "MAX_PLUGIN_FILES: u32 = 64;", "MAX_PLUGIN_FILES"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub enum PluginLifecycleState", "PluginLifecycleState enum"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub enum PluginLifecycleState", "PluginLifecycleState enum"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn can_plugin_transition(", "can_plugin_transition"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn can_plugin_transition(", "can_plugin_transition"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn can_activate_plugin(", "can_activate_plugin"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn can_activate_plugin(", "can_activate_plugin"],
  ["rattle/crates/agent_steer_fsm/src/lib.rt", "MAX_STEER_RETRIES: u32 = 5;", "MAX_STEER_RETRIES"],
  ["crates/jeo-bot-policy/src/agent_steer_fsm.rs", "MAX_STEER_RETRIES: u32 = 5;", "MAX_STEER_RETRIES"],
  ["rattle/crates/agent_steer_fsm/src/lib.rt", "MAX_STEER_SKIP_STEPS: u32 = 8;", "MAX_STEER_SKIP_STEPS"],
  ["crates/jeo-bot-policy/src/agent_steer_fsm.rs", "MAX_STEER_SKIP_STEPS: u32 = 8;", "MAX_STEER_SKIP_STEPS"],
  ["rattle/crates/agent_steer_fsm/src/lib.rt", "MAX_STEER_REROUTES: u32 = 3;", "MAX_STEER_REROUTES"],
  ["crates/jeo-bot-policy/src/agent_steer_fsm.rs", "MAX_STEER_REROUTES: u32 = 3;", "MAX_STEER_REROUTES"],
  ["rattle/crates/agent_steer_fsm/src/lib.rt", "MAX_AGENT_STEPS_PER_RUN: u32 = 32;", "MAX_AGENT_STEPS_PER_RUN"],
  ["crates/jeo-bot-policy/src/agent_steer_fsm.rs", "MAX_AGENT_STEPS_PER_RUN: u32 = 32;", "MAX_AGENT_STEPS_PER_RUN"],
  ["rattle/crates/agent_steer_fsm/src/lib.rt", "pub enum AgentRunFsmState", "AgentRunFsmState enum"],
  ["crates/jeo-bot-policy/src/agent_steer_fsm.rs", "pub enum AgentRunFsmState", "AgentRunFsmState enum"],
  ["rattle/crates/agent_steer_fsm/src/lib.rt", "pub enum AgentSteerAction", "AgentSteerAction enum"],
  ["crates/jeo-bot-policy/src/agent_steer_fsm.rs", "pub enum AgentSteerAction", "AgentSteerAction enum"],
  ["rattle/crates/agent_steer_fsm/src/lib.rt", "pub fn can_steer_run(", "can_steer_run"],
  ["crates/jeo-bot-policy/src/agent_steer_fsm.rs", "pub fn can_steer_run(", "can_steer_run"],
  ["rattle/crates/sandbox_mode_fsm/src/lib.rt", "SANDBOX_DEFAULT_TIMEOUT_SECS: u64 = 60;", "SANDBOX_DEFAULT_TIMEOUT_SECS"],
  ["crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "SANDBOX_DEFAULT_TIMEOUT_SECS: u64 = 60;", "SANDBOX_DEFAULT_TIMEOUT_SECS"],
  ["rattle/crates/sandbox_mode_fsm/src/lib.rt", "SANDBOX_MAX_TIMEOUT_SECS: u64 = 600;", "SANDBOX_MAX_TIMEOUT_SECS"],
  ["crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "SANDBOX_MAX_TIMEOUT_SECS: u64 = 600;", "SANDBOX_MAX_TIMEOUT_SECS"],
  ["rattle/crates/sandbox_mode_fsm/src/lib.rt", "SANDBOX_MAX_OUTPUT_BYTES: u32 = 65536;", "SANDBOX_MAX_OUTPUT_BYTES"],
  ["crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "SANDBOX_MAX_OUTPUT_BYTES: u32 = 65536;", "SANDBOX_MAX_OUTPUT_BYTES"],
  ["rattle/crates/sandbox_mode_fsm/src/lib.rt", "SANDBOX_SECRET_SCAN_MAX_DEPTH: u32 = 4;", "SANDBOX_SECRET_SCAN_MAX_DEPTH"],
  ["crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "SANDBOX_SECRET_SCAN_MAX_DEPTH: u32 = 4;", "SANDBOX_SECRET_SCAN_MAX_DEPTH"],
  ["rattle/crates/sandbox_mode_fsm/src/lib.rt", "pub enum SandboxPolicyMode", "SandboxPolicyMode enum"],
  ["crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "pub enum SandboxPolicyMode", "SandboxPolicyMode enum"],
  ["rattle/crates/sandbox_mode_fsm/src/lib.rt", "pub fn decide_sandbox_execution(", "decide_sandbox_execution"],
  ["crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "pub fn decide_sandbox_execution(", "decide_sandbox_execution"],
  ["rattle/crates/sandbox_mode_fsm/src/lib.rt", "pub fn is_sandbox_enforced(", "is_sandbox_enforced"],
  ["crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "pub fn is_sandbox_enforced(", "is_sandbox_enforced"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MIN_PROMOTION_SESSIONS: u32 = 2;", "MIN_PROMOTION_SESSIONS"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "MIN_PROMOTION_SESSIONS: u32 = 2;", "MIN_PROMOTION_SESSIONS"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MIN_PROMOTION_BOTS: u32 = 2;", "MIN_PROMOTION_BOTS"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "MIN_PROMOTION_BOTS: u32 = 2;", "MIN_PROMOTION_BOTS"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MIN_PROMOTION_CONFIDENCE_BPS: u32 = 8000;", "MIN_PROMOTION_CONFIDENCE_BPS"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "MIN_PROMOTION_CONFIDENCE_BPS: u32 = 8000;", "MIN_PROMOTION_CONFIDENCE_BPS"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "DEFAULT_SUBAGENT_STEP_BUDGET: u32 = 16;", "DEFAULT_SUBAGENT_STEP_BUDGET"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "DEFAULT_SUBAGENT_STEP_BUDGET: u32 = 16;", "DEFAULT_SUBAGENT_STEP_BUDGET"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MAX_SUBAGENT_STEP_BUDGET: u32 = 32;", "MAX_SUBAGENT_STEP_BUDGET"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "MAX_SUBAGENT_STEP_BUDGET: u32 = 32;", "MAX_SUBAGENT_STEP_BUDGET"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MAX_CONCURRENT_SUBAGENTS_PER_BOT: u32 = 4;", "MAX_CONCURRENT_SUBAGENTS_PER_BOT"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "MAX_CONCURRENT_SUBAGENTS_PER_BOT: u32 = 4;", "MAX_CONCURRENT_SUBAGENTS_PER_BOT"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "DEFAULT_EPHEMERAL_TRACE_TTL_DAYS: u32 = 7;", "DEFAULT_EPHEMERAL_TRACE_TTL_DAYS"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "DEFAULT_EPHEMERAL_TRACE_TTL_DAYS: u32 = 7;", "DEFAULT_EPHEMERAL_TRACE_TTL_DAYS"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MAX_CAPABILITY_TOKEN_TTL_SECS: u64 = 900;", "MAX_CAPABILITY_TOKEN_TTL_SECS"],
  ["crates/jeo-bot-policy/src/capability_token.rs", "MAX_CAPABILITY_TOKEN_TTL_SECS: u64 = 900;", "MAX_CAPABILITY_TOKEN_TTL_SECS"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MAX_CAPABILITY_ACTIONS: u32 = 32;", "MAX_CAPABILITY_ACTIONS"],
  ["crates/jeo-bot-policy/src/capability_token.rs", "MAX_CAPABILITY_ACTIONS: u32 = 32;", "MAX_CAPABILITY_ACTIONS"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "MAX_CAPABILITY_PATHS: u32 = 32;", "MAX_CAPABILITY_PATHS"],
  ["crates/jeo-bot-policy/src/capability_token.rs", "MAX_CAPABILITY_PATHS: u32 = 32;", "MAX_CAPABILITY_PATHS"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "pub enum MemorySensitivity", "MemorySensitivity enum"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "pub enum MemorySensitivity", "MemorySensitivity enum"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "pub enum PromotionGateVerdict", "PromotionGateVerdict enum"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "pub enum PromotionGateVerdict", "PromotionGateVerdict enum"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "pub enum SubagentRunState", "SubagentRunState enum"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "pub enum SubagentRunState", "SubagentRunState enum"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "pub fn can_subagent_transition(", "can_subagent_transition"],
  ["crates/jeo-bot-policy/src/promotion_gate.rs", "pub fn can_subagent_transition(", "can_subagent_transition"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "pub fn is_valid_capability_ttl(", "is_valid_capability_ttl"],
  ["crates/jeo-bot-policy/src/capability_token.rs", "pub fn is_valid_capability_ttl(", "is_valid_capability_ttl"],
  ["rattle/crates/promotion_gate_fsm/src/lib.rt", "pub fn is_lease_epoch_fenced(", "is_lease_epoch_fenced"],
  ["crates/jeo-bot-policy/src/capability_token.rs", "pub fn is_lease_epoch_fenced(", "is_lease_epoch_fenced"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "MIN_BOT_LOCAL_ACTIVE_TURNS: u32 = 5;", "MIN_BOT_LOCAL_ACTIVE_TURNS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "MIN_BOT_LOCAL_ACTIVE_TURNS: u32 = 5;", "MIN_BOT_LOCAL_ACTIVE_TURNS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "MAX_BOT_LOCAL_QUALITY_FAILURE_BPS: u32 = 1500;", "MAX_BOT_LOCAL_QUALITY_FAILURE_BPS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "MAX_BOT_LOCAL_QUALITY_FAILURE_BPS: u32 = 1500;", "MAX_BOT_LOCAL_QUALITY_FAILURE_BPS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "MIN_CONTRACT_EVAL_CASES: u32 = 3;", "MIN_CONTRACT_EVAL_CASES"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "MIN_CONTRACT_EVAL_CASES: u32 = 3;", "MIN_CONTRACT_EVAL_CASES"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "MAX_CONTRACT_DRAFT_REVISIONS: u32 = 3;", "MAX_CONTRACT_DRAFT_REVISIONS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "MAX_CONTRACT_DRAFT_REVISIONS: u32 = 3;", "MAX_CONTRACT_DRAFT_REVISIONS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "CONTRACT_OVERLAP_WARN_BPS: u32 = 5000;", "CONTRACT_OVERLAP_WARN_BPS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "CONTRACT_OVERLAP_WARN_BPS: u32 = 5000;", "CONTRACT_OVERLAP_WARN_BPS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "CONTRACT_OVERLAP_HARD_REJECT_BPS: u32 = 7500;", "CONTRACT_OVERLAP_HARD_REJECT_BPS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "CONTRACT_OVERLAP_HARD_REJECT_BPS: u32 = 7500;", "CONTRACT_OVERLAP_HARD_REJECT_BPS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "CONTRACT_STALE_IDLE_DAYS: u32 = 30;", "CONTRACT_STALE_IDLE_DAYS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "CONTRACT_STALE_IDLE_DAYS: u32 = 30;", "CONTRACT_STALE_IDLE_DAYS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "CONTRACT_STALE_DECAY_MILLI: u32 = 500;", "CONTRACT_STALE_DECAY_MILLI"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "CONTRACT_STALE_DECAY_MILLI: u32 = 500;", "CONTRACT_STALE_DECAY_MILLI"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "CONTRACT_HIGH_FAILURE_RATE_BPS: u32 = 6000;", "CONTRACT_HIGH_FAILURE_RATE_BPS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "CONTRACT_HIGH_FAILURE_RATE_BPS: u32 = 6000;", "CONTRACT_HIGH_FAILURE_RATE_BPS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "MIN_DEBT_FAILURE_SAMPLE: u32 = 5;", "MIN_DEBT_FAILURE_SAMPLE"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "MIN_DEBT_FAILURE_SAMPLE: u32 = 5;", "MIN_DEBT_FAILURE_SAMPLE"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "CONTRACT_COOLDOWN_DAYS: u32 = 14;", "CONTRACT_COOLDOWN_DAYS"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "CONTRACT_COOLDOWN_DAYS: u32 = 14;", "CONTRACT_COOLDOWN_DAYS"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "pub enum VerifiedSkillState", "VerifiedSkillState enum"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "pub enum VerifiedSkillState", "VerifiedSkillState enum"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "pub enum VerifiedSkillScope", "VerifiedSkillScope enum"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "pub enum VerifiedSkillScope", "VerifiedSkillScope enum"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "pub fn can_verified_skill_transition(", "can_verified_skill_transition"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "pub fn can_verified_skill_transition(", "can_verified_skill_transition"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "pub fn can_promote_verified_skill_to_central(", "can_promote_verified_skill_to_central"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "pub fn can_promote_verified_skill_to_central(", "can_promote_verified_skill_to_central"],
  ["rattle/crates/verified_skill_fsm/src/lib.rt", "pub fn should_quarantine_for_skill_debt(", "should_quarantine_for_skill_debt"],
  ["crates/jeo-bot-policy/src/verified_skill_contract.rs", "pub fn should_quarantine_for_skill_debt(", "should_quarantine_for_skill_debt"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "PAIR_CODE_LEN: u32 = 8;", "PAIR_CODE_LEN"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "PAIR_CODE_LEN: u32 = 8;", "PAIR_CODE_LEN"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "PAIR_CODE_TTL_SECS: u64 = 600;", "PAIR_CODE_TTL_SECS"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "PAIR_CODE_TTL_SECS: u64 = 600;", "PAIR_CODE_TTL_SECS"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "MAX_PAIR_ATTEMPTS: u32 = 5;", "MAX_PAIR_ATTEMPTS"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "MAX_PAIR_ATTEMPTS: u32 = 5;", "MAX_PAIR_ATTEMPTS"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "MAX_PARTED_DEVICES: u32 = 200;", "MAX_PARTED_DEVICES"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "MAX_PARTED_DEVICES: u32 = 200;", "MAX_PARTED_DEVICES"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "POLL_HOLD_MAX_SECS: u64 = 25;", "POLL_HOLD_MAX_SECS"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "POLL_HOLD_MAX_SECS: u64 = 25;", "POLL_HOLD_MAX_SECS"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "MAX_PENDING_JOBS_PER_DEVICE: u32 = 16;", "MAX_PENDING_JOBS_PER_DEVICE"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "MAX_PENDING_JOBS_PER_DEVICE: u32 = 16;", "MAX_PENDING_JOBS_PER_DEVICE"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "MAX_COMPANION_URL_LEN: u32 = 120;", "MAX_COMPANION_URL_LEN"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "MAX_COMPANION_URL_LEN: u32 = 120;", "MAX_COMPANION_URL_LEN"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "pub enum PcDeviceState", "PcDeviceState enum"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "pub enum PcDeviceState", "PcDeviceState enum"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "pub enum PcJobState", "PcJobState enum"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "pub enum PcJobState", "PcJobState enum"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "pub fn can_pc_device_transition(", "can_pc_device_transition"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "pub fn can_pc_device_transition(", "can_pc_device_transition"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "pub fn can_pc_job_transition(", "can_pc_job_transition"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "pub fn can_pc_job_transition(", "can_pc_job_transition"],
  ["rattle/crates/pc_link_fsm/src/lib.rt", "pub fn clamp_poll_hold_secs(", "clamp_poll_hold_secs"],
  ["crates/jeo-bot-policy/src/pc_boundary.rs", "pub fn clamp_poll_hold_secs(", "clamp_poll_hold_secs"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "MIN_CONSECUTIVE_CLEAN_APPROVALS: u32 = 5;", "MIN_CONSECUTIVE_CLEAN_APPROVALS"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "MIN_CONSECUTIVE_CLEAN_APPROVALS: u32 = 5;", "MIN_CONSECUTIVE_CLEAN_APPROVALS"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "MIN_APPROVAL_GUARD_MS: u64 = 400;", "MIN_APPROVAL_GUARD_MS"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "MIN_APPROVAL_GUARD_MS: u64 = 400;", "MIN_APPROVAL_GUARD_MS"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "HIGH_BLAST_APPROVAL_GUARD_MS: u64 = 1200;", "HIGH_BLAST_APPROVAL_GUARD_MS"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "HIGH_BLAST_APPROVAL_GUARD_MS: u64 = 1200;", "HIGH_BLAST_APPROVAL_GUARD_MS"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "MAX_TRUST_PROFILE_SCOPE_CHARS: u32 = 120;", "MAX_TRUST_PROFILE_SCOPE_CHARS"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "MAX_TRUST_PROFILE_SCOPE_CHARS: u32 = 120;", "MAX_TRUST_PROFILE_SCOPE_CHARS"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "MAX_CALLSIGN_CHARS: u32 = 40;", "MAX_CALLSIGN_CHARS"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "MAX_CALLSIGN_CHARS: u32 = 40;", "MAX_CALLSIGN_CHARS"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "pub enum TrustLevel", "TrustLevel enum"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "pub enum TrustLevel", "TrustLevel enum"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "pub enum BlastRadius", "BlastRadius enum"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "pub enum BlastRadius", "BlastRadius enum"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "pub fn can_trust_level_transition(", "can_trust_level_transition"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "pub fn can_trust_level_transition(", "can_trust_level_transition"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "pub fn approval_guard_ms_for_blast(", "approval_guard_ms_for_blast"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "pub fn approval_guard_ms_for_blast(", "approval_guard_ms_for_blast"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "pub fn next_trust_level_after_clean_approval(", "next_trust_level_after_clean_approval"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "pub fn next_trust_level_after_clean_approval(", "next_trust_level_after_clean_approval"],
  ["rattle/crates/trust_ladder_fsm/src/lib.rt", "pub fn demote_trust_level_on_incident(", "demote_trust_level_on_incident"],
  ["crates/jeo-bot-policy/src/trust_ladder.rs", "pub fn demote_trust_level_on_incident(", "demote_trust_level_on_incident"],
];
for (const [file, needle, label] of constantChecks) {
  assertIncludes(file, needle, label);
}

// 4. Exact `can_transition` matrix parity (all 36 `(from, to) => bool` pairs) between `.rt` and `.rs`
function parseCanTransitionMap(relPath) {
  const src = read(relPath);
  const fnIdx = src.indexOf("pub fn can_transition(");
  if (fnIdx < 0) {
    errors.push(`${relPath}: missing pub fn can_transition`);
    return null;
  }
  const bodySlice = src.slice(fnIdx, src.indexOf("\n}\n", fnIdx) + 3);
  const states = ["Queued", "Running", "NeedsConfirm", "Done", "Failed", "Cancelled"];
  const map = new Map();
  const outerRe = /TaskState::(\w+)\s*=>\s*(true|false|match\s+to\s*\{([^}]*)\})/g;
  let outer;
  while ((outer = outerRe.exec(bodySlice)) !== null) {
    const fromState = outer[1];
    if (outer[2] === "true" || outer[2] === "false") {
      const val = outer[2] === "true";
      for (const toState of states) map.set(`${fromState}->${toState}`, val);
    } else {
      const innerRe = /TaskState::(\w+)\s*=>\s*(true|false)/g;
      let inner;
      while ((inner = innerRe.exec(outer[3])) !== null) {
        map.set(`${fromState}->${inner[1]}`, inner[2] === "true");
      }
    }
  }
  if (map.size !== 36) {
    errors.push(`${relPath}: expected 36 can_transition pairs, parsed ${map.size}`);
    return null;
  }
  return map;
}

const rtTransitions = parseCanTransitionMap("rattle/crates/task_fsm/src/lib.rt");
const rsTransitions = parseCanTransitionMap("crates/jeo-bot-policy/src/task_fsm.rs");
let transitionChecks = 0;
if (rtTransitions && rsTransitions) {
  for (const [edge, rtVal] of rtTransitions.entries()) {
    transitionChecks += 1;
    const rsVal = rsTransitions.get(edge);
    if (rsVal !== rtVal) {
      errors.push(`task_fsm can_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsVal}`);
    }
  }
}

// 5. Exact `can_session_transition` matrix parity (all 9 `(from, to) => bool` pairs) between `.rt` and `.rs`
function parseCanSessionTransitionMap(relPath) {
  const src = read(relPath);
  const fnIdx = src.indexOf("pub fn can_session_transition(");
  if (fnIdx < 0) {
    errors.push(`${relPath}: missing pub fn can_session_transition`);
    return null;
  }
  const bodySlice = src.slice(fnIdx, src.indexOf("\n}\n", fnIdx) + 3);
  const states = ["Active", "Paused", "Archived"];
  const map = new Map();
  const outerRe = /SessionStatus::(\w+)\s*=>\s*(true|false|match\s+to\s*\{([^}]*)\})/g;
  let outer;
  while ((outer = outerRe.exec(bodySlice)) !== null) {
    const fromState = outer[1];
    if (outer[2] === "true" || outer[2] === "false") {
      const val = outer[2] === "true";
      for (const toState of states) map.set(`${fromState}->${toState}`, val);
    } else {
      const innerRe = /SessionStatus::(\w+)\s*=>\s*(true|false)/g;
      let inner;
      while ((inner = innerRe.exec(outer[3])) !== null) {
        map.set(`${fromState}->${inner[1]}`, inner[2] === "true");
      }
    }
  }
  if (map.size !== 9) {
    errors.push(`${relPath}: expected 9 can_session_transition pairs, parsed ${map.size}`);
    return null;
  }
  return map;
}

const rtSessionTransitions = parseCanSessionTransitionMap("rattle/crates/room_fsm/src/lib.rt");
const rsSessionTransitions = parseCanSessionTransitionMap("crates/jeo-bot-policy/src/room_fsm.rs");
let sessionTransitionChecks = 0;
if (rtSessionTransitions && rsSessionTransitions) {
  for (const [edge, rtVal] of rtSessionTransitions.entries()) {
    sessionTransitionChecks += 1;
    const rsVal = rsSessionTransitions.get(edge);
    if (rsVal !== rtVal) {
      errors.push(`room_fsm can_session_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsVal}`);
    }
  }
}

// 6. Bidirectional `.antt` spec constant parity against `.rt`
let anttSpecChecks = 0;
for (const crate of RATTLE_CRATES) {
  const rtPath = `rattle/crates/${crate}/src/lib.rt`;
  const rtSrc = read(rtPath);
  const rtConsts = new Map();
  const rtConstRe = /pub const ([A-Z0-9_]+):\s*u(?:8|16|32|64)\s*=\s*(\d+);/g;
  let m;
  while ((m = rtConstRe.exec(rtSrc)) !== null) {
    rtConsts.set(m[1], m[2]);
  }
  const specsDir = path.join(root, `rattle/crates/${crate}/specs`);
  const specFiles = fs.readdirSync(specsDir).filter((f) => f.endsWith(".antt") && f !== "Lib.antt");
  const anttConsts = new Map();
  for (const sf of specFiles) {
    const anttPath = `rattle/crates/${crate}/specs/${sf}`;
    const anttSrc = read(anttPath);
    const anttConstRe = /abbrev pub ([a-z0-9_]+)\s*:\s*ℕ\s*\n\1\s*=\s*(\d+)/g;
    let am;
    while ((am = anttConstRe.exec(anttSrc)) !== null) {
      anttConsts.set(am[1].toUpperCase(), am[2]);
    }
  }
  for (const [name, rtVal] of rtConsts.entries()) {
    anttSpecChecks += 1;
    if (!anttConsts.has(name)) {
      errors.push(`${crate}: .rt constant ${name}=${rtVal} missing from specs/*.antt`);
    } else if (anttConsts.get(name) !== rtVal) {
      errors.push(`${crate}: constant ${name} mismatch (.rt=${rtVal} vs .antt=${anttConsts.get(name)})`);
    }
  }
  for (const [name, anttVal] of anttConsts.entries()) {
    if (!rtConsts.has(name)) {
      errors.push(`${crate}: specs/*.antt constant ${name}=${anttVal} missing from src/lib.rt`);
    }
  }
}

// 7. Ensure rattle/BUILD.bazel and rattle/README.md list every crate in RATTLE_CRATES
const rattleBuild = read("rattle/BUILD.bazel");
const rattleReadme = read("rattle/README.md");
for (const crate of RATTLE_CRATES) {
  if (!rattleBuild.includes(`//crates/${crate}:${crate}_files`)) {
    errors.push(`rattle/BUILD.bazel: missing //crates/${crate}:${crate}_files`);
  }
  if (!rattleReadme.includes(`crates/${crate}`)) {
    errors.push(`rattle/README.md: missing crates/${crate}`);
  }
}

// 8. Normalized body parity for pure mirrored policy functions between `.rt` and `.rs`
function stripCommentsAndWs(s) {
  return s
    .replace(/\/\/[^\n]*/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

function extractFnRecord(relPath, fnName) {
  const src = read(relPath);
  const sigNeedle = `pub fn ${fnName}(`;
  const start = src.indexOf(sigNeedle);
  if (start < 0) {
    errors.push(`${relPath}: missing ${sigNeedle}`);
    return null;
  }
  // Find parameter list end.
  let parenDepth = 0;
  let sigEnd = -1;
  for (let i = src.indexOf("(", start); i < src.length; i += 1) {
    const ch = src[i];
    if (ch === "(") parenDepth += 1;
    else if (ch === ")") {
      parenDepth -= 1;
      if (parenDepth === 0) {
        sigEnd = i;
        break;
      }
    }
  }
  if (sigEnd < 0) {
    errors.push(`${relPath}: unclosed signature for ${fnName}`);
    return null;
  }
  // Scan contract clauses (`requires { ... }` / `ensures { ... }`) until the function body `{`.
  let cursor = sigEnd + 1;
  let requiresText = "";
  let bodyStart = -1;
  while (cursor < src.length) {
    const ch = src[cursor];
    if (ch === "{") {
      // Check if preceded by `requires` or `ensures`.
      const before = src.slice(sigEnd + 1, cursor);
      const kwMatch = before.match(/\b(requires|ensures)\s*$/);
      let depth = 0;
      let close = -1;
      for (let j = cursor; j < src.length; j += 1) {
        if (src[j] === "{") depth += 1;
        else if (src[j] === "}") {
          depth -= 1;
          if (depth === 0) {
            close = j;
            break;
          }
        }
      }
      if (close < 0) {
        errors.push(`${relPath}: unclosed block in ${fnName}`);
        return null;
      }
      if (kwMatch) {
        if (kwMatch[1] === "requires") {
          requiresText = stripCommentsAndWs(src.slice(cursor + 1, close));
        }
        sigEnd = close;
        cursor = close + 1;
        continue;
      }
      bodyStart = cursor;
      return {
        requires: requiresText,
        body: stripCommentsAndWs(src.slice(bodyStart + 1, close)),
      };
    }
    cursor += 1;
  }
  errors.push(`${relPath}: missing body for ${fnName}`);
  return null;
}

function normalizeExpr(raw) {
  let s = stripCommentsAndWs(raw);
  // Normalize `.clamp(lo, hi)` -> `clamp(x, lo, hi)` (stripping optional trailing comma from rustfmt).
  s = s.replace(
    /\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\.clamp\(\s*([^,]+?)\s*,\s*([^,)]+?)\s*,?\s*\)/g,
    "clamp($1, $2, $3)",
  );
  // Normalize if x < lo { lo } else if x > hi { hi } else { x } -> clamp(x, lo, hi).
  s = s.replace(
    /\bif\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*<\s*([A-Z0-9_]+)\s*\{\s*\2\s*\}\s*else\s+if\s+\1\s*>\s*([A-Z0-9_]+)\s*\{\s*\3\s*\}\s*else\s*\{\s*\1\s*\}/g,
    "clamp($1, $2, $3)",
  );
  // Normalize inclusive range contains `(lo..=hi).contains(&x)` -> `in_range(x, lo, hi)`.
  s = s.replace(
    /\(\s*([A-Z0-9_]+)\s*\.\.=\s*([A-Z0-9_]+)\s*\)\s*\.contains\(\s*&\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)/g,
    "in_range($3, $1, $2)",
  );
  // Normalize `x >= lo && x <= hi` -> `in_range(x, lo, hi)`.
  s = s.replace(
    /\b([a-zA-Z_][a-zA-Z0-9_]*)\s*>=\s*([A-Z0-9_]+)\s*&&\s*\1\s*<=\s*([A-Z0-9_]+)/g,
    "in_range($1, $2, $3)",
  );
  // Normalize chained `a.min(b).min(c)` -> `min(min(a, b), c)`.
  let prev;
  do {
    prev = s;
    s = s.replace(
      /\b([a-zA-Z_][a-zA-Z0-9_(), ]*?)\.min\(\s*([a-zA-Z0-9_]+)\s*\)/g,
      "min($1, $2)",
    );
    s = s.replace(
      /\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\.max\(\s*([a-zA-Z0-9_]+)\s*\)/g,
      "max($1, $2)",
    );
  } while (s !== prev);
  // Normalize `if a > b { b } else { a }` -> `min(a, b)`.
  s = s.replace(
    /\bif\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*>\s*([a-zA-Z0-9_]+)\s*\{\s*\2\s*\}\s*else\s*\{\s*\1\s*\}/g,
    "min($1, $2)",
  );
  // Normalize `if a > b { a } else { b }` -> `max(a, b)`.
  s = s.replace(
    /\bif\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*>\s*([a-zA-Z0-9_]+)\s*\{\s*\1\s*\}\s*else\s*\{\s*\2\s*\}/g,
    "max($1, $2)",
  );
  // Normalize `1u64 << k` and the exact pow2 ladder -> `pow2(k)`.
  s = s.replace(/\b1u64\s*<<\s*([a-zA-Z_][a-zA-Z0-9_]*)\b/g, "pow2($1)");
  s = s.replace(
    /\bif\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*==\s*0\s*\{\s*1\s*\}\s*else\s+if\s+\1\s*==\s*1\s*\{\s*2\s*\}\s*else\s+if\s+\1\s*==\s*2\s*\{\s*4\s*\}\s*else\s+if\s+\1\s*==\s*3\s*\{\s*8\s*\}\s*else\s*\{\s*16\s*\}/g,
    "pow2($1)",
  );
  // Collapse `let clamped = min(scaled, ceil_backoff); min(clamped, MAX)` into `min(min(scaled, ceil_backoff), MAX)`.
  s = s.replace(
    /let\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*=\s*(min\([^;]+\))\s*;\s*min\(\s*\1\s*,\s*([^)]+)\s*\)/g,
    "min($2, $3)",
  );
  return s.replace(/\s+/g, " ").trim();
}

const SKILL_STATES = [
  "Observed",
  "Drafted",
  "Linted",
  "SandboxedEval",
  "NeedsConfirm",
  "Active",
  "Stale",
  "Quarantined",
  "Retired",
  "Rejected",
];

function parseEnumMatchMap(body, scrutinee, enumName, variants) {
  const re = new RegExp(`match\\s+${scrutinee}\\s*\\{([\\s\\S]*)\\}`);
  const m = body.match(re);
  if (!m) return null;
  const inner = m[1];
  const map = new Map();
  const armRe = /([^,]+?)\s*=>\s*([^,]+)(?:,|$)/g;
  let arm;
  let wildcard = null;
  while ((arm = armRe.exec(inner)) !== null) {
    const pat = arm[1].trim();
    const val = arm[2].trim();
    if (/^[a-z_][a-z0-9_]*$/.test(pat)) {
      wildcard = { ident: pat, val };
      continue;
    }
    const parts = pat.split("|").map((p) => p.trim());
    for (const p of parts) {
      const prefix = `${enumName}::`;
      if (!p.startsWith(prefix)) return null;
      const v = p.slice(prefix.length);
      map.set(v, val);
    }
  }
  if (wildcard) {
    for (const v of variants) {
      if (!map.has(v)) {
        map.set(v, wildcard.val === wildcard.ident ? `${enumName}::${v}` : wildcard.val);
      }
    }
  }
  return map;
}

function verifyBodyParity(fnName, rtPath, rsPath, mode) {
  const rt = extractFnRecord(rtPath, fnName);
  const rs = extractFnRecord(rsPath, fnName);
  if (!rt || !rs) return false;
  if (mode === "can_quarantine_skill") {
    const rtGuard = rt.body.match(/^if\s+([^{]+)\{\s*false\s*\}\s*else\s*\{([\s\S]*)\}$/);
    const rsGuard = rs.body.match(/^if\s+([^{]+)\{\s*false\s*\}\s*else\s*\{([\s\S]*)\}$/);
    if (!rtGuard || !rsGuard || stripCommentsAndWs(rtGuard[1]) !== stripCommentsAndWs(rsGuard[1])) {
      errors.push(`${fnName}: guard mismatch (.rt vs .rs)`);
      return false;
    }
    const rtMap = parseEnumMatchMap(rtGuard[2], "state", "SkillState", SKILL_STATES);
    const rsMap = parseEnumMatchMap(rsGuard[2], "state", "SkillState", SKILL_STATES);
    if (!rtMap || !rsMap || rtMap.size !== SKILL_STATES.length || rsMap.size !== SKILL_STATES.length) {
      errors.push(`${fnName}: failed to parse all ${SKILL_STATES.length} SkillState arms`);
      return false;
    }
    for (const st of SKILL_STATES) {
      if (rtMap.get(st) !== rsMap.get(st)) {
        errors.push(`${fnName}: arm mismatch on SkillState::${st}: .rt=${rtMap.get(st)} vs .rs=${rsMap.get(st)}`);
        return false;
      }
    }
    return true;
  }
  if (mode === "resolve_quarantine_restore_state") {
    const rtMap = parseEnumMatchMap(rt.body, "pre_state", "SkillState", SKILL_STATES);
    const rsMap = parseEnumMatchMap(rs.body, "pre_state", "SkillState", SKILL_STATES);
    if (!rtMap || !rsMap || rtMap.size !== SKILL_STATES.length || rsMap.size !== SKILL_STATES.length) {
      errors.push(`${fnName}: failed to parse all ${SKILL_STATES.length} SkillState arms`);
      return false;
    }
    for (const st of SKILL_STATES) {
      if (rtMap.get(st) !== rsMap.get(st)) {
        errors.push(`${fnName}: arm mismatch on SkillState::${st}: .rt=${rtMap.get(st)} vs .rs=${rsMap.get(st)}`);
        return false;
      }
    }
    return true;
  }
  if (mode === "next_failure_state") {
    if (!rt.requires.includes("max_failures > 0")) {
      errors.push(`${fnName}: .rt missing requires { max_failures > 0 }`);
      return false;
    }
    const rsGuardMatch = rs.body.match(/^let\s+threshold\s*=\s*max_failures\.max\(1\)\s*;\s*(.*)$/);
    if (!rsGuardMatch) {
      errors.push(`${fnName}: .rs missing max_failures.max(1) runtime guard`);
      return false;
    }
    const normRt = normalizeExpr(rt.body);
    const normRs = normalizeExpr(rsGuardMatch[1].replace(/\bthreshold\b/g, "max_failures"));
    if (normRt !== normRs) {
      errors.push(`${fnName}: normalized body mismatch\n    .rt: ${normRt}\n    .rs: ${normRs}`);
      return false;
    }
    return true;
  }
  const normRt = normalizeExpr(rt.body);
  const normRs = normalizeExpr(rs.body);
  if (normRt !== normRs) {
    errors.push(`${fnName}: normalized body mismatch\n    .rt: ${normRt}\n    .rs: ${normRs}`);
    return false;
  }
  return true;
}

const bodyParityTargets = [
  ["can_quarantine_skill", "rattle/crates/skill_lifecycle_fsm/src/lib.rt", "crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "can_quarantine_skill"],
  ["resolve_quarantine_restore_state", "rattle/crates/skill_lifecycle_fsm/src/lib.rt", "crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs", "resolve_quarantine_restore_state"],
  ["next_channel_poll_backoff_secs", "rattle/crates/policy_gate/src/lib.rt", "crates/jeo-bot-policy/src/policy_gate.rs", "expr"],
  ["is_valid_channel_poll_interval", "rattle/crates/policy_gate/src/lib.rt", "crates/jeo-bot-policy/src/policy_gate.rs", "expr"],
  ["clamp_router_cooldown_secs", "rattle/crates/policy_gate/src/lib.rt", "crates/jeo-bot-policy/src/policy_gate.rs", "expr"],
  ["next_failure_state", "rattle/crates/scheduler_fsm/src/lib.rt", "crates/jeo-bot-policy/src/scheduler_fsm.rs", "next_failure_state"],
  ["clamp_max_hops", "rattle/crates/room_fsm/src/lib.rt", "crates/jeo-bot-policy/src/room_fsm.rs", "expr"],
  ["clamp_max_turns", "rattle/crates/room_fsm/src/lib.rt", "crates/jeo-bot-policy/src/room_fsm.rs", "expr"],
  ["clamp_sandbox_timeout_secs", "rattle/crates/sandbox_mode_fsm/src/lib.rt", "crates/jeo-bot-policy/src/sandbox_mode_fsm.rs", "expr"],
  ["is_plugin_manifest_size_allowed", "rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "expr"],
  ["is_plugin_file_count_allowed", "rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "expr"],
  ["can_retry_steer", "rattle/crates/agent_steer_fsm/src/lib.rt", "crates/jeo-bot-policy/src/agent_steer_fsm.rs", "expr"],
  ["can_reroute_steer", "rattle/crates/agent_steer_fsm/src/lib.rt", "crates/jeo-bot-policy/src/agent_steer_fsm.rs", "expr"],
  ["clamp_subagent_step_budget", "rattle/crates/promotion_gate_fsm/src/lib.rt", "crates/jeo-bot-policy/src/promotion_gate.rs", "expr"],
  ["available_subagent_slots", "rattle/crates/promotion_gate_fsm/src/lib.rt", "crates/jeo-bot-policy/src/promotion_gate.rs", "expr"],
  ["is_valid_capability_ttl", "rattle/crates/promotion_gate_fsm/src/lib.rt", "crates/jeo-bot-policy/src/capability_token.rs", "expr"],
  ["is_lease_epoch_fenced", "rattle/crates/promotion_gate_fsm/src/lib.rt", "crates/jeo-bot-policy/src/capability_token.rs", "expr"],
  ["can_promote_verified_skill_to_central", "rattle/crates/verified_skill_fsm/src/lib.rt", "crates/jeo-bot-policy/src/verified_skill_contract.rs", "expr"],
  ["should_quarantine_for_skill_debt", "rattle/crates/verified_skill_fsm/src/lib.rt", "crates/jeo-bot-policy/src/verified_skill_contract.rs", "expr"],
  ["clamp_poll_hold_secs", "rattle/crates/pc_link_fsm/src/lib.rt", "crates/jeo-bot-policy/src/pc_boundary.rs", "expr"],
  ["can_enqueue_pc_job", "rattle/crates/pc_link_fsm/src/lib.rt", "crates/jeo-bot-policy/src/pc_boundary.rs", "expr"],
  ["is_pair_attempt_allowed", "rattle/crates/pc_link_fsm/src/lib.rt", "crates/jeo-bot-policy/src/pc_boundary.rs", "expr"],
  ["approval_guard_ms_for_blast", "rattle/crates/trust_ladder_fsm/src/lib.rt", "crates/jeo-bot-policy/src/trust_ladder.rs", "expr"],
  ["next_trust_level_after_clean_approval", "rattle/crates/trust_ladder_fsm/src/lib.rt", "crates/jeo-bot-policy/src/trust_ladder.rs", "expr"],
  ["demote_trust_level_on_incident", "rattle/crates/trust_ladder_fsm/src/lib.rt", "crates/jeo-bot-policy/src/trust_ladder.rs", "expr"],
];

// 8b. Exact `can_plugin_transition` (36 pairs) and `can_steer_run` (72 pairs) matrix parity.
function parseTwoEnumMatrix(relPath, fnName, outerEnum, outerStates, innerEnum, innerStates) {
  const src = read(relPath);
  const fnIdx = src.indexOf(`pub fn ${fnName}(`);
  if (fnIdx < 0) {
    errors.push(`${relPath}: missing pub fn ${fnName}`);
    return null;
  }
  const bodySlice = src.slice(fnIdx, src.indexOf("\n}\n", fnIdx) + 3);
  const map = new Map();
  const outerRe = new RegExp(`${outerEnum}::(\\w+)\\s*=>\\s*(true|false|match\\s+\\w+\\s*\\{([^}]*)\\})`, "g");
  let outer;
  while ((outer = outerRe.exec(bodySlice)) !== null) {
    const fromState = outer[1];
    if (outer[2] === "true" || outer[2] === "false") {
      const val = outer[2] === "true";
      for (const toState of innerStates) map.set(`${fromState}->${toState}`, val);
    } else {
      const innerRe = new RegExp(`${innerEnum}::(\\w+)\\s*=>\\s*(true|false)`, "g");
      let inner;
      while ((inner = innerRe.exec(outer[3])) !== null) {
        map.set(`${fromState}->${inner[1]}`, inner[2] === "true");
      }
    }
  }
  const expected = outerStates.length * innerStates.length;
  if (map.size !== expected) {
    errors.push(`${relPath}: expected ${expected} ${fnName} pairs, parsed ${map.size}`);
    return null;
  }
  return map;
}

const PLUGIN_STATES = ["Registered", "Verified", "Active", "Disabled", "Revoked", "Quarantined"];
const rtPluginT = parseTwoEnumMatrix(
  "rattle/crates/plugin_lifecycle_fsm/src/lib.rt",
  "can_plugin_transition",
  "PluginLifecycleState",
  PLUGIN_STATES,
  "PluginLifecycleState",
  PLUGIN_STATES,
);
const rsPluginT = parseTwoEnumMatrix(
  "crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs",
  "can_plugin_transition",
  "PluginLifecycleState",
  PLUGIN_STATES,
  "PluginLifecycleState",
  PLUGIN_STATES,
);
let pluginTransitionChecks = 0;
if (rtPluginT && rsPluginT) {
  for (const [edge, rtVal] of rtPluginT.entries()) {
    pluginTransitionChecks += 1;
    if (rsPluginT.get(edge) !== rtVal) {
      errors.push(`plugin_lifecycle_fsm can_plugin_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsPluginT.get(edge)}`);
    }
  }
}

const AGENT_FSM_STATES = ["Queued", "Running", "Paused", "NeedsConfirm", "Blocked", "Completed", "Failed", "Cancelled"];
const AGENT_STEER_ACTIONS = ["Retry", "FallbackModel", "FallbackTool", "SkipStep", "RerouteBot", "Pause", "Resume", "Cancel", "ApplyOwnerDecision"];
const rtSteerT = parseTwoEnumMatrix(
  "rattle/crates/agent_steer_fsm/src/lib.rt",
  "can_steer_run",
  "AgentRunFsmState",
  AGENT_FSM_STATES,
  "AgentSteerAction",
  AGENT_STEER_ACTIONS,
);
const rsSteerT = parseTwoEnumMatrix(
  "crates/jeo-bot-policy/src/agent_steer_fsm.rs",
  "can_steer_run",
  "AgentRunFsmState",
  AGENT_FSM_STATES,
  "AgentSteerAction",
  AGENT_STEER_ACTIONS,
);
let agentSteerChecks = 0;
if (rtSteerT && rsSteerT) {
  for (const [edge, rtVal] of rtSteerT.entries()) {
    agentSteerChecks += 1;
    if (rsSteerT.get(edge) !== rtVal) {
      errors.push(`agent_steer_fsm can_steer_run mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsSteerT.get(edge)}`);
    }
  }
}

const SUBAGENT_STATES = ["Queued", "Running", "WaitingConfirm", "Done", "Failed", "Killed"];
const rtSubagentT = parseTwoEnumMatrix(
  "rattle/crates/promotion_gate_fsm/src/lib.rt",
  "can_subagent_transition",
  "SubagentRunState",
  SUBAGENT_STATES,
  "SubagentRunState",
  SUBAGENT_STATES,
);
const rsSubagentT = parseTwoEnumMatrix(
  "crates/jeo-bot-policy/src/promotion_gate.rs",
  "can_subagent_transition",
  "SubagentRunState",
  SUBAGENT_STATES,
  "SubagentRunState",
  SUBAGENT_STATES,
);
let subagentTransitionChecks = 0;
if (rtSubagentT && rsSubagentT) {
  for (const [edge, rtVal] of rtSubagentT.entries()) {
    subagentTransitionChecks += 1;
    if (rsSubagentT.get(edge) !== rtVal) {
      errors.push(`promotion_gate_fsm can_subagent_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsSubagentT.get(edge)}`);
    }
  }
}

const VERIFIED_SKILL_STATES = ["Drafted", "Replaying", "NeedsConfirm", "Active", "CentralVerified", "Quarantined", "Retired"];
const rtVerifiedT = parseTwoEnumMatrix(
  "rattle/crates/verified_skill_fsm/src/lib.rt",
  "can_verified_skill_transition",
  "VerifiedSkillState",
  VERIFIED_SKILL_STATES,
  "VerifiedSkillState",
  VERIFIED_SKILL_STATES,
);
const rsVerifiedT = parseTwoEnumMatrix(
  "crates/jeo-bot-policy/src/verified_skill_contract.rs",
  "can_verified_skill_transition",
  "VerifiedSkillState",
  VERIFIED_SKILL_STATES,
  "VerifiedSkillState",
  VERIFIED_SKILL_STATES,
);
let verifiedSkillTransitionChecks = 0;
if (rtVerifiedT && rsVerifiedT) {
  for (const [edge, rtVal] of rtVerifiedT.entries()) {
    verifiedSkillTransitionChecks += 1;
    if (rsVerifiedT.get(edge) !== rtVal) {
      errors.push(`verified_skill_fsm can_verified_skill_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsVerifiedT.get(edge)}`);
    }
  }
}

const PC_DEVICE_STATES = ["Pairing", "Online", "Offline", "Revoked"];
const rtPcDevT = parseTwoEnumMatrix(
  "rattle/crates/pc_link_fsm/src/lib.rt",
  "can_pc_device_transition",
  "PcDeviceState",
  PC_DEVICE_STATES,
  "PcDeviceState",
  PC_DEVICE_STATES,
);
const rsPcDevT = parseTwoEnumMatrix(
  "crates/jeo-bot-policy/src/pc_boundary.rs",
  "can_pc_device_transition",
  "PcDeviceState",
  PC_DEVICE_STATES,
  "PcDeviceState",
  PC_DEVICE_STATES,
);
let pcDeviceTransitionChecks = 0;
if (rtPcDevT && rsPcDevT) {
  for (const [edge, rtVal] of rtPcDevT.entries()) {
    pcDeviceTransitionChecks += 1;
    if (rsPcDevT.get(edge) !== rtVal) {
      errors.push(`pc_link_fsm can_pc_device_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsPcDevT.get(edge)}`);
    }
  }
}

const PC_JOB_STATES = ["Queued", "Leased", "Done", "Failed", "Cancelled"];
const rtPcJobT = parseTwoEnumMatrix(
  "rattle/crates/pc_link_fsm/src/lib.rt",
  "can_pc_job_transition",
  "PcJobState",
  PC_JOB_STATES,
  "PcJobState",
  PC_JOB_STATES,
);
const rsPcJobT = parseTwoEnumMatrix(
  "crates/jeo-bot-policy/src/pc_boundary.rs",
  "can_pc_job_transition",
  "PcJobState",
  PC_JOB_STATES,
  "PcJobState",
  PC_JOB_STATES,
);
let pcJobTransitionChecks = 0;
if (rtPcJobT && rsPcJobT) {
  for (const [edge, rtVal] of rtPcJobT.entries()) {
    pcJobTransitionChecks += 1;
    if (rsPcJobT.get(edge) !== rtVal) {
      errors.push(`pc_link_fsm can_pc_job_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsPcJobT.get(edge)}`);
    }
  }
}

const TRUST_LEVEL_STATES = ["L0PreviewOnly", "L1SafeReadAuto", "L2RoutineAutonomous", "L3HardGate"];
const rtTrustT = parseTwoEnumMatrix(
  "rattle/crates/trust_ladder_fsm/src/lib.rt",
  "can_trust_level_transition",
  "TrustLevel",
  TRUST_LEVEL_STATES,
  "TrustLevel",
  TRUST_LEVEL_STATES,
);
const rsTrustT = parseTwoEnumMatrix(
  "crates/jeo-bot-policy/src/trust_ladder.rs",
  "can_trust_level_transition",
  "TrustLevel",
  TRUST_LEVEL_STATES,
  "TrustLevel",
  TRUST_LEVEL_STATES,
);
let trustLadderTransitionChecks = 0;
if (rtTrustT && rsTrustT) {
  for (const [edge, rtVal] of rtTrustT.entries()) {
    trustLadderTransitionChecks += 1;
    if (rsTrustT.get(edge) !== rtVal) {
      errors.push(`trust_ladder_fsm can_trust_level_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsTrustT.get(edge)}`);
    }
  }
}
let bodyParityChecks = 0;
for (const [fnName, rtPath, rsPath, mode] of bodyParityTargets) {
  if (verifyBodyParity(fnName, rtPath, rsPath, mode)) {
    bodyParityChecks += 1;
  }
}

// 9. Zero unsafe across all Rust crates (especially policy and bots)
for (const entry of fs.readdirSync(path.join(root, "crates"), { withFileTypes: true })) {
  if (!entry.isDirectory()) continue;
  const crateDir = path.join(root, "crates", entry.name, "src");
  if (!fs.existsSync(crateDir)) continue;
  const rootFile = fs.existsSync(path.join(crateDir, "lib.rs"))
    ? `crates/${entry.name}/src/lib.rs`
    : `crates/${entry.name}/src/main.rs`;
  assertIncludes(rootFile, "#![forbid(unsafe_code)]", "#![forbid(unsafe_code)]");
  for (const rsFile of listFilesRecursive(crateDir).filter((f) => f.endsWith(".rs"))) {
    const content = fs.readFileSync(rsFile, "utf8");
    const rel = path.relative(root, rsFile);
    if (/\bunsafe\s*(\{|fn\b|impl\b|trait\b)/.test(content)) {
      errors.push(`${rel}: contains unsafe block/item`);
    }
  }
}

if (errors.length > 0) {
  console.error("Rattle parity check FAILED:");
  for (const err of errors) console.error(`  - ${err}`);
  process.exit(1);
}

console.log(
  JSON.stringify(
    {
      ok: true,
      rattleCrates: RATTLE_CRATES,
      pinnedCommit: EXPECTED_COMMIT,
      constantChecks: constantChecks.length,
      transitionChecks,
      sessionTransitionChecks,
      pluginTransitionChecks,
      agentSteerChecks,
      subagentTransitionChecks,
      verifiedSkillTransitionChecks,
      pcDeviceTransitionChecks,
      pcJobTransitionChecks,
      trustLadderTransitionChecks,
      anttSpecChecks,
      bodyParityChecks,
      rattleCompilerExecuted: false,
      note: "Static parity verified; formal Rattle/AnTT proof checking requires x86-64 Linux + Bazel.",
    },
    null,
    2,
  ),
);
