//! Runtime self-verification report for `jeo-bot-policy`.
//!
//! NOTE: This runs deterministic Rust unit checks mirroring the Rattle specs.
//! It does NOT claim formal proof checking by the `rattle` or `antt` compilers,
//! which require x86-64 Linux with Bazel.

use crate::cua_risk::{is_destructive_chord, CuaRiskEvaluator, CuaSecurityContext};
use crate::env_filter::{build_bot_child_env, has_ld_prefix, redact_secrets, LINKER_PREFIX_BYTES};
use crate::policy_gate::{
    assert_no_raw_bot_secrets, is_mcp_allowed, resolve_effective_tools,
    DEFAULT_CORE_MEMORY_BUDGET_CHARS, DEFAULT_RECALL_MEMORY_BUDGET_CHARS, DEFAULT_RECALL_TOP_K,
    DEFAULT_ROOM_WINDOW_MAX_CHARS, DEFAULT_ROOM_WINDOW_MESSAGES, DEFAULT_SKILLS_BUDGET_CHARS,
    DEFAULT_SKILL_TOP_K, READONLY_BOT_TOOLS, READONLY_TOOL_COUNT, SKILL_TOON_MAX_BYTES,
};
use crate::room_fsm::{
    compute_stop_cutoff, decide_handoff, extract_room_mentions, is_quiet_reply, HandoffDecision,
    DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS,
};
use crate::scheduler_fsm::{
    available_slots, effective_due_timestamp, is_minute_bucket_fresh, transition_after_failure,
    DEFAULT_MAX_CONSECUTIVE_FAILURES,
};
use crate::RATTLE_UPSTREAM_COMMIT;
use jeo_bot_types::{AccessMode, ScheduleKind};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCheckResult {
    pub crate_name: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyVerificationReport {
    pub all_passed: bool,
    pub rattle_upstream_commit: String,
    pub rattle_compiler_executed: bool,
    pub verification_mode: String,
    pub checks: Vec<PolicyCheckResult>,
}

pub fn run_policy_verification() -> PolicyVerificationReport {
    let mut checks = Vec::new();

    // 1. policy_gate
    let ro_tools = resolve_effective_tools(
        AccessMode::Readonly,
        Some(&["read".into(), "bash".into(), "jeox".into()]),
    );
    let gate_ok = READONLY_BOT_TOOLS.len() == READONLY_TOOL_COUNT as usize
        && SKILL_TOON_MAX_BYTES == 1536
        && DEFAULT_SKILL_TOP_K == 3
        && DEFAULT_RECALL_TOP_K == 6
        && DEFAULT_CORE_MEMORY_BUDGET_CHARS == 4096
        && DEFAULT_RECALL_MEMORY_BUDGET_CHARS == 3072
        && DEFAULT_SKILLS_BUDGET_CHARS == 6144
        && DEFAULT_ROOM_WINDOW_MESSAGES == 16
        && DEFAULT_ROOM_WINDOW_MAX_CHARS == 16384
        && ro_tools == Some(vec!["read".to_string(), "jeox".to_string()])
        && !is_mcp_allowed(AccessMode::Readonly, false, false)
        && assert_no_raw_bot_secrets(&json!({"token": "bad"})).is_err();
    checks.push(PolicyCheckResult {
        crate_name: "policy_gate".to_string(),
        passed: gate_ok,
        detail: "READONLY_BOT_TOOLS=5 intersection, context-budget constants, paused/readonly MCP gate, raw secret rejection"
            .to_string(),
    });

    // 2. room_fsm
    let mentions = extract_room_mentions(
        "hi @alpha `ignore @beta` ```@beta```\n> @beta",
        &["alpha".into(), "beta".into()],
        None,
    );
    let room_ok = mentions == vec!["alpha".to_string()]
        && is_quiet_reply("NO_REPLY")
        && compute_stop_cutoff(5, 3) == 5
        && decide_handoff(
            DEFAULT_ROOM_MAX_HOPS,
            1,
            DEFAULT_ROOM_MAX_HOPS,
            DEFAULT_ROOM_MAX_TURNS,
            10,
            0,
        ) == HandoffDecision::CappedHop
        && decide_handoff(
            1,
            DEFAULT_ROOM_MAX_TURNS,
            DEFAULT_ROOM_MAX_HOPS,
            DEFAULT_ROOM_MAX_TURNS,
            10,
            0,
        ) == HandoffDecision::CappedTurns
        && decide_handoff(0, 0, DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS, 4, 4)
            == HandoffDecision::CancelledByStop;
    checks.push(PolicyCheckResult {
        crate_name: "room_fsm".to_string(),
        passed: room_ok,
        detail: "mention parser filter, NO_REPLY quiet, 4-hop/12-turn caps, sequence-fenced stop"
            .to_string(),
    });

    // 3. env_filter
    let mut base = BTreeMap::new();
    base.insert("PATH".into(), "/usr/bin".into());
    base.insert("CLAUDE_CONFIG_DIR".into(), "/tmp/claude-cfg".into());
    base.insert("HARNESS_SESSION_ID".into(), "strip-me".into());
    base.insert("LD_PRELOAD".into(), "/tmp/evil.so".into());
    base.insert("DISCORD_BOT_TOKEN".into(), "strip-me".into());
    base.insert("GITHUB_TOKEN".into(), "strip-me".into());
    base.insert("CLAUDECODE".into(), "1".into());
    let filtered = build_bot_child_env(&base, &BTreeMap::new());
    let red = redact_secrets("api_key: secret12345");
    let env_ok = LINKER_PREFIX_BYTES == *b"LD_"
        && has_ld_prefix("LD_PRELOAD")
        && filtered.get("CLAUDE_CONFIG_DIR").map(String::as_str) == Some("/tmp/claude-cfg")
        && !filtered.contains_key("HARNESS_SESSION_ID")
        && !filtered.contains_key("LD_PRELOAD")
        && !filtered.contains_key("DISCORD_BOT_TOKEN")
        && !filtered.contains_key("GITHUB_TOKEN")
        && !filtered.contains_key("CLAUDECODE")
        && filtered.contains_key("PATH")
        && red.redacted_lines == 1;
    checks.push(PolicyCheckResult {
        crate_name: "env_filter".to_string(),
        passed: env_ok,
        detail: "LD_* linker prefix strip, CLAUDE_CONFIG_DIR pass-through, strict allowlist, secret line redaction".to_string(),
    });

    // 4. scheduler_fsm
    let fail = transition_after_failure(
        ScheduleKind::Cron,
        DEFAULT_MAX_CONSECUTIVE_FAILURES - 1,
        DEFAULT_MAX_CONSECUTIVE_FAILURES,
        None,
    );
    let sched_ok = is_minute_bucket_fresh(120_000, 60_000)
        && !is_minute_bucket_fresh(90_000, 60_000)
        && effective_due_timestamp(Some(100), 200) == 100
        && available_slots(2, 3) == 0
        && !fail.enabled;
    checks.push(PolicyCheckResult {
        crate_name: "scheduler_fsm".to_string(),
        passed: sched_ok,
        detail: "minute-bucket dedupe, pending_due priority, slot clamp, failure-streak pause"
            .to_string(),
    });

    // 5. cua_risk
    let mut eval = CuaRiskEvaluator::default();
    let pw = CuaSecurityContext {
        bundle_id: Some("com.apple.Passwords".into()),
        is_darwin: true,
        ..Default::default()
    };
    let cua_ok =
        is_destructive_chord("cmd+alt+q", true) && !eval.evaluate("click", None, None, &pw).allowed;
    checks.push(PolicyCheckResult {
        crate_name: "cua_risk".to_string(),
        passed: cua_ok,
        detail: "cmd+...+q destructive chord block and com.apple.Passwords credential block"
            .to_string(),
    });

    let all_passed = checks.iter().all(|c| c.passed);
    PolicyVerificationReport {
        all_passed,
        rattle_upstream_commit: RATTLE_UPSTREAM_COMMIT.to_string(),
        rattle_compiler_executed: false,
        verification_mode:
            "rust-mirror-runtime-checks-only (Rattle/AnTT Bazel proof check requires x86-64 Linux)"
                .to_string(),
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_policy_self_checks_pass() {
        let report = run_policy_verification();
        assert!(report.all_passed, "{report:?}");
        assert!(!report.rattle_compiler_executed);
    }
}
