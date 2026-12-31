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
const RATTLE_CRATES = ["policy_gate", "room_fsm", "env_filter", "scheduler_fsm", "task_fsm", "items_fsm", "skill_lifecycle_fsm", "plugin_lifecycle_fsm", "webhook_ledger_fsm", "peer_acl_fsm"];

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
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_CHANNEL_WEBHOOK_BODY_BYTES: u32 = 262144;", "MAX_CHANNEL_WEBHOOK_BODY_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_CHANNEL_WEBHOOK_BODY_BYTES: u32 = 262144;", "MAX_CHANNEL_WEBHOOK_BODY_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_ROUTER_FALLBACK_HOPS: u32 = 5;", "MAX_ROUTER_FALLBACK_HOPS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_ROUTER_FALLBACK_HOPS: u32 = 5;", "MAX_ROUTER_FALLBACK_HOPS"],
  ["rattle/crates/policy_gate/src/lib.rt", "ROUTER_CIRCUIT_BREAKER_THRESHOLD: u32 = 3;", "ROUTER_CIRCUIT_BREAKER_THRESHOLD"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "ROUTER_CIRCUIT_BREAKER_THRESHOLD: u32 = 3;", "ROUTER_CIRCUIT_BREAKER_THRESHOLD"],
  ["rattle/crates/policy_gate/src/lib.rt", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS: u64 = 60;", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS: u64 = 60;", "ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_REQUEST_BODY_BYTES: u32 = 1048576;", "MAX_PROXY_REQUEST_BODY_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_REQUEST_BODY_BYTES: u32 = 1048576;", "MAX_PROXY_REQUEST_BODY_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_MULTIMODAL_BODY_BYTES: u32 = 50331648;", "MAX_PROXY_MULTIMODAL_BODY_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_MULTIMODAL_BODY_BYTES: u32 = 50331648;", "MAX_PROXY_MULTIMODAL_BODY_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_TOOLS: u32 = 64;", "MAX_PROXY_TOOLS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_TOOLS: u32 = 64;", "MAX_PROXY_TOOLS"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_TOOL_SCHEMA_BYTES: u32 = 32768;", "MAX_PROXY_TOOL_SCHEMA_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_TOOL_SCHEMA_BYTES: u32 = 32768;", "MAX_PROXY_TOOL_SCHEMA_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_TOTAL_TOOLS_BYTES: u32 = 262144;", "MAX_PROXY_TOTAL_TOOLS_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_TOTAL_TOOLS_BYTES: u32 = 262144;", "MAX_PROXY_TOTAL_TOOLS_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_TOOL_DESCRIPTION_CHARS: u32 = 8192;", "MAX_PROXY_TOOL_DESCRIPTION_CHARS"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_TOOL_DESCRIPTION_CHARS: u32 = 8192;", "MAX_PROXY_TOOL_DESCRIPTION_CHARS"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_IMAGES_PER_REQUEST: u32 = 8;", "MAX_PROXY_IMAGES_PER_REQUEST"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_IMAGES_PER_REQUEST: u32 = 8;", "MAX_PROXY_IMAGES_PER_REQUEST"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_IMAGE_DECODED_BYTES: u32 = 4194304;", "MAX_PROXY_IMAGE_DECODED_BYTES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_IMAGE_DECODED_BYTES: u32 = 4194304;", "MAX_PROXY_IMAGE_DECODED_BYTES"],
  ["rattle/crates/policy_gate/src/lib.rt", "MAX_PROXY_MESSAGES: u32 = 128;", "MAX_PROXY_MESSAGES"],
  ["crates/jeo-bot-policy/src/policy_gate.rs", "MAX_PROXY_MESSAGES: u32 = 128;", "MAX_PROXY_MESSAGES"],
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
  ["rattle/crates/items_fsm/src/lib.rt", "MAX_ITEM_TITLE_CHARS: u32 = 200;", "MAX_ITEM_TITLE_CHARS"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "MAX_ITEM_TITLE_CHARS: u32 = 200;", "MAX_ITEM_TITLE_CHARS"],
  ["rattle/crates/items_fsm/src/lib.rt", "MAX_ITEM_QUESTION_CHARS: u32 = 140;", "MAX_ITEM_QUESTION_CHARS"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "MAX_ITEM_QUESTION_CHARS: u32 = 140;", "MAX_ITEM_QUESTION_CHARS"],
  ["rattle/crates/items_fsm/src/lib.rt", "MAX_ITEM_QUESTION_OPTIONS: u32 = 8;", "MAX_ITEM_QUESTION_OPTIONS"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "MAX_ITEM_QUESTION_OPTIONS: u32 = 8;", "MAX_ITEM_QUESTION_OPTIONS"],
  ["rattle/crates/items_fsm/src/lib.rt", "WAITING_CHECKBACK_SECS: u64 = 259200;", "WAITING_CHECKBACK_SECS"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "WAITING_CHECKBACK_SECS: u64 = 259200;", "WAITING_CHECKBACK_SECS"],
  ["rattle/crates/items_fsm/src/lib.rt", "MAX_ITEM_LINKS: u32 = 1000;", "MAX_ITEM_LINKS"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "MAX_ITEM_LINKS: u32 = 1000;", "MAX_ITEM_LINKS"],
  ["rattle/crates/items_fsm/src/lib.rt", "pub fn can_transition(from: ItemState, to: ItemState) -> bool", "items_fsm can_transition"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "pub fn can_transition(from: ItemState, to: ItemState) -> bool", "items_fsm can_transition"],
  ["rattle/crates/items_fsm/src/lib.rt", "pub fn is_terminal_item_state(state: ItemState) -> bool", "is_terminal_item_state"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "pub fn is_terminal_item_state(state: ItemState) -> bool", "is_terminal_item_state"],
  ["rattle/crates/items_fsm/src/lib.rt", "pub fn can_close_item(", "can_close_item"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "pub fn can_close_item(", "can_close_item"],
  ["rattle/crates/items_fsm/src/lib.rt", "pub fn is_valid_option_count(option_count: u32) -> bool", "is_valid_option_count"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "pub fn is_valid_option_count(option_count: u32) -> bool", "is_valid_option_count"],
  ["rattle/crates/items_fsm/src/lib.rt", "pub fn is_valid_recommended_option(recommended_1based: u32, option_count: u32) -> bool", "is_valid_recommended_option"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "pub fn is_valid_recommended_option(recommended_1based: u32, option_count: u32) -> bool", "is_valid_recommended_option"],
  ["rattle/crates/items_fsm/src/lib.rt", "pub fn is_waiting_checkback_due(waiting_elapsed_secs: u64, has_linked_wake: bool) -> bool", "is_waiting_checkback_due"],
  ["crates/jeo-bot-policy/src/items_fsm.rs", "pub fn is_waiting_checkback_due(waiting_elapsed_secs: u64, has_linked_wake: bool) -> bool", "is_waiting_checkback_due"],
  ["rattle/crates/items_fsm/src/lib.rt", "pub enum ItemState", "ItemState enum"],
  ["crates/jeo-bot-types/src/items.rs", "pub enum ItemState", "ItemState enum"],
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
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "PLUGIN_MANIFEST_VERSION: u32 = 2;", "PLUGIN_MANIFEST_VERSION"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "PLUGIN_MANIFEST_VERSION: u32 = 2;", "PLUGIN_MANIFEST_VERSION"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "MAX_PLUGIN_CAPABILITIES: u32 = 15;", "MAX_PLUGIN_CAPABILITIES"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "MAX_PLUGIN_CAPABILITIES: u32 = 15;", "MAX_PLUGIN_CAPABILITIES"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "MAX_SANDBOXED_UI_BYTES: u32 = 131072;", "MAX_SANDBOXED_UI_BYTES"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "MAX_SANDBOXED_UI_BYTES: u32 = 131072;", "MAX_SANDBOXED_UI_BYTES"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "PLUGIN_HOOK_TIMEOUT_MS: u64 = 2000;", "PLUGIN_HOOK_TIMEOUT_MS"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "PLUGIN_HOOK_TIMEOUT_MS: u64 = 2000;", "PLUGIN_HOOK_TIMEOUT_MS"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "PLUGIN_KILLLIST_TTL_SECS: u64 = 21600;", "PLUGIN_KILLLIST_TTL_SECS"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "PLUGIN_KILLLIST_TTL_SECS: u64 = 21600;", "PLUGIN_KILLLIST_TTL_SECS"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "PLUGIN_WORKER_MAX_ACTIVE: u32 = 5;", "PLUGIN_WORKER_MAX_ACTIVE"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "PLUGIN_WORKER_MAX_ACTIVE: u32 = 5;", "PLUGIN_WORKER_MAX_ACTIVE"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub enum PluginLifecycleState", "PluginLifecycleState enum"],
  ["crates/jeo-bot-types/src/plugins.rs", "pub enum PluginLifecycleState", "PluginLifecycleState enum"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn is_terminal_plugin_state(", "is_terminal_plugin_state"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn is_terminal_plugin_state(", "is_terminal_plugin_state"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn can_transition(from: PluginLifecycleState, to: PluginLifecycleState) -> bool", "plugin_lifecycle_fsm can_transition"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn can_transition(from: PluginLifecycleState, to: PluginLifecycleState) -> bool", "plugin_lifecycle_fsm can_transition"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn check_plugin_transition(", "check_plugin_transition"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn check_plugin_transition(", "check_plugin_transition"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn can_activate_plugin(", "can_activate_plugin"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn can_activate_plugin(", "can_activate_plugin"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn is_sandboxed_ui_size_allowed(", "is_sandboxed_ui_size_allowed"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn is_sandboxed_ui_size_allowed(", "is_sandboxed_ui_size_allowed"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn is_killlist_cache_fresh(", "is_killlist_cache_fresh"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn is_killlist_cache_fresh(", "is_killlist_cache_fresh"],
  ["rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "pub fn can_acquire_worker_slot(", "can_acquire_worker_slot"],
  ["crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "pub fn can_acquire_worker_slot(", "can_acquire_worker_slot"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_BODY_BYTES: u32 = 102400;", "WEBHOOK_MAX_BODY_BYTES"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_BODY_BYTES: u32 = 102400;", "WEBHOOK_MAX_BODY_BYTES"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_WHERE_CLAUSES: u32 = 8;", "WEBHOOK_MAX_WHERE_CLAUSES"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_WHERE_CLAUSES: u32 = 8;", "WEBHOOK_MAX_WHERE_CLAUSES"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_IN_VALUES: u32 = 10;", "WEBHOOK_MAX_IN_VALUES"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_IN_VALUES: u32 = 10;", "WEBHOOK_MAX_IN_VALUES"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_PICK_FIELDS: u32 = 12;", "WEBHOOK_MAX_PICK_FIELDS"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_PICK_FIELDS: u32 = 12;", "WEBHOOK_MAX_PICK_FIELDS"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_PATH_LENGTH: u32 = 200;", "WEBHOOK_MAX_PATH_LENGTH"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_PATH_LENGTH: u32 = 200;", "WEBHOOK_MAX_PATH_LENGTH"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_VALUE_LENGTH: u32 = 200;", "WEBHOOK_MAX_VALUE_LENGTH"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_VALUE_LENGTH: u32 = 200;", "WEBHOOK_MAX_VALUE_LENGTH"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_SUBJECT_LENGTH: u32 = 256;", "WEBHOOK_MAX_SUBJECT_LENGTH"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_SUBJECT_LENGTH: u32 = 256;", "WEBHOOK_MAX_SUBJECT_LENGTH"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_RULE_BYTES: u32 = 2560;", "WEBHOOK_MAX_RULE_BYTES"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_RULE_BYTES: u32 = 2560;", "WEBHOOK_MAX_RULE_BYTES"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_JSON_DEPTH: u32 = 128;", "WEBHOOK_MAX_JSON_DEPTH"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_JSON_DEPTH: u32 = 128;", "WEBHOOK_MAX_JSON_DEPTH"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_JSON_NODES: u32 = 100000;", "WEBHOOK_MAX_JSON_NODES"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_JSON_NODES: u32 = 100000;", "WEBHOOK_MAX_JSON_NODES"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_HOOK_HOURLY_CAP: u32 = 200;", "WEBHOOK_HOOK_HOURLY_CAP"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_HOOK_HOURLY_CAP: u32 = 200;", "WEBHOOK_HOOK_HOURLY_CAP"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_ACCOUNT_HOURLY_CAP: u32 = 300;", "WEBHOOK_ACCOUNT_HOURLY_CAP"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_ACCOUNT_HOURLY_CAP: u32 = 300;", "WEBHOOK_ACCOUNT_HOURLY_CAP"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_DAILY_CAP: u32 = 10000;", "WEBHOOK_DAILY_CAP"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_DAILY_CAP: u32 = 10000;", "WEBHOOK_DAILY_CAP"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "WEBHOOK_MAX_FENCED_TEXT_CHARS: u32 = 4096;", "WEBHOOK_MAX_FENCED_TEXT_CHARS"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WEBHOOK_MAX_FENCED_TEXT_CHARS: u32 = 4096;", "WEBHOOK_MAX_FENCED_TEXT_CHARS"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub enum WebhookCallState", "WebhookCallState enum"],
  ["crates/jeo-bot-types/src/wave4.rs", "pub enum WebhookCallState", "WebhookCallState enum"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub fn is_terminal_webhook_call_state(", "is_terminal_webhook_call_state"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "pub fn is_terminal_webhook_call_state(", "is_terminal_webhook_call_state"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub fn can_transition(from: WebhookCallState, to: WebhookCallState) -> bool", "webhook_ledger_fsm can_transition"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "pub fn can_transition(from: WebhookCallState, to: WebhookCallState) -> bool", "webhook_ledger_fsm can_transition"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub fn check_webhook_transition(", "check_webhook_transition"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "pub fn check_webhook_transition(", "check_webhook_transition"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub fn is_epoch_fresh(", "is_epoch_fresh"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "pub fn is_epoch_fresh(", "is_epoch_fresh"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub fn is_webhook_body_allowed(", "is_webhook_body_allowed"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "pub fn is_webhook_body_allowed(", "is_webhook_body_allowed"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub fn effective_hook_hourly_cap(", "effective_hook_hourly_cap"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "pub fn effective_hook_hourly_cap(", "effective_hook_hourly_cap"],
  ["rattle/crates/webhook_ledger_fsm/src/lib.rt", "pub fn can_grant_start(", "can_grant_start"],
  ["crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "pub fn can_grant_start(", "can_grant_start"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "UDS_MAX_FRAME_BYTES: u32 = 262144;", "UDS_MAX_FRAME_BYTES"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "UDS_MAX_FRAME_BYTES: u32 = 262144;", "UDS_MAX_FRAME_BYTES"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "UDS_MAX_CONCURRENT_PEERS: u32 = 32;", "UDS_MAX_CONCURRENT_PEERS"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "UDS_MAX_CONCURRENT_PEERS: u32 = 32;", "UDS_MAX_CONCURRENT_PEERS"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "UDS_MAX_METHODS_PER_ROLE: u32 = 12;", "UDS_MAX_METHODS_PER_ROLE"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "UDS_MAX_METHODS_PER_ROLE: u32 = 12;", "UDS_MAX_METHODS_PER_ROLE"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "UDS_TOKEN_MIN_BYTES: u32 = 32;", "UDS_TOKEN_MIN_BYTES"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "UDS_TOKEN_MIN_BYTES: u32 = 32;", "UDS_TOKEN_MIN_BYTES"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "UDS_REQUEST_TIMEOUT_MS: u64 = 15000;", "UDS_REQUEST_TIMEOUT_MS"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "UDS_REQUEST_TIMEOUT_MS: u64 = 15000;", "UDS_REQUEST_TIMEOUT_MS"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "UDS_DEFAULT_TTL_SECS: u64 = 3600;", "UDS_DEFAULT_TTL_SECS"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "UDS_DEFAULT_TTL_SECS: u64 = 3600;", "UDS_DEFAULT_TTL_SECS"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "pub enum PeerSessionState", "PeerSessionState enum"],
  ["crates/jeo-bot-types/src/wave5a.rs", "pub enum PeerSessionState", "PeerSessionState enum"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "pub fn is_terminal_peer_state(", "is_terminal_peer_state"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "pub fn is_terminal_peer_state(", "is_terminal_peer_state"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "pub fn can_transition(from: PeerSessionState, to: PeerSessionState) -> bool", "peer_acl_fsm can_transition"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "pub fn can_transition(from: PeerSessionState, to: PeerSessionState) -> bool", "peer_acl_fsm can_transition"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "pub fn check_peer_transition(", "check_peer_transition"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "pub fn check_peer_transition(", "check_peer_transition"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "pub fn can_invoke_peer_rpc(", "can_invoke_peer_rpc"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "pub fn can_invoke_peer_rpc(", "can_invoke_peer_rpc"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "pub fn is_uds_frame_size_allowed(", "is_uds_frame_size_allowed"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "pub fn is_uds_frame_size_allowed(", "is_uds_frame_size_allowed"],
  ["rattle/crates/peer_acl_fsm/src/lib.rt", "pub fn can_accept_peer(", "can_accept_peer"],
  ["crates/jeo-bot-policy/src/peer_acl_fsm.rs", "pub fn can_accept_peer(", "can_accept_peer"],
];
for (const [file, needle, label] of constantChecks) {
  assertIncludes(file, needle, label);
}

// 4. Exact `can_transition` matrix parity (all 36 `(from, to) => bool` pairs) between `.rt` and `.rs`
function parseCanTransitionMap(relPath, enumName, states) {
  const src = read(relPath);
  const fnIdx = src.indexOf("pub fn can_transition(");
  if (fnIdx < 0) {
    errors.push(`${relPath}: missing pub fn can_transition`);
    return null;
  }
  const bodySlice = src.slice(fnIdx, src.indexOf("\n}\n", fnIdx) + 3);
  const map = new Map();
  const outerRe = new RegExp(`${enumName}::(\\w+)\\s*=>\\s*(true|false|match\\s+to\\s*\\{([^}]*)\\})`, "g");
  let outer;
  while ((outer = outerRe.exec(bodySlice)) !== null) {
    const fromState = outer[1];
    if (outer[2] === "true" || outer[2] === "false") {
      const val = outer[2] === "true";
      for (const toState of states) map.set(`${fromState}->${toState}`, val);
    } else {
      const innerRe = new RegExp(`${enumName}::(\\w+)\\s*=>\\s*(true|false)`, "g");
      let inner;
      while ((inner = innerRe.exec(outer[3])) !== null) {
        map.set(`${fromState}->${inner[1]}`, inner[2] === "true");
      }
    }
  }
  const expectedPairs = states.length * states.length;
  if (map.size !== expectedPairs) {
    errors.push(`${relPath}: expected ${expectedPairs} can_transition pairs, parsed ${map.size}`);
    return null;
  }
  return map;
}

const transitionSpecs = [
  {
    name: "task_fsm",
    rt: "rattle/crates/task_fsm/src/lib.rt",
    rs: "crates/jeo-bot-policy/src/task_fsm.rs",
    enumName: "TaskState",
    states: ["Queued", "Running", "NeedsConfirm", "Done", "Failed", "Cancelled"],
  },
  {
    name: "items_fsm",
    rt: "rattle/crates/items_fsm/src/lib.rt",
    rs: "crates/jeo-bot-policy/src/items_fsm.rs",
    enumName: "ItemState",
    states: ["Planned", "Working", "Waiting", "NeedsYou", "Done", "Canceled"],
  },
  {
    name: "plugin_lifecycle_fsm",
    rt: "rattle/crates/plugin_lifecycle_fsm/src/lib.rt",
    rs: "crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs",
    enumName: "PluginLifecycleState",
    states: ["Discovered", "Verified", "Enabled", "Active", "Disabled", "Quarantined", "Revoked"],
  },
  {
    name: "peer_acl_fsm",
    rt: "rattle/crates/peer_acl_fsm/src/lib.rt",
    rs: "crates/jeo-bot-policy/src/peer_acl_fsm.rs",
    enumName: "PeerSessionState",
    states: ["Unauthenticated", "Authenticated", "Scoped", "Denied", "Revoked", "Closed"],
  },
];

let transitionChecks = 0;
for (const spec of transitionSpecs) {
  const rtTransitions = parseCanTransitionMap(spec.rt, spec.enumName, spec.states);
  const rsTransitions = parseCanTransitionMap(spec.rs, spec.enumName, spec.states);
  if (rtTransitions && rsTransitions) {
    for (const [edge, rtVal] of rtTransitions.entries()) {
      transitionChecks += 1;
      const rsVal = rsTransitions.get(edge);
      if (rsVal !== rtVal) {
        errors.push(`${spec.name} can_transition mismatch on ${edge}: .rt=${rtVal} vs .rs=${rsVal}`);
      }
    }
  }
}

// 4b. L1: Cross-check `items_fsm` `.antt` spec transitions and body logic against `.rt` and `.rs`
function parseItemsAnttTransitions(relPath, states) {
  const src = read(relPath);
  const explicit = new Map();
  const lineRe = /^can_transition_spec\s+(\w+)\s+(\w+)\s*=\s*(true|false)\s*$/gm;
  let m;
  let explicitEdges = 0;
  let wildcardCount = 0;
  let wildcardVal = null;
  while ((m = lineRe.exec(src)) !== null) {
    if (m[1] === "_" && m[2] === "_") {
      wildcardCount += 1;
      wildcardVal = m[3] === "true";
      continue;
    }
    const key = `${m[1]}->${m[2]}`;
    if (!states.includes(m[1]) || !states.includes(m[2])) {
      errors.push(`${relPath}: unknown state pair in can_transition_spec: ${key}`);
      continue;
    }
    explicit.set(key, m[3] === "true");
    explicitEdges += 1;
  }
  if (explicitEdges === 0) {
    errors.push(`${relPath}: failed to parse any can_transition_spec clauses`);
    return null;
  }
  if (wildcardCount !== 1 || wildcardVal !== false) {
    errors.push(
      `${relPath}: can_transition_spec wildcard '_ _' must appear exactly once and evaluate to false (count=${wildcardCount}, value=${wildcardVal})`
    );
  }
  const map = new Map();
  for (const from of states) {
    for (const to of states) {
      const key = `${from}->${to}`;
      map.set(key, explicit.has(key) ? explicit.get(key) : wildcardVal === true);
    }
  }
  return map;
}

const itemsStates = ["Planned", "Working", "Waiting", "NeedsYou", "Done", "Canceled"];
const anttItemsMap = parseItemsAnttTransitions("rattle/crates/items_fsm/specs/ItemsFsm.antt", itemsStates);
const rtItemsMap = parseCanTransitionMap("rattle/crates/items_fsm/src/lib.rt", "ItemState", itemsStates);
const rsItemsMap = parseCanTransitionMap("crates/jeo-bot-policy/src/items_fsm.rs", "ItemState", itemsStates);
if (anttItemsMap && rtItemsMap && rsItemsMap) {
  for (const [edge, anttVal] of anttItemsMap.entries()) {
    const rtVal = rtItemsMap.get(edge);
    const rsVal = rsItemsMap.get(edge);
    if (anttVal !== rtVal || anttVal !== rsVal) {
      errors.push(`items_fsm .antt parity mismatch on ${edge}: .antt=${anttVal} .rt=${rtVal} .rs=${rsVal}`);
    }
  }
}

function normalizeWs(s) {
  return s.replace(/\s+/g, " ").trim();
}

function extractFnBody(relPath, sigPrefix) {
  const src = read(relPath);
  const start = src.indexOf(sigPrefix);
  if (start < 0) {
    errors.push(`${relPath}: missing function starting with ${JSON.stringify(sigPrefix)}`);
    return null;
  }
  const parenEnd = src.indexOf(")", start);
  // Skip Rattle `ensures { ... }` block if present before the function body `{`.
  let searchFrom = parenEnd;
  const ensuresIdx = src.indexOf("ensures {", parenEnd);
  const firstBrace = src.indexOf("{\n", parenEnd);
  if (ensuresIdx >= 0 && ensuresIdx < firstBrace) {
    let eDepth = 0;
    for (let i = src.indexOf("{", ensuresIdx); i < src.length; i += 1) {
      if (src[i] === "{") eDepth += 1;
      else if (src[i] === "}") {
        eDepth -= 1;
        if (eDepth === 0) {
          searchFrom = i + 1;
          break;
        }
      }
    }
  }
  const bodyStart = src.indexOf("{", searchFrom);
  if (bodyStart < 0) {
    errors.push(`${relPath}: missing function body for ${sigPrefix}`);
    return null;
  }
  let depth = 0;
  for (let i = bodyStart; i < src.length; i += 1) {
    if (src[i] === "{") depth += 1;
    else if (src[i] === "}") {
      depth -= 1;
      if (depth === 0) return normalizeWs(src.slice(bodyStart + 1, i));
    }
  }
  errors.push(`${relPath}: unterminated body for ${sigPrefix}`);
  return null;
}

const bodyParityChecks = [
  ["can_close_item", "pub fn can_close_item("],
  ["is_terminal_item_state", "pub fn is_terminal_item_state("],
  ["is_valid_option_count", "pub fn is_valid_option_count("],
  ["is_valid_recommended_option", "pub fn is_valid_recommended_option("],
  ["is_waiting_checkback_due", "pub fn is_waiting_checkback_due("],
];
for (const [label, sig] of bodyParityChecks) {
  const rtBody = extractFnBody("rattle/crates/items_fsm/src/lib.rt", sig);
  const rsBody = extractFnBody("crates/jeo-bot-policy/src/items_fsm.rs", sig);
  if (rtBody !== null && rsBody !== null && rtBody !== rsBody) {
    errors.push(`items_fsm ${label} body mismatch:\n    .rt: ${rtBody}\n    .rs: ${rsBody}`);
  }
}

const anttCloseSrc = read("rattle/crates/items_fsm/specs/ItemsFsm.antt");
if (!/can_close_item_spec\s+active_workers\s+pending_waits\s+open_prs\s+force_with_reason\s*=\s*\n\s*force_with_reason\s*\|\|\s*\(leb\s+active_workers\s+0\s*&&\s*leb\s+pending_waits\s+0\s*&&\s*leb\s+open_prs\s+0\)/.test(anttCloseSrc)) {
  errors.push("rattle/crates/items_fsm/specs/ItemsFsm.antt: can_close_item_spec body mismatch");
}

// 4c. Cross-check `plugin_lifecycle_fsm` `.antt` spec transitions and body logic against `.rt` and `.rs`
const pluginStates = ["Discovered", "Verified", "Enabled", "Active", "Disabled", "Quarantined", "Revoked"];
const anttPluginMap = parseItemsAnttTransitions("rattle/crates/plugin_lifecycle_fsm/specs/PluginLifecycleFsm.antt", pluginStates);
const rtPluginMap = parseCanTransitionMap("rattle/crates/plugin_lifecycle_fsm/src/lib.rt", "PluginLifecycleState", pluginStates);
const rsPluginMap = parseCanTransitionMap("crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", "PluginLifecycleState", pluginStates);
if (anttPluginMap && rtPluginMap && rsPluginMap) {
  for (const [edge, anttVal] of anttPluginMap.entries()) {
    const rtVal = rtPluginMap.get(edge);
    const rsVal = rsPluginMap.get(edge);
    if (anttVal !== rtVal || anttVal !== rsVal) {
      errors.push(`plugin_lifecycle_fsm .antt parity mismatch on ${edge}: .antt=${anttVal} .rt=${rtVal} .rs=${rsVal}`);
    }
  }
}

const pluginBodyParityChecks = [
  ["is_terminal_plugin_state", "pub fn is_terminal_plugin_state("],
  ["check_plugin_transition", "pub fn check_plugin_transition("],
  ["can_activate_plugin", "pub fn can_activate_plugin("],
  ["is_sandboxed_ui_size_allowed", "pub fn is_sandboxed_ui_size_allowed("],
  ["is_killlist_cache_fresh", "pub fn is_killlist_cache_fresh("],
  ["can_acquire_worker_slot", "pub fn can_acquire_worker_slot("],
];
for (const [label, sig] of pluginBodyParityChecks) {
  const rtBody = extractFnBody("rattle/crates/plugin_lifecycle_fsm/src/lib.rt", sig);
  const rsBody = extractFnBody("crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs", sig);
  if (rtBody !== null && rsBody !== null && rtBody !== rsBody) {
    errors.push(`plugin_lifecycle_fsm ${label} body mismatch:\n    .rt: ${rtBody}\n    .rs: ${rsBody}`);
  }
}

// 4d. Cross-check `webhook_ledger_fsm` `.antt` spec transitions and body logic against `.rt` and `.rs`
const webhookStates = [
  "Received", "Queued", "Ignored", "Paused", "Delivered", "Cancelled",
  "WaitingCapacity", "Started", "Folded", "Refused", "Missed",
  "Unavailable", "Completed", "Failed", "Unverifiable",
];
const anttWebhookMap = parseItemsAnttTransitions("rattle/crates/webhook_ledger_fsm/specs/WebhookLedgerFsm.antt", webhookStates);
const rtWebhookMap = parseCanTransitionMap("rattle/crates/webhook_ledger_fsm/src/lib.rt", "WebhookCallState", webhookStates);
const rsWebhookMap = parseCanTransitionMap("crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", "WebhookCallState", webhookStates);
if (anttWebhookMap && rtWebhookMap && rsWebhookMap) {
  for (const [edge, anttVal] of anttWebhookMap.entries()) {
    const rtVal = rtWebhookMap.get(edge);
    const rsVal = rsWebhookMap.get(edge);
    if (anttVal !== rtVal || anttVal !== rsVal) {
      errors.push(`webhook_ledger_fsm .antt parity mismatch on ${edge}: .antt=${anttVal} .rt=${rtVal} .rs=${rsVal}`);
    }
    transitionChecks += 1;
  }
}

const webhookBodyParityChecks = [
  ["is_terminal_webhook_call_state", "pub fn is_terminal_webhook_call_state("],
  ["check_webhook_transition", "pub fn check_webhook_transition("],
  ["is_epoch_fresh", "pub fn is_epoch_fresh("],
  ["is_webhook_body_allowed", "pub fn is_webhook_body_allowed("],
  ["effective_hook_hourly_cap", "pub fn effective_hook_hourly_cap("],
  ["can_grant_start", "pub fn can_grant_start("],
];
for (const [label, sig] of webhookBodyParityChecks) {
  const rtBody = extractFnBody("rattle/crates/webhook_ledger_fsm/src/lib.rt", sig);
  const rsBody = extractFnBody("crates/jeo-bot-policy/src/webhook_ledger_fsm.rs", sig);
  if (rtBody !== null && rsBody !== null && rtBody !== rsBody) {
    errors.push(`webhook_ledger_fsm ${label} body mismatch:\n    .rt: ${rtBody}\n    .rs: ${rsBody}`);
  }
}

// 4e. Cross-check `peer_acl_fsm` `.antt` spec transitions and body logic against `.rt` and `.rs`
const peerStates = ["Unauthenticated", "Authenticated", "Scoped", "Denied", "Revoked", "Closed"];
const anttPeerMap = parseItemsAnttTransitions("rattle/crates/peer_acl_fsm/specs/PeerAclFsm.antt", peerStates);
const rtPeerMap = parseCanTransitionMap("rattle/crates/peer_acl_fsm/src/lib.rt", "PeerSessionState", peerStates);
const rsPeerMap = parseCanTransitionMap("crates/jeo-bot-policy/src/peer_acl_fsm.rs", "PeerSessionState", peerStates);
if (anttPeerMap && rtPeerMap && rsPeerMap) {
  for (const [edge, anttVal] of anttPeerMap.entries()) {
    const rtVal = rtPeerMap.get(edge);
    const rsVal = rsPeerMap.get(edge);
    if (anttVal !== rtVal || anttVal !== rsVal) {
      errors.push(`peer_acl_fsm .antt parity mismatch on ${edge}: .antt=${anttVal} .rt=${rtVal} .rs=${rsVal}`);
    }
    transitionChecks += 1;
  }
}

const peerBodyParityChecks = [
  ["is_terminal_peer_state", "pub fn is_terminal_peer_state("],
  ["check_peer_transition", "pub fn check_peer_transition("],
  ["can_invoke_peer_rpc", "pub fn can_invoke_peer_rpc("],
  ["is_uds_frame_size_allowed", "pub fn is_uds_frame_size_allowed("],
  ["can_accept_peer", "pub fn can_accept_peer("],
];
for (const [label, sig] of peerBodyParityChecks) {
  const rtBody = extractFnBody("rattle/crates/peer_acl_fsm/src/lib.rt", sig);
  const rsBody = extractFnBody("crates/jeo-bot-policy/src/peer_acl_fsm.rs", sig);
  if (rtBody !== null && rsBody !== null && rtBody !== rsBody) {
    errors.push(`peer_acl_fsm ${label} body mismatch:\n    .rt: ${rtBody}\n    .rs: ${rsBody}`);
  }
}

// 5. Zero unsafe across all Rust crates (especially policy and bots)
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
      rattleCompilerExecuted: false,
      note: "Static parity verified; formal Rattle/AnTT proof checking requires x86-64 Linux + Bazel.",
    },
    null,
    2,
  ),
);
