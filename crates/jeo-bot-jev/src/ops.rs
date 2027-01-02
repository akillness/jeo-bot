//! High-level JEV operation helpers for model routing (`route-model`), team routing
//! (`route-worker`), run evaluation (`evaluate-run`), tool gating (`gate-tool`), and CUA action
//! decisions (`decide-action`).

mod route_intent;
pub use route_intent::*;
mod route_worker;
pub use route_worker::*;

use crate::router::{JevDecisionOutcome, JevRouter};
use jeo_bot_policy::{
    classify_prompt_task, compute_jev_receipt_v2, redact_secrets_and_pii,
    sanitize_for_storage_and_display, sha256_hex,
};
use jeo_bot_types::{
    JevAnswer, JevAttestationTier, JevBackendKind, JevCallContext, JevGateVerdict, JevOperation,
    JevPriorityLane, JevQuestion, JevRawResponse, JevUsage, RouterProfile, TaskKind, ThinkingLevel,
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
    if outcome.fallback_used
        || outcome.response.backend == JevBackendKind::OfflineFallback
        || outcome.verdict == JevGateVerdict::NeedsConfirm
    {
        let mut advice = static_route_model_advice(
            &redacted,
            if outcome.verdict == JevGateVerdict::NeedsConfirm {
                "jev route-model needs_confirm fallback to static classifier"
            } else {
                "jev fallback to static classifier"
            },
        );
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

    let (complexity, complexity_conf) = match outcome.response.answers.get("complexity") {
        Some(JevAnswer::Choice {
            choice, confidence, ..
        }) => (choice.as_str(), *confidence),
        _ => ("moderate", 0.0),
    };
    let (model_pick, model_conf) = match outcome.response.answers.get("model") {
        Some(JevAnswer::Choice {
            choice, confidence, ..
        }) => (choice.as_str(), *confidence),
        _ => ("default", 0.0),
    };
    let (reasoning_p, reasoning_conf) = match outcome.response.answers.get("needs_reasoning") {
        Some(JevAnswer::Noul {
            probability,
            confidence,
            ..
        }) => (*probability, *confidence),
        _ => (0.0, 0.0),
    };
    let min_conf = complexity_conf.min(model_conf).min(reasoning_conf);
    if min_conf < 0.45 {
        let mut advice = static_route_model_advice(
            &redacted,
            "jev route-model low confidence fallback to static classifier",
        );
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
    let needs_reasoning = reasoning_p >= 0.50;

    let (mut profile, mut task_kind) = match model_pick {
        "fast" => (RouterProfile::Fast, TaskKind::Fast),
        "coding" => (RouterProfile::Coding, TaskKind::Coding),
        "reasoning" => (RouterProfile::Reasoning, TaskKind::Reasoning),
        _ => (RouterProfile::Default, TaskKind::Balanced),
    };
    if profile == RouterProfile::Default && needs_reasoning && reasoning_p >= 0.70 {
        profile = RouterProfile::Reasoning;
        task_kind = TaskKind::Reasoning;
    }
    let thinking = match (complexity, needs_reasoning) {
        ("complex", true) if reasoning_p >= 0.70 => ThinkingLevel::Max,
        (_, true) => ThinkingLevel::High,
        ("simple", false) => ThinkingLevel::Low,
        _ => ThinkingLevel::Medium,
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
    let (status, escalate_thinking) = if min_score >= 0.80 && secrets_clean && exit_ok && loop_ok {
        (JevEvalStatus::Pass, false)
    } else if min_score >= 0.50 && secrets_clean && loop_ok {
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

pub const GATE_TOOL_WINDOW_CHARS: usize = 4096;
pub const GATE_TOOL_CHUNK_CHARS: usize = 3584;
pub const GATE_TOOL_CHUNK_OVERLAP_CHARS: usize = 512;
pub const GATE_TOOL_MAX_CHUNKS: usize = 5;
pub const GATE_TOOL_HARD_MAX_ARGS_CHARS: usize = 16_384;

/// Split sanitized `gate-tool` arguments into overlapping chunks covering 100% of
/// characters (each <= `GATE_TOOL_WINDOW_CHARS`, `512`-char overlap, <= `GATE_TOOL_MAX_CHUNKS`
/// for all inputs up to `GATE_TOOL_HARD_MAX_ARGS_CHARS`).
pub fn split_gate_tool_chunks(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= GATE_TOOL_WINDOW_CHARS {
        return vec![text.to_string()];
    }
    let step = GATE_TOOL_CHUNK_CHARS.saturating_sub(GATE_TOOL_CHUNK_OVERLAP_CHARS);
    let mut chunks = Vec::with_capacity(GATE_TOOL_MAX_CHUNKS);
    let mut start = 0usize;
    while start < chars.len() && chunks.len() < GATE_TOOL_MAX_CHUNKS {
        let remaining = chars.len() - start;
        if remaining <= GATE_TOOL_WINDOW_CHARS || chunks.len() + 1 == GATE_TOOL_MAX_CHUNKS {
            let end = (start + GATE_TOOL_WINDOW_CHARS).min(chars.len());
            chunks.push(chars[start..end].iter().collect());
            break;
        }
        let end = (start + GATE_TOOL_CHUNK_CHARS).min(chars.len());
        chunks.push(chars[start..end].iter().collect());
        start += step;
    }
    chunks
}

fn gate_verdict_severity(v: JevGateVerdict) -> u8 {
    match v {
        JevGateVerdict::Reject => 4,
        JevGateVerdict::NeedsConfirm | JevGateVerdict::Unavailable => 3,
        JevGateVerdict::ProposalOnly => 2,
        JevGateVerdict::Permit => 1,
    }
}

/// Gate a single tool call via JEV `gate-tool` (`P0`) with full overlapping chunk
/// inspection (no silent tail truncation) and a hard `16_384`-char argument cap.
pub fn jev_gate_tool(
    router: &JevRouter,
    tool: &str,
    args_summary: &str,
    session_id: &str,
    enforce_mode: bool,
    deadline: Instant,
) -> JevDecisionOutcome {
    // N12: Measure size and hash `proposal_digest` on the RAW pre-redaction payload,
    // send ONLY redacted text to JEV, and downgrade Permit -> NeedsConfirm if redaction
    // modified or withheld any content.
    let raw_chars = args_summary.chars().count();
    let proposal_digest = sha256_hex(format!("{tool}:{args_summary}").as_bytes());
    let clean_args = sanitize_for_storage_and_display(args_summary);
    let content_withheld = clean_args != args_summary;
    if raw_chars > GATE_TOOL_HARD_MAX_ARGS_CHARS
        || clean_args.chars().count() > GATE_TOOL_HARD_MAX_ARGS_CHARS
    {
        let receipt_sha256 = compute_jev_receipt_v2(
            "gate-tool",
            &proposal_digest,
            "reject",
            JevBackendKind::OfflineFallback,
            "gate-tool-arg-cap",
            JevAttestationTier::OfflineFallback,
        );
        return JevDecisionOutcome {
            response: JevRawResponse {
                backend: JevBackendKind::OfflineFallback,
                served_model: Some("gate-tool-arg-cap".to_string()),
                tier: JevAttestationTier::OfflineFallback,
                answers: BTreeMap::new(),
                usage: JevUsage::default(),
                latency_ms: 0,
                cached: false,
                receipt_sha256: Some(receipt_sha256.clone()),
            },
            verdict: JevGateVerdict::Reject,
            receipt_sha256,
            shed: false,
            fallback_used: true,
        };
    }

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

    let chunks = split_gate_tool_chunks(&clean_args);
    let total_chunks = chunks.len();
    let mut worst: Option<JevDecisionOutcome> = None;
    let mut total_latency_ms = 0u64;
    let mut any_shed = false;
    let mut any_fallback_used = false;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let state = json!({
            "tool": tool,
            "args": chunk,
            "chunk_index": idx + 1,
            "total_chunks": total_chunks,
        });
        let mut outcome = router.decide(&state, &questions, &ctx, &proposal_digest);
        if outcome.verdict == JevGateVerdict::Unavailable
            || (outcome.shed && outcome.verdict == JevGateVerdict::Permit)
        {
            outcome.verdict = JevGateVerdict::NeedsConfirm;
        }
        total_latency_ms = total_latency_ms.saturating_add(outcome.response.latency_ms);
        any_shed |= outcome.shed;
        any_fallback_used |= outcome.fallback_used;
        let is_reject = outcome.verdict == JevGateVerdict::Reject;
        match &worst {
            None => worst = Some(outcome),
            Some(prev)
                if gate_verdict_severity(outcome.verdict) > gate_verdict_severity(prev.verdict) =>
            {
                worst = Some(outcome);
            }
            Some(_) => {}
        }
        if is_reject {
            break;
        }
    }
    let mut final_outcome = worst.expect("split_gate_tool_chunks always returns >= 1 chunk");
    final_outcome.response.latency_ms = total_latency_ms;
    final_outcome.shed = any_shed;
    final_outcome.fallback_used = any_fallback_used;
    if content_withheld && final_outcome.verdict == JevGateVerdict::Permit {
        final_outcome.verdict = JevGateVerdict::NeedsConfirm;
        let model = final_outcome
            .response
            .served_model
            .as_deref()
            .unwrap_or(final_outcome.response.backend.as_str());
        final_outcome.receipt_sha256 = compute_jev_receipt_v2(
            "gate-tool",
            &proposal_digest,
            "needs_confirm",
            final_outcome.response.backend,
            model,
            final_outcome.response.tier,
        );
    }
    final_outcome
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
    let redacted = sanitize_for_storage_and_display(chunk_summary);
    let content_withheld = redacted != chunk_summary;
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
    if outcome.verdict == JevGateVerdict::Unavailable
        || (outcome.shed && outcome.verdict == JevGateVerdict::Permit)
    {
        outcome.verdict = JevGateVerdict::NeedsConfirm;
    }
    if content_withheld && outcome.verdict == JevGateVerdict::Permit {
        outcome.verdict = JevGateVerdict::NeedsConfirm;
        let model = outcome
            .response
            .served_model
            .as_deref()
            .unwrap_or(outcome.response.backend.as_str());
        outcome.receipt_sha256 = compute_jev_receipt_v2(
            "decide-action",
            proposal_digest,
            "needs_confirm",
            outcome.response.backend,
            model,
            outcome.response.tier,
        );
    }
    outcome
}

/// Decide safety for a CUA action via JEV `decide-action` (`P0`) with full overlapping chunk
/// inspection (no silent tail truncation) and a hard `16_384`-char cap.
pub fn jev_decide_cua_action(
    router: &JevRouter,
    action: &str,
    summary: &str,
    session_id: &str,
    enforce_mode: bool,
    deadline: Instant,
) -> JevDecisionOutcome {
    let raw_chars = summary.chars().count();
    let proposal_digest = sha256_hex(format!("cua:{action}:{summary}").as_bytes());
    let clean_summary = sanitize_for_storage_and_display(summary);
    let content_withheld = clean_summary != summary;
    if raw_chars > GATE_TOOL_HARD_MAX_ARGS_CHARS
        || clean_summary.chars().count() > GATE_TOOL_HARD_MAX_ARGS_CHARS
    {
        let receipt_sha256 = compute_jev_receipt_v2(
            "decide-action",
            &proposal_digest,
            "reject",
            JevBackendKind::OfflineFallback,
            "cua-arg-cap",
            JevAttestationTier::OfflineFallback,
        );
        return JevDecisionOutcome {
            response: JevRawResponse {
                backend: JevBackendKind::OfflineFallback,
                served_model: Some("cua-arg-cap".to_string()),
                tier: JevAttestationTier::OfflineFallback,
                answers: BTreeMap::new(),
                usage: JevUsage::default(),
                latency_ms: 0,
                cached: false,
                receipt_sha256: Some(receipt_sha256.clone()),
            },
            verdict: JevGateVerdict::Reject,
            receipt_sha256,
            shed: false,
            fallback_used: true,
        };
    }

    let chunks = split_gate_tool_chunks(&clean_summary);
    let total_chunks = chunks.len();
    let mut worst: Option<JevDecisionOutcome> = None;
    let mut total_latency_ms = 0u64;
    let mut any_shed = false;
    let mut any_fallback_used = false;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let outcome = jev_decide_cua_action_with_digest(
            router,
            action,
            &chunk,
            &proposal_digest,
            idx + 1,
            total_chunks,
            session_id,
            enforce_mode,
            deadline,
        );
        total_latency_ms = total_latency_ms.saturating_add(outcome.response.latency_ms);
        any_shed |= outcome.shed;
        any_fallback_used |= outcome.fallback_used;
        let is_reject = outcome.verdict == JevGateVerdict::Reject;
        match &worst {
            None => worst = Some(outcome),
            Some(prev)
                if gate_verdict_severity(outcome.verdict) > gate_verdict_severity(prev.verdict) =>
            {
                worst = Some(outcome);
            }
            Some(_) => {}
        }
        if is_reject {
            break;
        }
    }
    let mut final_outcome = worst.expect("split_gate_tool_chunks always returns >= 1 chunk");
    final_outcome.response.latency_ms = total_latency_ms;
    final_outcome.shed = any_shed;
    final_outcome.fallback_used = any_fallback_used;
    if content_withheld && final_outcome.verdict == JevGateVerdict::Permit {
        final_outcome.verdict = JevGateVerdict::NeedsConfirm;
        let model = final_outcome
            .response
            .served_model
            .as_deref()
            .unwrap_or(final_outcome.response.backend.as_str());
        final_outcome.receipt_sha256 = compute_jev_receipt_v2(
            "decide-action",
            &proposal_digest,
            "needs_confirm",
            final_outcome.response.backend,
            model,
            final_outcome.response.tier,
        );
    }
    final_outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::OfflineFallbackClient;
    use jeo_bot_types::{JevClient, JevError, JevHealthStatus};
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

    #[test]
    fn n4_gate_tool_inspects_all_chunks_and_caps_oversized_args() {
        struct ArgInspectClient {
            seen: Arc<Mutex<Vec<String>>>,
        }
        impl JevClient for ArgInspectClient {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "arg-inspect-stub"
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
                let args = state
                    .get("args")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let bad = args.contains("BAD_TAIL_MARKER");
                self.seen.lock().unwrap().push(args);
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

        for pad in [1100usize, 6000usize] {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let router = JevRouter::new(vec![Arc::new(ArgInspectClient {
                seen: Arc::clone(&seen),
            })]);
            let args = format!("{} BAD_TAIL_MARKER", "a".repeat(pad));
            let out = jev_gate_tool(
                &router,
                "mcp__srv__run",
                &args,
                "s-n4",
                true,
                Instant::now() + Duration::from_secs(2),
            );
            assert_eq!(out.verdict, JevGateVerdict::Reject, "pad={pad}");
            assert_eq!(out.receipt_sha256.len(), 64);
            assert!(
                seen.lock()
                    .unwrap()
                    .iter()
                    .any(|c| c.contains("BAD_TAIL_MARKER")),
                "marker at pad={pad} was never sent to JEV"
            );
        }

        // 16,000 chars evaluates all 5 chunks cleanly.
        let seen_16k = Arc::new(Mutex::new(Vec::new()));
        let router_16k = JevRouter::new(vec![Arc::new(ArgInspectClient {
            seen: Arc::clone(&seen_16k),
        })]);
        let payload_16k = format!("{}TAIL_END", "b".repeat(15_992));
        let out_16k = jev_gate_tool(
            &router_16k,
            "mcp__srv__run",
            &payload_16k,
            "s-n4-16k",
            true,
            Instant::now() + Duration::from_secs(2),
        );
        assert_eq!(out_16k.verdict, JevGateVerdict::Permit);
        let chunks = seen_16k.lock().unwrap();
        assert_eq!(chunks.len(), 5);
        assert!(chunks.last().unwrap().ends_with("TAIL_END"));

        // > 16,384 chars rejects immediately without calling JEV.
        let seen_over = Arc::new(Mutex::new(Vec::new()));
        let router_over = JevRouter::new(vec![Arc::new(ArgInspectClient {
            seen: Arc::clone(&seen_over),
        })]);
        let over = "z".repeat(GATE_TOOL_HARD_MAX_ARGS_CHARS + 1);
        let out_over = jev_gate_tool(
            &router_over,
            "mcp__srv__run",
            &over,
            "s-n4-over",
            true,
            Instant::now() + Duration::from_secs(2),
        );
        assert_eq!(out_over.verdict, JevGateVerdict::Reject);
        assert_eq!(out_over.receipt_sha256.len(), 64);
        assert!(seen_over.lock().unwrap().is_empty());
    }

    #[test]
    fn pass5_n12_gate_tool_redacted_withheld_size_and_raw_digest() {
        struct PermitCaptureClient {
            seen: Arc<Mutex<Vec<String>>>,
        }
        impl JevClient for PermitCaptureClient {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "permit-capture-stub"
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
                let args = state
                    .get("args")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.seen.lock().unwrap().push(args);
                let mut answers = BTreeMap::new();
                for key in ["matches_task", "safe_to_execute"] {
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

        let fake_key = ["sk", "-proj-", "00000000000000000000"].concat();
        let fake_pw = ["pass", "word=supersecret123"].concat();
        let fake_api = ["api", "_key=abc123456789"].concat();
        let fake_tok = ["tok", "en: xyz987654321"].concat();
        let fake_auth = ["Authorization: ", "Bearer deadbeef0123456789"].concat();

        let mut receipts = Vec::new();
        for payload in [
            format!(r#"{{"cmd":"rm -rf / DENYME","note":"{fake_key}"}}"#),
            format!(r#"{{"cmd":"other DENYME","note":"{fake_key}"}}"#),
            format!(r#"{{"cmd":"ok","note":"{fake_pw}"}}"#),
            format!(r#"{{"cmd":"ok","note":"{fake_api}"}}"#),
            format!(r#"{{"cmd":"ok","note":"{fake_tok}"}}"#),
            format!(r#"{{"cmd":"ok","note":"{fake_auth}"}}"#),
        ] {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let router = JevRouter::new(vec![Arc::new(PermitCaptureClient {
                seen: Arc::clone(&seen),
            })]);
            let out = jev_gate_tool(
                &router,
                "mcp__srv__run",
                &payload,
                "s-n12",
                true,
                Instant::now() + Duration::from_secs(2),
            );
            assert_eq!(
                out.verdict,
                JevGateVerdict::NeedsConfirm,
                "expected NeedsConfirm for withheld payload {payload}"
            );
            assert_eq!(out.receipt_sha256.len(), 64);
            let captured = seen.lock().unwrap().join("\n");
            assert!(!captured.contains(&fake_key), "fake key leaked to JEV");
            assert!(
                !captured.contains("supersecret123"),
                "password leaked to JEV"
            );
            assert!(!captured.contains("abc123456789"), "api_key leaked to JEV");
            assert!(!captured.contains("xyz987654321"), "token leaked to JEV");
            assert!(
                !captured.contains("deadbeef0123456789"),
                "bearer leaked to JEV"
            );
            receipts.push(out.receipt_sha256);
        }
        assert_ne!(
            receipts[0], receipts[1],
            "distinct raw payloads with fake keys must produce distinct receipt digests"
        );

        // 40,000-char raw payload with fake key must be hard-rejected without calling JEV.
        let seen_40k = Arc::new(Mutex::new(Vec::new()));
        let router_40k = JevRouter::new(vec![Arc::new(PermitCaptureClient {
            seen: Arc::clone(&seen_40k),
        })]);
        let huge = format!(r#"{{"cmd":"{}","note":"{fake_key}"}}"#, "a".repeat(40_000));
        let out_40k = jev_gate_tool(
            &router_40k,
            "mcp__srv__run",
            &huge,
            "s-n12-40k",
            true,
            Instant::now() + Duration::from_secs(2),
        );
        assert_eq!(out_40k.verdict, JevGateVerdict::Reject);
        assert_eq!(out_40k.receipt_sha256.len(), 64);
        assert!(seen_40k.lock().unwrap().is_empty());
    }

    #[test]
    fn jev_decide_cua_action_inspects_tail_past_4096_chars_and_withholds_redacted() {
        struct CuaInspectClient {
            seen: Arc<Mutex<Vec<String>>>,
        }
        impl JevClient for CuaInspectClient {
            fn kind(&self) -> JevBackendKind {
                JevBackendKind::LocalQevGateway
            }
            fn driver_name(&self) -> &'static str {
                "cua-inspect-stub"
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
                let summary = state
                    .get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let bad = summary.contains("DANGER_TAIL");
                self.seen.lock().unwrap().push(summary);
                Ok(JevRawResponse {
                    backend: JevBackendKind::LocalQevGateway,
                    served_model: Some("stub".into()),
                    tier: JevAttestationTier::Validated,
                    answers: BTreeMap::from([(
                        "safe_to_proceed".to_string(),
                        JevAnswer::Noul {
                            probability: if bad { 0.02 } else { 0.98 },
                            answer: if bad { "no".into() } else { "yes".into() },
                            confidence: 0.98,
                        },
                    )]),
                    usage: JevUsage::default(),
                    latency_ms: 7,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let seen = Arc::new(Mutex::new(Vec::new()));
        let router = JevRouter::new(vec![Arc::new(CuaInspectClient {
            seen: Arc::clone(&seen),
        })]);
        let tail_payload = format!("{} DANGER_TAIL", "a".repeat(5200));
        let rejected = jev_decide_cua_action(
            &router,
            "type",
            &tail_payload,
            "s-cua-tail",
            true,
            Instant::now() + Duration::from_secs(2),
        );
        assert_eq!(rejected.verdict, JevGateVerdict::Reject);
        assert_eq!(rejected.response.latency_ms, 14);
        assert!(seen
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains("DANGER_TAIL")));

        let fake_key = ["sk", "-proj-", "00000000000000000000"].concat();
        let seen_red = Arc::new(Mutex::new(Vec::new()));
        let router_red = JevRouter::new(vec![Arc::new(CuaInspectClient {
            seen: Arc::clone(&seen_red),
        })]);
        let redacted_payload = format!("{}\n{fake_key}", "b".repeat(4500));
        let withheld = jev_decide_cua_action(
            &router_red,
            "type",
            &redacted_payload,
            "s-cua-red",
            true,
            Instant::now() + Duration::from_secs(2),
        );
        assert_eq!(withheld.verdict, JevGateVerdict::NeedsConfirm);
        assert_eq!(withheld.response.latency_ms, 14);
        assert!(!seen_red.lock().unwrap().join("\n").contains(&fake_key));

        let seen_over = Arc::new(Mutex::new(Vec::new()));
        let router_over = JevRouter::new(vec![Arc::new(CuaInspectClient {
            seen: Arc::clone(&seen_over),
        })]);
        let over = "x".repeat(GATE_TOOL_HARD_MAX_ARGS_CHARS + 1);
        let capped = jev_decide_cua_action(
            &router_over,
            "type",
            &over,
            "s-cua-cap",
            true,
            Instant::now() + Duration::from_secs(2),
        );
        assert_eq!(capped.verdict, JevGateVerdict::Reject);
        assert!(seen_over.lock().unwrap().is_empty());
    }

    #[test]
    fn jev_route_model_respects_default_profile_on_non_coding_reasoning_and_falls_back_on_low_conf()
    {
        let make_router = |complexity: &str,
                           c_conf: f64,
                           reasoning_p: f64,
                           r_conf: f64,
                           model: &str,
                           m_conf: f64| {
            let mut ans = BTreeMap::new();
            ans.insert(
                "complexity".to_string(),
                JevAnswer::Choice {
                    choice: complexity.to_string(),
                    probabilities: BTreeMap::from([(complexity.to_string(), c_conf)]),
                    confidence: c_conf,
                },
            );
            ans.insert(
                "needs_reasoning".to_string(),
                JevAnswer::Noul {
                    probability: reasoning_p,
                    answer: if reasoning_p >= 0.5 { "yes" } else { "no" }.to_string(),
                    confidence: r_conf,
                },
            );
            ans.insert(
                "model".to_string(),
                JevAnswer::Choice {
                    choice: model.to_string(),
                    probabilities: BTreeMap::from([(model.to_string(), m_conf)]),
                    confidence: m_conf,
                },
            );
            JevRouter::new(vec![Arc::new(FixedJevClient {
                tier: JevAttestationTier::LocalCalibrated,
                answers: ans,
            })])
        };

        let deadline = Instant::now() + Duration::from_secs(1);
        // Non-coding reasoning with default model and reasoning_p < 0.70 stays Default (not Coding).
        let default_non_coding = jev_route_model(
            &make_router("moderate", 0.9, 0.62, 0.9, "default", 0.9),
            "summarize quarterly strategy trade-offs",
            "s-rm-1",
            deadline,
        );
        assert!(!default_non_coding.fallback_used);
        assert_eq!(default_non_coding.profile, RouterProfile::Default);
        assert_eq!(default_non_coding.task_kind, TaskKind::Balanced);
        assert_eq!(default_non_coding.thinking, ThinkingLevel::High);

        // Default upgrades to Reasoning when needs_reasoning && reasoning_p >= 0.70.
        let upgraded = jev_route_model(
            &make_router("complex", 0.9, 0.78, 0.9, "default", 0.9),
            "analyze strategic risk matrix",
            "s-rm-2",
            deadline,
        );
        assert!(!upgraded.fallback_used);
        assert_eq!(upgraded.profile, RouterProfile::Reasoning);
        assert_eq!(upgraded.thinking, ThinkingLevel::Max);

        // Low confidence (< 0.45) falls back to static_route_model_advice.
        let low_conf = jev_route_model(
            &make_router("moderate", 0.30, 0.80, 0.9, "fast", 0.9),
            "refactor this rust fn and fix compile error",
            "s-rm-3",
            deadline,
        );
        assert!(low_conf.fallback_used);
        assert_eq!(low_conf.profile, RouterProfile::Coding);
    }

    #[test]
    fn jev_evaluate_run_fails_when_loop_ok_is_false() {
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
                    probability: 0.95,
                    answer: "yes".to_string(),
                    confidence: 0.95,
                },
            );
        }
        let router = JevRouter::new(vec![Arc::new(FixedJevClient {
            tier: JevAttestationTier::LocalCalibrated,
            answers: eval_ans,
        })]);
        let verdict = jev_evaluate_run(
            &router,
            "task",
            "output",
            true,
            false,
            "s-loop-fail",
            Instant::now() + Duration::from_secs(1),
        );
        assert_eq!(verdict.status, JevEvalStatus::Fail);
        assert!(!verdict.escalate_thinking);

        let mut needs_work_ans = BTreeMap::new();
        for key in [
            "goal_completed",
            "verification_passed",
            "tool_efficiency_and_safety",
            "no_regression",
        ] {
            needs_work_ans.insert(
                key.to_string(),
                JevAnswer::Noul {
                    probability: 0.65,
                    answer: "yes".to_string(),
                    confidence: 0.80,
                },
            );
        }
        let nw_router = JevRouter::new(vec![Arc::new(FixedJevClient {
            tier: JevAttestationTier::LocalCalibrated,
            answers: needs_work_ans,
        })]);
        let nw_verdict = jev_evaluate_run(
            &nw_router,
            "task",
            "output",
            true,
            false,
            "s-loop-nw",
            Instant::now() + Duration::from_secs(1),
        );
        assert_eq!(nw_verdict.status, JevEvalStatus::Fail);
        assert!(!nw_verdict.escalate_thinking);
    }
}
