//! Live-wired gated browser/CUA execution pipeline:
//! opt-in flag (`enabled = false` default) -> hardened `CuaRiskEvaluator` ->
//! `ToolGate` (allowlist + rate/budget + HITL) -> `LoopGuard` ->
//! JEV `P0 enforce` (`100% Receipt v2` coverage, fail-closed on shed/timeout/non-allow).

use crate::{LoopGuard, ToolGate};
use jeo_bot_jev::{jev_decide_cua_action, JevRouter};
use jeo_bot_policy::{
    compute_jev_receipt_v2, redact_secrets_and_pii, sha256_hex, CuaSecurityContext,
};
use jeo_bot_types::{
    BotConfig, CuaConfigFile, CuaRiskTier, JevAttestationTier, JevBackendKind, JevGateVerdict,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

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
    tool_gate: ToolGate,
    loop_guard: LoopGuard,
    rate_window: VecDeque<Instant>,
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
            loop_guard: LoopGuard::new(max_steps.max(1), max_repeats.max(1)),
            rate_window: VecDeque::new(),
        }
    }

    pub fn reconfigure_loop_guard(&mut self, max_steps: u32, max_repeats: u32) {
        self.loop_guard = LoopGuard::new(max_steps.max(1), max_repeats.max(1));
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
        let url_part = req
            .ctx
            .browser
            .as_ref()
            .and_then(|b| b.url.as_deref())
            .unwrap_or("");
        let raw_summary = format!(
            "action={act} app={} url={url_part} chord={} text={}",
            req.ctx.app.as_deref().unwrap_or(""),
            req.chord.as_deref().unwrap_or(""),
            req.text.as_deref().unwrap_or("")
        );
        let redacted_summary: String = redact_secrets_and_pii(&raw_summary)
            .text
            .chars()
            .take(512)
            .collect();
        let proposal_digest = sha256_hex(format!("cua:{act}:{redacted_summary}").as_bytes());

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
        // probe_failed for all Elevated actions, obfuscated terminal/cmd+v payloads, OAuth/payment HITL).
        let risk =
            self.tool_gate
                .check_cua(&act, req.chord.as_deref(), req.text.as_deref(), &req.ctx);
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

        // Stage 3: Live-wired LoopGuard halting runaway repeated actions / cycles.
        let text_digest = sha256_hex(req.text.as_deref().unwrap_or("").as_bytes());
        let fp = format!(
            "cua:{act}:{}:{}:{}",
            req.target_fingerprint.as_deref().unwrap_or(""),
            req.chord.as_deref().unwrap_or(""),
            &text_digest[..12]
        );
        if let Err(err) = self.loop_guard.record_step(&fp) {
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
        let Some(router) = jev_router else {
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
        let outcome = jev_decide_cua_action(
            router,
            &act,
            &redacted_summary,
            &req.session_id,
            true,
            deadline,
        );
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
                latency_ms: outcome.response.latency_ms,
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
                latency_ms: outcome.response.latency_ms,
                redacted_summary,
            };
        }
        match outcome.verdict {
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
                latency_ms: outcome.response.latency_ms,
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
                latency_ms: outcome.response.latency_ms,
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
                latency_ms: outcome.response.latency_ms,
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
            access_mode: AccessMode::WorktreeWrite,
            workspace: "/tmp".into(),
            model: None,
            provider: None,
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
}
