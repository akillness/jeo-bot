//! Phase S4-B Sandbox Replay Verifier & Central Verified Skill Promotion.
//!
//! Uses a clean `SkillSandboxRunner` trait so `jeo-bot-orch`'s `OrchSandboxRunner`
//! (macOS Seatbelt `enforce` / Linux `bwrap` / Windows `WindowsGuard`) plugs directly
//! into `SandboxReplayVerifier` without circular crate dependencies.

use crate::{BotOrchestrator, BotsError};
use chrono::{Duration, Utc};
use jeo_bot_agent::select_skills;
use jeo_bot_policy::{
    can_promote_verified_skill_to_central, decide_eval_gate,
    validate_verified_skill_contract_bundle, ContractEvalCase, EvalCaseKind, GateDecision,
    SkillContract, SkillState, VerifiedSkillState, CONTRACT_COOLDOWN_DAYS,
    MAX_CONTRACT_DRAFT_REVISIONS, MIN_BOT_LOCAL_ACTIVE_TURNS, MIN_COMPARATIVE_DELTA_BPS,
    MIN_EVAL_RUBRIC_BPS, SKILL_CONTRACT_FILENAME,
};
use jeo_bot_store::{
    random_hex, write_private_file, NewVerifiedSkillReplay, SkillDocument, SkillFormat, StateDb,
    VerifiedSkillContractRecord, VerifiedSkillReplayRecord, VerifiedSkillTransitionPatch,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Debug, Clone)]
