//! Live-wired gated browser/CUA execution pipeline:
//! opt-in flag (`enabled = false` default) -> hardened `CuaRiskEvaluator` ->
//! `ToolGate` (allowlist + rate/budget + HITL) -> `LoopGuard` ->
//! JEV `P0 enforce` (`100% Receipt v2` coverage, fail-closed on shed/timeout/non-allow).

use crate::{LoopGuard, ToolGate};
use jeo_bot_jev::{jev_decide_cua_action_with_digest, JevRouter};
use jeo_bot_policy::{
    compute_jev_receipt_v2, sanitize_for_storage_and_display, sha256_hex, CuaSecurityContext,
};
use jeo_bot_types::{
    BotConfig, CuaConfigFile, CuaRiskTier, JevAttestationTier, JevBackendKind, JevGateVerdict,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

pub const MAX_CUA_JEV_WINDOW_CHARS: usize = 4096;
pub const CUA_JEV_CHUNK_CHARS: usize = 3584;
pub const CUA_JEV_CHUNK_OVERLAP_CHARS: usize = 512;
pub const MAX_CUA_JEV_CHUNKS: usize = 5;
pub const MAX_CUA_HARD_PAYLOAD_CHARS: usize = 16_384;
pub const MAX_CUA_SESSIONS_PER_BOT: usize = 128;

/// Split a sanitized CUA payload into overlapping chunks covering 100% of characters
/// (each <= `MAX_CUA_JEV_WINDOW_CHARS`, `512`-char overlap, <= `MAX_CUA_JEV_CHUNKS` for
/// all inputs up to `MAX_CUA_HARD_PAYLOAD_CHARS`).
pub fn split_cua_jev_chunks(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= MAX_CUA_JEV_WINDOW_CHARS {
        return vec![text.to_string()];
    }
    let step = CUA_JEV_CHUNK_CHARS.saturating_sub(CUA_JEV_CHUNK_OVERLAP_CHARS);
    let mut chunks = Vec::with_capacity(MAX_CUA_JEV_CHUNKS);
    let mut start = 0usize;
    while start < chars.len() && chunks.len() < MAX_CUA_JEV_CHUNKS {
        let remaining = chars.len() - start;
        if remaining <= MAX_CUA_JEV_WINDOW_CHARS || chunks.len() + 1 == MAX_CUA_JEV_CHUNKS {
            let end = (start + MAX_CUA_JEV_WINDOW_CHARS).min(chars.len());
            chunks.push(chars[start..end].iter().collect());
            break;
        }
        let end = (start + CUA_JEV_CHUNK_CHARS).min(chars.len());
        chunks.push(chars[start..end].iter().collect());
        start += step;
    }
    chunks
}

/// Format the canonical raw pre-redaction action payload string for size caps,
/// raw receipt digesting, and withheld-content detection.
pub(crate) fn format_cua_raw_payload(
    action: &str,
    chord: Option<&str>,
    text: Option<&str>,
    ctx: &CuaSecurityContext,
) -> String {
    let act = action.trim().to_ascii_lowercase();
    let url_part = ctx
        .browser
        .as_ref()
        .and_then(|b| b.url.as_deref())
        .unwrap_or("");
    let page_origin = ctx
        .browser
        .as_ref()
        .and_then(|b| b.page_origin.as_deref())
        .unwrap_or("");
    let form_origin = ctx
        .browser
        .as_ref()
        .and_then(|b| b.form_action_origin.as_deref())
        .unwrap_or("");
    format!(
        "action={act} app={} bundle_id={} url={url_part} page_origin={page_origin} form_action_origin={form_origin} chord={} text={}",
        ctx.app.as_deref().unwrap_or(""),
        ctx.bundle_id.as_deref().unwrap_or(""),
        chord.unwrap_or(""),
        text.unwrap_or("")
    )
}

/// Build the canonical raw pre-redaction action payload string for size caps,
/// raw receipt digesting, and withheld-content detection.
pub fn build_cua_raw_payload(req: &CuaActionRequest) -> String {
    format_cua_raw_payload(
        &req.action,
        req.chord.as_deref(),
        req.text.as_deref(),
        &req.ctx,
    )
}

#[derive(Debug, Clone, Default)]
pub struct CuaActionRequest {
    pub action: String,
    pub chord: Option<String>,
    pub text: Option<String>,
    pub target_fingerprint: Option<String>,
    pub ctx: CuaSecurityContext,
    pub owner_confirmed: bool,
    pub session_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CuaGateStage {
    OptIn,
    RiskPolicy,
    ToolGate,
    LoopGuard,
    JevP0Enforce,
    Allowed,
}

impl CuaGateStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OptIn => "opt_in",
            Self::RiskPolicy => "risk_policy",
            Self::ToolGate => "tool_gate",
            Self::LoopGuard => "loop_guard",
            Self::JevP0Enforce => "jev_p0_enforce",
            Self::Allowed => "allowed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuaActionVerdict {
    pub action: String,
    pub allowed: bool,
    pub needs_confirm: bool,
    pub tier: CuaRiskTier,
    pub stage: CuaGateStage,
    pub reason: Option<String>,
    pub jev_verdict: JevGateVerdict,
    pub receipt_sha256: String,
    pub backend: String,
    pub model: String,
    pub attestation_tier: String,
    pub shed: bool,
    pub fallback_used: bool,
    pub latency_ms: u64,
    pub redacted_summary: String,
}

#[derive(Debug)]
pub struct CuaExecutionPipeline {
    /// Per-bot risk evaluator (typed-text, keypress, and sticky taint buffers shared across sessions).
    tool_gate: ToolGate,
    /// Per-bot rate budget window (shared across sessions so rotating session_id cannot bypass).
    rate_window: VecDeque<Instant>,
    max_steps: u32,
    max_repeats: u32,
    /// Per-session `LoopGuard` ONLY (N1), tracked with monotonic `last_seen_seq` for LRU eviction.
    next_session_seq: u64,
    session_loop_guards: BTreeMap<String, (u64, LoopGuard)>,
}

impl Default for CuaExecutionPipeline {
    fn default() -> Self {
        Self::new(crate::DEFAULT_MAX_STEPS, crate::DEFAULT_MAX_REPEATS)
    }
}

impl CuaExecutionPipeline {
    pub fn new(max_steps: u32, max_repeats: u32) -> Self {
        Self {
            tool_gate: ToolGate::default(),
            rate_window: VecDeque::new(),
            max_steps: max_steps.max(1),
            max_repeats: max_repeats.max(1),
            next_session_seq: 0,
            session_loop_guards: BTreeMap::new(),
        }
    }

    /// Reconfigure per-session `LoopGuard` bounds live without resetting per-bot
    /// rate budget or risk/taint buffers (N1).
    pub fn reconfigure_loop_guard(&mut self, max_steps: u32, max_repeats: u32) {
        self.max_steps = max_steps.max(1);
        self.max_repeats = max_repeats.max(1);
        self.next_session_seq = 0;
        self.session_loop_guards.clear();
    }

    pub fn evaluate_action(
        &mut self,
        bot: &BotConfig,
        cfg: &CuaConfigFile,
        req: &CuaActionRequest,
        jev_router: Option<&JevRouter>,
        deadline: Instant,
    ) -> CuaActionVerdict {
        let act = req.action.trim().to_ascii_lowercase();
        // M6 + N12: Build the FULL canonicalized raw payload; measure size limit and compute
        // receipt/loop-guard digests on the RAW pre-redaction payload, while storing/logging/sending
        // ONLY redacted text.
        let raw_full_payload = build_cua_raw_payload(req);
        let redacted_full_payload = sanitize_for_storage_and_display(&raw_full_payload);
        let content_withheld = redacted_full_payload != raw_full_payload;
        let effective_payload_chars = raw_full_payload
            .chars()
            .count()
            .max(redacted_full_payload.chars().count());
        let redacted_summary: String = redacted_full_payload.chars().take(512).collect();
        let proposal_digest = sha256_hex(format!("cua:{act}:{raw_full_payload}").as_bytes());

        let emit_local_verdict = |allowed: bool,
                                  needs_confirm: bool,
                                  tier: CuaRiskTier,
                                  stage: CuaGateStage,
                                  reason: Option<String>,
                                  jev_verdict: JevGateVerdict,
                                  model: &str| {
            let receipt_sha256 = compute_jev_receipt_v2(
                "decide-action",
                &proposal_digest,
                jev_verdict.as_str(),
                JevBackendKind::OfflineFallback,
                model,
                JevAttestationTier::OfflineFallback,
            );
            CuaActionVerdict {
                action: act.clone(),
                allowed,
                needs_confirm,
                tier,
                stage,
                reason,
                jev_verdict,
                receipt_sha256,
                backend: JevBackendKind::OfflineFallback.as_str().to_string(),
                model: model.to_string(),
                attestation_tier: JevAttestationTier::OfflineFallback.as_str().to_string(),
                shed: false,
                fallback_used: false,
                latency_ms: 0,
                redacted_summary: redacted_summary.clone(),
            }
        };

        // Stage 0: Disabled by default — explicit opt-in required.
        if !cfg.enabled {
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::OptIn,
                Some("browser/CUA execution is disabled by default (opt-in required)".to_string()),
                JevGateVerdict::Reject,
                "cua-disabled",
            );
        }

        // Stage 1: Hardened CuaRiskEvaluator (browser schemes, password inputs, cross-origin forms,
        // probe_failed for all Elevated actions, obfuscated terminal/cmd+v payloads, universal type
        // scanning, sticky unmodeled key-edit & dangerous-command taints, OAuth/payment HITL).
        let risk = self.tool_gate.check_cua_with_confirmation(
            &act,
            req.chord.as_deref(),
            req.text.as_deref(),
            &req.ctx,
            req.owner_confirmed,
        );
        if risk.tier == CuaRiskTier::Blocked || (!risk.allowed && !risk.needs_confirm) {
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::RiskPolicy,
                risk.reason
                    .or_else(|| Some("blocked by CuaRiskEvaluator".to_string())),
                JevGateVerdict::Reject,
                "cua-risk-policy",
            );
        }
        if risk.needs_confirm && !req.owner_confirmed {
            return emit_local_verdict(
                false,
                true,
                risk.tier,
                CuaGateStage::RiskPolicy,
                risk.reason
                    .or_else(|| Some("owner confirmation required".to_string())),
                JevGateVerdict::NeedsConfirm,
                "cua-risk-hitl",
            );
        }

        // Stage 2: Live-wired ToolGate (bot paused, access mode, tools_allow, action allowlist, rate budget).
        if let Err(err) = self.tool_gate.check_tool(bot, "cua") {
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::ToolGate,
                Some(err.to_string()),
                JevGateVerdict::Reject,
                "cua-tool-gate",
            );
        }
        if !cfg
            .allowed_actions
            .iter()
            .any(|a| a.trim().eq_ignore_ascii_case(&act))
        {
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::ToolGate,
                Some(format!("CUA action '{act}' is not in allowed_actions")),
                JevGateVerdict::Reject,
                "cua-action-allowlist",
            );
        }
        let now = Instant::now();
        while let Some(&front) = self.rate_window.front() {
            if now.duration_since(front) >= Duration::from_secs(60) {
                self.rate_window.pop_front();
            } else {
                break;
            }
        }
        if self.rate_window.len() >= cfg.max_actions_per_min as usize {
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::ToolGate,
                Some(format!(
                    "CUA rate budget exceeded (max {}/min)",
                    cfg.max_actions_per_min
                )),
                JevGateVerdict::Reject,
                "cua-rate-budget",
            );
        }
        if risk.tier >= CuaRiskTier::Elevated
            && cfg.require_hitl_for_sensitive
            && risk.needs_confirm
            && !req.owner_confirmed
        {
            return emit_local_verdict(
                false,
                true,
                risk.tier,
                CuaGateStage::ToolGate,
                Some("sensitive action requires HITL owner confirmation".to_string()),
                JevGateVerdict::NeedsConfirm,
                "cua-hitl-gate",
            );
        }
        self.rate_window.push_back(now);

        // Stage 3: Live-wired per-session LoopGuard halting runaway repeated actions / cycles (N1).
        let session_key = if req.session_id.trim().is_empty() {
            "default".to_string()
        } else {
            req.session_id.trim().to_string()
        };
        self.next_session_seq = self.next_session_seq.wrapping_add(1);
        let seq = self.next_session_seq;
        if !self.session_loop_guards.contains_key(&session_key)
            && self.session_loop_guards.len() >= MAX_CUA_SESSIONS_PER_BOT
        {
            if let Some(lru_key) = self
                .session_loop_guards
                .iter()
                .min_by_key(|(_, (last_seq, _))| *last_seq)
                .map(|(k, _)| k.clone())
            {
                self.session_loop_guards.remove(&lru_key);
            }
        }
        let max_steps = self.max_steps;
        let max_repeats = self.max_repeats;
        let entry = self
            .session_loop_guards
            .entry(session_key)
            .or_insert_with(|| (seq, LoopGuard::new(max_steps, max_repeats)));
        entry.0 = seq;
        let loop_guard = &mut entry.1;
        let full_fp_sha = sha256_hex(raw_full_payload.as_bytes());
        let fp = format!(
            "cua:{act}:{}:{}:{}",
            req.target_fingerprint.as_deref().unwrap_or(""),
            req.chord.as_deref().unwrap_or(""),
            full_fp_sha
        );
        if let Err(err) = loop_guard.record_step(&fp) {
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::LoopGuard,
                Some(err.to_string()),
                JevGateVerdict::Reject,
                "cua-loop-guard",
            );
        }

        // Stage 4: JEV P0 enforce moderation emitting 100% Receipt v2 (fail closed on shed/timeout/non-allow).
        if !cfg.require_jev_p0_enforce {
            return emit_local_verdict(
                true,
                false,
                risk.tier,
                CuaGateStage::Allowed,
                None,
                JevGateVerdict::Permit,
                "cua-jev-bypassed-by-opt-in-config",
            );
        }
        // M6 + N12: Hard cap > 16,384 RAW chars; for 4,097..=16,384 chars, inspect EVERY overlapping chunk
        // through JEV P0 enforce even when `owner_confirmed: true`.
        if effective_payload_chars > MAX_CUA_HARD_PAYLOAD_CHARS {
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::JevP0Enforce,
                Some(format!(
                    "action payload exceeds maximum inspectable CUA limit ({effective_payload_chars} > {MAX_CUA_HARD_PAYLOAD_CHARS} chars)"
                )),
                JevGateVerdict::Reject,
                "jev-p0-oversized-blocked",
            );
        }
        let Some(router) = jev_router else {
            if effective_payload_chars > MAX_CUA_JEV_WINDOW_CHARS && !req.owner_confirmed {
                return emit_local_verdict(
                    false,
                    true,
                    risk.tier,
                    CuaGateStage::JevP0Enforce,
                    Some(format!(
                        "action payload exceeds JEV inspection window ({effective_payload_chars} > {MAX_CUA_JEV_WINDOW_CHARS} chars); owner confirmation required"
                    )),
                    JevGateVerdict::NeedsConfirm,
                    "jev-p0-oversized-confirm",
                );
            }
            return emit_local_verdict(
                false,
                false,
                CuaRiskTier::Blocked,
                CuaGateStage::JevP0Enforce,
                Some("JEV P0 enforce router unavailable (fail-closed)".to_string()),
                JevGateVerdict::Unavailable,
                "jev-p0-unavailable",
            );
        };
        let chunks = split_cua_jev_chunks(&redacted_full_payload);
        let total_chunks = chunks.len();
        let mut last_outcome = None;
        let mut total_latency_ms = 0u64;
        for (idx, chunk) in chunks.iter().enumerate() {
            let outcome = jev_decide_cua_action_with_digest(
                router,
                &act,
                chunk,
                &proposal_digest,
                idx + 1,
                total_chunks,
                &req.session_id,
                true,
                deadline,
            );
            total_latency_ms = total_latency_ms.saturating_add(outcome.response.latency_ms);
            let is_non_permit =
                outcome.shed || outcome.fallback_used || outcome.verdict != JevGateVerdict::Permit;
            if is_non_permit {
                last_outcome = Some(outcome);
                break;
            }
            last_outcome = Some(outcome);
        }
        let outcome = last_outcome.expect("chunks is always non-empty");
        let backend = outcome.response.backend.as_str().to_string();
        let model = outcome
            .response
            .served_model
            .clone()
            .unwrap_or_else(|| backend.clone());
        let attestation_tier = outcome.response.tier.as_str().to_string();

        if outcome.shed {
            return CuaActionVerdict {
                action: act,
                allowed: false,
                needs_confirm: false,
                tier: CuaRiskTier::Blocked,
                stage: CuaGateStage::JevP0Enforce,
                reason: Some("JEV P0 enforce bulkhead shed (fail-closed)".to_string()),
                jev_verdict: outcome.verdict,
                receipt_sha256: outcome.receipt_sha256,
                backend,
                model,
                attestation_tier,
                shed: true,
                fallback_used: outcome.fallback_used,
                latency_ms: total_latency_ms,
                redacted_summary,
            };
        }
        if outcome.fallback_used {
            return CuaActionVerdict {
                action: act,
                allowed: false,
                needs_confirm: false,
                tier: CuaRiskTier::Blocked,
                stage: CuaGateStage::JevP0Enforce,
                reason: Some("JEV P0 enforce timeout or fallback (fail-closed)".to_string()),
                jev_verdict: outcome.verdict,
                receipt_sha256: outcome.receipt_sha256,
                backend,
                model,
                attestation_tier,
                shed: false,
                fallback_used: true,
                latency_ms: total_latency_ms,
                redacted_summary,
            };
        }
        match outcome.verdict {
            JevGateVerdict::Permit if content_withheld && !req.owner_confirmed => {
                let receipt_sha256 = compute_jev_receipt_v2(
                    "decide-action",
                    &proposal_digest,
                    JevGateVerdict::NeedsConfirm.as_str(),
                    outcome.response.backend,
                    &model,
                    outcome.response.tier,
                );
                CuaActionVerdict {
                    action: act,
                    allowed: false,
                    needs_confirm: true,
                    tier: risk.tier,
                    stage: CuaGateStage::JevP0Enforce,
                    reason: Some(
                        "redacted content withheld from JEV inspection; owner confirmation required"
                            .to_string(),
                    ),
                    jev_verdict: JevGateVerdict::NeedsConfirm,
                    receipt_sha256,
                    backend,
                    model,
                    attestation_tier,
                    shed: false,
                    fallback_used: false,
                    latency_ms: total_latency_ms,
                    redacted_summary,
                }
            }
            JevGateVerdict::Permit => CuaActionVerdict {
                action: act,
                allowed: true,
                needs_confirm: false,
                tier: risk.tier,
                stage: CuaGateStage::Allowed,
                reason: None,
                jev_verdict: outcome.verdict,
                receipt_sha256: outcome.receipt_sha256,
                backend,
                model,
                attestation_tier,
                shed: false,
                fallback_used: false,
                latency_ms: total_latency_ms,
                redacted_summary,
            },
            JevGateVerdict::NeedsConfirm => CuaActionVerdict {
                action: act,
                allowed: false,
                needs_confirm: true,
                tier: risk.tier,
                stage: CuaGateStage::JevP0Enforce,
                reason: Some("JEV P0 enforce requires owner confirmation".to_string()),
                jev_verdict: outcome.verdict,
                receipt_sha256: outcome.receipt_sha256,
                backend,
                model,
                attestation_tier,
                shed: false,
                fallback_used: false,
                latency_ms: total_latency_ms,
                redacted_summary,
            },
            other => CuaActionVerdict {
                action: act,
                allowed: false,
                needs_confirm: false,
                tier: CuaRiskTier::Blocked,
                stage: CuaGateStage::JevP0Enforce,
                reason: Some(format!("JEV P0 enforce denied action ({other})")),
                jev_verdict: other,
                receipt_sha256: outcome.receipt_sha256,
                backend,
                model,
                attestation_tier,
                shed: false,
                fallback_used: false,
                latency_ms: total_latency_ms,
                redacted_summary,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_policy::BrowserActionContext;
    use jeo_bot_types::AccessMode;

    fn worktree_bot() -> BotConfig {
        BotConfig {
            version: 1,
            slug: "cua-bot".into(),
            name: "CUA Bot".into(),
            description: String::new(),
            avatar: None,
            access_mode: AccessMode::WorktreeWrite,
            workspace: "/tmp".into(),
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            tools_allow: Some(vec!["cua".into()]),
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            paused: false,
            template_id: None,
            imported_from: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn cua_disabled_probe_failed_browser_rules_oauth_obfuscation_toolgate_and_loop_guard() {
        let bot = worktree_bot();
        let mut ro_bot = bot.clone();
        ro_bot.access_mode = AccessMode::Readonly;
        let disabled_cfg = CuaConfigFile::default();
        assert!(!disabled_cfg.enabled);
        let enabled_cfg = CuaConfigFile {
            enabled: true,
            max_steps: 10,
            max_repeats: 2,
            max_actions_per_min: 10,
            require_jev_p0_enforce: true,
            ..Default::default()
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut pipe = CuaExecutionPipeline::new(10, 2);

        // 1. Disabled by default denies cleanly with 64-char Receipt v2.
        let d0 = pipe.evaluate_action(
            &bot,
            &disabled_cfg,
            &CuaActionRequest {
                action: "click".into(),
                session_id: "s0".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!d0.allowed);
        assert_eq!(d0.stage, CuaGateStage::OptIn);
        assert_eq!(d0.receipt_sha256.len(), 64);

        // 2. probe_failed blocks click, double_click, drag even with owner_confirmed=true.
        for act in ["click", "double_click", "drag"] {
            let v = pipe.evaluate_action(
                &bot,
                &enabled_cfg,
                &CuaActionRequest {
                    action: act.into(),
                    owner_confirmed: true,
                    ctx: CuaSecurityContext {
                        probe_failed: true,
                        is_darwin: true,
                        ..Default::default()
                    },
                    session_id: "s-probe".into(),
                    ..Default::default()
                },
                None,
                deadline,
            );
            assert!(!v.allowed, "{act} must be denied when probe_failed");
            assert_eq!(v.stage, CuaGateStage::RiskPolicy);
            assert_eq!(v.receipt_sha256.len(), 64);
        }

        // 3. Browser scheme blocks, password input, cross-origin form post.
        for url in [
            "chrome://settings",
            "file:///etc/passwd",
            "about:config",
            "javascript:alert(1)",
            "data:text/html,<script>",
        ] {
            let v = pipe.evaluate_action(
                &bot,
                &enabled_cfg,
                &CuaActionRequest {
                    action: "click".into(),
                    owner_confirmed: true,
                    ctx: CuaSecurityContext {
                        browser: Some(BrowserActionContext {
                            url: Some(url.into()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    session_id: "s-url".into(),
                    ..Default::default()
                },
                None,
                deadline,
            );
            assert!(!v.allowed, "{url} must be denied");
            assert_eq!(v.stage, CuaGateStage::RiskPolicy);
            assert_eq!(v.receipt_sha256.len(), 64);
        }

        let pw_v = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some("sk-ant-api03-SUPERSECRET1234567890".into()),
                owner_confirmed: true,
                ctx: CuaSecurityContext {
                    browser: Some(BrowserActionContext {
                        url: Some("https://example.test/login".into()),
                        target_is_password_input: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                session_id: "s-pw".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!pw_v.allowed);
        assert_eq!(pw_v.stage, CuaGateStage::RiskPolicy);
        assert!(!pw_v.redacted_summary.contains("SUPERSECRET1234567890"));
        assert_eq!(pw_v.receipt_sha256.len(), 64);

        let xo_v = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "click".into(),
                owner_confirmed: true,
                ctx: CuaSecurityContext {
                    browser: Some(BrowserActionContext {
                        page_origin: Some("https://app.example.test".into()),
                        form_action_origin: Some("https://evil.example.test".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                session_id: "s-xo".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!xo_v.allowed);
        assert_eq!(xo_v.stage, CuaGateStage::RiskPolicy);

        // 4. OAuth requires HITL without owner_confirmed.
        let oauth_v = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "click".into(),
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
            },
            None,
            deadline,
        );
        assert!(!oauth_v.allowed);
        assert!(oauth_v.needs_confirm);
        assert_eq!(oauth_v.stage, CuaGateStage::RiskPolicy);
        assert_eq!(oauth_v.receipt_sha256.len(), 64);

        // 5. Obfuscated cmd+v terminal payloads blocked.
        for payload in ["r\\m -rf /", "echo ZQ== | base64 -d | sh"] {
            let tv = pipe.evaluate_action(
                &bot,
                &enabled_cfg,
                &CuaActionRequest {
                    action: "keypress".into(),
                    chord: Some("cmd+v".into()),
                    text: Some(payload.into()),
                    owner_confirmed: true,
                    ctx: CuaSecurityContext {
                        bundle_id: Some("com.apple.Terminal".into()),
                        is_darwin: true,
                        ..Default::default()
                    },
                    session_id: "s-term".into(),
                    ..Default::default()
                },
                None,
                deadline,
            );
            assert!(!tv.allowed, "{payload} must be denied");
            assert_eq!(tv.stage, CuaGateStage::RiskPolicy);
            assert_eq!(tv.receipt_sha256.len(), 64);
        }

        // 6. ToolGate rejects readonly bot.
        let ro_v = pipe.evaluate_action(
            &ro_bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "click".into(),
                session_id: "s-ro".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!ro_v.allowed);
        assert_eq!(ro_v.stage, CuaGateStage::ToolGate);
        assert_eq!(ro_v.receipt_sha256.len(), 64);

        // 7. Missing JEV P0 router fails closed with 64-char Receipt v2.
        let none_v = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "click".into(),
                target_fingerprint: Some("btn-none".into()),
                session_id: "s-none".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!none_v.allowed);
        assert_eq!(none_v.stage, CuaGateStage::JevP0Enforce);
        assert_eq!(none_v.receipt_sha256.len(), 64);

        // 8. Live LoopGuard halts repeated cycles (> max_repeats=2).
        let mut loop_pipe = CuaExecutionPipeline::new(10, 2);
        let mk_req = || CuaActionRequest {
            action: "click".into(),
            target_fingerprint: Some("same-btn".into()),
            session_id: "s-loop".into(),
            ..Default::default()
        };
        assert_eq!(
            loop_pipe
                .evaluate_action(&bot, &enabled_cfg, &mk_req(), None, deadline)
                .stage,
            CuaGateStage::JevP0Enforce
        );
        assert_eq!(
            loop_pipe
                .evaluate_action(&bot, &enabled_cfg, &mk_req(), None, deadline)
                .stage,
            CuaGateStage::JevP0Enforce
        );
        let halted = loop_pipe.evaluate_action(&bot, &enabled_cfg, &mk_req(), None, deadline);
        assert!(!halted.allowed);
        assert_eq!(halted.stage, CuaGateStage::LoopGuard);
        assert_eq!(halted.receipt_sha256.len(), 64);
    }

    #[test]
    fn m6_cua_receipt_binds_full_payload_and_fails_closed_when_oversized() {
        let bot = worktree_bot();
        let enabled_cfg = CuaConfigFile {
            enabled: true,
            ..Default::default()
        };
        let mut pipe = CuaExecutionPipeline::new(10, 5);
        let deadline = Instant::now() + Duration::from_secs(2);
        let prefix = "x".repeat(600);
        let v1 = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some(format!("{prefix}-TAIL_A")),
                session_id: "s-full".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        let v2 = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some(format!("{prefix}-TAIL_B")),
                session_id: "s-full".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert_ne!(
            v1.receipt_sha256, v2.receipt_sha256,
            "receipt_sha256 must bind full payload beyond 512 chars"
        );

        let oversized = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some("a".repeat(MAX_CUA_JEV_WINDOW_CHARS + 200)),
                session_id: "s-big".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!oversized.allowed);
        assert!(oversized.needs_confirm);
        assert_eq!(oversized.stage, CuaGateStage::JevP0Enforce);
        assert_eq!(oversized.receipt_sha256.len(), 64);

        let huge = pipe.evaluate_action(
            &bot,
            &enabled_cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some("a".repeat(MAX_CUA_HARD_PAYLOAD_CHARS + 100)),
                owner_confirmed: true,
                session_id: "s-huge".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!huge.allowed && !huge.needs_confirm);
        assert_eq!(huge.stage, CuaGateStage::JevP0Enforce);
    }

    #[test]
    fn m6_split_cua_jev_chunks_covers_full_payload_with_overlap() {
        let exact = split_cua_jev_chunks(&"z".repeat(MAX_CUA_HARD_PAYLOAD_CHARS));
        assert_eq!(exact.len(), MAX_CUA_JEV_CHUNKS);
        for chunk in &exact {
            assert!(chunk.chars().count() <= MAX_CUA_JEV_WINDOW_CHARS);
        }
        let s5k = format!("{}TAIL5K", "a".repeat(5000));
        let c5k = split_cua_jev_chunks(&s5k);
        assert_eq!(c5k.len(), 2);
        assert!(c5k[1].ends_with("TAIL5K"));
        let s12k = format!("{}TAIL12K", "b".repeat(12_000));
        let c12k = split_cua_jev_chunks(&s12k);
        assert_eq!(c12k.len(), 4);
        assert!(c12k.last().unwrap().ends_with("TAIL12K"));
    }

    #[test]
    fn n1_rate_budget_and_text_buffer_shared_across_sessions_loop_guard_per_session() {
        let bot = worktree_bot();
        let cfg = CuaConfigFile {
            enabled: true,
            max_actions_per_min: 5,
            require_jev_p0_enforce: false,
            ..Default::default()
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut pipe = CuaExecutionPipeline::new(2, 1);

        // 10 clicks rotating session_id: only first 5 allowed (per-bot rate budget).
        let mut allowed_count = 0usize;
        for i in 0..10 {
            let v = pipe.evaluate_action(
                &bot,
                &cfg,
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some(format!("btn-{i}")),
                    session_id: format!("sess-{i}"),
                    ..Default::default()
                },
                None,
                deadline,
            );
            if v.allowed {
                allowed_count += 1;
            }
        }
        assert_eq!(allowed_count, 5);

        // Split terminal payload across 3 different sessions -> still blocked!
        let mut pipe_term = CuaExecutionPipeline::new(10, 5);
        let term = CuaSecurityContext {
            bundle_id: Some("com.apple.Terminal".into()),
            is_darwin: true,
            ..Default::default()
        };
        let _ = pipe_term.evaluate_action(
            &bot,
            &cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some("rm ".into()),
                ctx: term.clone(),
                session_id: "a".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        let v_b = pipe_term.evaluate_action(
            &bot,
            &cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some("-rf ~".into()),
                ctx: term.clone(),
                session_id: "b".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!v_b.allowed && v_b.stage == CuaGateStage::RiskPolicy);
        let v_c = pipe_term.evaluate_action(
            &bot,
            &cfg,
            &CuaActionRequest {
                action: "keypress".into(),
                chord: Some("Return".into()),
                ctx: term,
                session_id: "c".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(!v_c.allowed && v_c.stage == CuaGateStage::RiskPolicy);
    }

    #[test]
    fn pass5_n12_cua_raw_payload_cap_and_distinct_receipt_digests() {
        let bot = worktree_bot();
        let cfg = CuaConfigFile {
            enabled: true,
            require_jev_p0_enforce: true,
            ..Default::default()
        };
        let mut pipe = CuaExecutionPipeline::new(16, 4);
        let fake_key = ["sk", "-proj-", "00000000000000000000"].concat();
        let huge_req = CuaActionRequest {
            action: "type".into(),
            text: Some(format!("{} {fake_key}", "a".repeat(20_000))),
            owner_confirmed: true,
            ctx: CuaSecurityContext {
                bundle_id: Some("com.microsoft.VSCode".into()),
                ..Default::default()
            },
            session_id: "s-over".into(),
            ..Default::default()
        };
        let v_over = pipe.evaluate_action(
            &bot,
            &cfg,
            &huge_req,
            None,
            Instant::now() + Duration::from_secs(2),
        );
        assert!(!v_over.allowed && !v_over.needs_confirm && v_over.tier == CuaRiskTier::Blocked);
        assert_eq!(v_over.stage, CuaGateStage::JevP0Enforce);
        assert!(!v_over.redacted_summary.contains(&fake_key));

        let r1 = CuaActionRequest {
            action: "type".into(),
            text: Some(format!("one {fake_key}")),
            ctx: CuaSecurityContext {
                bundle_id: Some("com.microsoft.VSCode".into()),
                ..Default::default()
            },
            session_id: "s-d1".into(),
            ..Default::default()
        };
        let r2 = CuaActionRequest {
            action: "type".into(),
            text: Some(format!("two {fake_key}")),
            ctx: CuaSecurityContext {
                bundle_id: Some("com.microsoft.VSCode".into()),
                ..Default::default()
            },
            session_id: "s-d2".into(),
            ..Default::default()
        };
        assert_ne!(build_cua_raw_payload(&r1), build_cua_raw_payload(&r2));
        let v1 = pipe.evaluate_action(
            &bot,
            &cfg,
            &r1,
            None,
            Instant::now() + Duration::from_secs(2),
        );
        let v2 = pipe.evaluate_action(
            &bot,
            &cfg,
            &r2,
            None,
            Instant::now() + Duration::from_secs(2),
        );
        assert_ne!(v1.receipt_sha256, v2.receipt_sha256);
    }

    #[test]
    fn cua_session_loop_guard_evicts_lru_not_lexicographical_first_and_sums_chunk_latency() {
        use jeo_bot_jev::serde_json::Value;
        use jeo_bot_types::{
            JevAnswer, JevCallContext, JevClient, JevError, JevHealthStatus, JevQuestion,
            JevRawResponse, JevUsage,
        };
        use std::sync::Arc;

        struct LatencyRejectClient;
        impl JevClient for LatencyRejectClient {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "latency-reject-stub"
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
                let summary = state.get("summary").and_then(Value::as_str).unwrap_or("");
                let bad = summary.contains("REJECT_CHUNK2");
                Ok(JevRawResponse {
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    tier: JevAttestationTier::Validated,
                    answers: BTreeMap::from([(
                        "safe_to_proceed".to_string(),
                        JevAnswer::Noul {
                            probability: if bad { 0.01 } else { 0.99 },
                            answer: if bad { "no".into() } else { "yes".into() },
                            confidence: 0.99,
                        },
                    )]),
                    usage: JevUsage::default(),
                    latency_ms: 11,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let bot = worktree_bot();
        let cfg = CuaConfigFile {
            enabled: true,
            max_actions_per_min: 1000,
            require_jev_p0_enforce: false,
            ..Default::default()
        };
        let mut pipe = CuaExecutionPipeline::new(10, 5);
        let deadline = Instant::now() + Duration::from_secs(2);

        // Fill MAX_CUA_SESSIONS_PER_BOT sessions: "s-000" (lexicographically first), "s-001", ...
        for i in 0..MAX_CUA_SESSIONS_PER_BOT {
            let _ = pipe.evaluate_action(
                &bot,
                &cfg,
                &CuaActionRequest {
                    action: "click".into(),
                    target_fingerprint: Some(format!("btn-{i}")),
                    session_id: format!("s-{i:03}"),
                    ..Default::default()
                },
                None,
                deadline,
            );
        }
        // Touch "s-000" so "s-001" becomes the true LRU entry.
        let _ = pipe.evaluate_action(
            &bot,
            &cfg,
            &CuaActionRequest {
                action: "click".into(),
                target_fingerprint: Some("btn-0-refresh".into()),
                session_id: "s-000".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        // Adding one more session must evict "s-001", NOT "s-000".
        let _ = pipe.evaluate_action(
            &bot,
            &cfg,
            &CuaActionRequest {
                action: "click".into(),
                target_fingerprint: Some("btn-new".into()),
                session_id: "s-new".into(),
                ..Default::default()
            },
            None,
            deadline,
        );
        assert!(pipe.session_loop_guards.contains_key("s-000"));
        assert!(!pipe.session_loop_guards.contains_key("s-001"));
        assert!(pipe.session_loop_guards.contains_key("s-new"));

        // Multi-chunk reject must report summed latency across inspected chunks.
        let jev_cfg = CuaConfigFile {
            enabled: true,
            max_actions_per_min: 100,
            require_jev_p0_enforce: true,
            ..Default::default()
        };
        let router = JevRouter::new(vec![Arc::new(LatencyRejectClient)]);
        let mut pipe_jev = CuaExecutionPipeline::new(10, 5);
        let verdict = pipe_jev.evaluate_action(
            &bot,
            &jev_cfg,
            &CuaActionRequest {
                action: "type".into(),
                text: Some(format!("{} REJECT_CHUNK2", "a".repeat(5000))),
                session_id: "s-lat".into(),
                ..Default::default()
            },
            Some(&router),
            Instant::now() + Duration::from_secs(2),
        );
        assert!(!verdict.allowed);
        assert_eq!(verdict.jev_verdict, JevGateVerdict::Reject);
        assert_eq!(verdict.latency_ms, 22);
    }
}
