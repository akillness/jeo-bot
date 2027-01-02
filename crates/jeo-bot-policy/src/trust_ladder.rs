//! Phase S4-D Progressive Trust Ladder (`L0–L3`), delta approval guard constants,
//! and strict `private_only` companion preferences policy (1:1 mirror of
//! `rattle/crates/trust_ladder_fsm`).

use crate::env_filter::redact_secrets_and_pii;
use crate::promotion_gate::MemorySensitivity;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::str::FromStr;

pub const MIN_CONSECUTIVE_CLEAN_APPROVALS: u32 = 5;
pub const MIN_APPROVAL_GUARD_MS: u64 = 400;
pub const HIGH_BLAST_APPROVAL_GUARD_MS: u64 = 1200;
pub const MAX_TRUST_PROFILE_SCOPE_CHARS: u32 = 120;
pub const MAX_CALLSIGN_CHARS: u32 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustLevel {
    L0PreviewOnly,
    L1SafeReadAuto,
    L2RoutineAutonomous,
    L3HardGate,
}

impl TrustLevel {
    pub const ALL: [Self; 4] = [
        Self::L0PreviewOnly,
        Self::L1SafeReadAuto,
        Self::L2RoutineAutonomous,
        Self::L3HardGate,
    ];

    pub const fn as_u8(self) -> u8 {
        match self {
            Self::L0PreviewOnly => 0,
            Self::L1SafeReadAuto => 1,
            Self::L2RoutineAutonomous => 2,
            Self::L3HardGate => 3,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::L1SafeReadAuto,
            2 => Self::L2RoutineAutonomous,
            3 => Self::L3HardGate,
            _ => Self::L0PreviewOnly,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::L0PreviewOnly => "l0_preview_only",
            Self::L1SafeReadAuto => "l1_safe_read_auto",
            Self::L2RoutineAutonomous => "l2_routine_autonomous",
            Self::L3HardGate => "l3_hard_gate",
        }
    }
}

impl FromStr for TrustLevel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "0" | "l0" | "l0_preview_only" => Ok(Self::L0PreviewOnly),
            "1" | "l1" | "l1_safe_read_auto" => Ok(Self::L1SafeReadAuto),
            "2" | "l2" | "l2_routine_autonomous" => Ok(Self::L2RoutineAutonomous),
            "3" | "l3" | "l3_hard_gate" => Ok(Self::L3HardGate),
            other => Err(format!("invalid trust level '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlastRadius {
    Low,
    Medium,
    High,
}

impl BlastRadius {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

impl FromStr for BlastRadius {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            other => Err(format!("invalid blast radius '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalSteeringChoice {
    ProceedAsRequested,
    NarrowScope,
    DryRunOnly,
    Cancel,
}

impl ApprovalSteeringChoice {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProceedAsRequested => "proceed_as_requested",
            Self::NarrowScope => "narrow_scope",
            Self::DryRunOnly => "dry_run_only",
            Self::Cancel => "cancel",
        }
    }
}

impl FromStr for ApprovalSteeringChoice {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "proceed_as_requested" | "proceed" => Ok(Self::ProceedAsRequested),
            "narrow_scope" | "narrow" => Ok(Self::NarrowScope),
            "dry_run_only" | "dry_run" => Ok(Self::DryRunOnly),
            "cancel" => Ok(Self::Cancel),
            other => Err(format!("invalid steering choice '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustExecutionMode {
    PreApprovalRequired,
    SafeReadAuto,
    AutonomousUndoable,
    HardGateLocked,
}

impl TrustExecutionMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PreApprovalRequired => "pre_approval_required",
            Self::SafeReadAuto => "safe_read_auto",
            Self::AutonomousUndoable => "autonomous_undoable",
            Self::HardGateLocked => "hard_gate_locked",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneStyle {
    #[default]
    WarmKoHaeyo,
    ConciseKo,
    EnPlain,
}

impl ToneStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WarmKoHaeyo => "warm_ko_haeyo",
            Self::ConciseKo => "concise_ko",
            Self::EnPlain => "en_plain",
        }
    }
}

impl FromStr for ToneStyle {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "warm_ko_haeyo" => Ok(Self::WarmKoHaeyo),
            "concise_ko" => Ok(Self::ConciseKo),
            "en_plain" => Ok(Self::EnPlain),
            other => Err(format!("invalid tone style '{other}'")),
        }
    }
}

/// Strict owner companion preference input (unknown fields rejected fail-closed;
/// sensitivity is always forced to `private_only` and never accepted from callers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanionPreferencesInput {
    pub display_callsign: Option<String>,
    pub tone_style: ToneStyle,
    pub quiet_hours_json: Option<String>,
    pub briefing_cadence_json: Option<String>,
    pub mascot_proactive_tips: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedCompanionPreferences {
    pub display_callsign: Option<String>,
    pub tone_style: ToneStyle,
    pub quiet_hours_json: String,
    pub briefing_cadence_json: String,
    pub mascot_proactive_tips: bool,
    pub sensitivity: MemorySensitivity,
}