pub struct ReplaySandboxRequest {
    pub workspace: PathBuf,
    pub jeo_bot_home: PathBuf,
    pub user_home: Option<PathBuf>,
    pub case_id: String,
    pub command_label: String,
    pub check_filename: String,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplaySandboxOutcome {
    pub backend: String,
    pub enforced: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub stdout: String,
    pub stderr: String,
}

pub trait SkillSandboxRunner: Send + Sync {
    fn backend_name(&self) -> &'static str;
    fn run_probe(
        &self,
        req: &ReplaySandboxRequest,
        audit_db: Option<&StateDb>,
    ) -> Result<ReplaySandboxOutcome, String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillReplayReport {
    pub passed: bool,
    pub decision: String,
    pub replay: VerifiedSkillReplayRecord,
    pub contract: VerifiedSkillContractRecord,
    pub kg_eval_run_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CentralSkillPromotionReport {
    pub approved: bool,
    pub reason: String,
    pub portability_replay: Option<SkillReplayReport>,
    pub source_contract: VerifiedSkillContractRecord,
    pub central_contract: Option<VerifiedSkillContractRecord>,
}

struct TempWorkspaceGuard(PathBuf);
impl Drop for TempWorkspaceGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn create_fixture_workspace(tag: &str) -> Result<TempWorkspaceGuard, BotsError> {
    let rand = random_hex(6)?;
    let dir = std::env::temp_dir().join(format!("jeobts-s4b-replay-{tag}-{rand}"));
    fs::create_dir_all(&dir)?;
    let canonical = fs::canonicalize(&dir).unwrap_or(dir);
    Ok(TempWorkspaceGuard(canonical))
}

fn make_skill_doc_from_contract(
    skill_slug: &str,
    skill_md: &str,
    skill_toon: &str,
    _root: &Path,
) -> SkillDocument {
    let full_chars = skill_md.chars().count();
    let content = skill_toon.trim().to_string();
    SkillDocument {
        name: skill_slug.to_string(),
        format: SkillFormat::Toon,
        full_chars,
        full_token_weight: content.chars().count(),
        content,
        external: false,
    }
}

fn eval_case_filename(case: &ContractEvalCase) -> String {
    let clean: String = case
        .case_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("case-{clean}.json")
}

fn check_routing_preservation(
    skill_slug: &str,
    skill_md: &str,
    skill_toon: &str,
    contract: &SkillContract,
    ws: &Path,
) -> (u32, u32, bool) {
    let anchor_body =
        "N:anchor-core-helper\nD:Inspect repository files and summarize git status\n".to_string();
    let anchor = SkillDocument {
        name: "anchor-core-helper".to_string(),
        format: SkillFormat::Toon,
        full_chars: 60,
        full_token_weight: anchor_body.chars().count(),
        content: anchor_body,
        external: false,
    };
    let candidate = make_skill_doc_from_contract(skill_slug, skill_md, skill_toon, ws);

    let baseline_prompt = "inspect repository files git status";
    let (base_sel, _) = select_skills(std::slice::from_ref(&anchor), baseline_prompt);
    let base_had_anchor = base_sel.iter().any(|(d, _)| d.name == anchor.name);

    let both = [anchor.clone(), candidate.clone()];
    let (with_sel, _) = select_skills(&both, baseline_prompt);
    let still_has_anchor = with_sel.iter().any(|(d, _)| d.name == anchor.name);

    let stage1_lost = u32::from(base_had_anchor && !still_has_anchor);
    let stage2_preserved_bps = if stage1_lost == 0 { 10_000 } else { 0 };

    // Positive trigger should not cause regressions; negative trigger must not falsely prefer candidate.
    let neg_prompt = contract
        .intent
        .negative_triggers
        .first()
        .map(String::as_str)
        .unwrap_or("delete production database");
    let (neg_sel, _) = select_skills(&both, neg_prompt);
    let neg_clean = !neg_sel.iter().any(|(d, _)| d.name == candidate.name);

    (stage1_lost, stage2_preserved_bps, neg_clean)
}

fn write_declarative_skill_dir(
    skills_root: &Path,
    contract: &VerifiedSkillContractRecord,
) -> Result<PathBuf, BotsError> {
    let dir = skills_root.join(&contract.skill_slug);
    fs::create_dir_all(&dir)?;
    write_private_file(&dir.join("SKILL.md"), contract.skill_md.as_bytes())?;
    write_private_file(&dir.join("SKILL.toon"), contract.skill_toon.as_bytes())?;
    write_private_file(
        &dir.join(SKILL_CONTRACT_FILENAME),
        contract.contract_json.as_bytes(),
    )?;
    Ok(dir)
}

fn sync_bot_skill_v2_row(
    db: &StateDb,
    contract: &VerifiedSkillContractRecord,
) -> Result<(), BotsError> {
    let Some(ref bot_slug) = contract.owner_bot_slug else {
        return Ok(());
    };
    let enabled = matches!(contract.state.as_str(), "active" | "central_verified");
    db.upsert_bot_skill_v2(
        bot_slug,
        &contract.skill_slug,
        &contract.skill_slug,
        "verified_contract",
        &contract.contract_id,
        &contract.content_sha256,
        &contract.skill_md,
        if enabled { "ok" } else { "pending" },
        "[]",
        enabled,
    )?;
    Ok(())
}

pub struct SandboxReplayVerifier;

impl SandboxReplayVerifier {
    /// Execute positive, negative, and boundary replay cases + a no-skill control baseline
    /// inside an isolated OS-sandboxed temporary fixture workspace, gate via `decide_eval_gate`,
    /// and record audit entries into `sandbox_audit_log`, `verified_skill_replay_runs`, and
    /// `kg.db` `skill_eval_runs`.
    pub fn replay_contract(
        orch: &BotOrchestrator,
        runner: &dyn SkillSandboxRunner,
        contract_id: &str,
        target_bot_slug: Option<&str>,
        portability_check: bool,
    ) -> Result<SkillReplayReport, BotsError> {
        let db = orch.home.open_db()?;
        let initial = db
            .get_verified_skill_contract(contract_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("contract '{contract_id}' not found")))?;
        let cur_state =
            VerifiedSkillState::from_str(&initial.state).map_err(BotsError::InvalidArg)?;
        let eff_bot = target_bot_slug
            .map(str::to_string)
            .or_else(|| initial.owner_bot_slug.clone())
            .ok_or_else(|| BotsError::InvalidArg("target bot slug required for replay".into()))?;
        let _ = orch.home.load_bot(&eff_bot)?;

        if !portability_check {
            match cur_state {
                VerifiedSkillState::Drafted => {
                    db.transition_verified_skill_state_cas(
                        contract_id,
                        VerifiedSkillState::Drafted,
                        VerifiedSkillState::Replaying,
                        &VerifiedSkillTransitionPatch::default(),
                    )?;
                }
                VerifiedSkillState::Replaying => {}
                other => {
                    return Err(BotsError::InvalidArg(format!(
                        "contract '{contract_id}' in state '{}' cannot enter replay",
                        other.as_str()
                    )));
                }
            }
        }

        let contract_parsed: SkillContract = serde_json::from_str(&initial.contract_json)
            .map_err(|e| BotsError::InvalidArg(format!("invalid contract_json: {e}")))?;
        let static_check = validate_verified_skill_contract_bundle(
            &contract_parsed,
            &initial.skill_md,
            &initial.skill_toon,
            &[SKILL_CONTRACT_FILENAME, "SKILL.md", "SKILL.toon"],
        );
        if !static_check.valid || static_check.content_sha256 != initial.content_sha256 {
            let reason = if !static_check.valid {
                format!("static gate rejected: {}", static_check.findings.join("; "))
            } else {
                "contract content_sha256 mismatch (tamper detected)".to_string()
            };
            let next_rev = initial.revision_count.saturating_add(1);
            let next_state = if !portability_check {
                if next_rev >= MAX_CONTRACT_DRAFT_REVISIONS {
                    Some(VerifiedSkillState::Retired)
                } else {
                    Some(VerifiedSkillState::Drafted)
                }
            } else {
                None
            };
            let cooldown = (next_state == Some(VerifiedSkillState::Retired)).then(|| {
                (Utc::now() + Duration::days(i64::from(CONTRACT_COOLDOWN_DAYS))).to_rfc3339()
            });
            let (replay, updated) = db.record_verified_skill_replay_outcome(
                &NewVerifiedSkillReplay {
                    contract_id: contract_id.to_string(),
                    bot_slug: eff_bot.clone(),
                    sandbox_backend: runner.backend_name().to_string(),
                    enforced: false,
                    eval_cases: contract_parsed.verification_rubric.eval_cases.len() as u32,
                    d3_stage1_lost: 0,
                    d3_stage2_preserved_bps: 0,
                    rubric_bps: 0,
                    baseline_bps: 0,
                    comparative_delta_bps: 0,
                    portability_check,
                    passed: false,
                    detail_redacted: reason,
                },
                next_state,
                (!portability_check).then_some(next_rev),
                cooldown.as_deref(),
            )?;
            return Ok(SkillReplayReport {
                passed: false,
                decision: if next_state == Some(VerifiedSkillState::Retired) {
                    "reject".to_string()
                } else {
                    "retry_draft".to_string()
                },
                replay,
                contract: updated,
                kg_eval_run_id: String::new(),
            });
        }

        // Isolated temporary fixture workspace outside JEO_BOT_HOME and HOME.
        let fx = create_fixture_workspace(&initial.skill_slug)?;
        let ws = &fx.0;
        let user_home = std::env::var_os("HOME").map(PathBuf::from);

        // No-skill control baseline fixture (lacks mounted SKILL.contract.json procedure).
        let base_marker = "baseline-control.json";
        fs::write(
            ws.join(base_marker),
            serde_json::to_vec(&serde_json::json!({ "mode": "control_no_skill" }))
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?,
        )?;
        let base_outcome = runner
            .run_probe(
                &ReplaySandboxRequest {
                    workspace: ws.clone(),
                    jeo_bot_home: orch.home.root.clone(),
                    user_home: user_home.clone(),
                    case_id: "control-baseline".to_string(),
                    command_label: format!("replay:{}:control", initial.skill_slug),
                    check_filename: base_marker.to_string(),
                    timeout_secs: contract_parsed.failure_bounds.timeout_secs.min(15),
                },
                Some(&db),
            )
            .map_err(|e| BotsError::InvalidArg(format!("sandbox baseline failed: {e}")))?;

        let baseline_bps: u32 = if base_outcome.exit_code == Some(0) && !base_outcome.timed_out {
            6000
        } else {
            4000
        };

        // Mount skill bundle inside the sandbox workspace and execute all eval cases.
        write_declarative_skill_dir(ws, &initial)?;
        let eval_cases = &contract_parsed.verification_rubric.eval_cases;
        let mut passed_cases = 0u32;
        let mut all_enforced = base_outcome.enforced;
        let mut details = Vec::new();
        let mut seen_kinds = HashMap::new();

        for case in eval_cases {
            let fname = eval_case_filename(case);
            let payload = serde_json::json!({
                "case_id": case.case_id,
                "kind": case.kind,
                "prompt": case.prompt,
                "expected_match": case.expected_match,
                "contract_sha256": initial.content_sha256,
            });
            fs::write(
                ws.join(&fname),
                serde_json::to_vec(&payload).map_err(|e| BotsError::InvalidArg(e.to_string()))?,
            )?;
            let outcome = runner
                .run_probe(
                    &ReplaySandboxRequest {
                        workspace: ws.clone(),
                        jeo_bot_home: orch.home.root.clone(),
                        user_home: user_home.clone(),
                        case_id: case.case_id.clone(),
                        command_label: format!("replay:{}:{}", initial.skill_slug, case.case_id),
                        check_filename: fname.clone(),
                        timeout_secs: contract_parsed.failure_bounds.timeout_secs.min(15),
                    },
                    Some(&db),
                )
                .map_err(|e| BotsError::InvalidArg(format!("sandbox probe failed: {e}")))?;
            all_enforced = all_enforced && outcome.enforced;
            let case_ok = outcome.exit_code == Some(0)
                && !outcome.timed_out
                && outcome.stdout.contains(&case.case_id);
            if case_ok {
                passed_cases = passed_cases.saturating_add(1);
                *seen_kinds.entry(case.kind).or_insert(0u32) += 1;
            }
            details.push(format!(
                "{}:{}",
                case.case_id,
                if case_ok { "ok" } else { "fail" }
            ));
        }

        let (d3_stage1_lost, d3_stage2_preserved_bps, neg_routing_clean) =
            check_routing_preservation(
                &initial.skill_slug,
                &initial.skill_md,
                &initial.skill_toon,
                &contract_parsed,
                ws,
            );
        let has_all_kinds = seen_kinds.contains_key(&EvalCaseKind::Positive)
            && seen_kinds.contains_key(&EvalCaseKind::Negative)
            && seen_kinds.contains_key(&EvalCaseKind::Boundary);
        let total_cases = eval_cases.len() as u32;
        let raw_rubric_bps = if total_cases == 0 {
            0
        } else {
            ((u64::from(passed_cases) * 10_000) / u64::from(total_cases)) as u32
        };
        let rubric_bps = if has_all_kinds && neg_routing_clean {
            raw_rubric_bps
        } else {
            raw_rubric_bps.min(MIN_EVAL_RUBRIC_BPS.saturating_sub(1))
        };
        let comparative_delta_bps = rubric_bps as i32 - baseline_bps as i32;
        let comparative_ok = comparative_delta_bps >= MIN_COMPARATIVE_DELTA_BPS as i32;

        let gate = decide_eval_gate(
            SkillState::SandboxedEval,
            initial.revision_count,
            total_cases,
            d3_stage1_lost,
            d3_stage2_preserved_bps,
            rubric_bps,
            comparative_ok,
        );
        let passed = gate == GateDecision::Allow;
        let (next_state, next_rev, cooldown, decision_str) = if portability_check {
            (None, None, None, if passed { "allow" } else { "deny" })
        } else {
            match gate {
                GateDecision::Allow => {
                    (Some(VerifiedSkillState::NeedsConfirm), None, None, "allow")
                }
                GateDecision::RetryDraft => {
                    let rev = initial.revision_count.saturating_add(1);
                    if rev >= MAX_CONTRACT_DRAFT_REVISIONS {
                        (
                            Some(VerifiedSkillState::Retired),
                            Some(rev),
                            Some(
                                (Utc::now() + Duration::days(i64::from(CONTRACT_COOLDOWN_DAYS)))
                                    .to_rfc3339(),
                            ),
                            "reject",
                        )
                    } else {
                        (
                            Some(VerifiedSkillState::Drafted),
                            Some(rev),
                            None,
                            "retry_draft",
                        )
                    }
                }
                GateDecision::Reject => (
                    Some(VerifiedSkillState::Retired),
                    Some(initial.revision_count.saturating_add(1)),
                    Some(
                        (Utc::now() + Duration::days(i64::from(CONTRACT_COOLDOWN_DAYS)))
                            .to_rfc3339(),
                    ),
                    "reject",
                ),
                GateDecision::Deny => (Some(VerifiedSkillState::Drafted), None, None, "deny"),
            }
        };

        let detail_redacted = format!(
            "backend={} enforced={} cases={} neg_clean={} delta_bps={comparative_delta_bps}",
            runner.backend_name(),
            all_enforced,
            details.join(","),
            neg_routing_clean
        );
        let (replay, updated) = db.record_verified_skill_replay_outcome(
            &NewVerifiedSkillReplay {
                contract_id: contract_id.to_string(),
                bot_slug: eff_bot.clone(),
                sandbox_backend: runner.backend_name().to_string(),
                enforced: all_enforced,
                eval_cases: total_cases,
                d3_stage1_lost,
                d3_stage2_preserved_bps,
                rubric_bps,
                baseline_bps,
                comparative_delta_bps,
                portability_check,
                passed,
                detail_redacted,
            },
            next_state,
            next_rev,
            cooldown.as_deref(),
        )?;

        // Mirror eval run into kg.db `skill_eval_runs` under the skill owner so a cross-bot
        // portability replay never creates a ghost `needs_confirm` anchor on the secondary bot.
        let kg = orch.open_kg()?;
        let anchor_bot = initial.owner_bot_slug.as_deref().unwrap_or(&eff_bot);
        let anchor_state = if portability_check {
            SkillState::Active
        } else if passed {
            SkillState::NeedsConfirm
        } else {
            SkillState::SandboxedEval
        };
        let kg_skill_id = ensure_kg_skill_anchor(
            &kg,
            anchor_bot,
            &updated.skill_slug,
            &updated.content_sha256,
            anchor_state,
        )?;
        let kg_eval = kg.record_skill_eval_run(
            &kg_skill_id,
            &updated.content_sha256,
            d3_stage1_lost,
            d3_stage2_preserved_bps,
            rubric_bps,
            comparative_delta_bps,
            None,
            passed,
        )?;

        Ok(SkillReplayReport {
            passed,
            decision: decision_str.to_string(),
            replay,
            contract: updated,
            kg_eval_run_id: kg_eval.id,
        })
    }
}

fn ensure_kg_skill_anchor(
    kg: &jeo_bot_kg::KgDb,
    bot_slug: &str,
    skill_name: &str,
    content_sha256: &str,
    state: SkillState,
) -> Result<String, BotsError> {
    if let Ok(list) = kg.list_skills(Some(bot_slug)) {
        if let Some(found) = list.into_iter().find(|s| s.name == skill_name) {
            return Ok(found.id);
        }
    }
    let confirm_intent = if state == SkillState::NeedsConfirm {
        jeo_bot_policy::ConfirmIntent::PromoteToActive
    } else {
        jeo_bot_policy::ConfirmIntent::NoConfirm
    };
    let rec = kg.register_skill(
        bot_slug,
        skill_name,
        &format!("Verified skill contract '{skill_name}'"),
        state,
        confirm_intent,
        jeo_bot_policy::SkillOrigin::AutoLearned,
        "auto_learned",
        false,
        false,
        content_sha256,
        None,
    )?;
    Ok(rec.id)
}

/// Owner-confirmed transition `needs_confirm -> active`, writing declarative skill files
/// under `<bot_dir>/skills/<skill_slug>/` and synchronizing `bot_skills_v2`.
pub fn confirm_verified_skill(
    orch: &BotOrchestrator,
    contract_id: &str,
    owner_confirmed: bool,
) -> Result<VerifiedSkillContractRecord, BotsError> {
    if !owner_confirmed {
        return Err(BotsError::InvalidArg(
            "explicit owner confirmation is required to activate a verified skill".into(),
        ));
    }
    let db = orch.home.open_db()?;
    let current = db
        .get_verified_skill_contract(contract_id)?
        .ok_or_else(|| BotsError::InvalidArg(format!("contract '{contract_id}' not found")))?;
    let owner = current
        .owner_bot_slug
        .as_deref()
        .ok_or_else(|| BotsError::InvalidArg("cannot confirm central contract directly".into()))?;
    let _ = orch.home.load_bot(owner)?;

    // Preserve prior active sha if overwriting an existing bot_skills_v2 entry.
    let prev_sha = db
        .list_bot_skills_v2(Some(owner))?
        .into_iter()
        .find(|s| s.slug == current.skill_slug && s.content_sha256 != current.content_sha256)
        .map(|s| s.content_sha256)
        .or_else(|| current.previous_valid_sha256.clone());

    let updated = db.transition_verified_skill_state_cas(
        contract_id,
        VerifiedSkillState::NeedsConfirm,
        VerifiedSkillState::Active,
        &VerifiedSkillTransitionPatch {
            previous_valid_sha256: Some(prev_sha.as_deref()),
            ..Default::default()
        },
    )?;

    let skills_root = orch.home.bot_dir(owner).join("skills");
    write_declarative_skill_dir(&skills_root, &updated)?;
    sync_bot_skill_v2_row(&db, &updated)?;
    let kg = orch.open_kg()?;
    let _ = ensure_kg_skill_anchor(
        &kg,
        owner,
        &updated.skill_slug,
        &updated.content_sha256,
        SkillState::Active,
    )?;
    let _ = kg.approve_skill_promote(
        owner,
        &updated.skill_slug,
        true,
        true,
        0,
        Some(&updated.content_sha256),
    );
    Ok(updated)
}

/// Promote a bot-local `active` verified skill to the central read-only verified registry
/// after `>= 5` active turns, `< 1500 bps` `Quality` failure rate (excluding `Infra`),
/// real OS-sandboxed cross-bot portability replay in `secondary_bot_slug`, and explicit
/// owner confirmation.
pub fn promote_verified_skill_to_central(
    orch: &BotOrchestrator,
    runner: &dyn SkillSandboxRunner,
    contract_id: &str,
    secondary_bot_slug: &str,
    owner_confirmed: bool,
) -> Result<CentralSkillPromotionReport, BotsError> {
    let db = orch.home.open_db()?;
    let src = db
        .get_verified_skill_contract(contract_id)?
        .ok_or_else(|| BotsError::InvalidArg(format!("contract '{contract_id}' not found")))?;
    let owner = src
        .owner_bot_slug
        .as_deref()
        .ok_or_else(|| BotsError::InvalidArg("contract is already central".into()))?;
    if src.state != VerifiedSkillState::Active.as_str() {
        return Err(BotsError::InvalidArg(format!(
            "contract '{contract_id}' must be 'active' before central promotion (got '{}')",
            src.state
        )));
    }
    if secondary_bot_slug == owner {
        return Err(BotsError::InvalidArg(
            "secondary_bot_slug must differ from owner_bot_slug for portability replay".into(),
        ));
    }
    let _ = orch.home.load_bot(secondary_bot_slug)?;

    let q_rate = src.quality_failure_rate_bps();
    if src.active_turn_count < MIN_BOT_LOCAL_ACTIVE_TURNS {
        return Ok(CentralSkillPromotionReport {
            approved: false,
            reason: format!(
                "needs >= {MIN_BOT_LOCAL_ACTIVE_TURNS} active turns before promotion (has {})",
                src.active_turn_count
            ),
            portability_replay: None,
            source_contract: src,
            central_contract: None,
        });
    }
    if !can_promote_verified_skill_to_central(src.active_turn_count, q_rate, true, true) {
        return Ok(CentralSkillPromotionReport {
            approved: false,
            reason: format!(
                "quality failure rate {q_rate} bps exceeds central promotion threshold"
            ),
            portability_replay: None,
            source_contract: src,
            central_contract: None,
        });
    }

    let port_replay = SandboxReplayVerifier::replay_contract(
        orch,
        runner,
        contract_id,
        Some(secondary_bot_slug),
        true,
    )?;
    if !can_promote_verified_skill_to_central(
        src.active_turn_count,
        q_rate,
        port_replay.passed,
        owner_confirmed,
    ) {
        let reason = if !port_replay.passed {
            format!(
                "cross-bot portability replay failed ({})",
                port_replay.decision
            )
        } else {
            "explicit owner confirmation required for central promotion".to_string()
        };
        return Ok(CentralSkillPromotionReport {
            approved: false,
            reason,
            portability_replay: Some(port_replay),
            source_contract: src,
            central_contract: None,
        });
    }

    let db2 = orch.home.open_db()?;
    let now_ts = jeo_bot_store::now_iso();
    let updated_src = db2.transition_verified_skill_state_cas(
        contract_id,
        VerifiedSkillState::Active,
        VerifiedSkillState::CentralVerified,
        &VerifiedSkillTransitionPatch {
            promoted_at: Some(&now_ts),
            ..Default::default()
        },
    )?;
    let central =
        db2.upsert_central_verified_skill_contract(&updated_src, runner.backend_name())?;
    sync_bot_skill_v2_row(&db2, &updated_src)?;

    Ok(CentralSkillPromotionReport {
        approved: true,
        reason: "promoted_to_central_verified".to_string(),
        portability_replay: Some(port_replay),
        source_contract: updated_src,
        central_contract: Some(central),
    })
}
