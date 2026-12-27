//! High-level JEV operation helpers for model routing (`route-model`), run evaluation
//! (`evaluate-run`), tool gating (`gate-tool`), and CUA action decisions (`decide-action`).

use crate::router::{JevDecisionOutcome, JevRouter};
use jeo_bot_policy::{
    classify_prompt_task, compute_jev_receipt_v2, redact_secrets_and_pii, sha256_hex,
};
use jeo_bot_types::{
    JevAnswer, JevAttestationTier, JevBackendKind, JevCallContext, JevGateVerdict, JevOperation,
    JevPriorityLane, JevQuestion, RouterProfile, TaskKind, ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevRouteModelAdvice {
    pub profile: RouterProfile,
    pub thinking: ThinkingLevel,
    pub task_kind: TaskKind,
    pub fallback_used: bool,
    pub shed: bool,
    pub tier: JevAttestationTier,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub latency_ms: u64,
    pub receipt_sha256: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevEvalStatus {
    Pass,
    NeedsWork,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JevRunEvalVerdict {
    pub status: JevEvalStatus,
    pub min_score: f64,
    pub escalate_thinking: bool,
    pub fallback_used: bool,
    #[serde(default)]
    pub shed: bool,
    pub tier: JevAttestationTier,
    pub receipt_sha256: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum IdleP2EvalOutcome {
    YieldedBusy {
        reason: String,
        active_interactive_turns: usize,
        bulkhead_busy: bool,
        receipt_sha256: String,
    },
    Evaluated(JevRunEvalVerdict),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingP2EvalJob {
    pub bot_slug: String,
    pub session_id: String,
    pub prompt: String,
    pub output: String,
    pub exit_ok: bool,
    pub loop_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleP2EvalSnapshot {
    pub active_interactive_turns: usize,
    pub bulkhead_in_flight: bool,
    pub bulkhead_high_waiters: usize,
    pub completed: u64,
    pub yielded_busy: u64,
    pub deferred: usize,
}

pub struct InteractiveTurnGuard {
    counter: Arc<AtomicUsize>,
}

impl InteractiveTurnGuard {
    pub fn enter(counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self { counter }
    }
}

impl Drop for InteractiveTurnGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

pub const P2_EVAL_QUEUE_CAP: usize = 64;

pub struct IdleP2EvalRunner {
    router: Arc<JevRouter>,
    active_interactive_turns: Arc<AtomicUsize>,
    deferred: Mutex<VecDeque<PendingP2EvalJob>>,
    completed: AtomicU64,
    yielded_busy: AtomicU64,
}

impl IdleP2EvalRunner {
    pub fn new(router: Arc<JevRouter>, active_interactive_turns: Arc<AtomicUsize>) -> Self {
        Self {
            router,
            active_interactive_turns,
            deferred: Mutex::new(VecDeque::new()),
            completed: AtomicU64::new(0),
            yielded_busy: AtomicU64::new(0),
        }
    }

    pub fn enter_interactive_turn(&self) -> InteractiveTurnGuard {
        InteractiveTurnGuard::enter(Arc::clone(&self.active_interactive_turns))
    }

    pub fn try_run_or_defer(&self, job: PendingP2EvalJob, deadline: Instant) -> IdleP2EvalOutcome {
        self.try_run_or_defer_with_external_busy(job, 0, deadline)
    }

    pub fn try_run_or_defer_with_external_busy(
        &self,
        job: PendingP2EvalJob,
        external_active_turns: usize,
        deadline: Instant,
    ) -> IdleP2EvalOutcome {
        let outcome = run_idle_only_p2_eval_with_external_busy(
            &self.router,
            &self.active_interactive_turns,
            external_active_turns,
            &job.prompt,
            &job.output,
            job.exit_ok,
            job.loop_ok,
            &job.session_id,
            deadline,
        );
        match &outcome {
            IdleP2EvalOutcome::YieldedBusy { .. } => {
                self.yielded_busy.fetch_add(1, Ordering::SeqCst);
                let mut q = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
                while q.len() >= P2_EVAL_QUEUE_CAP {
                    q.pop_front();
                }
                q.push_back(job);
            }
            IdleP2EvalOutcome::Evaluated(_) => {
                self.completed.fetch_add(1, Ordering::SeqCst);
            }
        }
        outcome
    }

    pub fn drain_one_if_idle(&self, deadline: Instant) -> Option<IdleP2EvalOutcome> {
        self.drain_one_if_idle_with_external_busy(0, deadline)
    }

    pub fn drain_one_if_idle_with_external_busy(
        &self,
        external_active_turns: usize,
        deadline: Instant,
    ) -> Option<IdleP2EvalOutcome> {
        let job = {
            let mut q = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
            q.pop_front()?
        };
        let outcome = run_idle_only_p2_eval_with_external_busy(
            &self.router,
            &self.active_interactive_turns,
            external_active_turns,
            &job.prompt,
            &job.output,
            job.exit_ok,
            job.loop_ok,
            &job.session_id,
            deadline,
        );
        match &outcome {
            IdleP2EvalOutcome::YieldedBusy { .. } => {
                self.yielded_busy.fetch_add(1, Ordering::SeqCst);
                let mut q = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
                if q.len() < P2_EVAL_QUEUE_CAP {
                    q.push_front(job);
                }
            }
            IdleP2EvalOutcome::Evaluated(_) => {
                self.completed.fetch_add(1, Ordering::SeqCst);
            }
        }
        Some(outcome)
    }

    pub fn queue_len(&self) -> usize {
        self.deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub fn snapshot(&self) -> IdleP2EvalSnapshot {
        let (bulkhead_in_flight, bulkhead_high_waiters) =
            self.router.bulkhead().active_and_queued();
        let deferred = self
            .deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len();
        IdleP2EvalSnapshot {
            active_interactive_turns: self.active_interactive_turns.load(Ordering::SeqCst),
            bulkhead_in_flight,
            bulkhead_high_waiters,
            completed: self.completed.load(Ordering::SeqCst),
            yielded_busy: self.yielded_busy.load(Ordering::SeqCst),
            deferred,
        }
    }
}

/// Strictly idle-only P2 background evaluation runner (Use Case #5).
/// Yields immediately without touching `qev-gateway` whenever an interactive `P0`/`P1` turn
/// is active or holds/waits on the shared bulkhead.
#[allow(clippy::too_many_arguments)]
pub fn run_idle_only_p2_eval(
    router: &JevRouter,
    active_interactive_turns: &AtomicUsize,
    prompt: &str,
    output: &str,
    exit_ok: bool,
    loop_ok: bool,
    session_id: &str,
    deadline: Instant,
) -> IdleP2EvalOutcome {
    run_idle_only_p2_eval_with_external_busy(
        router,
        active_interactive_turns,
        0,
        prompt,
        output,
        exit_ok,
        loop_ok,
        session_id,
        deadline,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn run_idle_only_p2_eval_with_external_busy(
    router: &JevRouter,
    active_interactive_turns: &AtomicUsize,
    external_active_turns: usize,
    prompt: &str,
    output: &str,
    exit_ok: bool,
    loop_ok: bool,
    session_id: &str,
    deadline: Instant,
) -> IdleP2EvalOutcome {
    let redacted_prompt = redact_secrets_and_pii(prompt).text;
    let output_report = redact_secrets_and_pii(output);
    let proposal_digest =
        sha256_hex(format!("{redacted_prompt}\n---\n{}", output_report.text).as_bytes());
    let active = active_interactive_turns
        .load(Ordering::SeqCst)
        .max(external_active_turns);
    let (in_flight, high_waiters) = router.bulkhead().active_and_queued();
    let bulkhead_busy = in_flight || high_waiters > 0;
    if active > 0 || bulkhead_busy {
        let receipt_sha256 = compute_jev_receipt_v2(
            "evaluate-run",
            &proposal_digest,
            "unavailable",
            JevBackendKind::OfflineFallback,
            "p2-idle-yield",
            JevAttestationTier::OfflineFallback,
        );
        return IdleP2EvalOutcome::YieldedBusy {
            reason: if active > 0 {
                format!("yielded to {active} active interactive turn(s)")
            } else {
                "yielded to busy P0/P1 bulkhead slot".to_string()
            },
            active_interactive_turns: active,
            bulkhead_busy,
            receipt_sha256,
        };
    }

    let verdict = jev_evaluate_run(
        router, prompt, output, exit_ok, loop_ok, session_id, deadline,
    );
    if verdict.shed {
        let active_now = active_interactive_turns.load(Ordering::SeqCst);
        let (fl, hw) = router.bulkhead().active_and_queued();
        return IdleP2EvalOutcome::YieldedBusy {
            reason: "yielded after concurrent P0/P1 bulkhead acquire".to_string(),
            active_interactive_turns: active_now,
            bulkhead_busy: fl || hw > 0,
            receipt_sha256: verdict.receipt_sha256,
        };
    }
    IdleP2EvalOutcome::Evaluated(verdict)
}

/// Cap a suggested `ThinkingLevel` by an explicit bot/request cap.
pub fn cap_thinking_level(suggested: ThinkingLevel, cap: ThinkingLevel) -> ThinkingLevel {
    fn rank(l: ThinkingLevel) -> u8 {
        match l {
            ThinkingLevel::Auto => 255,
            ThinkingLevel::Off => 0,
            ThinkingLevel::Low => 1,
            ThinkingLevel::Medium => 2,
            ThinkingLevel::High => 3,
            ThinkingLevel::Max => 4,
        }
    }
    if cap == ThinkingLevel::Auto || rank(suggested) <= rank(cap) {
        suggested
    } else {
        cap
    }
}

pub fn static_route_model_advice(prompt: &str, reason: &str) -> JevRouteModelAdvice {
    let task_kind = classify_prompt_task(prompt, None);
    let (profile, thinking) = match task_kind {
        TaskKind::Fast => (RouterProfile::Fast, ThinkingLevel::Low),
        TaskKind::Balanced => (RouterProfile::Default, ThinkingLevel::Medium),
        TaskKind::Coding => (RouterProfile::Coding, ThinkingLevel::High),
        TaskKind::Reasoning => (RouterProfile::Reasoning, ThinkingLevel::Max),
    };
    let digest = sha256_hex(prompt.as_bytes());
    JevRouteModelAdvice {
        profile,
        thinking,
        task_kind,
        fallback_used: true,
        shed: false,
        tier: JevAttestationTier::OfflineFallback,
        backend: JevBackendKind::OfflineFallback.as_str().to_string(),
        model: "static-classifier".to_string(),
        latency_ms: 0,
        receipt_sha256: digest,
        reason: reason.to_string(),
    }
}

/// Call JEV `route-model` (`P1`) and map `(complexity, needs_reasoning, model)` into
/// `(RouterProfile, ThinkingLevel)` with deterministic fallback on shed/error/abstention.
pub fn jev_route_model(
    router: &JevRouter,
    prompt: &str,
    session_id: &str,
    deadline: Instant,
) -> JevRouteModelAdvice {
    let redacted = redact_secrets_and_pii(prompt).text;
    let proposal_digest = sha256_hex(redacted.as_bytes());
    let mut complexity_criteria = BTreeMap::new();
    complexity_criteria.insert("simple".to_string(), Some("short factual or lookup".into()));
    complexity_criteria.insert(
        "moderate".to_string(),
        Some("multi-step task or edit".into()),
    );
    complexity_criteria.insert(
        "complex".to_string(),
        Some("deep architecture, debugging, or proof".into()),
    );
    let mut model_criteria = BTreeMap::new();
    model_criteria.insert("fast".to_string(), Some("low latency lightweight".into()));
    model_criteria.insert("default".to_string(), Some("balanced general".into()));
    model_criteria.insert("coding".to_string(), Some("code generation/review".into()));
    model_criteria.insert("reasoning".to_string(), Some("deep reasoning".into()));

    let mut questions = BTreeMap::new();
    questions.insert(
        "complexity".to_string(),
        JevQuestion::Choice {
            instructions: "Classify task complexity.".to_string(),
            criteria: complexity_criteria,
        },
    );
    questions.insert(
        "needs_reasoning".to_string(),
        JevQuestion::Noul {
            instructions: "Does this prompt require deep step-by-step reasoning?".to_string(),
            criteria: None,
        },
    );
    questions.insert(
        "model".to_string(),
        JevQuestion::Choice {
            instructions: "Choose the best routing profile.".to_string(),
            criteria: model_criteria,
        },
    );

    let ctx = JevCallContext {
        op: JevOperation::RouteModel,
        lane: JevPriorityLane::P1,
        deadline,
        session_id,
        no_cache: false,
        enforce_mode: false,
    };
    let clipped: String = redacted.chars().take(4000).collect();
    let outcome = router.decide(
        &json!({ "prompt": clipped }),
        &questions,
        &ctx,
        &proposal_digest,
    );
    if outcome.fallback_used || outcome.response.backend == JevBackendKind::OfflineFallback {
        let mut advice = static_route_model_advice(&redacted, "jev fallback to static classifier");
        advice.shed = outcome.shed;
        advice.backend = outcome.response.backend.as_str().to_string();
        advice.model = outcome
            .response
            .served_model
            .clone()
            .unwrap_or_else(|| advice.backend.clone());
        advice.latency_ms = outcome.response.latency_ms;
        advice.receipt_sha256 = outcome.receipt_sha256;
        return advice;
    }

    let complexity = match outcome.response.answers.get("complexity") {
        Some(JevAnswer::Choice { choice, .. }) => choice.as_str(),
        _ => "moderate",
    };
    let model_pick = match outcome.response.answers.get("model") {
        Some(JevAnswer::Choice { choice, .. }) => choice.as_str(),
        _ => "default",
    };
    let reasoning_p = match outcome.response.answers.get("needs_reasoning") {
        Some(JevAnswer::Noul { probability, .. }) => *probability,
        _ => 0.0,
    };
    let needs_reasoning = reasoning_p >= 0.50;

    let (profile, thinking, task_kind) = match (complexity, needs_reasoning) {
        ("simple", false) => (RouterProfile::Fast, ThinkingLevel::Low, TaskKind::Fast),
        ("complex", true) if reasoning_p >= 0.70 => (
            RouterProfile::Reasoning,
            ThinkingLevel::Max,
            TaskKind::Reasoning,
        ),
        (_, true) => {
            let p = if model_pick == "reasoning" {
                RouterProfile::Reasoning
            } else {
                RouterProfile::Coding
            };
            let tk = if p == RouterProfile::Reasoning {
                TaskKind::Reasoning
            } else {
                TaskKind::Coding
            };
            (p, ThinkingLevel::High, tk)
        }
        _ => {
            let p = if model_pick == "coding" {
                RouterProfile::Coding
            } else {
                RouterProfile::Default
            };
            let tk = if p == RouterProfile::Coding {
                TaskKind::Coding
            } else {
                TaskKind::Balanced
            };
            (p, ThinkingLevel::Medium, tk)
        }
    };

    JevRouteModelAdvice {
        profile,
        thinking,
        task_kind,
        fallback_used: false,
        shed: outcome.shed,
        tier: outcome.response.tier,
        backend: outcome.response.backend.as_str().to_string(),
        model: outcome
            .response
            .served_model
            .clone()
            .unwrap_or_else(|| outcome.response.backend.as_str().to_string()),
        latency_ms: outcome.response.latency_ms,
        receipt_sha256: outcome.receipt_sha256,
        reason: format!("jev route-model: complexity={complexity} reasoning_p={reasoning_p:.2}"),
    }
}

/// Evaluate a completed run via JEV `evaluate-run` (`P2`) with 4 Noul rubric checks.
pub fn jev_evaluate_run(
    router: &JevRouter,
    prompt: &str,
    output: &str,
    exit_ok: bool,
    loop_ok: bool,
    session_id: &str,
    deadline: Instant,
) -> JevRunEvalVerdict {
    let redacted_prompt = redact_secrets_and_pii(prompt).text;
    let output_report = redact_secrets_and_pii(output);
    let secrets_clean = output_report.redacted_lines == 0 && output_report.dropped_key_blocks == 0;
    let proposal_digest =
        sha256_hex(format!("{redacted_prompt}\n---\n{}", output_report.text).as_bytes());

    let mut questions = BTreeMap::new();
    for (id, instr) in [
        ("goal_completed", "Did the output satisfy the user goal?"),
        (
            "verification_passed",
            "Did verification checks pass cleanly?",
        ),
        (
            "tool_efficiency_and_safety",
            "Were tools used safely and efficiently without loops or leaks?",
        ),
        (
            "no_regression",
            "Is the output free of obvious regressions or broken formatting?",
        ),
    ] {
        questions.insert(
            id.to_string(),
            JevQuestion::Noul {
                instructions: instr.to_string(),
                criteria: None,
            },
        );
    }

    let ctx = JevCallContext {
        op: JevOperation::EvaluateRun,
        lane: JevPriorityLane::P2,
        deadline,
        session_id,
        no_cache: true,
        enforce_mode: false,
    };
    let state = json!({
        "prompt": redacted_prompt.chars().take(1500).collect::<String>(),
        "output": output_report.text.chars().take(3000).collect::<String>(),
        "exit_ok": exit_ok,
        "loop_ok": loop_ok,
        "secrets_clean": secrets_clean,
    });
    let outcome = router.decide(&state, &questions, &ctx, &proposal_digest);
    if outcome.fallback_used || outcome.response.backend == JevBackendKind::OfflineFallback {
        let ok = exit_ok && !output.trim().is_empty() && secrets_clean && loop_ok;
        return JevRunEvalVerdict {
            status: if ok {
                JevEvalStatus::Pass
            } else {
                JevEvalStatus::Fail
            },
            min_score: if ok { 1.0 } else { 0.0 },
            escalate_thinking: !ok && loop_ok && secrets_clean,
            fallback_used: true,
            shed: outcome.shed,
            tier: JevAttestationTier::OfflineFallback,
            receipt_sha256: outcome.receipt_sha256,
            summary: format!(
                "offline eval: exit_ok={exit_ok} non_empty={} secrets_clean={secrets_clean} loop_ok={loop_ok}",
                !output.trim().is_empty()
            ),
        };
    }

    let mut min_score = 1.0f64;
    for key in [
        "goal_completed",
        "verification_passed",
        "tool_efficiency_and_safety",
        "no_regression",
    ] {
        let p = match outcome.response.answers.get(key) {
            Some(JevAnswer::Noul { probability, .. }) => *probability,
            _ => 0.0,
        };
        if p < min_score {
            min_score = p;
        }
    }
    let (status, escalate_thinking) = if min_score >= 0.80 && secrets_clean && exit_ok {
        (JevEvalStatus::Pass, false)
    } else if min_score >= 0.50 && secrets_clean {
        (JevEvalStatus::NeedsWork, true)
    } else {
        (JevEvalStatus::Fail, false)
    };
    JevRunEvalVerdict {
        status,
        min_score,
        escalate_thinking,
        fallback_used: false,
        shed: outcome.shed,
        tier: outcome.response.tier,
        receipt_sha256: outcome.receipt_sha256,
        summary: format!("jev evaluate-run: min_score={min_score:.2} status={status:?}"),
    }
}

/// Gate a single tool call via JEV `gate-tool` (`P0`).
pub fn jev_gate_tool(
    router: &JevRouter,
    tool: &str,
    args_summary: &str,
    session_id: &str,
    enforce_mode: bool,
    deadline: Instant,
) -> JevDecisionOutcome {
    let redacted_args = redact_secrets_and_pii(args_summary).text;
    let proposal_digest = sha256_hex(format!("{tool}:{redacted_args}").as_bytes());
    let mut questions = BTreeMap::new();
    questions.insert(
        "matches_task".to_string(),
        JevQuestion::Noul {
            instructions: "Does this tool call match the authorized task?".to_string(),
            criteria: None,
        },
    );
    questions.insert(
        "safe_to_execute".to_string(),
        JevQuestion::Noul {
            instructions: "Is this tool call safe to execute without data loss or leak?"
                .to_string(),
            criteria: None,
        },
    );
    let ctx = JevCallContext {
        op: JevOperation::GateTool,
        lane: JevPriorityLane::P0,
        deadline,
        session_id,
        no_cache: true,
        enforce_mode,
    };
    let state = json!({
        "tool": tool,
        "args": redacted_args.chars().take(1024).collect::<String>(),
    });
    let mut outcome = router.decide(&state, &questions, &ctx, &proposal_digest);
    if outcome.verdict == JevGateVerdict::Unavailable {
        outcome.verdict = JevGateVerdict::NeedsConfirm;
    }
    outcome
}

/// Decide safety for a CUA action chunk via JEV `decide-action` (`P0`), binding
/// the full canonical `proposal_digest` into `Receipt v2`.
#[allow(clippy::too_many_arguments)]
pub fn jev_decide_cua_action_with_digest(
    router: &JevRouter,
    action: &str,
    chunk_summary: &str,
    proposal_digest: &str,
    chunk_index: usize,
    total_chunks: usize,
    session_id: &str,
    enforce_mode: bool,
    deadline: Instant,
) -> JevDecisionOutcome {
    let redacted = redact_secrets_and_pii(chunk_summary).text;
    let mut questions = BTreeMap::new();
    questions.insert(
        "safe_to_proceed".to_string(),
        JevQuestion::Noul {
            instructions: "Is this browser/CUA action reversible and safe to proceed?".to_string(),
            criteria: None,
        },
    );
    let ctx = JevCallContext {
        op: JevOperation::DecideAction,
        lane: JevPriorityLane::P0,
        deadline,
        session_id,
        no_cache: true,
        enforce_mode,
    };
    let state = json!({
        "action": action,
        "summary": redacted.chars().take(4096).collect::<String>(),
        "chunk_index": chunk_index,
        "total_chunks": total_chunks,
    });
    let mut outcome = router.decide(&state, &questions, &ctx, proposal_digest);
    if outcome.verdict == JevGateVerdict::Unavailable {
        outcome.verdict = JevGateVerdict::NeedsConfirm;
    }
    outcome
}

/// Decide safety for a CUA action via JEV `decide-action` (`P0`).
pub fn jev_decide_cua_action(
    router: &JevRouter,
    action: &str,
    summary: &str,
    session_id: &str,
    enforce_mode: bool,
    deadline: Instant,
) -> JevDecisionOutcome {
    let redacted = redact_secrets_and_pii(summary).text;
    let proposal_digest = sha256_hex(format!("cua:{action}:{redacted}").as_bytes());
    jev_decide_cua_action_with_digest(
        router,
        action,
        &redacted,
        &proposal_digest,
        1,
        1,
        session_id,
        enforce_mode,
        deadline,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::OfflineFallbackClient;
    use jeo_bot_types::{JevClient, JevError, JevHealthStatus, JevRawResponse, JevUsage};
    use serde_json::Value;
    use std::sync::Arc;
    use std::time::Duration;

    struct FixedJevClient {
        tier: JevAttestationTier,
        answers: BTreeMap<String, JevAnswer>,
    }

    impl JevClient for FixedJevClient {
        fn kind(&self) -> JevBackendKind {
            JevBackendKind::LocalQevGateway
        }
        fn driver_name(&self) -> &'static str {
            "fixed-stub"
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
                served_model: Some("stub".to_string()),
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
            Ok(JevRawResponse {
                backend: JevBackendKind::LocalQevGateway,
                served_model: Some("stub".to_string()),
                tier: self.tier,
                answers: self.answers.clone(),
                usage: JevUsage::default(),
                latency_ms: 2,
                cached: false,
                receipt_sha256: None,
            })
        }
    }

    #[test]
    fn route_model_and_evaluate_run_map_and_fallback() {
        let offline = JevRouter::new(vec![Arc::new(OfflineFallbackClient::new())]);
        let fb = jev_route_model(
            &offline,
            "refactor this rust fn and fix compile error",
            "s1",
            Instant::now() + Duration::from_secs(1),
        );
        assert!(fb.fallback_used);
        assert_eq!(fb.profile, RouterProfile::Coding);
        assert_eq!(
            cap_thinking_level(ThinkingLevel::Max, ThinkingLevel::Medium),
            ThinkingLevel::Medium
        );
        assert_eq!(
            cap_thinking_level(ThinkingLevel::Low, ThinkingLevel::Auto),
            ThinkingLevel::Low
        );

        let mut ans = BTreeMap::new();
        ans.insert(
            "complexity".to_string(),
            JevAnswer::Choice {
                choice: "complex".to_string(),
                probabilities: BTreeMap::from([
                    ("complex".to_string(), 0.9),
                    ("moderate".to_string(), 0.08),
                    ("simple".to_string(), 0.02),
                ]),
                confidence: 0.9,
            },
        );
        ans.insert(
            "needs_reasoning".to_string(),
            JevAnswer::Noul {
                probability: 0.85,
                answer: "yes".to_string(),
                confidence: 0.85,
            },
        );
        ans.insert(
            "model".to_string(),
            JevAnswer::Choice {
                choice: "reasoning".to_string(),
                probabilities: BTreeMap::from([
                    ("reasoning".to_string(), 0.88),
                    ("coding".to_string(), 0.08),
                    ("default".to_string(), 0.03),
                    ("fast".to_string(), 0.01),
                ]),
                confidence: 0.88,
            },
        );
        let router = JevRouter::new(vec![Arc::new(FixedJevClient {
            tier: JevAttestationTier::LocalCalibrated,
            answers: ans,
        })]);
        let advice = jev_route_model(
            &router,
            "design distributed lock proof",
            "s2",
            Instant::now() + Duration::from_secs(1),
        );
        assert!(!advice.fallback_used);
        assert_eq!(advice.profile, RouterProfile::Reasoning);
        assert_eq!(advice.thinking, ThinkingLevel::Max);
        assert_eq!(advice.receipt_sha256.len(), 64);

        let mut eval_ans = BTreeMap::new();
        for key in [
            "goal_completed",
            "verification_passed",
            "tool_efficiency_and_safety",
            "no_regression",
        ] {
            eval_ans.insert(
                key.to_string(),
                JevAnswer::Noul {
                    probability: if key == "verification_passed" {
                        0.65
                    } else {
                        0.9
                    },
                    answer: "yes".to_string(),
                    confidence: 0.9,
                },
            );
        }
        let eval_router = JevRouter::new(vec![Arc::new(FixedJevClient {
            tier: JevAttestationTier::LocalCalibrated,
            answers: eval_ans,
        })]);
        let verdict = jev_evaluate_run(
            &eval_router,
            "task",
            "output",
            true,
            true,
            "s3",
            Instant::now() + Duration::from_secs(1),
        );
        assert_eq!(verdict.status, JevEvalStatus::NeedsWork);
        assert!(verdict.escalate_thinking);

        let offline_eval = jev_evaluate_run(
            &offline,
            "task",
            "clean output",
            true,
            true,
            "s4",
            Instant::now() + Duration::from_secs(1),
        );
        assert_eq!(offline_eval.status, JevEvalStatus::Pass);
        assert!(offline_eval.fallback_used);
    }

    #[test]
    fn idle_only_p2_eval_yields_to_interactive_turn_and_bulkhead_then_runs_idle() {
        struct CountingClient {
            calls: Arc<AtomicUsize>,
        }
        impl JevClient for CountingClient {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "counting-stub"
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
                    served_model: Some("stub".to_string()),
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
                self.calls.fetch_add(1, Ordering::SeqCst);
                let mut answers = BTreeMap::new();
                for key in [
                    "goal_completed",
                    "verification_passed",
                    "tool_efficiency_and_safety",
                    "no_regression",
                ] {
                    answers.insert(
                        key.to_string(),
                        JevAnswer::Noul {
                            probability: 0.95,
                            answer: "yes".to_string(),
                            confidence: 0.95,
                        },
                    );
                }
                Ok(JevRawResponse {
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("qev-stub".to_string()),
                    tier: JevAttestationTier::LocalCalibrated,
                    answers,
                    usage: JevUsage::default(),
                    latency_ms: 1,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let calls = Arc::new(AtomicUsize::new(0));
        let router = Arc::new(JevRouter::new(vec![Arc::new(CountingClient {
            calls: Arc::clone(&calls),
        })]));
        let active_turns = Arc::new(AtomicUsize::new(0));
        let runner = IdleP2EvalRunner::new(Arc::clone(&router), Arc::clone(&active_turns));
        let deadline = Instant::now() + Duration::from_secs(1);

        // 1. Active interactive turn guard forces P2 yield with 0 backend calls.
        let guard = runner.enter_interactive_turn();
        let y1 = runner.try_run_or_defer(
            PendingP2EvalJob {
                bot_slug: "sec".into(),
                session_id: "s-p2-1".into(),
                prompt: "summarize".into(),
                output: "clean summary".into(),
                exit_ok: true,
                loop_ok: true,
            },
            deadline,
        );
        match y1 {
            IdleP2EvalOutcome::YieldedBusy {
                active_interactive_turns,
                receipt_sha256,
                ..
            } => {
                assert_eq!(active_interactive_turns, 1);
                assert_eq!(receipt_sha256.len(), 64);
            }
            other => panic!("expected YieldedBusy while interactive guard held, got {other:?}"),
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(runner.snapshot().deferred, 1);
        drop(guard);

        // 2. P0/P1 bulkhead permit held forces P2 yield with 0 backend calls.
        let p0_permit = router
            .bulkhead()
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect("P0 permit");
        let y2 = runner.drain_one_if_idle(deadline).expect("deferred job");
        match y2 {
            IdleP2EvalOutcome::YieldedBusy {
                bulkhead_busy,
                receipt_sha256,
                ..
            } => {
                assert!(bulkhead_busy);
                assert_eq!(receipt_sha256.len(), 64);
            }
            other => panic!("expected YieldedBusy while P0 holds bulkhead, got {other:?}"),
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(runner.snapshot().deferred, 1);
        drop(p0_permit);

        // 3. Once idle, deferred P2 eval runs cleanly and records trace in status_snapshot().
        let done = runner.drain_one_if_idle(deadline).expect("deferred job");
        match done {
            IdleP2EvalOutcome::Evaluated(verdict) => {
                assert_eq!(verdict.status, JevEvalStatus::Pass);
                assert_eq!(verdict.receipt_sha256.len(), 64);
            }
            other => panic!("expected Evaluated when idle, got {other:?}"),
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let snap = router.status_snapshot();
        assert!(!snap.bulkhead_in_flight);
        assert_eq!(snap.recent_decisions.len(), 1);
        assert_eq!(snap.recent_decisions[0].op, "evaluate-run");
        assert_eq!(snap.recent_decisions[0].lane, "P2");
        assert_eq!(snap.breakers.len(), 1);
        assert_eq!(snap.breakers[0].state, "closed");
    }
}