impl CompanionPreferencesInput {
    pub fn from_strict_json(raw: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(raw).map_err(|e| format!("invalid companion prefs: {e}"))
    }

    pub fn from_strict_json_bytes(raw: &[u8]) -> Result<Self, String> {
        serde_json::from_slice::<Self>(raw).map_err(|e| format!("invalid companion prefs: {e}"))
    }

    pub fn validate_and_sanitize(&self) -> Result<SanitizedCompanionPreferences, String> {
        let callsign = match self.display_callsign.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => {
                if raw.chars().count() > MAX_CALLSIGN_CHARS as usize {
                    return Err(format!(
                        "display_callsign exceeds {MAX_CALLSIGN_CHARS} chars"
                    ));
                }
                if raw.chars().any(|c| c.is_control()) {
                    return Err("display_callsign contains control characters".to_string());
                }
                let red = redact_secrets_and_pii(raw).text;
                let cleaned = red.trim().to_string();
                if cleaned.is_empty() {
                    None
                } else {
                    Some(cleaned)
                }
            }
        };

        let quiet_hours_json =
            normalize_json_object_field(self.quiet_hours_json.as_deref(), "quiet_hours_json")?;
        let briefing_cadence_json = normalize_json_object_field(
            self.briefing_cadence_json.as_deref(),
            "briefing_cadence_json",
        )?;

        Ok(SanitizedCompanionPreferences {
            display_callsign: callsign,
            tone_style: self.tone_style,
            quiet_hours_json,
            briefing_cadence_json,
            mascot_proactive_tips: self.mascot_proactive_tips,
            // Companion preferences are permanently private_only (never promotable to __central__).
            sensitivity: MemorySensitivity::PrivateOnly,
        })
    }
}

fn normalize_json_object_field(raw: Option<&str>, field_name: &str) -> Result<String, String> {
    let text = raw.map(str::trim).unwrap_or("{}");
    if text.is_empty() {
        return Ok("{}".to_string());
    }
    if text.len() > 2048 {
        return Err(format!("{field_name} exceeds 2048 bytes"));
    }
    let val: Value =
        serde_json::from_str(text).map_err(|e| format!("{field_name} is invalid JSON: {e}"))?;
    if !val.is_object() {
        return Err(format!("{field_name} must be a JSON object"));
    }
    serde_json::to_string(&val).map_err(|e| format!("{field_name} encode error: {e}"))
}

/// Irreversible / high-impact actions permanently locked at `L3HardGate`.
pub fn is_hard_gate_action_class(action_class: &str) -> bool {
    matches!(
        action_class.trim().to_ascii_lowercase().as_str(),
        "file_delete"
            | "external_send"
            | "payment"
            | "prod_push"
            | "privilege_escalation"
            | "remote_pc_new_folder_mount"
            | "destructive_shell"
    )
}

/// Low-risk read/draft/todo actions permitted at `L1SafeReadAuto`.
pub fn is_safe_read_action_class(action_class: &str) -> bool {
    matches!(
        action_class.trim().to_ascii_lowercase().as_str(),
        "file_read"
            | "git_diff_read"
            | "browser_read"
            | "todo_write"
            | "draft_write"
            | "shell_readonly"
            | "status_ping"
            | "folder_list"
            | "folder_read"
    )
}

pub fn normalize_trust_scope(scope: &str) -> Result<String, String> {
    let s = scope.trim();
    if s.is_empty() {
        return Ok("global".to_string());
    }
    if s.chars().count() > MAX_TRUST_PROFILE_SCOPE_CHARS as usize {
        return Err(format!(
            "target_scope exceeds {MAX_TRUST_PROFILE_SCOPE_CHARS} chars"
        ));
    }
    if s.chars().any(|c| c.is_control()) {
        return Err("target_scope contains control characters".to_string());
    }
    Ok(s.to_string())
}

pub fn is_hard_gate_trust_level(level: TrustLevel) -> bool {
    match level {
        TrustLevel::L3HardGate => true,
        TrustLevel::L0PreviewOnly
        | TrustLevel::L1SafeReadAuto
        | TrustLevel::L2RoutineAutonomous => false,
    }
}

