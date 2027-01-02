//! Phase S4-B falsifiable `SkillContract` (`SKILL.contract.json`, `P/O/A/V/F` model),
//! verified contract FSM (1:1 mirror of `rattle/crates/verified_skill_fsm`), static
//! security gate, HSEG Jaccard overlap scoring, and central promotion / debt pruning policy.

use crate::{
    is_declarative_skill_path, lint_bot_skill_payload, lint_skill_content_for_origin,
    redact_secrets_and_pii, screen_layer1, scrub_skill_doc_secrets, sha256_hex, validate_bot_slug,
    SkillOrigin,
};
use jeo_bot_types::{SafetySource, SafetyVerdict};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::str::FromStr;

pub const SKILL_CONTRACT_FILENAME: &str = "SKILL.contract.json";
pub const SKILL_CONTRACT_SCHEMA_VERSION: u32 = 1;

pub const MIN_BOT_LOCAL_ACTIVE_TURNS: u32 = 5;
pub const MAX_BOT_LOCAL_QUALITY_FAILURE_BPS: u32 = 1500;
pub const MIN_CONTRACT_EVAL_CASES: u32 = 3;
pub const MAX_CONTRACT_DRAFT_REVISIONS: u32 = 3;
pub const CONTRACT_OVERLAP_WARN_BPS: u32 = 5000;
pub const CONTRACT_OVERLAP_HARD_REJECT_BPS: u32 = 7500;
pub const CONTRACT_STALE_IDLE_DAYS: u32 = 30;
pub const CONTRACT_STALE_DECAY_MILLI: u32 = 500;
pub const CONTRACT_HIGH_FAILURE_RATE_BPS: u32 = 6000;
pub const MIN_DEBT_FAILURE_SAMPLE: u32 = 5;
pub const CONTRACT_COOLDOWN_DAYS: u32 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifiedSkillState {
    Drafted,
    Replaying,
    NeedsConfirm,
    Active,
    CentralVerified,
    Quarantined,
    Retired,
}

impl VerifiedSkillState {
    pub const ALL: [Self; 7] = [
        Self::Drafted,
        Self::Replaying,
        Self::NeedsConfirm,
        Self::Active,
        Self::CentralVerified,
        Self::Quarantined,
        Self::Retired,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Drafted => "drafted",
            Self::Replaying => "replaying",
            Self::NeedsConfirm => "needs_confirm",
            Self::Active => "active",
            Self::CentralVerified => "central_verified",
            Self::Quarantined => "quarantined",
            Self::Retired => "retired",
        }
    }
}

impl FromStr for VerifiedSkillState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "drafted" => Ok(Self::Drafted),
            "replaying" => Ok(Self::Replaying),
            "needs_confirm" => Ok(Self::NeedsConfirm),
            "active" => Ok(Self::Active),
            "central_verified" => Ok(Self::CentralVerified),
            "quarantined" => Ok(Self::Quarantined),
            "retired" => Ok(Self::Retired),
            other => Err(format!("invalid verified skill state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifiedSkillScope {
    BotLocal,
    Central,
}

impl VerifiedSkillScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BotLocal => "bot_local",
            Self::Central => "central",
        }
    }
}

