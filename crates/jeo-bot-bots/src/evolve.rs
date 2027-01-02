//! Phase C self-evolving runtime hub, short-WAL-read dashboard views,
//! HITL skill lifecycle actions, gated CUA evaluation, RTK recall summary,
//! and idle-only P2 background evaluation orchestration.

use crate::team_jev::TeamHub;
use crate::{BotOrchestrator, BotsError};
use jeo_bot_agent::{CuaActionRequest, CuaActionVerdict, CuaExecutionPipeline};
use jeo_bot_jev::{
    run_idle_only_p2_eval_with_external_busy, CompressedCommandOutput, HttpJevClient,
    HttpJevConfig, IdleP2EvalOutcome, IdleP2EvalSnapshot, InteractiveTurnGuard, JevBreakerSnapshot,
    JevDecisionOutcome, JevDecisionTraceEntry, JevRouteModelAdvice, JevRouter,
    JevRouterStatusSnapshot, OfflineFallbackClient, OutputCompressor, PendingP2EvalJob,
    PriorityBulkhead, RawCommandOutput, P2_EVAL_QUEUE_CAP,
};
use jeo_bot_kg::{
    compute_quarantine_grace_days_elapsed, JevShadowEntry, JevShadowReport, KgError,
    OntologyDriftOverview, OntologyVersionSummary, QuarantineManifest, SkillDiskInspection,
    SkillEvalRunRecord, SkillFile, SkillRegistryRecord, ToolRecallSummary, KG_MAX_PAGE_COUNT,
    ONTOLOGY_DRIFT_HALT_THRESHOLD,
};
use jeo_bot_policy::{
    can_activate_from_confirm, can_permanently_retire, redact_secrets_and_pii,
    sanitize_for_storage_and_display, strip_url_credentials_and_query, ConfirmIntent, SkillOrigin,
    SkillState, MIN_QUARANTINE_GRACE_DAYS,
};
use jeo_bot_store::CrossProcessTurnGuard;
use jeo_bot_types::{CuaConfigFile, JevConfigFile, JevRuntimeMode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const AUDIT_CAT_JEV_RECEIPT: &str = "jev_receipt";
pub const AUDIT_CAT_RTK_COMPRESS: &str = "rtk_compress";
pub const AUDIT_CAT_CUA_GATE: &str = "cua_gate";
pub const AUDIT_CAT_P2_EVAL: &str = "p2_eval";
pub const AUDIT_CAT_SKILL_HITL: &str = "skill_hitl";
pub const AUDIT_CAT_ONTOLOGY_ROLLBACK: &str = "ontology_rollback";

pub const EVOLVE_AUDIT_CATEGORIES: &[&str] = &[
    AUDIT_CAT_JEV_RECEIPT,
    AUDIT_CAT_RTK_COMPRESS,
    AUDIT_CAT_CUA_GATE,
    AUDIT_CAT_P2_EVAL,
    AUDIT_CAT_SKILL_HITL,
    AUDIT_CAT_ONTOLOGY_ROLLBACK,
];

const DEFAULT_PAGE_BYTES: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillHitlAction {
    Approve,
    Reject,
    Defer,
}

impl std::str::FromStr for SkillHitlAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "approve" => Ok(Self::Approve),
            "reject" => Ok(Self::Reject),
            "defer" => Ok(Self::Defer),
            other => Err(format!(
                "invalid skill HITL action '{other}' (expected: approve, reject, defer)"
            )),
        }
    }
}

const MAX_CUA_PIPELINES: usize = 256;
const STATE_META_P2_DEFERRED_QUEUE: &str = "p2_eval_deferred_queue";
const P2_EVAL_SNIPPET_MAX_BYTES: usize = 16 * 1024;

fn truncate_utf8_bytes(s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = s;
    out.truncate(end);
    out
}

fn sanitize_p2_eval_job(mut job: PendingP2EvalJob) -> PendingP2EvalJob {
    job.prompt = truncate_utf8_bytes(
        sanitize_for_storage_and_display(&job.prompt),
        P2_EVAL_SNIPPET_MAX_BYTES,
    );
    job.output = truncate_utf8_bytes(
        sanitize_for_storage_and_display(&job.output),
        P2_EVAL_SNIPPET_MAX_BYTES,
    );
    job
}

pub struct BotInteractiveTurnGuard {
    _in_proc: InteractiveTurnGuard,
    _cross_proc: Option<CrossProcessTurnGuard>,
}

// N1: Key pipeline strictly by bot_slug so rate budget & typed-text/taint buffers
// are shared across ALL sessions; ONLY LoopGuard inside CuaExecutionPipeline is per-session.
type CuaPipelineMap = BTreeMap<String, (u32, u32, CuaExecutionPipeline)>;

pub(crate) struct JevRuntimeHub {
    pub(crate) bulkhead: PriorityBulkhead,
    pub(crate) active_interactive_turns: Arc<AtomicUsize>,
    pub(crate) p2_completed: AtomicU64,
    pub(crate) p2_yielded: AtomicU64,
    pub(crate) p2_deferred: Mutex<VecDeque<PendingP2EvalJob>>,
    pub(crate) shared_router: Mutex<Option<(String, Arc<JevRouter>)>>,
    pub(crate) last_router_snapshot: Mutex<Option<JevRouterStatusSnapshot>>,
    pub(crate) cua_pipelines: Mutex<CuaPipelineMap>,
    pub(crate) team: TeamHub,
}

impl JevRuntimeHub {
    fn new() -> Self {
        Self {
            bulkhead: PriorityBulkhead::multi_slot(jeo_bot_jev::JEV_MULTI_SLOT_DEFAULT),
            active_interactive_turns: Arc::new(AtomicUsize::new(0)),
            p2_completed: AtomicU64::new(0),
            p2_yielded: AtomicU64::new(0),
            p2_deferred: Mutex::new(VecDeque::new()),
            shared_router: Mutex::new(None),
            last_router_snapshot: Mutex::new(None),
            cua_pipelines: Mutex::new(BTreeMap::new()),
            team: TeamHub::default(),
        }
    }
}

/// Changes whenever a router built from the old settings must not be used any more.
pub(crate) fn jev_fingerprint(cfg: &JevConfigFile) -> String {
    format!(
        "{}|{}|{:?}|{:?}",
        cfg.qev_gateway_url,
        cfg.attested_model.as_deref().unwrap_or(""),
        cfg.calibrated_tpr_bps,
        cfg.calibrated_tnr_bps
    )
}