pub fn can_trust_level_transition(from: TrustLevel, to: TrustLevel) -> bool {
    match from {
        TrustLevel::L0PreviewOnly => match to {
            TrustLevel::L0PreviewOnly => false,
            TrustLevel::L1SafeReadAuto => true,
            TrustLevel::L2RoutineAutonomous => true,
            TrustLevel::L3HardGate => true,
        },
        TrustLevel::L1SafeReadAuto => match to {
            TrustLevel::L0PreviewOnly => true,
            TrustLevel::L1SafeReadAuto => false,
            TrustLevel::L2RoutineAutonomous => true,
            TrustLevel::L3HardGate => true,
        },
        TrustLevel::L2RoutineAutonomous => match to {
            TrustLevel::L0PreviewOnly => true,
            TrustLevel::L1SafeReadAuto => true,
            TrustLevel::L2RoutineAutonomous => false,
            TrustLevel::L3HardGate => true,
        },
        TrustLevel::L3HardGate => false,
    }
}

pub fn approval_guard_ms_for_blast(blast: BlastRadius) -> u64 {
    match blast {
        BlastRadius::High => HIGH_BLAST_APPROVAL_GUARD_MS,
        BlastRadius::Low | BlastRadius::Medium => MIN_APPROVAL_GUARD_MS,
    }
}

pub fn next_trust_level_after_clean_approval(
    current: TrustLevel,
    reversible: bool,
    hard_gated: bool,
    next_clean_approvals: u32,
    undos_since_demotion: u32,
) -> TrustLevel {
    if hard_gated {
        TrustLevel::L3HardGate
    } else if !reversible {
        TrustLevel::L0PreviewOnly
    } else if undos_since_demotion == 0 && next_clean_approvals >= MIN_CONSECUTIVE_CLEAN_APPROVALS {
        TrustLevel::L2RoutineAutonomous
    } else if next_clean_approvals >= 2 {
        TrustLevel::L1SafeReadAuto
    } else {
        current
    }
}