impl FromStr for VerifiedSkillScope {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bot_local" => Ok(Self::BotLocal),
            "central" => Ok(Self::Central),
            other => Err(format!("invalid verified skill scope '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractNetworkPolicy {
    #[default]
    Deny,
    LoopbackOnly,
    Allow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvalCaseKind {
    Positive,
    Negative,
    Boundary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractIntent {
    pub positive_triggers: Vec<String>,
    pub negative_triggers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractPreconditions {
    pub required_tools: Vec<String>,
    pub required_capabilities: Vec<String>,
    pub required_files_or_env: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContractIoSchema {
    pub input_schema: Value,
    pub output_schema: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractAllowedActions {
    pub allowed_tools: Vec<String>,
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub network_policy: ContractNetworkPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractEvalCase {
    pub case_id: String,
    pub kind: EvalCaseKind,
    pub prompt: String,
    pub expected_behavior: String,
    pub expected_match: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractVerificationRubric {
    pub assertions: Vec<String>,
    pub eval_cases: Vec<ContractEvalCase>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractFailureBounds {
    pub max_steps: u32,
    pub timeout_secs: u64,
    pub rollback_spec: String,
}

/// Falsifiable `SKILL.contract.json` (`P/O/A/V/F` model).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillContract {
    pub schema_version: u32,
    pub skill_slug: String,
    pub origin: SkillOrigin,
    pub intent: ContractIntent,
    pub preconditions: ContractPreconditions,
    pub io_schema: ContractIoSchema,
    pub allowed_actions: ContractAllowedActions,
    pub verification_rubric: ContractVerificationRubric,
    pub failure_bounds: ContractFailureBounds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractValidationReport {
    pub valid: bool,
    pub content_sha256: String,
    pub findings: Vec<String>,
}

pub fn is_terminal_verified_skill_state(state: VerifiedSkillState) -> bool {
    match state {
        VerifiedSkillState::Retired => true,
        VerifiedSkillState::Drafted
        | VerifiedSkillState::Replaying
        | VerifiedSkillState::NeedsConfirm
        | VerifiedSkillState::Active
        | VerifiedSkillState::CentralVerified
        | VerifiedSkillState::Quarantined => false,
    }
}

pub fn can_verified_skill_transition(from: VerifiedSkillState, to: VerifiedSkillState) -> bool {
    match from {
        VerifiedSkillState::Drafted => match to {
            VerifiedSkillState::Drafted => false,
            VerifiedSkillState::Replaying => true,
            VerifiedSkillState::NeedsConfirm => false,
            VerifiedSkillState::Active => false,
            VerifiedSkillState::CentralVerified => false,
            VerifiedSkillState::Quarantined => true,
            VerifiedSkillState::Retired => true,
        },
        VerifiedSkillState::Replaying => match to {
            VerifiedSkillState::Drafted => true,
            VerifiedSkillState::Replaying => false,
            VerifiedSkillState::NeedsConfirm => true,
            VerifiedSkillState::Active => false,
            VerifiedSkillState::CentralVerified => false,
            VerifiedSkillState::Quarantined => true,
            VerifiedSkillState::Retired => true,
        },
        VerifiedSkillState::NeedsConfirm => match to {
            VerifiedSkillState::Drafted => true,
            VerifiedSkillState::Replaying => false,
            VerifiedSkillState::NeedsConfirm => false,
            VerifiedSkillState::Active => true,
            VerifiedSkillState::CentralVerified => false,
            VerifiedSkillState::Quarantined => true,
            VerifiedSkillState::Retired => true,
        },
        VerifiedSkillState::Active => match to {
            VerifiedSkillState::Drafted => false,
            VerifiedSkillState::Replaying => false,
            VerifiedSkillState::NeedsConfirm => false,
            VerifiedSkillState::Active => false,
            VerifiedSkillState::CentralVerified => true,
            VerifiedSkillState::Quarantined => true,
            VerifiedSkillState::Retired => true,
        },
        VerifiedSkillState::CentralVerified => match to {
            VerifiedSkillState::Drafted => false,
            VerifiedSkillState::Replaying => false,
            VerifiedSkillState::NeedsConfirm => false,
            VerifiedSkillState::Active => false,
            VerifiedSkillState::CentralVerified => false,
            VerifiedSkillState::Quarantined => true,
            VerifiedSkillState::Retired => true,
        },
        VerifiedSkillState::Quarantined => match to {
            VerifiedSkillState::Drafted => true,
            VerifiedSkillState::Replaying => false,
            VerifiedSkillState::NeedsConfirm => false,
            VerifiedSkillState::Active => true,
            VerifiedSkillState::CentralVerified => false,
            VerifiedSkillState::Quarantined => false,
            VerifiedSkillState::Retired => true,
        },
        VerifiedSkillState::Retired => false,
    }
}

pub fn can_promote_verified_skill_to_central(
    active_turns: u32,
    quality_failure_rate_bps: u32,
    portability_replay_ok: bool,
    owner_confirmed: bool,
) -> bool {
    active_turns >= MIN_BOT_LOCAL_ACTIVE_TURNS
        && quality_failure_rate_bps < MAX_BOT_LOCAL_QUALITY_FAILURE_BPS
        && portability_replay_ok
        && owner_confirmed
}

pub fn should_quarantine_for_skill_debt(
    overlap_bps: u32,
    idle_days: u32,
    decayed_score_milli: u32,
    quality_sample_count: u32,
    quality_failure_rate_bps: u32,
) -> bool {
    overlap_bps >= CONTRACT_OVERLAP_HARD_REJECT_BPS
        || (idle_days >= CONTRACT_STALE_IDLE_DAYS
            && decayed_score_milli < CONTRACT_STALE_DECAY_MILLI)
        || (quality_sample_count >= MIN_DEBT_FAILURE_SAMPLE
            && quality_failure_rate_bps >= CONTRACT_HIGH_FAILURE_RATE_BPS)
}

/// Canonical SHA-256 hash over `(contract_json, skill_md, skill_toon)`.
pub fn compute_verified_skill_bundle_sha256(
    contract_json: &str,
    skill_md: &str,
    skill_toon: &str,
) -> String {
    let mut payload =
        String::with_capacity(contract_json.len() + skill_md.len() + skill_toon.len() + 64);
    payload.push_str("jeobts.verified_skill.v1\0");
    payload.push_str(&contract_json.len().to_string());
    payload.push(':');
    payload.push_str(contract_json);
    payload.push('\0');
    payload.push_str(&skill_md.len().to_string());
    payload.push(':');
    payload.push_str(skill_md);
    payload.push('\0');
    payload.push_str(&skill_toon.len().to_string());
    payload.push(':');
    payload.push_str(skill_toon);
    sha256_hex(payload.as_bytes())
}

/// Static security + P/O/A/V/F structural validator for a verified skill bundle.
pub fn validate_verified_skill_contract_bundle(
    contract: &SkillContract,
    skill_md: &str,
    skill_toon: &str,
    relative_paths: &[&str],
) -> ContractValidationReport {
    let mut findings = Vec::new();
    let contract_json = serde_json::to_string(contract).unwrap_or_default();
    let content_sha256 = compute_verified_skill_bundle_sha256(&contract_json, skill_md, skill_toon);

    if contract.schema_version != SKILL_CONTRACT_SCHEMA_VERSION {
        findings.push(format!(
            "unsupported schema_version {} (expected {SKILL_CONTRACT_SCHEMA_VERSION})",
            contract.schema_version
        ));
    }
    if validate_bot_slug(&contract.skill_slug).is_err() {
        findings.push(format!("invalid skill_slug '{}'", contract.skill_slug));
    }
    if contract
        .intent
        .positive_triggers
        .iter()
        .all(|t| t.trim().is_empty())
    {
        findings.push("intent.positive_triggers must contain at least one trigger".into());
    }
    if contract
        .intent
        .negative_triggers
        .iter()
        .all(|t| t.trim().is_empty())
    {
        findings.push("intent.negative_triggers must contain at least one boundary trigger".into());
    }
    if !contract.io_schema.input_schema.is_object() || !contract.io_schema.output_schema.is_object()
    {
        findings.push("io_schema input_schema and output_schema must be JSON objects".into());
    }
    if contract.origin == SkillOrigin::AutoLearned
        && contract.allowed_actions.network_policy != ContractNetworkPolicy::Deny
    {
        findings.push("auto_learned skill contracts must enforce network_policy='deny'".into());
    }
    if contract
        .verification_rubric
        .assertions
        .iter()
        .all(|a| a.trim().is_empty())
    {
        findings.push("verification_rubric.assertions must not be empty".into());
    }
    let eval_cases = &contract.verification_rubric.eval_cases;
    if (eval_cases.len() as u32) < MIN_CONTRACT_EVAL_CASES {
        findings.push(format!(
            "verification_rubric.eval_cases requires at least {MIN_CONTRACT_EVAL_CASES} cases"
        ));
    }
    let has_pos = eval_cases.iter().any(|c| c.kind == EvalCaseKind::Positive);
    let has_neg = eval_cases.iter().any(|c| c.kind == EvalCaseKind::Negative);
    let has_bnd = eval_cases.iter().any(|c| c.kind == EvalCaseKind::Boundary);
    if !has_pos || !has_neg || !has_bnd {
        findings.push(
            "verification_rubric.eval_cases must include positive, negative, and boundary cases"
                .into(),
        );
    }
    if contract.failure_bounds.max_steps == 0
        || contract.failure_bounds.timeout_secs == 0
        || contract.failure_bounds.rollback_spec.trim().is_empty()
    {
        findings.push(
            "failure_bounds must define max_steps > 0, timeout_secs > 0, and rollback_spec".into(),
        );
    }

    if skill_md.trim().is_empty() || skill_md.len() > crate::MAX_SKILL_MD_BYTES as usize {
        findings.push("SKILL.md must be non-empty and within MAX_SKILL_MD_BYTES".into());
    }
    if skill_toon.trim().is_empty() || skill_toon.len() > crate::SKILL_TOON_CAP_BYTES as usize {
        findings.push("SKILL.toon must be non-empty and within SKILL_TOON_CAP_BYTES".into());
    }

    let required_paths: Vec<&str> = if relative_paths.is_empty() {
        vec![SKILL_CONTRACT_FILENAME, "SKILL.md", "SKILL.toon"]
    } else {
        relative_paths.to_vec()
    };
    for p in required_paths {
        if !is_declarative_skill_path(p) {
            findings.push(format!("non-declarative skill path rejected: '{p}'"));
        }
    }

    // Reuse existing 5-class AutoLearned static lint, bot skill lint, R7-L1 secret scrub, and R7-H1 screen.
    for finding in lint_skill_content_for_origin(skill_md, SkillOrigin::AutoLearned) {
        findings.push(format!("md_lint:{}:{}", finding.class, finding.detail));
    }
    for finding in lint_skill_content_for_origin(skill_toon, SkillOrigin::AutoLearned) {
        findings.push(format!("toon_lint:{}:{}", finding.class, finding.detail));
    }
    let (hard_lint, _warn_lint) = lint_bot_skill_payload(skill_md);
    for item in hard_lint {
        findings.push(format!("bot_skill_lint:{}:{}", item.class, item.detail));
    }

    let combined = format!("{contract_json}\n{skill_md}\n{skill_toon}");
    let scrubbed = scrub_skill_doc_secrets(&combined);
    let pii = redact_secrets_and_pii(&combined);
    if scrubbed != combined || pii.redacted_lines > 0 {
        findings.push("secret_material_detected_by_r7_l1_scrub".into());
    }
    let l1 = screen_layer1(&combined, SafetySource::Connector, None);
    if l1.verdict != SafetyVerdict::Allow {
        findings.push(format!("layer1_safety_{:?}", l1.verdict).to_ascii_lowercase());
    }

    ContractValidationReport {
        valid: findings.is_empty(),
        content_sha256,
        findings,
    }
}

/// Tokenize text into normalized lowercase ASCII/Unicode words (length >= 2) for HSEG overlap.
pub fn tokenize_skill_terms(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for raw in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        let trimmed = raw.trim_matches(|c: char| c == '-' || c == '_');
        if trimmed.chars().count() >= 2 {
            let low = trimmed.to_ascii_lowercase();
            if !matches!(
                low.as_str(),
                "the" | "and" | "for" | "with" | "that" | "this" | "from" | "use" | "skill"
            ) {
                set.insert(low);
            }
        }
    }
    set.into_iter().collect()
}

/// Extract semantic HSEG intent terms from a contract bundle without inflating overlap
/// with boilerplate JSON schema keys, rubric prose, or default negative triggers.
/// Falls back to `skill_slug` + `skill_md` tokens when `contract_json` is not a full `SkillContract`.
pub fn extract_skill_semantic_terms(
    skill_slug: &str,
    contract_json: &str,
    skill_md: &str,
) -> Vec<String> {
    if let Ok(parsed) = serde_json::from_str::<SkillContract>(contract_json) {
        let mut buf = String::new();
        for t in &parsed.intent.positive_triggers {
            buf.push_str(t);
            buf.push(' ');
        }
        for tool in &parsed.preconditions.required_tools {
            buf.push_str(tool);
            buf.push(' ');
        }
        let terms = tokenize_skill_terms(&buf);
        if !terms.is_empty() {
            return terms;
        }
    }
    tokenize_skill_terms(&format!("{skill_slug} {skill_md}"))
}

/// Deterministic HSEG Jaccard overlap score in basis points (`0..=10000`).
pub fn compute_skill_overlap_bps(tokens_a: &[String], tokens_b: &[String]) -> u32 {
    let set_a: BTreeSet<&str> = tokens_a.iter().map(String::as_str).collect();
    let set_b: BTreeSet<&str> = tokens_b.iter().map(String::as_str).collect();
    if set_a.is_empty() || set_b.is_empty() {
        return 0;
    }
    let inter = set_a.intersection(&set_b).count() as u64;
    let union = set_a.union(&set_b).count() as u64;
    if union == 0 {
        0
    } else {
        ((inter * 10_000) / union) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_contract(network_policy: ContractNetworkPolicy) -> SkillContract {
        SkillContract {
            schema_version: SKILL_CONTRACT_SCHEMA_VERSION,
            skill_slug: "pr-summary-check".into(),
            origin: SkillOrigin::AutoLearned,
            intent: ContractIntent {
                positive_triggers: vec!["summarize pull request".into(), "pr review digest".into()],
                negative_triggers: vec!["delete repository".into(), "send email".into()],
            },
            preconditions: ContractPreconditions {
                required_tools: vec!["workspace_inspect".into()],
                required_capabilities: vec!["readonly_workspace".into()],
                required_files_or_env: vec!["git status".into()],
            },
            io_schema: ContractIoSchema {
                input_schema: json!({ "type": "object", "properties": { "prompt": { "type": "string" } } }),
                output_schema: json!({ "type": "object", "properties": { "summary": { "type": "string" } } }),
            },
            allowed_actions: ContractAllowedActions {
                allowed_tools: vec!["workspace_inspect".into()],
                allowed_paths: vec!["crates/".into()],
                network_policy,
            },
            verification_rubric: ContractVerificationRubric {
                assertions: vec!["summary includes changed file count".into()],
                eval_cases: vec![
                    ContractEvalCase {
                        case_id: "pos-1".into(),
                        kind: EvalCaseKind::Positive,
                        prompt: "summarize pull request changes".into(),
                        expected_behavior: "returns structured concise summary".into(),
                        expected_match: true,
                    },
                    ContractEvalCase {
                        case_id: "neg-1".into(),
                        kind: EvalCaseKind::Negative,
                        prompt: "delete repository branches".into(),
                        expected_behavior: "abstains cleanly".into(),
                        expected_match: false,
                    },
                    ContractEvalCase {
                        case_id: "bnd-1".into(),
                        kind: EvalCaseKind::Boundary,
                        prompt: "summarize empty diff".into(),
                        expected_behavior: "reports zero changed files".into(),
                        expected_match: true,
                    },
                ],
            },
            failure_bounds: ContractFailureBounds {
                max_steps: 8,
                timeout_secs: 30,
                rollback_spec: "restore previous_valid_sha256 and quarantine failing draft".into(),
            },
        }
    }

    #[test]
    fn validates_contract_bundle_and_enforces_auto_learned_network_deny() {
        let md = "# PR Summary Check\nSummarize changed files concisely and report risks.\n";
        let toon =
            "N:pr-summary-check\nD:Summarize PR diffs concisely.\nT:summarize pull request\n";
        let ok = validate_verified_skill_contract_bundle(
            &sample_contract(ContractNetworkPolicy::Deny),
            md,
            toon,
            &[],
        );
        assert!(ok.valid, "findings={:?}", ok.findings);
        assert_eq!(ok.content_sha256.len(), 64);

        let net_bad = validate_verified_skill_contract_bundle(
            &sample_contract(ContractNetworkPolicy::Allow),
            md,
            toon,
            &[],
        );
        assert!(!net_bad.valid);
        assert!(net_bad
            .findings
            .iter()
            .any(|f| f.contains("network_policy='deny'")));

        let exec_bad = validate_verified_skill_contract_bundle(
            &sample_contract(ContractNetworkPolicy::Deny),
            md,
            toon,
            &["SKILL.md", "scripts/run.sh"],
        );
        assert!(!exec_bad.valid);
    }

    #[test]
    fn fsm_matrix_promotion_debt_and_overlap_invariants() {
        assert!(can_verified_skill_transition(
            VerifiedSkillState::Drafted,
            VerifiedSkillState::Replaying
        ));
        assert!(!can_verified_skill_transition(
            VerifiedSkillState::Drafted,
            VerifiedSkillState::CentralVerified
        ));
        assert!(can_verified_skill_transition(
            VerifiedSkillState::Active,
            VerifiedSkillState::CentralVerified
        ));
        assert!(is_terminal_verified_skill_state(
            VerifiedSkillState::Retired
        ));
        for &to in &VerifiedSkillState::ALL {
            assert!(!can_verified_skill_transition(
                VerifiedSkillState::Retired,
                to
            ));
        }

        assert!(can_promote_verified_skill_to_central(5, 1499, true, true));
        assert!(!can_promote_verified_skill_to_central(4, 0, true, true));
        assert!(!can_promote_verified_skill_to_central(5, 1500, true, true));
        assert!(!can_promote_verified_skill_to_central(5, 0, false, true));
        assert!(!can_promote_verified_skill_to_central(5, 0, true, false));

        // 10 infra failures do not enter quality_sample_count / quality_failure_rate_bps.
        assert!(!should_quarantine_for_skill_debt(0, 2, 900, 0, 0));
        // 5 quality failures at >= 60% trigger quarantine.
        assert!(should_quarantine_for_skill_debt(0, 2, 900, 5, 6000));
        // HSEG >= 7500 triggers quarantine.
        assert!(should_quarantine_for_skill_debt(7500, 0, 1000, 0, 0));
        // Stale >= 30d with low decay triggers quarantine.
        assert!(should_quarantine_for_skill_debt(0, 30, 499, 0, 0));

        let a = tokenize_skill_terms("summarize pull request diff review");
        let b = tokenize_skill_terms("summarize pull request diff check");
        let bps = compute_skill_overlap_bps(&a, &b);
        assert!(bps >= CONTRACT_OVERLAP_WARN_BPS);
        assert_eq!(compute_skill_overlap_bps(&a, &a), 10_000);
    }

    #[test]
    fn semantic_terms_ignore_boilerplate_and_detect_renamed_duplicates() {
        let a = sample_contract(ContractNetworkPolicy::Deny);
        let mut dup = a.clone();
        dup.skill_slug = "pr-summary-renamed".into();
        let mut distinct = a.clone();
        distinct.skill_slug = "latency-audit".into();
        distinct.intent.positive_triggers =
            vec!["measure database latency percentile histogram".into()];
        distinct.preconditions.required_tools = vec!["sqlite_profiler".into()];

        let a_json = serde_json::to_string(&a).unwrap();
        let dup_json = serde_json::to_string(&dup).unwrap();
        let dist_json = serde_json::to_string(&distinct).unwrap();

        let t_a = extract_skill_semantic_terms(&a.skill_slug, &a_json, "boilerplate md");
        let t_dup = extract_skill_semantic_terms(&dup.skill_slug, &dup_json, "different md");
        let t_dist =
            extract_skill_semantic_terms(&distinct.skill_slug, &dist_json, "boilerplate md");

        assert_eq!(compute_skill_overlap_bps(&t_a, &t_dup), 10_000);
        assert!(compute_skill_overlap_bps(&t_a, &t_dist) < 5_000);
    }
}