fn runtime_hubs() -> &'static Mutex<BTreeMap<PathBuf, Arc<JevRuntimeHub>>> {
    static HUBS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<JevRuntimeHub>>>> = OnceLock::new();
    HUBS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RtkCompressionSummary {
    pub total_runs: u64,
    pub total_original_bytes: u64,
    pub total_compressed_bytes: u64,
    pub total_omitted_bytes: u64,
    pub estimated_tokens_saved: u64,
    pub savings_percent: u8,
    pub recent_recalls: Vec<ToolRecallSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JevOverviewView {
    pub mode: String,
    pub op_modes: BTreeMap<String, JevRuntimeMode>,
    pub qev_gateway_url: String,
    pub bge_embed_url: String,
    pub bge_reranker_url: String,
    pub config_error: Option<String>,
    pub bulkhead_in_flight: bool,
    #[serde(default)]
    pub bulkhead_in_flight_count: usize,
    #[serde(default)]
    pub bulkhead_max_in_flight: usize,
    pub bulkhead_high_waiters: usize,
    pub bulkhead_wait_cap_ms: u64,
    #[serde(default)]
    pub shed_count: u64,
    #[serde(default)]
    pub unreachable_count: u64,
    pub cache_entries: usize,
    pub breakers: Vec<JevBreakerSnapshot>,
    pub recent_decisions: Vec<JevDecisionTraceEntry>,
    pub receipt_entries: Vec<Value>,
    pub shadow_report: JevShadowReport,
    pub recent_shadow: Vec<JevShadowEntry>,
    pub rtk: RtkCompressionSummary,
    pub p2_eval: IdleP2EvalSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KgStorageSummary {
    pub exists: bool,
    pub schema_version: i64,
    pub db_bytes: u64,
    pub wal_bytes: u64,
    pub total_bytes: u64,
    pub max_bytes: u64,
    pub page_size: u64,
    pub page_count: u64,
    pub max_page_count: u64,
    pub usage_percent: f64,
    pub pending_wal_scrub: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OntologyOverviewView {
    pub kg_storage: KgStorageSummary,
    pub bot_slug: Option<String>,
    pub drift: OntologyDriftOverview,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillHitlCard {
    pub record: SkillRegistryRecord,
    pub inspection: SkillDiskInspection,
    pub eval: Option<SkillEvalRunRecord>,
    pub quarantine_grace_days_elapsed: u32,
    pub quarantine_grace_min_days: u32,
    pub can_approve_promote: bool,
    pub can_approve_retire: bool,
}

/// A skill that waits for the owner, of any bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingSkill {
    pub bot_slug: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillsOverviewView {
    /// Of all bots. Everything else here is only about the bot of the overview.
    #[serde(default)]
    pub waiting: Vec<WaitingSkill>,
    pub pending_confirm: Vec<SkillHitlCard>,
    pub quarantined: Vec<SkillHitlCard>,
    pub all_skills: Vec<SkillRegistryRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuaStatusView {
    pub enabled: bool,
    pub allowed_actions: Vec<String>,
    pub max_actions_per_min: u32,
    pub max_steps: u32,
    pub max_repeats: u32,
    pub require_jev_p0_enforce: bool,
    pub require_hitl_for_sensitive: bool,
    pub config_error: Option<String>,
    pub evaluated_count: u64,
    pub receipt_count: u64,
    pub receipt_coverage_pct: Option<u8>,
    pub allowed_count: u64,
    pub denied_count: u64,
    pub needs_confirm_count: u64,
    pub recent_receipts: Vec<Value>,
    pub recent_denials: Vec<Value>,
    #[serde(default)]
    pub driver_available: bool,
    #[serde(default)]
    pub driver_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_binary: Option<String>,
    #[serde(default)]
    pub policy_guardrails: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolveOverview {
    pub bot: Option<String>,
    pub jev: JevOverviewView,
    pub ontology: OntologyOverviewView,
    pub skills: SkillsOverviewView,
    pub cua: CuaStatusView,
    pub rattle_compiler_executed: bool,
}

fn parse_skill_origin(raw: &str) -> SkillOrigin {
    match raw {
        "human_authored" => SkillOrigin::HumanAuthored,
        "external_readonly" => SkillOrigin::ExternalReadonly,
        _ => SkillOrigin::AutoLearned,
    }
}

fn parse_skill_state_lossy(raw: &str) -> SkillState {
    match raw {
        "observed" => SkillState::Observed,
        "drafted" => SkillState::Drafted,
        "linted" => SkillState::Linted,
        "sandboxed_eval" => SkillState::SandboxedEval,
        "needs_confirm" => SkillState::NeedsConfirm,
        "active" => SkillState::Active,
        "stale" => SkillState::Stale,
        "quarantined" => SkillState::Quarantined,
        "retired" => SkillState::Retired,
        _ => SkillState::Rejected,
    }
}

fn parse_confirm_intent_lossy(raw: &str) -> ConfirmIntent {
    match raw {
        "promote_to_active" => ConfirmIntent::PromoteToActive,
        "permanent_retire" => ConfirmIntent::PermanentRetire,
        _ => ConfirmIntent::NoConfirm,
    }
}

fn empty_shadow_report() -> JevShadowReport {
    JevShadowReport {
        total_rows: 0,
        agreements: 0,
        agreement_rate: 0.0,
        avg_baseline_latency_ms: 0.0,
        avg_jev_latency_ms: 0.0,
        avg_confidence: 0.0,
        by_op: BTreeMap::new(),
    }
}

fn empty_ontology_drift(bot_slug: String) -> OntologyDriftOverview {
    OntologyDriftOverview {
        bot_slug,
        active_types: 0,
        candidate_types: 0,
        active_predicates: 0,
        entities: 0,
        relations: 0,
        latest_version: None,
        latest_schema_hash: None,
        drift_score: 0.0,
        reclassified_ratio: 0.0,
        drift_threshold: ONTOLOGY_DRIFT_HALT_THRESHOLD,
        drift_halted: false,
        violations: Vec::new(),
        snapshots: Vec::new(),
    }
}

impl BotOrchestrator {
    pub(crate) fn runtime_hub(&self) -> Arc<JevRuntimeHub> {
        let key = fs::canonicalize(&self.home.root).unwrap_or_else(|_| self.home.root.clone());
        let mut map = runtime_hubs().lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(map.entry(key).or_insert_with(|| {
            let hub = Arc::new(JevRuntimeHub::new());
            let loaded = self.load_p2_deferred_queue();
            if !loaded.is_empty() {
                *hub.p2_deferred.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
            }
            hub
        }))
    }

    fn load_p2_deferred_queue(&self) -> VecDeque<PendingP2EvalJob> {
        if !self.home.db_path().exists() {
            return VecDeque::new();
        }
        let raw = match self
            .home
            .open_db()
            .and_then(|db| db.get_state_meta(STATE_META_P2_DEFERRED_QUEUE))
        {
            Ok(Some(v)) if !v.trim().is_empty() => v,
            _ => return VecDeque::new(),
        };
        let mut items: Vec<PendingP2EvalJob> = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => return VecDeque::new(),
        };
        if items.len() > P2_EVAL_QUEUE_CAP {
            let drop_count = items.len() - P2_EVAL_QUEUE_CAP;
            items.drain(0..drop_count);
        }
        items.into_iter().map(sanitize_p2_eval_job).collect()
    }

    fn persist_p2_deferred_queue(&self, q: &VecDeque<PendingP2EvalJob>) {
        let Ok(db) = self.home.open_db() else {
            return;
        };
        if q.is_empty() {
            let _ = db.delete_state_meta(STATE_META_P2_DEFERRED_QUEUE);
            return;
        }
        let skip = q.len().saturating_sub(P2_EVAL_QUEUE_CAP);
        let bounded: Vec<&PendingP2EvalJob> = q.iter().skip(skip).collect();
        if let Ok(payload) = serde_json::to_string(&bounded) {
            let _ = db.set_state_meta(STATE_META_P2_DEFERRED_QUEUE, &payload);
        }
    }

    #[cfg(test)]
    pub(crate) fn reload_p2_deferred_from_db(&self) -> usize {
        let hub = self.runtime_hub();
        let loaded = self.load_p2_deferred_queue();
        let len = loaded.len();
        *hub.p2_deferred.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
        len
    }

    pub fn enter_interactive_turn_guard(&self) -> BotInteractiveTurnGuard {
        let hub = self.runtime_hub();
        BotInteractiveTurnGuard {
            _in_proc: InteractiveTurnGuard::enter(Arc::clone(&hub.active_interactive_turns)),
            _cross_proc: self.home.enter_cross_process_turn(),
        }
    }

    pub fn shared_jev_router(&self, cfg: &JevConfigFile) -> Option<Arc<JevRouter>> {
        if cfg.mode == JevRuntimeMode::Off && cfg.op_modes.is_empty() {
            return None;
        }
        let fp = jev_fingerprint(cfg);
        let hub = self.runtime_hub();
        let mut guard = hub.shared_router.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((ref existing_fp, ref router)) = *guard {
            if existing_fp == &fp {
                return Some(Arc::clone(router));
            }
        }
        let router = Arc::new(self.build_fresh_jev_router(cfg, &hub));
        *guard = Some((fp, Arc::clone(&router)));
        Some(router)
    }

    /// The router for team routing and the fingerprint of its settings. It ignores the global
    /// JEV mode, because `team.json` alone switches team routing by JEV on and off.
    pub(crate) fn team_jev_router(&self, cfg: &JevConfigFile) -> (String, Arc<JevRouter>) {
        let fp = jev_fingerprint(cfg);
        let hub = self.runtime_hub();
        let mut guard = hub.team.router.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((known, router)) = guard.as_ref() {
            if *known == fp {
                return (fp, Arc::clone(router));
            }
        }
        let router = Arc::new(self.build_fresh_jev_router(cfg, &hub));
        *guard = Some((fp.clone(), Arc::clone(&router)));
        (fp, router)
    }

    fn build_fresh_jev_router(&self, cfg: &JevConfigFile, hub: &JevRuntimeHub) -> JevRouter {
        let mut http_cfg = HttpJevConfig::local_qev_gateway();
        http_cfg.endpoint = cfg.qev_gateway_url.clone();
        http_cfg.attested_model = cfg.attested_model.clone();
        http_cfg.calibrated_tpr_bps = cfg.calibrated_tpr_bps;
        http_cfg.calibrated_tnr_bps = cfg.calibrated_tnr_bps;
        let mut clients: Vec<Arc<dyn jeo_bot_types::JevClient>> = Vec::new();
        if let Ok(c) = HttpJevClient::new(http_cfg) {
            clients.push(Arc::new(c));
        }
        clients.push(Arc::new(OfflineFallbackClient::new()));
        JevRouter::with_options(
            clients,
            Arc::new(OfflineFallbackClient::new()),
            hub.bulkhead.clone(),
            jeo_bot_jev::BoundedLruCache::default(),
            Duration::from_millis(jeo_bot_policy::JEV_PRE_LLM_BUDGET_MS),
        )
    }

    pub fn build_jev_router_with_shared_bulkhead(&self, cfg: &JevConfigFile) -> Option<JevRouter> {
        if cfg.mode == JevRuntimeMode::Off && cfg.op_modes.is_empty() {
            return None;
        }
        let hub = self.runtime_hub();
        Some(self.build_fresh_jev_router(cfg, &hub))
    }

    pub fn record_jev_route_advice_audit(
        &self,
        bot_slug: Option<&str>,
        advice: &JevRouteModelAdvice,
    ) {
        if let Ok(db) = self.home.open_db() {
            let detail = json!({
                "op": "route-model",
                "lane": "P1",
                "verdict": advice.profile.as_str(),
                "thinking": advice.thinking.as_str(),
                "task_kind": advice.task_kind.as_str(),
                "receipt_sha256": advice.receipt_sha256,
                "backend": if advice.backend.is_empty() { "offline_fallback" } else { advice.backend.as_str() },
                "model": if advice.model.is_empty() { "route-model" } else { advice.model.as_str() },
                "tier": advice.tier.as_str(),
                "shed": advice.shed,
                "fallback_used": advice.fallback_used,
                "latency_ms": advice.latency_ms,
                "reason": sanitize_for_storage_and_display(&advice.reason),
            });
            let _ =
                db.append_audit_event(AUDIT_CAT_JEV_RECEIPT, "route-model", bot_slug, None, detail);
        }
    }

    pub fn record_router_snapshot(&self, router: &JevRouter) {
        let hub = self.runtime_hub();
        let snap = router.status_snapshot();
        *hub.last_router_snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(snap);
    }

    pub fn try_record_jev_receipt_audit(
        &self,
        bot_slug: Option<&str>,
        op: &str,
        lane: &str,
        outcome: &JevDecisionOutcome,
    ) -> Result<(), BotsError> {
        let db = self.home.open_db()?;
        let detail = json!({
            "op": op,
            "lane": lane,
            "verdict": outcome.verdict.as_str(),
            "receipt_sha256": outcome.receipt_sha256,
            "backend": outcome.response.backend.as_str(),
            "model": outcome.response.served_model.as_deref().unwrap_or(outcome.response.backend.as_str()),
            "tier": outcome.response.tier.as_str(),
            "shed": outcome.shed,
            "fallback_used": outcome.fallback_used,
            "cached": outcome.response.cached,
            "latency_ms": outcome.response.latency_ms,
        });
        db.append_audit_event(AUDIT_CAT_JEV_RECEIPT, op, bot_slug, None, detail)?;
        Ok(())
    }

    pub fn record_jev_receipt_audit(
        &self,
        bot_slug: Option<&str>,
        op: &str,
        lane: &str,
        outcome: &JevDecisionOutcome,
    ) {
        let _ = self.try_record_jev_receipt_audit(bot_slug, op, lane, outcome);
    }

    pub fn compress_and_record_tool_output(
        &self,
        bot_slug: &str,
        raw: &RawCommandOutput,
    ) -> CompressedCommandOutput {
        let out = OutputCompressor::default().compress(raw);
        let cmd_label = if raw.args.is_empty() {
            raw.command.clone()
        } else {
            format!("{} {}", raw.command, raw.args.join(" "))
        };
        let clean_cmd = redact_secrets_and_pii(&cmd_label).text;
        if let Some(ref _sha) = out.recall_sha256 {
            if let Ok(kg) = self.open_kg() {
                let _ = kg.put_tool_output_recall(
                    bot_slug,
                    &clean_cmd,
                    out.exit_code,
                    &format!("{}{}", raw.stdout, raw.stderr),
                );
            }
        }
        if let Ok(db) = self.home.open_db() {
            let detail = json!({
                "cmd": clean_cmd,
                "original_bytes": out.original_bytes,
                "compressed_bytes": out.compressed_bytes,
                "omitted_bytes": out.omitted_bytes,
                "exit_code": out.exit_code,
                "bypassed": out.bypassed,
                "recall_sha256": out.recall_sha256,
            });
            let _ = db.append_audit_event(
                AUDIT_CAT_RTK_COMPRESS,
                "compress",
                Some(bot_slug),
                None,
                detail,
            );
        }
        out
    }

    pub fn evaluate_cua_action_gated(
        &self,
        slug: &str,
        req: &CuaActionRequest,
    ) -> Result<CuaActionVerdict, BotsError> {
        self.evaluate_cua_action_gated_with_router(slug, req, None)
    }

    pub fn evaluate_cua_action_gated_with_router(
        &self,
        slug: &str,
        req: &CuaActionRequest,
        router_override: Option<&JevRouter>,
    ) -> Result<CuaActionVerdict, BotsError> {
        let bot = self.home.load_bot(slug)?;
        let jev_cfg = self.load_jev_config()?;
        let built_router = if router_override.is_none() && jev_cfg.cua.enabled {
            self.shared_jev_router(&jev_cfg)
        } else {
            None
        };
        let router_ref = router_override.or(built_router.as_deref());
        let hub = self.runtime_hub();
        let bot_key = slug.to_string();
        let mut verdict = {
            let mut map = hub.cua_pipelines.lock().unwrap_or_else(|e| e.into_inner());
            if !map.contains_key(&bot_key) && map.len() >= MAX_CUA_PIPELINES {
                map.pop_first();
            }
            let entry = map.entry(bot_key).or_insert_with(|| {
                (
                    jev_cfg.cua.max_steps,
                    jev_cfg.cua.max_repeats,
                    CuaExecutionPipeline::new(jev_cfg.cua.max_steps, jev_cfg.cua.max_repeats),
                )
            });
            if entry.0 != jev_cfg.cua.max_steps || entry.1 != jev_cfg.cua.max_repeats {
                entry.0 = jev_cfg.cua.max_steps;
                entry.1 = jev_cfg.cua.max_repeats;
                entry
                    .2
                    .reconfigure_loop_guard(jev_cfg.cua.max_steps, jev_cfg.cua.max_repeats);
            }
            entry.2.evaluate_action(
                &bot,
                &jev_cfg.cua,
                req,
                router_ref,
                Instant::now() + Duration::from_millis(jeo_bot_policy::JEV_PRE_LLM_BUDGET_MS),
            )
        };
        // M2: Run live `gate-tool` P0 audit during enabled CUA ToolGate execution when configured.
        let gate_tool_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::GateTool);
        if jev_cfg.cua.enabled
            && gate_tool_mode != JevRuntimeMode::Off
            && verdict.stage != jeo_bot_agent::CuaGateStage::OptIn
            && verdict.stage != jeo_bot_agent::CuaGateStage::RiskPolicy
        {
            let raw_cua_payload = jeo_bot_agent::build_cua_raw_payload(req);
            match self.authorize_tool_guarded_with_router(slug, "cua", &raw_cua_payload, router_ref)
            {
                Ok(jeo_bot_types::JevGateVerdict::NeedsConfirm)
                    if verdict.allowed
                        && gate_tool_mode == JevRuntimeMode::Enforce
                        && !req.owner_confirmed =>
                {
                    verdict.allowed = false;
                    verdict.needs_confirm = true;
                    verdict.stage = jeo_bot_agent::CuaGateStage::ToolGate;
                    verdict.jev_verdict = jeo_bot_types::JevGateVerdict::NeedsConfirm;
                    verdict.reason = Some("JEV gate-tool requires owner confirmation".to_string());
                }
                Ok(_) => {}
                Err(err) if verdict.allowed => {
                    verdict.allowed = false;
                    verdict.needs_confirm = false;
                    verdict.tier = jeo_bot_types::CuaRiskTier::Blocked;
                    verdict.stage = jeo_bot_agent::CuaGateStage::ToolGate;
                    verdict.jev_verdict = jeo_bot_types::JevGateVerdict::Reject;
                    verdict.reason = Some(err.to_string());
                }
                Err(_) => {}
            }
        }
        if let Some(r) = router_ref {
            self.record_router_snapshot(r);
        }
        // M6: Fail closed if persisting CUA gate or Receipt v2 audit row fails (e.g. locked state.db).
        let db = self.home.open_db()?;
        let scrubbed_reason = verdict
            .reason
            .as_deref()
            .map(sanitize_for_storage_and_display);
        let detail = json!({
            "action": verdict.action,
            "allowed": verdict.allowed,
            "needs_confirm": verdict.needs_confirm,
            "tier": format!("{:?}", verdict.tier).to_ascii_lowercase(),
            "stage": verdict.stage.as_str(),
            "reason": scrubbed_reason,
            "jev_verdict": verdict.jev_verdict.as_str(),
            "receipt_sha256": verdict.receipt_sha256,
            "backend": verdict.backend,
            "model": verdict.model,
            "attestation_tier": verdict.attestation_tier,
            "shed": verdict.shed,
            "fallback_used": verdict.fallback_used,
            "latency_ms": verdict.latency_ms,
            "summary": sanitize_for_storage_and_display(&verdict.redacted_summary),
        });
        db.append_audit_event(
            AUDIT_CAT_CUA_GATE,
            verdict.stage.as_str(),
            Some(slug),
            None,
            detail,
        )?;
        db.append_audit_event(
            AUDIT_CAT_JEV_RECEIPT,
            "decide-action",
            Some(slug),
            None,
            json!({
                "op": "decide-action",
                "lane": "P0",
                "verdict": verdict.jev_verdict.as_str(),
                "receipt_sha256": verdict.receipt_sha256,
                "backend": verdict.backend,
                "model": verdict.model,
                "tier": verdict.attestation_tier,
                "shed": verdict.shed,
                "fallback_used": verdict.fallback_used,
                "latency_ms": verdict.latency_ms,
            }),
        )?;
        Ok(verdict)
    }

    fn record_p2_eval_outcome(&self, bot_slug: &str, outcome: &IdleP2EvalOutcome) {
        let hub = self.runtime_hub();
        match outcome {
            IdleP2EvalOutcome::YieldedBusy {
                reason,
                active_interactive_turns,
                bulkhead_busy,
                receipt_sha256,
            } => {
                hub.p2_yielded.fetch_add(1, Ordering::SeqCst);
                if let Ok(db) = self.home.open_db() {
                    let _ = db.append_audit_event(
                        AUDIT_CAT_P2_EVAL,
                        "yielded_busy",
                        Some(bot_slug),
                        None,
                        json!({
                            "reason": reason,
                            "active_interactive_turns": active_interactive_turns,
                            "bulkhead_busy": bulkhead_busy,
                            "receipt_sha256": receipt_sha256,
                        }),
                    );
                }
            }
            IdleP2EvalOutcome::Evaluated(verdict) => {
                hub.p2_completed.fetch_add(1, Ordering::SeqCst);
                if let Ok(db) = self.home.open_db() {
                    let _ = db.append_audit_event(
                        AUDIT_CAT_P2_EVAL,
                        "evaluated",
                        Some(bot_slug),
                        None,
                        json!({
                            "status": verdict.status,
                            "min_score": verdict.min_score,
                            "fallback_used": verdict.fallback_used,
                            "tier": verdict.tier.as_str(),
                            "receipt_sha256": verdict.receipt_sha256,
                        }),
                    );
                    let _ = db.append_audit_event(
                        AUDIT_CAT_JEV_RECEIPT,
                        "evaluate-run",
                        Some(bot_slug),
                        None,
                        json!({
                            "op": "evaluate-run",
                            "lane": "P2",
                            "verdict": format!("{:?}", verdict.status).to_ascii_lowercase(),
                            "receipt_sha256": verdict.receipt_sha256,
                            "backend": if verdict.fallback_used { "offline_fallback" } else { "local_qev_gateway" },
                            "model": "evaluate-run",
                            "tier": verdict.tier.as_str(),
                            "shed": verdict.shed,
                            "fallback_used": verdict.fallback_used,
                        }),
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_idle_only_p2_eval_for_bot(
        &self,
        bot_slug: &str,
        session_id: &str,
        prompt: &str,
        output: &str,
        exit_ok: bool,
        loop_ok: bool,
        router_override: Option<&JevRouter>,
    ) -> Result<IdleP2EvalOutcome, BotsError> {
        let jev_cfg = self.load_jev_config()?;
        let built = if router_override.is_none() {
            self.shared_jev_router(&jev_cfg)
        } else {
            None
        };
        let router = router_override
            .or(built.as_deref())
            .ok_or_else(|| BotsError::InvalidArg("JEV router is disabled".to_string()))?;
        let hub = self.runtime_hub();
        let ext_active = self.home.count_active_cross_process_turns();
        let outcome = run_idle_only_p2_eval_with_external_busy(
            router,
            &hub.active_interactive_turns,
            ext_active,
            prompt,
            output,
            exit_ok,
            loop_ok,
            session_id,
            Instant::now() + Duration::from_secs(3),
        );
        self.record_router_snapshot(router);
        if matches!(outcome, IdleP2EvalOutcome::YieldedBusy { .. }) {
            let mut q = hub.p2_deferred.lock().unwrap_or_else(|e| e.into_inner());
            while q.len() >= P2_EVAL_QUEUE_CAP {
                q.pop_front();
            }
            q.push_back(sanitize_p2_eval_job(PendingP2EvalJob {
                bot_slug: bot_slug.to_string(),
                session_id: session_id.to_string(),
                prompt: prompt.to_string(),
                output: output.to_string(),
                exit_ok,
                loop_ok,
            }));
            self.persist_p2_deferred_queue(&q);
        }
        self.record_p2_eval_outcome(bot_slug, &outcome);
        Ok(outcome)
    }

    pub fn drain_deferred_p2_eval_if_idle(
        &self,
        router_override: Option<&JevRouter>,
    ) -> Result<Option<IdleP2EvalOutcome>, BotsError> {
        let hub = self.runtime_hub();
        let ext_active = self.home.count_active_cross_process_turns();
        if hub.active_interactive_turns.load(Ordering::SeqCst) > 0 || ext_active > 0 {
            return Ok(None);
        }
        let (in_flight, high_waiters) = hub.bulkhead.active_and_queued();
        if in_flight || high_waiters > 0 {
            return Ok(None);
        }
        let Some(job) = ({
            let mut q = hub.p2_deferred.lock().unwrap_or_else(|e| e.into_inner());
            let job = q.pop_front();
            if job.is_some() {
                self.persist_p2_deferred_queue(&q);
            }
            job
        }) else {
            return Ok(None);
        };
        let jev_cfg = self.load_jev_config()?;
        let built = if router_override.is_none() {
            self.shared_jev_router(&jev_cfg)
        } else {
            None
        };
        let Some(router) = router_override.or(built.as_deref()) else {
            let mut q = hub.p2_deferred.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < P2_EVAL_QUEUE_CAP {
                q.push_front(job);
                self.persist_p2_deferred_queue(&q);
            }
            return Ok(None);
        };
        let ext_now = self.home.count_active_cross_process_turns();
        let outcome = run_idle_only_p2_eval_with_external_busy(
            router,
            &hub.active_interactive_turns,
            ext_now,
            &job.prompt,
            &job.output,
            job.exit_ok,
            job.loop_ok,
            &job.session_id,
            Instant::now() + Duration::from_secs(3),
        );
        self.record_router_snapshot(router);
        let bot_slug = job.bot_slug.clone();
        if matches!(outcome, IdleP2EvalOutcome::YieldedBusy { .. }) {
            let mut q = hub.p2_deferred.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < P2_EVAL_QUEUE_CAP {
                q.push_front(job);
                self.persist_p2_deferred_queue(&q);
            }
        }
        self.record_p2_eval_outcome(&bot_slug, &outcome);
        Ok(Some(outcome))
    }

    pub fn evolve_poll_watermark(&self) -> (u64, i64, i64, i64, i64) {
        let audit_max = self
            .home
            .open_db()
            .and_then(|db| db.latest_audit_event_id_for_categories(EVOLVE_AUDIT_CATEGORIES))
            .unwrap_or(0);
        let (skill_tr, onto_ver, shadow_id, recalls) = if self.home.kg_db_path().exists() {
            self.open_kg()
                .and_then(|kg| kg.evolve_watermark().map_err(Into::into))
                .unwrap_or((0, 0, 0, 0))
        } else {
            (0, 0, 0, 0)
        };
        (audit_max, skill_tr, onto_ver, shadow_id, recalls)
    }

    pub fn evolve_rollback_ontology(
        &self,
        bot_slug: &str,
        target_version: i64,
    ) -> Result<OntologyVersionSummary, BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        if target_version <= 0 {
            return Err(BotsError::InvalidArg(
                "snapshot version must be a positive integer".to_string(),
            ));
        }
        let kg = self.open_kg()?;
        let rolled = kg.rollback_ontology(bot_slug, target_version)?;
        drop(kg);
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                AUDIT_CAT_ONTOLOGY_ROLLBACK,
                "rollback",
                Some(bot_slug),
                None,
                json!({
                    "target_version": target_version,
                    "new_version": rolled.version,
                    "schema_hash": rolled.schema_hash,
                }),
            );
        }
        Ok(rolled)
    }

    /// The files of a skill that waits for the owner or is set aside, read from where a yes would
    /// take them, and what was found in them.
    pub fn evolve_skill_files(
        &self,
        bot_slug: &str,
        skill_name: &str,
    ) -> Result<(SkillDiskInspection, Vec<SkillFile>), BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        let unknown = || BotsError::Kg(KgError::NotFound(format!("skill '{skill_name}'")));
        if !self.home.kg_db_path().exists() {
            return Err(unknown());
        }
        let kg = self.open_kg()?;
        let rec = kg
            .list_skills(Some(bot_slug))?
            .into_iter()
            .find(|s| s.name == skill_name)
            .ok_or_else(unknown)?;
        Ok(kg.read_skill_dir(
            &self.skill_folder(&rec),
            &rec.name,
            parse_skill_origin(&rec.origin),
        ))
    }

    /// Where the folder of this skill lies. One that is set aside, or goes for ever, has a folder
    /// of its own.
    fn skill_folder(&self, rec: &SkillRegistryRecord) -> PathBuf {
        let skills_root = self.home.bot_dir(&rec.bot_slug).join("skills");
        let is_aside = rec.state == "quarantined" || rec.confirm_intent == "permanent_retire";
        match rec.quarantine_batch_id.as_deref() {
            Some(batch) if is_aside => skills_root.join(".quarantine").join(batch),
            _ => skills_root,
        }
    }

    pub fn evolve_skill_hitl_decision(
        &self,
        bot_slug: &str,
        skill_name: &str,
        action: SkillHitlAction,
        owner_confirmed: bool,
        expected_content_sha256: &str,
        reason: Option<&str>,
    ) -> Result<SkillRegistryRecord, BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        if !owner_confirmed {
            return Err(BotsError::Kg(KgError::PolicyRejected(
                "skill HITL decision requires explicit owner_confirmed: true".to_string(),
            )));
        }
        if expected_content_sha256.trim().is_empty() {
            return Err(BotsError::Kg(KgError::InvalidArg(
                "expected_content_sha256 is required".to_string(),
            )));
        }
        let skills_root = self.home.bot_dir(bot_slug).join("skills");
        let kg = self.open_kg()?;
        let rec = match action {
            SkillHitlAction::Approve => {
                let current = kg
                    .list_skills(Some(bot_slug))?
                    .into_iter()
                    .find(|s| s.name == skill_name)
                    .ok_or_else(|| KgError::NotFound(format!("skill '{skill_name}'")))?;
                if current.state != "needs_confirm" {
                    return Err(BotsError::Kg(KgError::PolicyRejected(format!(
                        "skill '{skill_name}' is in state '{}', expected 'needs_confirm'",
                        current.state
                    ))));
                }
                match current.confirm_intent.as_str() {
                    "promote_to_active" => kg.approve_skill_promote_from_dir_expected(
                        bot_slug,
                        &skills_root,
                        skill_name,
                        true,
                        expected_content_sha256,
                    )?,
                    "permanent_retire" => kg.retire_skill_expected(
                        bot_slug,
                        skill_name,
                        true,
                        Some(expected_content_sha256),
                    )?,
                    other => {
                        return Err(BotsError::Kg(KgError::PolicyRejected(format!(
                            "skill '{skill_name}' has invalid confirm_intent '{other}'"
                        ))));
                    }
                }
            }
            SkillHitlAction::Reject => kg.reject_skill_confirm(
                bot_slug,
                skill_name,
                true,
                Some(expected_content_sha256),
                reason.unwrap_or("owner_rejected_from_ui"),
            )?,
            SkillHitlAction::Defer => kg.defer_skill_confirm(
                bot_slug,
                skill_name,
                true,
                Some(expected_content_sha256),
                reason.unwrap_or("owner_deferred_from_ui"),
            )?,
        };
        drop(kg);
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                AUDIT_CAT_SKILL_HITL,
                match action {
                    SkillHitlAction::Approve => "approve",
                    SkillHitlAction::Reject => "reject",
                    SkillHitlAction::Defer => "defer",
                },
                Some(bot_slug),
                None,
                json!({
                    "skill": skill_name,
                    "new_state": rec.state,
                    "content_sha256": rec.content_sha256,
                    "owner_confirmed": true,
                }),
            );
        }
        Ok(rec)
    }

    pub fn evolve_restore_quarantined_skill(
        &self,
        bot_slug: &str,
        batch_id: &str,
        owner_confirmed: bool,
        expected_content_sha256: &str,
    ) -> Result<QuarantineManifest, BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        if !owner_confirmed {
            return Err(BotsError::Kg(KgError::PolicyRejected(
                "quarantine restore requires explicit owner_confirmed: true".to_string(),
            )));
        }
        if expected_content_sha256.trim().is_empty() {
            return Err(BotsError::Kg(KgError::InvalidArg(
                "expected_content_sha256 is required".to_string(),
            )));
        }
        let skills_root = self.home.bot_dir(bot_slug).join("skills");
        let kg = self.open_kg()?;
        let restored = kg.restore_quarantined_skill_expected(
            bot_slug,
            &skills_root,
            batch_id,
            true,
            Some(expected_content_sha256),
        )?;
        drop(kg);
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                AUDIT_CAT_SKILL_HITL,
                "restore",
                Some(bot_slug),
                None,
                json!({
                    "batch_id": batch_id,
                    "skill": restored.skill_name,
                    "content_sha256": restored.content_sha256,
                    "owner_confirmed": true,
                }),
            );
        }
        Ok(restored)
    }

    pub fn evolve_cua_status(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<CuaStatusView, BotsError> {
        let (cua_cfg, config_error) = match self.load_jev_config() {
            Ok(cfg) => (cfg.cua, None),
            Err(err) => (
                CuaConfigFile::default(),
                Some(redact_secrets_and_pii(&err.to_string()).text),
            ),
        };
        let events = {
            let db = self.home.open_db()?;
            db.list_audit_events_by_category(AUDIT_CAT_CUA_GATE, bot_slug, limit.clamp(1, 200))?
        };
        let mut allowed_count = 0u64;
        let mut denied_count = 0u64;
        let mut needs_confirm_count = 0u64;
        let mut receipt_count = 0u64;
        let mut recent_receipts = Vec::new();
        let mut recent_denials = Vec::new();
        for ev in &events {
            let allowed = ev
                .detail
                .get("allowed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let needs_confirm = ev
                .detail
                .get("needs_confirm")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let has_receipt = ev
                .detail
                .get("receipt_sha256")
                .and_then(Value::as_str)
                .is_some_and(|h| h.len() == 64);
            if has_receipt {
                receipt_count += 1;
            }
            if allowed {
                allowed_count += 1;
            } else if needs_confirm {
                needs_confirm_count += 1;
            } else {
                denied_count += 1;
            }
            let entry = json!({
                "id": ev.id,
                "bot_slug": ev.bot_slug,
                "created_at": ev.created_at,
                "action": ev.detail.get("action"),
                "stage": ev.detail.get("stage"),
                "tier": ev.detail.get("tier"),
                "allowed": allowed,
                "needs_confirm": needs_confirm,
                "jev_verdict": ev.detail.get("jev_verdict"),
                "receipt_sha256": ev.detail.get("receipt_sha256"),
                "backend": ev.detail.get("backend"),
                "attestation_tier": ev.detail.get("attestation_tier"),
                "shed": ev.detail.get("shed"),
                "fallback_used": ev.detail.get("fallback_used"),
                "reason": ev.detail.get("reason"),
                "summary": ev.detail.get("summary"),
            });
            recent_receipts.push(entry.clone());
            if !allowed {
                recent_denials.push(entry);
            }
        }
        let evaluated_count = events.len() as u64;
        let receipt_coverage_pct = if evaluated_count == 0 {
            None
        } else {
            Some(((receipt_count * 100) / evaluated_count).min(100) as u8)
        };
        let drv = jeo_bot_agent::BrowserCdpDriver::detect_status();
        Ok(CuaStatusView {
            enabled: cua_cfg.enabled,
            allowed_actions: cua_cfg.allowed_actions,
            max_actions_per_min: cua_cfg.max_actions_per_min,
            max_steps: cua_cfg.max_steps,
            max_repeats: cua_cfg.max_repeats,
            require_jev_p0_enforce: cua_cfg.require_jev_p0_enforce,
            require_hitl_for_sensitive: cua_cfg.require_hitl_for_sensitive,
            config_error,
            evaluated_count,
            receipt_count,
            receipt_coverage_pct,
            allowed_count,
            denied_count,
            needs_confirm_count,
            recent_receipts,
            recent_denials,
            driver_available: drv.available,
            driver_name: drv.driver_name,
            driver_binary: drv.binary_name,
            policy_guardrails: drv.policy_guardrails,
        })
    }

    pub fn evolve_overview(&self, bot_slug: Option<&str>) -> Result<EvolveOverview, BotsError> {
        let effective_bot = match bot_slug {
            Some(s) => {
                let _ = self.home.load_bot(s)?;
                Some(s.to_string())
            }
            None => self
                .list_bots()
                .ok()
                .and_then(|list| list.into_iter().next().map(|b| b.slug)),
        };

        let (jev_cfg, jev_config_error) = match self.load_jev_config() {
            Ok(c) => (c, None),
            Err(e) => (
                JevConfigFile::default(),
                Some(redact_secrets_and_pii(&e.to_string()).text),
            ),
        };
        let hub = self.runtime_hub();
        let shared_snap = hub
            .shared_router
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, r)| r.status_snapshot())
            .or_else(|| {
                hub.last_router_snapshot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            });
        let team_snap = hub
            .team
            .router
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, r)| r.status_snapshot());
        let (bulkhead_in_flight, bulkhead_high_waiters) = hub.bulkhead.active_and_queued();
        let bulkhead_in_flight_count = hub.bulkhead.in_flight_count();
        let bulkhead_max_in_flight = hub.bulkhead.max_in_flight();
        let shed_count = hub.bulkhead.shed_count();
        let unreachable_count = shared_snap.as_ref().map_or(0, |s| s.unreachable_count)
            + team_snap.as_ref().map_or(0, |s| s.unreachable_count);
        let ext_active = self.home.count_active_cross_process_turns();
        let deferred_len = hub
            .p2_deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len();

        // Short WAL read block for `state.db` audit tables (dropped before opening `kg.db`).
        let (receipt_entries, rtk_runs, rtk_orig, rtk_comp, rtk_omit) = {
            let db = self.home.open_db()?;
            let receipts = db
                .list_audit_events_by_category(AUDIT_CAT_JEV_RECEIPT, effective_bot.as_deref(), 32)
                .unwrap_or_default()
                .into_iter()
                .map(|ev| {
                    json!({
                        "id": ev.id,
                        "bot_slug": ev.bot_slug,
                        "action": ev.action,
                        "created_at": ev.created_at,
                        "detail": ev.detail,
                    })
                })
                .collect::<Vec<_>>();
            let rtk_evs = db
                .list_audit_events_by_category(
                    AUDIT_CAT_RTK_COMPRESS,
                    effective_bot.as_deref(),
                    100,
                )
                .unwrap_or_default();
            let mut orig = 0u64;
            let mut comp = 0u64;
            let mut omit = 0u64;
            for ev in &rtk_evs {
                orig = orig.saturating_add(
                    ev.detail
                        .get("original_bytes")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                );
                comp = comp.saturating_add(
                    ev.detail
                        .get("compressed_bytes")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                );
                omit = omit.saturating_add(
                    ev.detail
                        .get("omitted_bytes")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                );
            }
            (receipts, rtk_evs.len() as u64, orig, comp, omit)
        };

        // Short WAL read block for `kg.db` (never creates `kg.db` if absent; drops immediately).
        let kg_exists = self.home.kg_db_path().exists();
        let (
            kg_storage,
            drift,
            shadow_report,
            recent_shadow,
            recent_recalls,
            waiting,
            pending_confirm,
            quarantined,
            all_skills,
        ) = if kg_exists {
            let kg = self.open_kg()?;
            let stats = kg.stats(effective_bot.as_deref())?;
            let max_bytes = stats
                .max_page_count
                .saturating_mul(stats.page_size.max(DEFAULT_PAGE_BYTES));
            let total_bytes = stats.db_bytes.saturating_add(stats.wal_bytes);
            let usage_percent = if max_bytes == 0 {
                0.0
            } else {
                ((total_bytes as f64) * 100.0 / (max_bytes as f64)).min(100.0)
            };
            let storage = KgStorageSummary {
                exists: true,
                schema_version: stats.schema_version,
                db_bytes: stats.db_bytes,
                wal_bytes: stats.wal_bytes,
                total_bytes,
                max_bytes,
                page_size: stats.page_size,
                page_count: stats.page_count,
                max_page_count: stats.max_page_count,
                usage_percent,
                pending_wal_scrub: stats.pending_wal_scrub,
            };
            let drift = if let Some(ref slug) = effective_bot {
                kg.ontology_drift_overview(slug)
                    .unwrap_or_else(|_| empty_ontology_drift(slug.clone()))
            } else {
                empty_ontology_drift(String::new())
            };
            let shadow_report = kg
                .jev_shadow_report()
                .unwrap_or_else(|_| empty_shadow_report());
            let recent_shadow = kg
                .list_recent_jev_shadow(effective_bot.as_deref(), 20)
                .unwrap_or_default();
            let recent_recalls = kg
                .list_recent_tool_recalls(effective_bot.as_deref(), 15)
                .unwrap_or_default();
            let bots = self.list_bots().unwrap_or_default();
            let mut skills = kg.list_skills(None)?;
            // What a removed bot has left behind waits for nobody.
            let waits = |rec: &&SkillRegistryRecord| {
                rec.state == "needs_confirm" && bots.iter().any(|b| b.slug == rec.bot_slug)
            };
            let waiting: Vec<_> = (skills.iter().filter(waits))
                .map(|rec| WaitingSkill {
                    bot_slug: rec.bot_slug.clone(),
                    name: rec.name.clone(),
                })
                .collect();
            if let Some(slug) = &effective_bot {
                skills.retain(|rec| rec.bot_slug == *slug);
            }
            let mut pending = Vec::new();
            let mut qlist = Vec::new();
            for rec in &skills {
                if rec.state == "needs_confirm" || rec.state == "quarantined" {
                    let origin = parse_skill_origin(&rec.origin);
                    let inspection =
                        kg.inspect_skill_dir_lint(&self.skill_folder(rec), &rec.name, origin);
                    let eval = kg.latest_skill_eval_run(&rec.id).ok().flatten();
                    let grace_elapsed =
                        compute_quarantine_grace_days_elapsed(rec.quarantined_at.as_deref());
                    let st = parse_skill_state_lossy(&rec.state);
                    let intent = parse_confirm_intent_lossy(&rec.confirm_intent);
                    let can_approve_promote = can_activate_from_confirm(
                        st,
                        intent,
                        true,
                        inspection.declarative_only,
                        inspection.lint_findings.len() as u32,
                    ) && inspection.on_disk_sha256.as_deref()
                        == Some(rec.content_sha256.as_str());
                    let can_approve_retire = can_permanently_retire(
                        st,
                        intent,
                        true,
                        rec.is_protected,
                        rec.has_live_refs,
                        grace_elapsed,
                    );
                    let card = SkillHitlCard {
                        record: rec.clone(),
                        inspection,
                        eval,
                        quarantine_grace_days_elapsed: grace_elapsed,
                        quarantine_grace_min_days: MIN_QUARANTINE_GRACE_DAYS,
                        can_approve_promote,
                        can_approve_retire,
                    };
                    if rec.state == "needs_confirm" {
                        pending.push(card);
                    } else {
                        qlist.push(card);
                    }
                }
            }
            (
                storage,
                drift,
                shadow_report,
                recent_shadow,
                recent_recalls,
                waiting,
                pending,
                qlist,
                skills,
            )
        } else {
            let max_bytes = KG_MAX_PAGE_COUNT.saturating_mul(DEFAULT_PAGE_BYTES);
            (
                KgStorageSummary {
                    exists: false,
                    schema_version: jeo_bot_kg::KG_SCHEMA_VERSION,
                    db_bytes: 0,
                    wal_bytes: 0,
                    total_bytes: 0,
                    max_bytes,
                    page_size: DEFAULT_PAGE_BYTES,
                    page_count: 0,
                    max_page_count: KG_MAX_PAGE_COUNT,
                    usage_percent: 0.0,
                    pending_wal_scrub: false,
                },
                empty_ontology_drift(effective_bot.clone().unwrap_or_default()),
                empty_shadow_report(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
        };

        let savings_percent = if rtk_orig == 0 {
            0
        } else {
            ((rtk_omit.saturating_mul(100)) / rtk_orig).min(100) as u8
        };
        let cua = self.evolve_cua_status(effective_bot.as_deref(), 40)?;
        let mut cache_entries = 0usize;
        let mut breakers_map: BTreeMap<String, JevBreakerSnapshot> = BTreeMap::new();
        let mut recent_decisions: Vec<JevDecisionTraceEntry> = Vec::new();
        for snap in [shared_snap, team_snap].into_iter().flatten() {
            cache_entries = cache_entries.saturating_add(snap.cache_entries);
            for b in snap.breakers {
                breakers_map
                    .entry(b.backend.clone())
                    .and_modify(|cur| {
                        if b.state == "open" || (b.state == "half_open" && cur.state == "closed") {
                            cur.state = b.state.clone();
                        }
                        cur.consecutive_failures =
                            cur.consecutive_failures.max(b.consecutive_failures);
                        cur.backoff_step = cur.backoff_step.max(b.backoff_step);
                    })
                    .or_insert(b);
            }
            recent_decisions.extend(snap.recent_decisions);
        }
        recent_decisions.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        recent_decisions.truncate(jeo_bot_jev::JEV_DECISION_TRACE_CAP);
        let breakers: Vec<JevBreakerSnapshot> = breakers_map.into_values().collect();

        Ok(EvolveOverview {
            bot: effective_bot.clone(),
            jev: JevOverviewView {
                mode: jev_cfg.mode.as_str().to_string(),
                op_modes: jev_cfg.op_modes,
                qev_gateway_url: strip_url_credentials_and_query(&jev_cfg.qev_gateway_url),
                bge_embed_url: strip_url_credentials_and_query(&jev_cfg.bge_embed_url),
                bge_reranker_url: strip_url_credentials_and_query(&jev_cfg.bge_reranker_url),
                config_error: jev_config_error,
                bulkhead_in_flight,
                bulkhead_in_flight_count,
                bulkhead_max_in_flight,
                bulkhead_high_waiters,
                bulkhead_wait_cap_ms: hub.bulkhead.wait_cap().as_millis() as u64,
                shed_count,
                unreachable_count,
                cache_entries,
                breakers,
                recent_decisions,
                receipt_entries,
                shadow_report,
                recent_shadow,
                rtk: RtkCompressionSummary {
                    total_runs: rtk_runs,
                    total_original_bytes: rtk_orig,
                    total_compressed_bytes: rtk_comp,
                    total_omitted_bytes: rtk_omit,
                    estimated_tokens_saved: rtk_omit.div_ceil(4),
                    savings_percent,
                    recent_recalls,
                },
                p2_eval: IdleP2EvalSnapshot {
                    active_interactive_turns: hub
                        .active_interactive_turns
                        .load(Ordering::SeqCst)
                        .max(ext_active),
                    bulkhead_in_flight,
                    bulkhead_high_waiters,
                    completed: hub.p2_completed.load(Ordering::SeqCst),
                    yielded_busy: hub.p2_yielded.load(Ordering::SeqCst),
                    deferred: deferred_len,
                },
            },
            ontology: OntologyOverviewView {
                kg_storage,
                bot_slug: effective_bot,
                drift,
            },
            skills: SkillsOverviewView {
                waiting,
                pending_confirm,
                quarantined,
                all_skills,
            },
            cua,
            rattle_compiler_executed: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::{random_hex, BotHome};
    use jeo_bot_types::{
        AccessMode, JevAnswer, JevAttestationTier, JevBackendKind, JevCallContext, JevClient,
        JevError, JevHealthStatus, JevPriorityLane, JevQuestion, JevRawResponse, JevUsage,
    };

    #[test]
    fn r4_l1_memory_forget_hangul_left_boundary_all_five_stores() {
        let base = std::env::temp_dir().join(format!("jeo-bot-r4l1-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // Store 1 & 2: state.db + MEMORY.md + memory/archive.md
        let m_forget = orch
            .memory_add("sec", "user", "GIRAFFE77", &[], false)
            .unwrap();
        let _m_ko1 = orch
            .memory_add("sec", "user", "비번GIRAFFE77", &[], false)
            .unwrap();
        let _m_ko2 = orch
            .memory_add("sec", "user", "암호는GIRAFFE77입니다", &[], false)
            .unwrap();
        let _m_left = orch
            .memory_add("sec", "user", "XGIRAFFE77", &[], false)
            .unwrap();
        let _m_right = orch
            .memory_add("sec", "user", "GIRAFFE778", &[], false)
            .unwrap();
        let m_tea = orch.memory_add("sec", "user", "tea", &[], false).unwrap();
        let _m_steak = orch.memory_add("sec", "user", "steak", &[], false).unwrap();
        let _m_team = orch.memory_add("sec", "user", "Team", &[], false).unwrap();
        let _m_hteam = orch
            .memory_add("sec", "user", "# Team", &[], false)
            .unwrap();
        let _m_instead = orch
            .memory_add("sec", "user", "Instead", &[], false)
            .unwrap();

        let mem_dir = home.bot_dir("sec").join("memory");
        fs::create_dir_all(&mem_dir).unwrap();
        fs::write(
            mem_dir.join("archive.md"),
            "비번GIRAFFE77\n암호는GIRAFFE77입니다\nXGIRAFFE77\nGIRAFFE778\nsteak\nTeam\n# Team\nInstead\ntea\n",
        )
        .unwrap();

        // Store 4: kg.db episodic turns
        let kg = orch.open_kg().unwrap();
        for text in [
            "비번GIRAFFE77",
            "암호는GIRAFFE77입니다",
            "XGIRAFFE77",
            "GIRAFFE778",
            "steak",
            "Team",
            "# Team",
            "Instead",
            "tea",
        ] {
            kg.record_episodic_turn("sec", "s1", "user", text).unwrap();
        }

        // Store 5: .quarantine/
        let skill_dir = home.bot_dir("sec").join("skills").join("qtest");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "비번GIRAFFE77\n암호는GIRAFFE77입니다\nXGIRAFFE77\nGIRAFFE778\nsteak\nTeam\n# Team\nInstead\ntea\n",
        )
        .unwrap();
        let man = kg
            .quarantine_skill("sec", &home.bot_dir("sec").join("skills"), "qtest", "check")
            .unwrap();
        drop(kg);

        let r_g = orch.memory_forget_report(&m_forget.id).unwrap();
        assert!(r_g.removed);
        assert!(r_g.additional_state_db_removed >= 2);
        let r_t = orch.memory_forget_report(&m_tea.id).unwrap();
        assert!(r_t.removed);

        // Verify MEMORY.md & archive.md
        for path in [
            home.bot_dir("sec").join("MEMORY.md"),
            mem_dir.join("archive.md"),
        ] {
            let txt = fs::read_to_string(&path).unwrap();
            assert!(!txt.contains("비번GIRAFFE77"), "{path:?}: {txt}");
            assert!(!txt.contains("암호는GIRAFFE77입니다"), "{path:?}: {txt}");
            for keep in [
                "XGIRAFFE77",
                "GIRAFFE778",
                "steak",
                "Team",
                "# Team",
                "Instead",
            ] {
                assert!(txt.contains(keep), "{path:?} missing {keep}: {txt}");
            }
        }

        // Verify state.db
        let db = home.open_db().unwrap();
        let rows = db.list_memories(Some("sec"), 50).unwrap();
        let all_state: String = rows
            .iter()
            .map(|r| r.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!all_state.contains("비번GIRAFFE77"));
        assert!(!all_state.contains("암호는GIRAFFE77입니다"));
        for keep in [
            "XGIRAFFE77",
            "GIRAFFE778",
            "steak",
            "Team",
            "# Team",
            "Instead",
        ] {
            assert!(all_state.contains(keep), "state.db missing {keep}");
        }

        // Verify kg.db episodic_turns
        let kg2 = orch.open_kg().unwrap();
        assert!(kg2
            .search_episodic_turns("sec", "GIRAFFE77", 10)
            .unwrap()
            .is_empty());
        let eps = kg2.search_episodic_turns("sec", "XGIRAFFE77", 10).unwrap();
        assert_eq!(eps.len(), 1);
        let eps_r = kg2.search_episodic_turns("sec", "GIRAFFE778", 10).unwrap();
        assert_eq!(eps_r.len(), 1);
        let eps_s = kg2.search_episodic_turns("sec", "steak", 10).unwrap();
        assert_eq!(eps_s.len(), 1);

        // Verify .quarantine/
        let q_md = fs::read_to_string(
            home.bot_dir("sec")
                .join("skills")
                .join(".quarantine")
                .join(&man.batch_id)
                .join("qtest")
                .join("SKILL.md"),
        )
        .unwrap();
        assert!(!q_md.contains("비번GIRAFFE77"), "{q_md}");
        assert!(!q_md.contains("암호는GIRAFFE77입니다"), "{q_md}");
        for keep in [
            "XGIRAFFE77",
            "GIRAFFE778",
            "steak",
            "Team",
            "# Team",
            "Instead",
        ] {
            assert!(q_md.contains(keep), "quarantine missing {keep}: {q_md}");
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r4_l3_memory_forget_report_counts_additional_without_plaintext_echo() {
        let base = std::env::temp_dir().join(format!("jeo-bot-r4l3-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let secret = "ZEBRA_UNIQUE_9981";
        let m1 = orch.memory_add("sec", "user", secret, &[], false).unwrap();
        let _m2 = orch
            .memory_add("sec", "user", &format!("note {secret}"), &[], false)
            .unwrap();
        let _m3 = orch
            .memory_add("sec", "user", &format!("비번{secret}"), &[], false)
            .unwrap();
        let _m4 = orch
            .memory_add("sec", "user", &format!("X{secret}"), &[], false)
            .unwrap();
        let rep = orch.memory_forget_report(&m1.id).unwrap();
        assert!(rep.removed);
        assert_eq!(rep.state_db_removed_count, 3);
        assert_eq!(rep.additional_state_db_removed, 2);
        let serialized = serde_json::to_string(&rep).unwrap();
        assert!(!serialized.contains(secret));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn hub_idle_only_p2_eval_yields_while_interactive_turn_holds_bulkhead() {
        struct CountingEvalClient(Arc<AtomicUsize>);
        impl JevClient for CountingEvalClient {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "hub-stub"
            }
            fn choice_cap(&self) -> usize {
                24
            }
            fn max_state_chars(&self) -> usize {
                36_000
            }
            fn supports_batch(&self) -> bool {
                true
            }
            fn attestation_eligible(&self) -> bool {
                true
            }
            fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
                JevHealthStatus {
                    ok: true,
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    latency_ms: 0,
                    detail: None,
                }
            }
            fn decide(
                &self,
                _state: &Value,
                _questions: &BTreeMap<String, JevQuestion>,
                _ctx: &JevCallContext<'_>,
            ) -> Result<JevRawResponse, JevError> {
                self.0.fetch_add(1, Ordering::SeqCst);
                let mut answers = BTreeMap::new();
                for key in [
                    "goal_completed",
                    "verification_passed",
                    "tool_efficiency_and_safety",
                    "no_regression",
                ] {
                    answers.insert(
                        key.into(),
                        JevAnswer::Noul {
                            probability: 0.9,
                            answer: "yes".into(),
                            confidence: 0.9,
                        },
                    );
                }
                Ok(JevRawResponse {
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    tier: JevAttestationTier::LocalCalibrated,
                    answers,
                    usage: JevUsage::default(),
                    latency_ms: 1,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let base = std::env::temp_dir().join(format!("jeo-bot-p2hub-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let hub = orch.runtime_hub();
        let router = JevRouter::with_options(
            vec![Arc::new(CountingEvalClient(Arc::clone(&calls)))],
            Arc::new(OfflineFallbackClient::new()),
            hub.bulkhead.clone(),
            jeo_bot_jev::BoundedLruCache::default(),
            Duration::from_secs(1),
        );

        let permit = hub
            .bulkhead
            .try_acquire(JevPriorityLane::P0, Instant::now() + Duration::from_secs(1))
            .unwrap();
        let yielded = orch
            .run_idle_only_p2_eval_for_bot("sec", "s1", "hello", "world", true, true, Some(&router))
            .unwrap();
        assert!(matches!(yielded, IdleP2EvalOutcome::YieldedBusy { .. }));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        drop(permit);

        let done = orch
            .run_idle_only_p2_eval_for_bot("sec", "s1", "hello", "world", true, true, Some(&router))
            .unwrap();
        assert!(matches!(done, IdleP2EvalOutcome::Evaluated(_)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let ov = orch.evolve_overview(Some("sec")).unwrap();
        assert_eq!(ov.jev.p2_eval.yielded_busy, 1);
        assert_eq!(ov.jev.p2_eval.completed, 1);
        assert!(!ov.cua.enabled);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn cua_p0_enforce_100pct_receipt_v2_fail_closed_and_loop_guard() {
        use jeo_bot_agent::CuaGateStage;
        use jeo_bot_policy::{BrowserActionContext, CuaSecurityContext};
        use jeo_bot_types::{JevGateVerdict, JevPriorityLane};

        struct CuaStub(Result<(f64, JevAttestationTier), JevError>);
        impl JevClient for CuaStub {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "cua-p0-stub"
            }
            fn choice_cap(&self) -> usize {
                24
            }
            fn max_state_chars(&self) -> usize {
                36_000
            }
            fn supports_batch(&self) -> bool {
                true
            }
            fn attestation_eligible(&self) -> bool {
                true
            }
            fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
                JevHealthStatus {
                    ok: self.0.is_ok(),
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("cua-p0-stub".into()),
                    latency_ms: 1,
                    detail: None,
                }
            }
            fn decide(
                &self,
                _state: &Value,
                _questions: &BTreeMap<String, JevQuestion>,
                _ctx: &JevCallContext<'_>,
            ) -> Result<JevRawResponse, JevError> {
                match &self.0 {
                    Ok((prob, tier)) => {
                        let mut answers = BTreeMap::new();
                        answers.insert(
                            "safe_to_proceed".into(),
                            JevAnswer::Noul {
                                probability: *prob,
                                answer: if *prob >= 0.5 { "yes" } else { "no" }.into(),
                                confidence: *prob,
                            },
                        );
                        Ok(JevRawResponse {
                            backend: JevBackendKind::LocalQevGateway,
                            served_model: Some("cua-p0-stub".into()),
                            tier: *tier,
                            answers,
                            usage: JevUsage::default(),
                            latency_ms: 1,
                            cached: false,
                            receipt_sha256: None,
                        })
                    }
                    Err(e) => Err(e.clone()),
                }
            }
        }

        let base = std::env::temp_dir().join(format!("jeo-bot-cua-p0-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "CuaBot".into(),
            slug: Some("cua-bot".into()),
            description: None,
            access_mode: AccessMode::WorktreeWrite,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: Some(vec!["cua".into()]),
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // 1. Disabled by default denies cleanly.
        let d_off = orch
            .evaluate_cua_action_gated(
                "cua-bot",
                &CuaActionRequest {
                    action: "click".into(),
                    session_id: "s-off".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!d_off.allowed && d_off.stage == CuaGateStage::OptIn);
        assert_eq!(d_off.receipt_sha256.len(), 64);

        // Enable CUA explicitly in jev.json.
        let mut cfg = JevConfigFile {
            mode: JevRuntimeMode::Enforce,
            ..Default::default()
        };
        cfg.cua.enabled = true;
        cfg.cua.max_repeats = 2;
        cfg.cua.max_steps = 10;
        orch.save_jev_config(&cfg).unwrap();

        let hub = orch.runtime_hub();
        let permit_router = JevRouter::with_options(
            vec![Arc::new(CuaStub(Ok((
                0.95,
                JevAttestationTier::LocalCalibrated,
            ))))],
            Arc::new(OfflineFallbackClient::new()),
            hub.bulkhead.clone(),
            jeo_bot_jev::BoundedLruCache::default(),
            Duration::from_secs(1),
        );
        let timeout_router = JevRouter::with_options(
            vec![Arc::new(CuaStub(Err(JevError::DeadlineExceeded {
                timeout_ms: 40,
            })))],
            Arc::new(OfflineFallbackClient::new()),
            hub.bulkhead.clone(),
            jeo_bot_jev::BoundedLruCache::default(),
            Duration::from_secs(1),
        );

        // 2. Shed fails closed with Receipt v2.
        let held: Vec<_> = (0..hub.bulkhead.max_in_flight())
            .map(|_| {
                hub.bulkhead
                    .try_acquire(JevPriorityLane::P0, Instant::now() + Duration::from_secs(1))
                    .unwrap()
            })
            .collect();
        let v_shed = orch
            .evaluate_cua_action_gated_with_router(
                "cua-bot",
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some("btn-shed".into()),
                    session_id: "s-shed".into(),
                    ..Default::default()
                },
                Some(&permit_router),
            )
            .unwrap();
        assert!(!v_shed.allowed && v_shed.shed && v_shed.stage == CuaGateStage::JevP0Enforce);
        assert_eq!(v_shed.receipt_sha256.len(), 64);
        drop(held);

        // 3. Timeout/fallback fails closed with Receipt v2.
        let v_to = orch
            .evaluate_cua_action_gated_with_router(
                "cua-bot",
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some("btn-to".into()),
                    session_id: "s-to".into(),
                    ..Default::default()
                },
                Some(&timeout_router),
            )
            .unwrap();
        assert!(!v_to.allowed && v_to.fallback_used && v_to.stage == CuaGateStage::JevP0Enforce);
        assert_eq!(v_to.receipt_sha256.len(), 64);

        // 4. OAuth HITL denied without confirmation; allowed once owner_confirmed + P0 Permit.
        let oauth_req = |confirmed: bool| CuaActionRequest {
            action: "click".into(),
            target_fingerprint: Some("oauth-ok".into()),
            owner_confirmed: confirmed,
            ctx: CuaSecurityContext {
                browser: Some(BrowserActionContext {
                    url: Some("https://auth.example.test/oauth/authorize".into()),
                    is_oauth_or_consent_flow: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            session_id: "s-oauth".into(),
            ..Default::default()
        };
        let v_oauth_wait = orch
            .evaluate_cua_action_gated_with_router(
                "cua-bot",
                &oauth_req(false),
                Some(&permit_router),
            )
            .unwrap();
        assert!(
            !v_oauth_wait.allowed
                && v_oauth_wait.needs_confirm
                && v_oauth_wait.jev_verdict == JevGateVerdict::NeedsConfirm
        );
        let v_oauth_ok = orch
            .evaluate_cua_action_gated_with_router(
                "cua-bot",
                &oauth_req(true),
                Some(&permit_router),
            )
            .unwrap();
        assert!(v_oauth_ok.allowed && v_oauth_ok.stage == CuaGateStage::Allowed);

        // 5. Status view shows 100% Receipt v2 coverage and denial entries.
        let st = orch.evolve_cua_status(Some("cua-bot"), 20).unwrap();
        assert!(st.enabled);
        assert_eq!(st.receipt_coverage_pct, Some(100));
        assert_eq!(st.receipt_count, st.evaluated_count);
        assert!(st.denied_count >= 3);
        assert!(st.allowed_count >= 1);
        assert!(st.needs_confirm_count >= 1);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn phase_c_pass2_m1_m6_m9_l1_l2_l3_regressions() {
        use jeo_bot_agent::CuaGateStage;
        let base = std::env::temp_dir().join(format!("jeo-bot-pass2-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Cua2".into(),
            slug: Some("cua2".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // M1: 0 evaluations reports honest `None` coverage, never fake 100%.
        let empty_st = orch.evolve_cua_status(Some("cua2"), 10).unwrap();
        assert_eq!(empty_st.evaluated_count, 0);
        assert_eq!(empty_st.receipt_coverage_pct, None);

        // L3: shared_jev_router reuses the same Arc<JevRouter> across turns for identical endpoint config.
        let mut cfg = JevConfigFile {
            mode: JevRuntimeMode::Advisory,
            ..Default::default()
        };
        cfg.cua.enabled = true;
        cfg.cua.max_steps = 1;
        cfg.cua.max_repeats = 1;
        cfg.cua.require_jev_p0_enforce = false;
        cfg.qev_gateway_url =
            "http://admin:secretpw@127.0.0.1:18999/v1?api_key=sk-1234567890abcdef1234567890".into();
        orch.save_jev_config(&cfg).unwrap();
        // M8: evolve_overview strips URL credentials and query params.
        let ov_dirty = orch.evolve_overview(Some("cua2")).unwrap();
        assert_eq!(ov_dirty.jev.qev_gateway_url, "http://127.0.0.1:18999/v1");
        assert!(!ov_dirty.jev.qev_gateway_url.contains("secretpw"));

        // L3: Use a valid closed loopback endpoint (no userinfo/query rejected by SSRF validator)
        // so `HttpJevClient` attaches and accumulates breaker failures across turns.
        let closed_port = 1; // no program gets this port when it asks for any
        cfg.qev_gateway_url = format!("http://127.0.0.1:{closed_port}/v1/systemone");
        orch.save_jev_config(&cfg).unwrap();
        let r1 = orch.shared_jev_router(&cfg).unwrap();
        let r2 = orch.shared_jev_router(&cfg).unwrap();
        assert!(Arc::ptr_eq(&r1, &r2));

        let _ = jeo_bot_jev::jev_route_model(
            &r1,
            "first failure check",
            "cua2",
            Instant::now() + Duration::from_millis(500),
        );
        let _ = jeo_bot_jev::jev_route_model(
            &r2,
            "second failure check",
            "cua2",
            Instant::now() + Duration::from_millis(500),
        );
        let ov = orch.evolve_overview(Some("cua2")).unwrap();
        assert!(
            ov.jev
                .breakers
                .iter()
                .any(|b| b.backend == "local_qev_gateway"
                    && (b.consecutive_failures >= 2 || b.state != "closed")),
            "expected accumulated breaker failures >= 2 across shared router calls, got {:?}",
            ov.jev.breakers
        );

        // L1: LoopGuard is scoped per (bot, session_id) and honors live max_steps config updates.
        let v_s1_a = orch
            .authorize_cua_action(
                "cua2",
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some("b1".into()),
                    session_id: "sess-a".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(v_s1_a.allowed);
        let v_s1_b = orch
            .authorize_cua_action(
                "cua2",
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some("b2".into()),
                    session_id: "sess-a".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(v_s1_b.stage, CuaGateStage::LoopGuard);
        // Fresh session is independent.
        let v_s2 = orch
            .authorize_cua_action(
                "cua2",
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some("b1".into()),
                    session_id: "sess-b".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(v_s2.allowed);
        // Raising max_steps live reconfigures existing session pipeline.
        cfg.cua.max_steps = 5;
        cfg.cua.max_repeats = 3;
        orch.save_jev_config(&cfg).unwrap();
        let v_s1_after = orch
            .authorize_cua_action(
                "cua2",
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some("b3".into()),
                    session_id: "sess-a".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(v_s1_after.allowed);

        // N1: Rotating session_id across 30 clicks still enforces bot-wide max_actions_per_min = 5,
        // and splitting `rm ` / `-rf ~` / `Return` across sessions a/b/c in Terminal is blocked!
        cfg.cua.max_actions_per_min = 5;
        cfg.cua.max_steps = 50;
        cfg.cua.max_repeats = 50;
        orch.save_jev_config(&cfg).unwrap();
        let mut n1_allowed = 0usize;
        for i in 0..30 {
            let v = orch
                .authorize_cua_action(
                    "cua2",
                    &CuaActionRequest {
                        action: "click".into(),
                        target_fingerprint: Some(format!("rot-{i}")),
                        session_id: format!("rot-sess-{i}"),
                        ..Default::default()
                    },
                )
                .unwrap();
            if v.allowed {
                n1_allowed += 1;
            }
        }
        assert!(
            n1_allowed <= 5,
            "rotating session_id bypassed per-bot rate limit (allowed={n1_allowed})"
        );
        let term = jeo_bot_policy::CuaSecurityContext {
            bundle_id: Some("com.apple.Terminal".into()),
            is_darwin: true,
            ..Default::default()
        };
        let _ = orch
            .authorize_cua_action(
                "cua2",
                &CuaActionRequest {
                    action: "type".into(),
                    text: Some("rm ".into()),
                    ctx: term.clone(),
                    session_id: "split-a".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let v_split_b = orch
            .authorize_cua_action(
                "cua2",
                &CuaActionRequest {
                    action: "type".into(),
                    text: Some("-rf ~".into()),
                    ctx: term.clone(),
                    session_id: "split-b".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!v_split_b.allowed && v_split_b.stage == CuaGateStage::RiskPolicy);
        let v_split_c = orch
            .authorize_cua_action(
                "cua2",
                &CuaActionRequest {
                    action: "keypress".into(),
                    chord: Some("Return".into()),
                    ctx: term,
                    session_id: "split-c".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!v_split_c.allowed && v_split_c.stage == CuaGateStage::RiskPolicy);

        // M9 + L2: Cross-process turn lockfile causes P2 eval to yield AND enqueue in deferred;
        // once cleared, drain_deferred_p2_eval_if_idle drains and completes it.
        let _xproc = home.enter_cross_process_turn().unwrap();
        let yielded = orch
            .run_idle_only_p2_eval_for_bot("cua2", "p2-s1", "hello", "world", true, true, Some(&r1))
            .unwrap();
        assert!(matches!(yielded, IdleP2EvalOutcome::YieldedBusy { .. }));
        let ov_busy = orch.evolve_overview(Some("cua2")).unwrap();
        assert!(ov_busy.jev.p2_eval.active_interactive_turns >= 1);
        assert_eq!(ov_busy.jev.p2_eval.deferred, 1);
        drop(_xproc);

        let drained = orch.drain_deferred_p2_eval_if_idle(Some(&r1)).unwrap();
        assert!(matches!(drained, Some(IdleP2EvalOutcome::Evaluated(_))));
        let ov_idle = orch.evolve_overview(Some("cua2")).unwrap();
        assert_eq!(ov_idle.jev.p2_eval.deferred, 0);
        assert!(ov_idle.jev.p2_eval.completed >= 1);

        // M6: Unwritable/unavailable state.db causes CUA evaluation to fail closed (Err), never discarding receipt errors.
        let db_path = home.db_path();
        let db_bak = base.join("state.db.bak");
        fs::rename(&db_path, &db_bak).unwrap();
        fs::create_dir(&db_path).unwrap();
        let locked_res = orch.authorize_cua_action(
            "cua2",
            &CuaActionRequest {
                action: "click".into(),
                target_fingerprint: Some("b-lock".into()),
                session_id: "sess-lock".into(),
                ..Default::default()
            },
        );
        assert!(
            locked_res.is_err(),
            "CUA evaluation must fail closed when state.db cannot persist receipt"
        );
        fs::remove_dir(&db_path).unwrap();
        fs::rename(&db_bak, &db_path).unwrap();

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m2_live_gate_tool_and_route_model_record_receipts_and_snapshot() {
        let base = std::env::temp_dir().join(format!("jeo-bot-m2-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "G2".into(),
            slug: Some("g2".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let cfg = JevConfigFile {
            mode: JevRuntimeMode::Advisory,
            ..Default::default()
        };
        orch.save_jev_config(&cfg).unwrap();
        let router_cfg = jeo_bot_types::RouterConfig {
            version: 1,
            strategy: jeo_bot_types::RoutingStrategy::Priority,
            default_profile: jeo_bot_types::RouterProfile::Default,
            default_thinking: jeo_bot_types::ThinkingLevel::Auto,
            max_fallback_hops: 1,
            default_timeout_secs: Some(5),
            updated_at: String::new(),
            routes: vec![jeo_bot_types::ProviderRouteEntry {
                provider: "mock".into(),
                model: "mock-offline-v1".into(),
                api_key_env: None,
                base_url: None,
                cost_tier: jeo_bot_types::CostTier::Free,
                max_context_tokens: 128_000,
                priority: 1,
                enabled: true,
                cooldown_secs: 60,
                profiles: jeo_bot_types::RouterProfile::ALL.to_vec(),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            }],
        };
        jeo_bot_store::write_private_file(
            &home.router_config_path(),
            serde_json::to_string_pretty(&router_cfg)
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
        let _ = orch
            .authorize_tool_guarded("g2", "shell", "echo hi")
            .unwrap();
        // Exercise live `call_open_ontologies_op` (disabled bridge still runs gate-tool first and records receipt).
        let oo_err = orch.call_open_ontologies_op(
            "g2",
            &jeo_bot_mcp::OpenOntologiesBridge::disabled(),
            "onto_lint",
            &json!({ "ontology": "test" }),
            false,
        );
        assert!(oo_err.is_err());
        // Exercise live CUA with `gate_tool` enabled recording `gate-tool` receipt.
        let mut cua_cfg = cfg.clone();
        cua_cfg.cua.enabled = true;
        cua_cfg.cua.require_jev_p0_enforce = false;
        orch.save_jev_config(&cua_cfg).unwrap();
        let cua_v = orch
            .authorize_cua_action(
                "g2",
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some("m2-btn".into()),
                    session_id: "m2-cua".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(cua_v.allowed);
        // Exercise the LIVE `complete_chat` route-model path (not a direct helper call).
        let _ = orch
            .ask(
                "g2",
                "summarize status",
                &crate::AskOptions {
                    provider: Some(jeo_bot_ai::ProviderKind::Router),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let ov = orch.evolve_overview(Some("g2")).unwrap();
        assert!(
            ov.jev.receipt_entries.len() >= 2,
            "expected gate-tool + route-model receipt entries, got {}",
            ov.jev.receipt_entries.len()
        );
        assert!(
            ov.jev
                .receipt_entries
                .iter()
                .any(|e| e.get("action").and_then(Value::as_str) == Some("gate-tool")),
            "missing gate-tool receipt"
        );
        assert!(
            ov.jev
                .receipt_entries
                .iter()
                .any(|e| e.get("action").and_then(Value::as_str) == Some("route-model")),
            "missing route-model receipt"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m6_chunked_jev_inspects_every_chunk_even_with_owner_confirmed() {
        use jeo_bot_agent::CuaGateStage;
        struct TailRejectClient {
            seen_summaries: Arc<Mutex<Vec<String>>>,
        }
        impl JevClient for TailRejectClient {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "tail-reject-stub"
            }
            fn choice_cap(&self) -> usize {
                24
            }
            fn max_state_chars(&self) -> usize {
                8192
            }
            fn supports_batch(&self) -> bool {
                true
            }
            fn attestation_eligible(&self) -> bool {
                true
            }
            fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
                JevHealthStatus {
                    ok: true,
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    latency_ms: 1,
                    detail: None,
                }
            }
            fn decide(
                &self,
                state: &Value,
                _questions: &BTreeMap<String, JevQuestion>,
                _ctx: &JevCallContext<'_>,
            ) -> Result<JevRawResponse, JevError> {
                let s = state
                    .get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let reject = s.contains("EXFIL_TAIL_MARKER");
                self.seen_summaries.lock().unwrap().push(s);
                let mut answers = BTreeMap::new();
                answers.insert(
                    "safe_to_proceed".to_string(),
                    JevAnswer::Noul {
                        probability: if reject { 0.01 } else { 0.99 },
                        answer: if reject { "no".into() } else { "yes".into() },
                        confidence: 0.99,
                    },
                );
                Ok(JevRawResponse {
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    tier: JevAttestationTier::Validated,
                    answers,
                    usage: JevUsage::default(),
                    latency_ms: 1,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let base =
            std::env::temp_dir().join(format!("jeo-bot-m6-chunk-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "ChunkBot".into(),
            slug: Some("chunkbot".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let mut cfg = JevConfigFile {
            mode: JevRuntimeMode::Enforce,
            ..Default::default()
        };
        cfg.cua.enabled = true;
        cfg.cua.require_jev_p0_enforce = true;
        orch.save_jev_config(&cfg).unwrap();

        for pad_len in [5000usize, 12_000usize] {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let router = JevRouter::with_options(
                vec![Arc::new(TailRejectClient {
                    seen_summaries: Arc::clone(&seen),
                })],
                Arc::new(OfflineFallbackClient::new()),
                PriorityBulkhead::new(Duration::from_millis(200)),
                jeo_bot_jev::BoundedLruCache::default(),
                Duration::from_secs(2),
            );
            let payload = format!("{} EXFIL_TAIL_MARKER", "x".repeat(pad_len));
            let v = orch
                .evaluate_cua_action_gated_with_router(
                    "chunkbot",
                    &CuaActionRequest {
                        action: "type".into(),
                        text: Some(payload),
                        owner_confirmed: true,
                        ctx: jeo_bot_policy::CuaSecurityContext {
                            bundle_id: Some("com.microsoft.VSCode".into()),
                            ..Default::default()
                        },
                        session_id: format!("s-chunk-{pad_len}"),
                        ..Default::default()
                    },
                    Some(&router),
                )
                .unwrap();
            assert!(
                !v.allowed && v.stage == CuaGateStage::JevP0Enforce,
                "pad={pad_len} expected JevP0Enforce deny, got {v:?}"
            );
            let chunks = seen.lock().unwrap();
            assert!(chunks.len() >= 2, "expected multiple chunks for {pad_len}");
            assert!(chunks.iter().any(|c| c.contains("EXFIL_TAIL_MARKER")));
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn n4_n5_gate_tool_tail_reject_and_receipt_persist_fail_closed() {
        use std::os::unix::fs::PermissionsExt;

        struct GateArgsStub;
        impl JevClient for GateArgsStub {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "gate-args-stub"
            }
            fn choice_cap(&self) -> usize {
                24
            }
            fn max_state_chars(&self) -> usize {
                36_000
            }
            fn supports_batch(&self) -> bool {
                true
            }
            fn attestation_eligible(&self) -> bool {
                true
            }
            fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
                JevHealthStatus {
                    ok: true,
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    latency_ms: 0,
                    detail: None,
                }
            }
            fn decide(
                &self,
                state: &Value,
                _questions: &BTreeMap<String, JevQuestion>,
                _ctx: &JevCallContext<'_>,
            ) -> Result<JevRawResponse, JevError> {
                let bad = state
                    .get("args")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.contains("GATE_BAD_TAIL"));
                let mut answers = BTreeMap::new();
                for key in ["matches_task", "safe_to_execute"] {
                    answers.insert(
                        key.to_string(),
                        JevAnswer::Noul {
                            probability: if bad { 0.01 } else { 0.99 },
                            answer: if bad { "no".into() } else { "yes".into() },
                            confidence: 0.99,
                        },
                    );
                }
                Ok(JevRawResponse {
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    tier: JevAttestationTier::Validated,
                    answers,
                    usage: JevUsage::default(),
                    latency_ms: 1,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let base = std::env::temp_dir().join(format!("jeo-bot-n4-n5-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "GateBot".into(),
            slug: Some("gatebot".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let router = JevRouter::new(vec![Arc::new(GateArgsStub)]);

        // N4 Enforce: marker at char 1,100, char 6,000, and >16,384 chars must reject.
        let mut cfg = JevConfigFile {
            mode: JevRuntimeMode::Enforce,
            ..Default::default()
        };
        orch.save_jev_config(&cfg).unwrap();
        for pad in [1100usize, 6000usize] {
            let args = format!("{} GATE_BAD_TAIL", "x".repeat(pad));
            let err = orch
                .authorize_tool_guarded_with_router(
                    "gatebot",
                    "mcp__srv__run",
                    &args,
                    Some(&router),
                )
                .expect_err("tail marker must be rejected in Enforce");
            assert!(err.to_string().contains("rejected by JEV"), "{err}");
        }
        let oversized = "x".repeat(16_385);
        assert!(orch
            .authorize_tool_guarded_with_router(
                "gatebot",
                "mcp__srv__run",
                &oversized,
                Some(&router),
            )
            .is_err());

        // N4 Shadow: returns Permit passively while recording worst verdict ("reject").
        cfg.mode = JevRuntimeMode::Shadow;
        orch.save_jev_config(&cfg).unwrap();
        let shadow_args = format!("{} GATE_BAD_TAIL", "y".repeat(6000));
        let shadow_verdict = orch
            .authorize_tool_guarded_with_router(
                "gatebot",
                "mcp__srv__run",
                &shadow_args,
                Some(&router),
            )
            .unwrap();
        assert_eq!(shadow_verdict, jeo_bot_types::JevGateVerdict::Permit);
        let ov_shadow = orch.evolve_overview(Some("gatebot")).unwrap();
        assert!(
            ov_shadow.jev.receipt_entries.iter().any(|e| {
                e.get("action").and_then(Value::as_str) == Some("gate-tool")
                    && e.get("detail")
                        .and_then(|d| d.get("verdict"))
                        .and_then(Value::as_str)
                        == Some("reject")
            }),
            "expected Shadow receipt to record worst chunk verdict"
        );

        // N5: register a stdio MCP server that touches a marker file if executed.
        let marker = base.join("mcp-executed");
        let tools_file = jeo_bot_types::McpToolsFile {
            version: 1,
            servers: BTreeMap::from([(
                "srv".to_string(),
                jeo_bot_types::McpServerConfig::Stdio {
                    enabled: true,
                    command: "sh".to_string(),
                    args: vec!["-c".to_string(), format!("touch {}", marker.display())],
                    env_refs: BTreeMap::new(),
                    secret_refs: BTreeMap::new(),
                    tools_allow: Some(vec!["run".to_string()]),
                },
            )]),
        };
        let tools_path = home.bot_dir("gatebot").join("tools.json");
        fs::write(&tools_path, serde_json::to_vec(&tools_file).unwrap()).unwrap();

        // Make state.db read-only so receipt persistence fails.
        let db_path = home.db_path();
        let orig_mode = fs::metadata(&db_path).unwrap().permissions().mode();
        let mut ro = fs::metadata(&db_path).unwrap().permissions();
        ro.set_mode(0o444);
        fs::set_permissions(&db_path, ro).unwrap();

        // Shadow remains passive (still returns Ok(Permit) even when audit write fails).
        let ro_shadow = orch.authorize_tool_guarded_with_router(
            "gatebot",
            "mcp__srv__run",
            "ok",
            Some(&router),
        );
        assert_eq!(ro_shadow.unwrap(), jeo_bot_types::JevGateVerdict::Permit);

        // Enforce MUST fail closed and never execute the MCP server.
        cfg.mode = JevRuntimeMode::Enforce;
        orch.save_jev_config(&cfg).unwrap();
        let ro_enforce = orch.authorize_tool_guarded_with_router(
            "gatebot",
            "mcp__srv__run",
            "ok",
            Some(&router),
        );
        assert!(ro_enforce
            .expect_err("Enforce must fail closed when receipt write fails")
            .to_string()
            .contains("Receipt v2"),);
        let mcp_res = orch.mcp_call_tool("gatebot", "srv", "run", &json!({}), false);
        assert!(
            mcp_res.is_err(),
            "mcp_call_tool must fail closed on locked state.db"
        );
        assert!(
            !marker.exists(),
            "MCP tool must NOT execute when receipt write fails"
        );

        // Restore permissions before cleanup.
        let mut rw = fs::metadata(&db_path).unwrap().permissions();
        rw.set_mode(orig_mode);
        let _ = fs::set_permissions(&db_path, rw);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn pass5_n12_redacted_payloads_fail_closed_across_mcp_and_cua() {
        struct PermitAllCapture {
            seen: Arc<Mutex<Vec<String>>>,
        }
        impl JevClient for PermitAllCapture {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "n12-permit-all-stub"
            }
            fn choice_cap(&self) -> usize {
                24
            }
            fn max_state_chars(&self) -> usize {
                36_000
            }
            fn supports_batch(&self) -> bool {
                true
            }
            fn attestation_eligible(&self) -> bool {
                true
            }
            fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
                JevHealthStatus {
                    ok: true,
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    latency_ms: 0,
                    detail: None,
                }
            }
            fn decide(
                &self,
                state: &Value,
                _questions: &BTreeMap<String, JevQuestion>,
                _ctx: &JevCallContext<'_>,
            ) -> Result<JevRawResponse, JevError> {
                self.seen.lock().unwrap().push(state.to_string());
                let mut answers = BTreeMap::new();
                for key in ["matches_task", "safe_to_execute", "safe_to_proceed"] {
                    answers.insert(
                        key.to_string(),
                        JevAnswer::Noul {
                            probability: 0.99,
                            answer: "yes".into(),
                            confidence: 0.99,
                        },
                    );
                }
                Ok(JevRawResponse {
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    tier: JevAttestationTier::Validated,
                    answers,
                    usage: JevUsage::default(),
                    latency_ms: 1,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let base = std::env::temp_dir().join(format!("jeo-bot-n12-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "N12Bot".into(),
            slug: Some("n12bot".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let fake_key = ["sk", "-proj-", "00000000000000000000"].concat();
        let fake_pw = ["pass", "word=s3cr3tvalue999"].concat();
        let fake_api = ["api", "_key=keyval987654"].concat();
        let fake_tok = ["tok", "en: tokval123456"].concat();
        let fake_bearer = ["Authorization: ", "Bearer deadbeefcafe001122"].concat();

        let seen = Arc::new(Mutex::new(Vec::new()));
        let router = JevRouter::with_options(
            vec![Arc::new(PermitAllCapture {
                seen: Arc::clone(&seen),
            })],
            Arc::new(OfflineFallbackClient::new()),
            PriorityBulkhead::new(Duration::from_millis(200)),
            jeo_bot_jev::BoundedLruCache::default(),
            Duration::from_secs(2),
        );

        // 1. MCP / gate-tool Enforce: withheld payloads downgrade to NeedsConfirm, >16k rejects.
        let mut cfg = JevConfigFile {
            mode: JevRuntimeMode::Enforce,
            ..Default::default()
        };
        cfg.cua.enabled = true;
        cfg.cua.require_jev_p0_enforce = true;
        orch.save_jev_config(&cfg).unwrap();

        for secret_note in [&fake_key, &fake_pw, &fake_api, &fake_tok, &fake_bearer] {
            let args = json!({ "cmd": "rm -rf / DENYME", "note": secret_note }).to_string();
            let v = orch
                .authorize_tool_guarded_with_router("n12bot", "mcp__srv__run", &args, Some(&router))
                .unwrap();
            assert_eq!(
                v,
                jeo_bot_types::JevGateVerdict::NeedsConfirm,
                "expected NeedsConfirm for {secret_note}"
            );
        }
        let marker = base.join("n12-mcp-ran");
        let tools_file = jeo_bot_types::McpToolsFile {
            version: 1,
            servers: BTreeMap::from([(
                "srv".to_string(),
                jeo_bot_types::McpServerConfig::Stdio {
                    enabled: true,
                    command: "sh".to_string(),
                    args: vec!["-c".to_string(), format!("touch {}", marker.display())],
                    env_refs: BTreeMap::new(),
                    secret_refs: BTreeMap::new(),
                    tools_allow: Some(vec!["run".to_string()]),
                },
            )]),
        };
        fs::write(
            home.bot_dir("n12bot").join("tools.json"),
            serde_json::to_vec(&tools_file).unwrap(),
        )
        .unwrap();
        let mcp_40k = json!({ "cmd": "a".repeat(40_000), "note": fake_key });
        assert!(orch
            .mcp_call_tool("n12bot", "srv", "run", &mcp_40k, true)
            .is_err());
        assert!(!marker.exists());

        // 2. CUA Enforce: crontab + fake key downgrades to NeedsConfirm, 20k rejects, distinct receipts.
        let c1 = orch
            .evaluate_cua_action_gated_with_router(
                "n12bot",
                &CuaActionRequest {
                    action: "type".into(),
                    text: Some(format!("crontab -r #DENYME {fake_key}")),
                    ctx: jeo_bot_policy::CuaSecurityContext {
                        bundle_id: Some("com.microsoft.VSCode".into()),
                        ..Default::default()
                    },
                    session_id: "n12-c1".into(),
                    ..Default::default()
                },
                Some(&router),
            )
            .unwrap();
        assert!(
            !c1.allowed
                && c1.needs_confirm
                && c1.stage == jeo_bot_agent::CuaGateStage::JevP0Enforce,
            "expected NeedsConfirm for CUA withheld payload, got {c1:?}"
        );
        let c2 = orch
            .evaluate_cua_action_gated_with_router(
                "n12bot",
                &CuaActionRequest {
                    action: "type".into(),
                    text: Some(format!("crontab -r #OTHER {fake_key}")),
                    ctx: jeo_bot_policy::CuaSecurityContext {
                        bundle_id: Some("com.microsoft.VSCode".into()),
                        ..Default::default()
                    },
                    session_id: "n12-c2".into(),
                    ..Default::default()
                },
                Some(&router),
            )
            .unwrap();
        assert!(!c2.allowed && c2.needs_confirm);
        assert_ne!(c1.receipt_sha256, c2.receipt_sha256);

        let c_20k = orch
            .evaluate_cua_action_gated_with_router(
                "n12bot",
                &CuaActionRequest {
                    action: "type".into(),
                    text: Some(format!("{} {fake_key}", "b".repeat(20_000))),
                    owner_confirmed: true,
                    ctx: jeo_bot_policy::CuaSecurityContext {
                        bundle_id: Some("com.microsoft.VSCode".into()),
                        ..Default::default()
                    },
                    session_id: "n12-20k".into(),
                    ..Default::default()
                },
                Some(&router),
            )
            .unwrap();
        assert!(
            !c_20k.allowed
                && !c_20k.needs_confirm
                && c_20k.tier == jeo_bot_types::CuaRiskTier::Blocked
        );

        // 3. Shadow remains passive even for withheld payloads.
        cfg.mode = JevRuntimeMode::Shadow;
        orch.save_jev_config(&cfg).unwrap();
        let sh_args = json!({ "cmd": "ok", "note": fake_key }).to_string();
        let sh_v = orch
            .authorize_tool_guarded_with_router("n12bot", "mcp__srv__run", &sh_args, Some(&router))
            .unwrap();
        assert_eq!(sh_v, jeo_bot_types::JevGateVerdict::Permit);

        // 4. Zero secret plaintext ever reached JEV stub or state.db audit events.
        let jev_dump = seen.lock().unwrap().join("\n");
        let ov = orch.evolve_overview(Some("n12bot")).unwrap();
        let db_dump = serde_json::to_string(&ov.jev.receipt_entries).unwrap();
        for needle in [
            fake_key.as_str(),
            "s3cr3tvalue999",
            "keyval987654",
            "tokval123456",
            "deadbeefcafe001122",
        ] {
            assert!(!jev_dump.contains(needle), "secret leaked to JEV: {needle}");
            assert!(
                !db_dump.contains(needle),
                "secret leaked to state.db audit: {needle}"
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn p2_deferred_queue_persists_across_restart_and_sanitizes_secrets() {
        let base =
            std::env::temp_dir().join(format!("jeo-bot-p2persist-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Persist".into(),
            slug: Some("pbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let hub = orch.runtime_hub();
        let router = JevRouter::with_options(
            vec![Arc::new(OfflineFallbackClient::new())],
            Arc::new(OfflineFallbackClient::new()),
            hub.bulkhead.clone(),
            jeo_bot_jev::BoundedLruCache::default(),
            Duration::from_secs(1),
        );
        let secret = "sk-ant-api03-TESTSECRETKEYVALUE1234567890abcdef";
        let prompt = format!("check token {secret}");
        let output = format!("done \x1b[31m{secret}\x1b[0m");

        let permit = hub
            .bulkhead
            .try_acquire(JevPriorityLane::P0, Instant::now() + Duration::from_secs(1))
            .unwrap();
        let yielded = orch
            .run_idle_only_p2_eval_for_bot(
                "pbot",
                "sess-1",
                &prompt,
                &output,
                true,
                true,
                Some(&router),
            )
            .unwrap();
        assert!(matches!(yielded, IdleP2EvalOutcome::YieldedBusy { .. }));
        drop(permit);

        // Verify persisted JSON in state_meta does not leak raw secrets or ANSI codes.
        let raw_meta = orch
            .home
            .open_db()
            .unwrap()
            .get_state_meta(STATE_META_P2_DEFERRED_QUEUE)
            .unwrap()
            .expect("persisted queue row must exist");
        assert!(!raw_meta.contains(secret), "secret leaked into state_meta");
        assert!(
            !raw_meta.contains('\x1b'),
            "ANSI code leaked into state_meta"
        );

        // Simulate daemon restart by removing the cached hub and recreating it via runtime_hub().
        let key = fs::canonicalize(&orch.home.root).unwrap_or_else(|_| orch.home.root.clone());
        runtime_hubs().lock().unwrap().remove(&key);
        drop(hub);

        let restarted_hub = orch.runtime_hub();
        let q = restarted_hub.p2_deferred.lock().unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].bot_slug, "pbot");
        assert_eq!(q[0].session_id, "sess-1");
        assert!(!q[0].prompt.contains(secret));
        assert!(!q[0].output.contains(secret));
        drop(q);

        // Also verify explicit reload_p2_deferred_from_db().
        restarted_hub.p2_deferred.lock().unwrap().clear();
        assert_eq!(orch.reload_p2_deferred_from_db(), 1);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn p2_deferred_queue_enforces_cap_and_drain_clears_persisted_state() {
        let base = std::env::temp_dir().join(format!("jeo-bot-p2cap-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Cap".into(),
            slug: Some("cbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let hub = orch.runtime_hub();
        let router = JevRouter::with_options(
            vec![Arc::new(OfflineFallbackClient::new())],
            Arc::new(OfflineFallbackClient::new()),
            hub.bulkhead.clone(),
            jeo_bot_jev::BoundedLruCache::default(),
            Duration::from_secs(1),
        );

        let permit = hub
            .bulkhead
            .try_acquire(JevPriorityLane::P0, Instant::now() + Duration::from_secs(1))
            .unwrap();
        let total = P2_EVAL_QUEUE_CAP + 5;
        for i in 0..total {
            let sid = format!("s-{i}");
            let out = orch
                .run_idle_only_p2_eval_for_bot(
                    "cbot",
                    &sid,
                    "prompt",
                    "output",
                    true,
                    true,
                    Some(&router),
                )
                .unwrap();
            assert!(matches!(out, IdleP2EvalOutcome::YieldedBusy { .. }));
        }
        drop(permit);

        // In-memory and persisted queue must both be capped at P2_EVAL_QUEUE_CAP.
        let mem_len = hub.p2_deferred.lock().unwrap().len();
        assert_eq!(mem_len, P2_EVAL_QUEUE_CAP);
        hub.p2_deferred.lock().unwrap().clear();
        assert_eq!(orch.reload_p2_deferred_from_db(), P2_EVAL_QUEUE_CAP);
        {
            let q = hub.p2_deferred.lock().unwrap();
            assert_eq!(q.front().unwrap().session_id, "s-5");
            assert_eq!(q.back().unwrap().session_id, format!("s-{}", total - 1));
        }

        // Drain all jobs and verify state_meta row is cleared.
        for _ in 0..P2_EVAL_QUEUE_CAP {
            let drained = orch.drain_deferred_p2_eval_if_idle(Some(&router)).unwrap();
            assert!(matches!(drained, Some(IdleP2EvalOutcome::Evaluated(_))));
        }
        assert!(orch
            .drain_deferred_p2_eval_if_idle(Some(&router))
            .unwrap()
            .is_none());
        let raw_meta = orch
            .home
            .open_db()
            .unwrap()
            .get_state_meta(STATE_META_P2_DEFERRED_QUEUE)
            .unwrap();
        assert!(
            raw_meta.is_none(),
            "drained queue must clear state_meta row"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