pub fn demote_trust_level_on_incident(current: TrustLevel, hard_gated: bool) -> TrustLevel {
    if hard_gated {
        TrustLevel::L3HardGate
    } else {
        match current {
            TrustLevel::L3HardGate => TrustLevel::L3HardGate,
            TrustLevel::L0PreviewOnly
            | TrustLevel::L1SafeReadAuto
            | TrustLevel::L2RoutineAutonomous => TrustLevel::L0PreviewOnly,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustEvaluation {
    pub action_class: String,
    pub target_scope: String,
    pub effective_level: TrustLevel,
    pub execution_mode: TrustExecutionMode,
    pub blast_radius: BlastRadius,
    pub guard_ms: u64,
    pub hard_gate_locked: bool,
    pub requires_pre_approval: bool,
    pub can_undo: bool,
    pub approvals_remaining_for_l2: u32,
    pub reversible: bool,
}

pub fn evaluate_trust_decision(
    action_class: &str,
    target_scope: &str,
    stored_level: TrustLevel,
    consecutive_clean_approvals: u32,
    undos_since_demotion: u32,
    reversible: bool,
    explicit_blast: Option<BlastRadius>,
) -> TrustEvaluation {
    let clean_action = action_class.trim().to_ascii_lowercase();
    let clean_scope = if target_scope.trim().is_empty() {
        "global".to_string()
    } else {
        target_scope.trim().to_string()
    };
    let hard_gated =
        is_hard_gate_action_class(&clean_action) || stored_level == TrustLevel::L3HardGate;
    if hard_gated {
        return TrustEvaluation {
            action_class: clean_action,
            target_scope: clean_scope,
            effective_level: TrustLevel::L3HardGate,
            execution_mode: TrustExecutionMode::HardGateLocked,
            blast_radius: BlastRadius::High,
            guard_ms: HIGH_BLAST_APPROVAL_GUARD_MS,
            hard_gate_locked: true,
            requires_pre_approval: true,
            can_undo: false,
            approvals_remaining_for_l2: 0,
            reversible: false,
        };
    }

    let safe_read = is_safe_read_action_class(&clean_action);
    let blast_radius = explicit_blast.unwrap_or(if safe_read {
        BlastRadius::Low
    } else if reversible {
        BlastRadius::Medium
    } else {
        BlastRadius::High
    });
    let guard_ms = approval_guard_ms_for_blast(blast_radius);

    let effective_level = if !reversible {
        TrustLevel::L0PreviewOnly
    } else if stored_level == TrustLevel::L2RoutineAutonomous
        && undos_since_demotion == 0
        && consecutive_clean_approvals >= MIN_CONSECUTIVE_CLEAN_APPROVALS
    {
        TrustLevel::L2RoutineAutonomous
    } else if stored_level == TrustLevel::L1SafeReadAuto || safe_read {
        TrustLevel::L1SafeReadAuto
    } else {
        TrustLevel::L0PreviewOnly
    };

    let (execution_mode, requires_pre_approval, can_undo) = match effective_level {
        TrustLevel::L2RoutineAutonomous => (TrustExecutionMode::AutonomousUndoable, false, true),
        TrustLevel::L1SafeReadAuto if safe_read => {
            (TrustExecutionMode::SafeReadAuto, false, reversible)
        }
        TrustLevel::L1SafeReadAuto | TrustLevel::L0PreviewOnly => {
            (TrustExecutionMode::PreApprovalRequired, true, reversible)
        }
        TrustLevel::L3HardGate => (TrustExecutionMode::HardGateLocked, true, false),
    };

    let approvals_remaining_for_l2 =
        if !reversible || effective_level == TrustLevel::L2RoutineAutonomous {
            0
        } else {
            MIN_CONSECUTIVE_CLEAN_APPROVALS.saturating_sub(consecutive_clean_approvals)
        };

    TrustEvaluation {
        action_class: clean_action,
        target_scope: clean_scope,
        effective_level,
        execution_mode,
        blast_radius,
        guard_ms,
        hard_gate_locked: false,
        requires_pre_approval,
        can_undo,
        approvals_remaining_for_l2,
        reversible,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_ladder_promotes_to_l2_after_5_clean_approvals_and_demotes_immediately() {
        let mut level = TrustLevel::L0PreviewOnly;
        for step in 1..=5u32 {
            level = next_trust_level_after_clean_approval(level, true, false, step, 0);
            if step == 1 {
                assert_eq!(level, TrustLevel::L0PreviewOnly);
            } else if step < 5 {
                assert_eq!(level, TrustLevel::L1SafeReadAuto);
            } else {
                assert_eq!(level, TrustLevel::L2RoutineAutonomous);
            }
        }
        let eval_l2 = evaluate_trust_decision("file_edit", "repo:demo", level, 5, 0, true, None);
        assert_eq!(eval_l2.effective_level, TrustLevel::L2RoutineAutonomous);
        assert_eq!(
            eval_l2.execution_mode,
            TrustExecutionMode::AutonomousUndoable
        );
        assert!(!eval_l2.requires_pre_approval);
        assert!(eval_l2.can_undo);
        assert_eq!(eval_l2.guard_ms, MIN_APPROVAL_GUARD_MS);
        assert_eq!(eval_l2.approvals_remaining_for_l2, 0);

        let demoted = demote_trust_level_on_incident(level, false);
        assert_eq!(demoted, TrustLevel::L0PreviewOnly);
    }

    #[test]
    fn hard_gate_stays_permanently_locked_even_after_100_approvals() {
        for action in [
            "file_delete",
            "external_send",
            "payment",
            "prod_push",
            "privilege_escalation",
            "remote_pc_new_folder_mount",
            "destructive_shell",
        ] {
            assert!(is_hard_gate_action_class(action));
            let next =
                next_trust_level_after_clean_approval(TrustLevel::L3HardGate, true, true, 100, 0);
            assert_eq!(next, TrustLevel::L3HardGate);
            let eval = evaluate_trust_decision(
                action,
                "global",
                TrustLevel::L2RoutineAutonomous,
                100,
                0,
                true,
                Some(BlastRadius::Low),
            );
            assert!(eval.hard_gate_locked);
            assert_eq!(eval.effective_level, TrustLevel::L3HardGate);
            assert_eq!(eval.execution_mode, TrustExecutionMode::HardGateLocked);
            assert_eq!(eval.blast_radius, BlastRadius::High);
            assert_eq!(eval.guard_ms, HIGH_BLAST_APPROVAL_GUARD_MS);
            assert!(eval.requires_pre_approval);
            assert!(!eval.can_undo);
            assert!(!can_trust_level_transition(
                TrustLevel::L3HardGate,
                TrustLevel::L2RoutineAutonomous
            ));
        }
    }

    #[test]
    fn companion_preferences_enforce_strict_serde_and_private_only() {
        let ok = CompanionPreferencesInput::from_strict_json(
            r#"{"display_callsign":"Jang","tone_style":"warm_ko_haeyo","quiet_hours_json":"{\"start\":\"23:00\"}","briefing_cadence_json":"{}","mascot_proactive_tips":true}"#,
        )
        .unwrap()
        .validate_and_sanitize()
        .unwrap();
        assert_eq!(ok.sensitivity, MemorySensitivity::PrivateOnly);
        assert_eq!(ok.tone_style, ToneStyle::WarmKoHaeyo);

        assert!(CompanionPreferencesInput::from_strict_json(
            r#"{"display_callsign":"x","tone_style":"","quiet_hours_json":"{}","briefing_cadence_json":"{}","mascot_proactive_tips":true}"#,
        )
        .is_err());
        assert!(CompanionPreferencesInput::from_strict_json(
            r#"{"display_callsign":"x","tone_style":"warm_ko_haeyo","quiet_hours_json":"{}","briefing_cadence_json":"{}","mascot_proactive_tips":true,"sensitivity":"shareable_domain"}"#,
        )
        .is_err());
    }
}
