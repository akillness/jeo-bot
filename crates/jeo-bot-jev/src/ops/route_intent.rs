//! `route-intent`: fast System-1 classification of an incoming prompt into a
//! structured capability for the dedicated agent orchestration layer.
//!
//! Confidence policy:
//! - `>= 7500` bps (valid, non-shed JEV decision) -> direct capability dispatch
//! - `4000..7500` bps, shed, timeout, or backend unavailable -> escalate cleanly
//!   to LLM / deterministic intent fallback (never silently dropped).

use super::*;
use jeo_bot_policy::{compute_jev_receipt_v2, redact_secrets, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const ROUTE_INTENT_DIRECT_CONF_BPS: u32 = 7500;
pub const ROUTE_INTENT_ESCALATE_MIN_BPS: u32 = 4000;
pub const ROUTE_INTENT_BUDGET_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentCapability {
    DirectReply,
    ToolCall,
    BrowserCua,
    TodoItem,
    ScheduleAutomation,
    SubAgentTeam,
}

impl IntentCapability {
    pub const ALL: [Self; 6] = [
        Self::DirectReply,
        Self::ToolCall,
        Self::BrowserCua,
        Self::TodoItem,
        Self::ScheduleAutomation,
        Self::SubAgentTeam,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DirectReply => "direct_reply",
            Self::ToolCall => "tool_call",
            Self::BrowserCua => "browser_cua",
            Self::TodoItem => "todo_item",
            Self::ScheduleAutomation => "schedule_automation",
            Self::SubAgentTeam => "sub_agent_team",
        }
    }

    pub fn parse_strict(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "direct_reply" | "direct-reply" | "reply" | "chat" => Some(Self::DirectReply),
            "tool_call" | "tool-call" | "tool" | "mcp" => Some(Self::ToolCall),
            "browser_cua" | "browser-cua" | "browser" | "cua" => Some(Self::BrowserCua),
            "todo_item" | "todo-item" | "todo" | "task" => Some(Self::TodoItem),
            "schedule_automation" | "schedule-automation" | "schedule" | "automation" => {
                Some(Self::ScheduleAutomation)
            }
            "sub_agent_team" | "sub-agent-team" | "team" | "delegate" => Some(Self::SubAgentTeam),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteIntentRequest<'a> {
    pub prompt: &'a str,
    pub bot_slug: &'a str,
    pub available_tools: &'a [String],
    pub lane: JevPriorityLane,
    pub session_id: &'a str,
    pub deadline: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteIntentDecision {
    pub capability: IntentCapability,
    pub confidence_bps: u32,
    #[serde(default)]
    pub tool_candidates: Vec<String>,
    pub requires_confirm: bool,
    pub escalate_to_llm: bool,
    pub budget_ms: u64,
    pub receipt_sha256: String,
    pub fallback_used: bool,
    pub shed: bool,
    pub backend: String,
    pub reason: String,
}

/// Deterministic keyword-based intent classifier used as the safe fallback whenever
/// JEV is unavailable, sheds under load, or returns abstention/mid-confidence output.
pub fn deterministic_route_intent(
    prompt: &str,
    available_tools: &[String],
) -> (IntentCapability, u32, Vec<String>, bool, &'static str) {
    let lower = prompt.to_ascii_lowercase();
    let trimmed = prompt.trim();

    let is_todo = [
        "todo",
        "to-do",
        "할일",
        "할 일",
        "투두",
        "체크리스트",
        "remember to",
        "add task",
        "메모해",
    ]
    .iter()
    .any(|kw| lower.contains(kw) || trimmed.contains(kw));
    if is_todo {
        return (
            IntentCapability::TodoItem,
            7800,
            vec!["todo_items".to_string()],
            false,
            "deterministic_todo_cue",
        );
    }

    let is_schedule = [
        "schedule",
        "cron",
        "remind me",
        "every day",
        "every hour",
        "스케줄",
        "일정 등록",
        "알림 등록",
        "정기 실행",
        "매일",
        "매시간",
        "예약해",
    ]
    .iter()
    .any(|kw| lower.contains(kw) || trimmed.contains(kw));
    if is_schedule {
        return (
            IntentCapability::ScheduleAutomation,
            7800,
            vec!["automations_v2".to_string()],
            false,
            "deterministic_schedule_cue",
        );
    }

    let is_browser = [
        "browser",
        "click ",
        "screenshot",
        "open page",
        "navigate to",
        "브라우저",
        "스크린샷",
        "클릭해",
        "화면 제어",
        "웹페이지 열",
    ]
    .iter()
    .any(|kw| lower.contains(kw) || trimmed.contains(kw));
    if is_browser {
        return (
            IntentCapability::BrowserCua,
            7600,
            vec!["cua_pipeline".to_string()],
            true,
            "deterministic_browser_cua_cue",
        );
    }

    let is_tool = [
        "mcp",
        "call tool",
        "run tool",
        "invoke tool",
        "도구 호출",
        "도구 실행",
        "툴 호출",
        "툴 실행",
        "inspect workspace",
        "워크스페이스 확인",
    ]
    .iter()
    .any(|kw| lower.contains(kw) || trimmed.contains(kw));
    if is_tool {
        let candidates = if available_tools.is_empty() {
            vec!["workspace_inspect".to_string()]
        } else {
            available_tools.iter().take(4).cloned().collect()
        };
        return (
            IntentCapability::ToolCall,
            7600,
            candidates,
            false,
            "deterministic_tool_cue",
        );
    }

    let is_team = [
        "sub-agent",
        "subagent",
        "delegate to",
        "ask team",
        "서브에이전트",
        "팀에 맡",
        "협업해서",
        "위임해",
    ]
    .iter()
    .any(|kw| lower.contains(kw) || trimmed.contains(kw));
    if is_team {
        return (
            IntentCapability::SubAgentTeam,
            7200,
            vec!["team_delegate".to_string()],
            false,
            "deterministic_team_cue",
        );
    }

    (
        IntentCapability::DirectReply,
        6500,
        Vec::new(),
        false,
        "deterministic_direct_reply",
    )
}

fn intent_choice_criteria() -> BTreeMap<String, Option<String>> {
    let mut criteria = BTreeMap::new();
    criteria.insert(
        "direct_reply".to_string(),
        Some("Answer directly with conversation text".to_string()),
    );
    criteria.insert(
        "tool_call".to_string(),
        Some("Invoke an MCP or safe workspace inspection tool".to_string()),
    );
    criteria.insert(
        "browser_cua".to_string(),
        Some("Perform browser or GUI screen automation".to_string()),
    );
    criteria.insert(
        "todo_item".to_string(),
        Some("Create or manage a persistent todo item".to_string()),
    );
    criteria.insert(
        "schedule_automation".to_string(),
        Some("Create a recurring or scheduled automation rule".to_string()),
    );
    criteria.insert(
        "sub_agent_team".to_string(),
        Some("Delegate work across a team of sub-agents".to_string()),
    );
    criteria
}

/// Ask JEV to classify an incoming prompt into a structured [`IntentCapability`].
/// Enforces confidence gating (`>= 7500` bps direct dispatch; `4000..7500` / shed /
/// timeout / offline cleanly escalates with deterministic fallback).
pub fn jev_route_intent(router: &JevRouter, req: &RouteIntentRequest<'_>) -> RouteIntentDecision {
    let redacted = redact_secrets(req.prompt).text;
    let state = json!({
        "bot_slug": req.bot_slug,
        "prompt": redacted,
        "available_tools": req.available_tools.iter().take(12).collect::<Vec<_>>(),
    });
    let mut questions = BTreeMap::new();
    questions.insert(
        "intent".to_string(),
        JevQuestion::Choice {
            instructions:
                "Classify the single primary capability needed to satisfy this user request."
                    .to_string(),
            criteria: intent_choice_criteria(),
        },
    );
    let proposal_digest = sha256_hex(format!("{}:{}", req.bot_slug, redacted).as_bytes());
    let deadline = req
        .deadline
        .min(Instant::now() + Duration::from_millis(ROUTE_INTENT_BUDGET_MS));
    let ctx = JevCallContext {
        op: JevOperation::RouteIntent,
        lane: req.lane,
        deadline,
        session_id: req.session_id,
        no_cache: false,
        enforce_mode: false,
    };

    let outcome = router.decide(&state, &questions, &ctx, &proposal_digest);
    let (fb_cap, fb_conf, fb_tools, fb_confirm, fb_reason) =
        deterministic_route_intent(&redacted, req.available_tools);

    if outcome.shed || outcome.fallback_used {
        let reason = if outcome.shed {
            format!("jev_shed:{fb_reason}")
        } else {
            format!("jev_fallback:{fb_reason}")
        };
        let receipt_sha256 = if outcome.receipt_sha256.len() == 64 {
            outcome.receipt_sha256
        } else {
            compute_jev_receipt_v2(
                JevOperation::RouteIntent.as_str(),
                &proposal_digest,
                fb_cap.as_str(),
                outcome.response.backend,
                outcome
                    .response
                    .served_model
                    .as_deref()
                    .unwrap_or("rust-offline-fallback"),
                outcome.response.tier,
            )
        };
        return RouteIntentDecision {
            capability: fb_cap,
            confidence_bps: fb_conf,
            tool_candidates: fb_tools,
            requires_confirm: fb_confirm,
            escalate_to_llm: true,
            budget_ms: ROUTE_INTENT_BUDGET_MS,
            receipt_sha256,
            fallback_used: true,
            shed: outcome.shed,
            backend: outcome.response.backend.as_str().to_string(),
            reason,
        };
    }

    let parsed = outcome
        .response
        .answers
        .get("intent")
        .and_then(|ans| match ans {
            JevAnswer::Choice {
                choice,
                confidence,
                probabilities,
            } => {
                let cap = IntentCapability::parse_strict(choice)?;
                let best_prob = probabilities
                    .get(choice)
                    .copied()
                    .unwrap_or(*confidence)
                    .clamp(0.0, 1.0);
                let conf_val = if best_prob.is_finite() && best_prob > 0.0 {
                    best_prob
                } else {
                    confidence.clamp(0.0, 1.0)
                };
                let bps = if conf_val.is_finite() {
                    (conf_val * 10_000.0).round() as u32
                } else {
                    0
                };
                Some((cap, bps))
            }
            _ => None,
        });

    let Some((capability, confidence_bps)) = parsed else {
        return RouteIntentDecision {
            capability: fb_cap,
            confidence_bps: fb_conf,
            tool_candidates: fb_tools,
            requires_confirm: fb_confirm,
            escalate_to_llm: true,
            budget_ms: ROUTE_INTENT_BUDGET_MS,
            receipt_sha256: outcome.receipt_sha256,
            fallback_used: true,
            shed: false,
            backend: outcome.response.backend.as_str().to_string(),
            reason: format!("jev_unparseable:{fb_reason}"),
        };
    };

    let requires_confirm = matches!(capability, IntentCapability::BrowserCua);
    let tool_candidates = match capability {
        IntentCapability::ToolCall => {
            if req.available_tools.is_empty() {
                vec!["workspace_inspect".to_string()]
            } else {
                req.available_tools.iter().take(4).cloned().collect()
            }
        }
        IntentCapability::BrowserCua => vec!["cua_pipeline".to_string()],
        IntentCapability::TodoItem => vec!["todo_items".to_string()],
        IntentCapability::ScheduleAutomation => vec!["automations_v2".to_string()],
        IntentCapability::SubAgentTeam => vec!["team_delegate".to_string()],
        IntentCapability::DirectReply => Vec::new(),
    };

    let (escalate_to_llm, reason) = if confidence_bps >= ROUTE_INTENT_DIRECT_CONF_BPS {
        (false, "jev_direct_dispatch".to_string())
    } else if confidence_bps >= ROUTE_INTENT_ESCALATE_MIN_BPS {
        (true, "jev_mid_confidence_escalate".to_string())
    } else {
        (true, "jev_low_confidence_escalate".to_string())
    };

    let receipt_sha256 = if outcome.receipt_sha256.len() == 64 {
        outcome.receipt_sha256
    } else {
        compute_jev_receipt_v2(
            JevOperation::RouteIntent.as_str(),
            &proposal_digest,
            capability.as_str(),
            outcome.response.backend,
            outcome.response.served_model.as_deref().unwrap_or("jev"),
            outcome.response.tier,
        )
    };

    RouteIntentDecision {
        capability,
        confidence_bps,
        tool_candidates,
        requires_confirm,
        escalate_to_llm,
        budget_ms: ROUTE_INTENT_BUDGET_MS,
        receipt_sha256,
        fallback_used: false,
        shed: false,
        backend: outcome.response.backend.as_str().to_string(),
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoundedLruCache, OfflineFallbackClient, PriorityBulkhead};
    use jeo_bot_types::{JevClient, JevError, JevHealthStatus};
    use serde_json::Value;
    use std::sync::Arc;

    struct StubClient {
        choice: &'static str,
        confidence: f64,
        fail: bool,
    }

    impl JevClient for StubClient {
        fn kind(&self) -> JevBackendKind {
            JevBackendKind::LocalQevGateway
        }
        fn driver_name(&self) -> &'static str {
            "stub-jev"
        }
        fn choice_cap(&self) -> usize {
            16
        }
        fn max_state_chars(&self) -> usize {
            16_384
        }
        fn supports_batch(&self) -> bool {
            true
        }
        fn attestation_eligible(&self) -> bool {
            true
        }
        fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
            JevHealthStatus {
                backend: self.kind(),
                ok: !self.fail,
                served_model: Some("stub-qev".into()),
                latency_ms: 1,
                detail: Some("stub".into()),
            }
        }
        fn decide(
            &self,
            _state: &Value,
            questions: &BTreeMap<String, JevQuestion>,
            ctx: &JevCallContext<'_>,
        ) -> Result<JevRawResponse, JevError> {
            assert_eq!(ctx.op, JevOperation::RouteIntent);
            if self.fail {
                return Err(JevError::Unavailable("down".into()));
            }
            let mut answers = BTreeMap::new();
            for qid in questions.keys() {
                let mut probs = BTreeMap::new();
                probs.insert(self.choice.to_string(), self.confidence);
                answers.insert(
                    qid.clone(),
                    JevAnswer::Choice {
                        choice: self.choice.to_string(),
                        probabilities: probs,
                        confidence: self.confidence,
                    },
                );
            }
            Ok(JevRawResponse {
                backend: JevBackendKind::LocalQevGateway,
                served_model: Some("stub-qev".into()),
                tier: JevAttestationTier::LocalCalibrated,
                answers,
                usage: JevUsage::default(),
                latency_ms: 4,
                cached: false,
                receipt_sha256: None,
            })
        }
    }

    #[test]
    fn high_confidence_dispatches_directly_with_receipt() {
        let router = JevRouter::new(vec![Arc::new(StubClient {
            choice: "todo_item",
            confidence: 0.91,
            fail: false,
        })]);
        let decision = jev_route_intent(
            &router,
            &RouteIntentRequest {
                prompt: "투두에 추가해줘",
                bot_slug: "jarvis",
                available_tools: &[],
                lane: JevPriorityLane::P0,
                session_id: "s1",
                deadline: Instant::now() + Duration::from_secs(1),
            },
        );
        assert_eq!(decision.capability, IntentCapability::TodoItem);
        assert_eq!(decision.confidence_bps, 9100);
        assert!(!decision.escalate_to_llm);
        assert!(!decision.fallback_used);
        assert!(!decision.shed);
        assert_eq!(decision.receipt_sha256.len(), 64);
    }

    #[test]
    fn mid_confidence_escalates_to_llm() {
        let router = JevRouter::new(vec![Arc::new(StubClient {
            choice: "tool_call",
            confidence: 0.55,
            fail: false,
        })]);
        let decision = jev_route_intent(
            &router,
            &RouteIntentRequest {
                prompt: "maybe run something",
                bot_slug: "jarvis",
                available_tools: &["fs_list".to_string()],
                lane: JevPriorityLane::P0,
                session_id: "s2",
                deadline: Instant::now() + Duration::from_secs(1),
            },
        );
        assert_eq!(decision.capability, IntentCapability::ToolCall);
        assert_eq!(decision.confidence_bps, 5500);
        assert!(decision.escalate_to_llm);
        assert!(!decision.fallback_used);
        assert_eq!(decision.receipt_sha256.len(), 64);
    }

    #[test]
    fn offline_and_shed_escalate_with_deterministic_fallback() {
        let offline_router = JevRouter::new(vec![Arc::new(StubClient {
            choice: "direct_reply",
            confidence: 0.9,
            fail: true,
        })]);
        let offline = jev_route_intent(
            &offline_router,
            &RouteIntentRequest {
                prompt: "스케줄 등록해줘 매일 9시",
                bot_slug: "jarvis",
                available_tools: &[],
                lane: JevPriorityLane::P0,
                session_id: "s3",
                deadline: Instant::now() + Duration::from_secs(1),
            },
        );
        assert_eq!(offline.capability, IntentCapability::ScheduleAutomation);
        assert!(offline.escalate_to_llm);
        assert!(offline.fallback_used);
        assert!(!offline.shed);
        assert_eq!(offline.receipt_sha256.len(), 64);

        let bh = PriorityBulkhead::new(Duration::ZERO);
        let held = bh
            .try_acquire(JevPriorityLane::P0, Instant::now() + Duration::from_secs(5))
            .expect("hold slot");
        let shed_router = JevRouter::with_options(
            vec![Arc::new(StubClient {
                choice: "direct_reply",
                confidence: 0.9,
                fail: false,
            })],
            Arc::new(OfflineFallbackClient::new()),
            bh,
            BoundedLruCache::default(),
            Duration::from_millis(250),
        );
        let shed = jev_route_intent(
            &shed_router,
            &RouteIntentRequest {
                prompt: "투두에 추가해줘 우유 사기",
                bot_slug: "jarvis",
                available_tools: &[],
                lane: JevPriorityLane::P0,
                session_id: "s4",
                deadline: Instant::now() + Duration::from_secs(1),
            },
        );
        drop(held);
        assert_eq!(shed.capability, IntentCapability::TodoItem);
        assert!(shed.shed);
        assert!(shed.escalate_to_llm);
        assert!(shed.fallback_used);
        assert_eq!(shed.receipt_sha256.len(), 64);
    }
}
