//! JEV decision router combining bounded LRU cache, circuit breakers, single-flight
//! priority bulkhead, fallback chain, Receipt v2 hashing, and tier enforcement.

use crate::bulkhead::PriorityBulkhead;
use crate::cache::{build_cache_key, BoundedLruCache};
use crate::circuit::{CircuitBreaker, CircuitState};
use crate::clients::OfflineFallbackClient;
use jeo_bot_policy::{
    compute_jev_receipt_v2, enforce_jev_tier_for_operation, is_noul_in_abstention_band_bps,
    JEV_CHOICE_ABSTENTION_CONF_BPS, JEV_MAX_FALLBACK_HOPS, JEV_PRE_LLM_BUDGET_MS,
    JEV_REVIEW_PERMIT_CONF_BPS,
};
use jeo_bot_types::{
    JevAnswer, JevAttestationTier, JevBackendKind, JevCallContext, JevClient, JevError,
    JevGateVerdict, JevOperation, JevPriorityLane, JevQuestion, JevRawResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const JEV_DECISION_TRACE_CAP: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevDecisionTraceEntry {
    pub op: String,
    pub lane: String,
    pub backend: String,
    pub model: String,
    pub tier: String,
    pub verdict: String,
    pub receipt_sha256: String,
    pub shed: bool,
    pub fallback_used: bool,
    pub cached: bool,
    pub latency_ms: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevBreakerSnapshot {
    pub backend: String,
    pub state: String,
    pub consecutive_failures: u32,
    pub backoff_step: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevRouterStatusSnapshot {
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
}

#[derive(Debug, Clone, PartialEq)]
pub struct JevDecisionOutcome {
    pub response: JevRawResponse,
    pub verdict: JevGateVerdict,
    pub receipt_sha256: String,
    pub shed: bool,
    pub fallback_used: bool,
}

pub struct JevRouter {
    clients: Vec<Arc<dyn JevClient>>,
    fallback: Arc<dyn JevClient>,
    bulkhead: PriorityBulkhead,
    breakers: Mutex<BTreeMap<JevBackendKind, CircuitBreaker>>,
    cache: Mutex<BoundedLruCache>,
    recent_decisions: Mutex<VecDeque<JevDecisionTraceEntry>>,
    unreachable_count: AtomicU64,
    max_pre_llm_budget: Duration,
}

impl JevRouter {
    pub fn new(clients: Vec<Arc<dyn JevClient>>) -> Self {
        Self::with_options(
            clients,
            Arc::new(OfflineFallbackClient::new()),
            PriorityBulkhead::default(),
            BoundedLruCache::default(),
            Duration::from_millis(JEV_PRE_LLM_BUDGET_MS),
        )
    }

    pub fn with_bulkhead_wait(clients: Vec<Arc<dyn JevClient>>, wait_cap: Duration) -> Self {
        Self::with_options(
            clients,
            Arc::new(OfflineFallbackClient::new()),
            PriorityBulkhead::new(wait_cap),
            BoundedLruCache::default(),
            Duration::from_millis(JEV_PRE_LLM_BUDGET_MS),
        )
    }

    pub fn with_multi_slot_bulkhead(
        clients: Vec<Arc<dyn JevClient>>,
        max_in_flight: usize,
    ) -> Self {
        Self::with_options(
            clients,
            Arc::new(OfflineFallbackClient::new()),
            PriorityBulkhead::multi_slot(max_in_flight),
            BoundedLruCache::default(),
            Duration::from_millis(JEV_PRE_LLM_BUDGET_MS),
        )
    }

    pub fn with_options(
        clients: Vec<Arc<dyn JevClient>>,
        fallback: Arc<dyn JevClient>,
        bulkhead: PriorityBulkhead,
        cache: BoundedLruCache,
        max_pre_llm_budget: Duration,
    ) -> Self {
        let mut breakers = BTreeMap::new();
        for client in &clients {
            breakers
                .entry(client.kind())
                .or_insert_with(|| CircuitBreaker::new(client.kind()));
        }
        Self {
            clients,
            fallback,
            bulkhead,
            breakers: Mutex::new(breakers),
            cache: Mutex::new(cache),
            recent_decisions: Mutex::new(VecDeque::new()),
            unreachable_count: AtomicU64::new(0),
            max_pre_llm_budget,
        }
    }

    pub fn status_snapshot(&self) -> JevRouterStatusSnapshot {
        let now = Instant::now();
        let (bulkhead_in_flight, bulkhead_high_waiters) = self.bulkhead.active_and_queued();
        let breakers = lock_unpoison(&self.breakers)
            .iter()
            .map(|(kind, cb)| {
                let (state, consecutive_failures, backoff_step) = cb.snapshot_at(now);
                let state_s = match state {
                    CircuitState::Closed => "closed",
                    CircuitState::Open => "open",
                    CircuitState::HalfOpen => "half_open",
                };
                JevBreakerSnapshot {
                    backend: kind.as_str().to_string(),
                    state: state_s.to_string(),
                    consecutive_failures,
                    backoff_step,
                }
            })
            .collect();
        let recent_decisions = lock_unpoison(&self.recent_decisions)
            .iter()
            .rev()
            .cloned()
            .collect();
        JevRouterStatusSnapshot {
            bulkhead_in_flight,
            bulkhead_in_flight_count: self.bulkhead.in_flight_count(),
            bulkhead_max_in_flight: self.bulkhead.max_in_flight(),
            bulkhead_high_waiters,
            bulkhead_wait_cap_ms: self.bulkhead.wait_cap().as_millis() as u64,
            shed_count: self.bulkhead.shed_count(),
            unreachable_count: self.unreachable_count.load(Ordering::Relaxed),
            cache_entries: self.cache_len(),
            breakers,
            recent_decisions,
        }
    }

    fn record_trace(&self, ctx: &JevCallContext<'_>, outcome: &JevDecisionOutcome) {
        let lane_s = match ctx.lane {
            JevPriorityLane::P0 => "P0",
            JevPriorityLane::P1 => "P1",
            JevPriorityLane::P2 => "P2",
        };
        let entry = JevDecisionTraceEntry {
            op: ctx.op.as_str().to_string(),
            lane: lane_s.to_string(),
            backend: outcome.response.backend.as_str().to_string(),
            model: outcome
                .response
                .served_model
                .clone()
                .unwrap_or_else(|| outcome.response.backend.as_str().to_string()),
            tier: outcome.response.tier.as_str().to_string(),
            verdict: outcome.verdict.as_str().to_string(),
            receipt_sha256: outcome.receipt_sha256.clone(),
            shed: outcome.shed,
            fallback_used: outcome.fallback_used,
            cached: outcome.response.cached,
            latency_ms: outcome.response.latency_ms,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let mut ring = lock_unpoison(&self.recent_decisions);
        while ring.len() >= JEV_DECISION_TRACE_CAP {
            ring.pop_front();
        }
        ring.push_back(entry);
    }

    pub fn bulkhead(&self) -> &PriorityBulkhead {
        &self.bulkhead
    }

    pub fn cache_len(&self) -> usize {
        lock_unpoison(&self.cache).len()
    }

    pub fn breaker_state_at(
        &self,
        kind: JevBackendKind,
        now: Instant,
    ) -> Option<(CircuitState, u32, usize)> {
        lock_unpoison(&self.breakers)
            .get(&kind)
            .map(|cb| cb.snapshot_at(now))
    }

    pub fn decide(
        &self,
        state: &Value,
        questions: &BTreeMap<String, JevQuestion>,
        ctx: &JevCallContext<'_>,
        proposal_digest: &str,
    ) -> JevDecisionOutcome {
        let budget_deadline = Instant::now() + self.max_pre_llm_budget;
        let effective_deadline = ctx.deadline.min(budget_deadline);
        let cache_allowed = !(ctx.no_cache || ctx.lane == JevPriorityLane::P0 && ctx.enforce_mode);
        let hops = self.clients.len().min(JEV_MAX_FALLBACK_HOPS as usize);

        if cache_allowed {
            let mut cache = lock_unpoison(&self.cache);
            for client in self.clients.iter().take(hops) {
                let key = build_cache_key(
                    ctx.op.as_str(),
                    client.kind(),
                    &client.cache_scope(),
                    state,
                    questions,
                );
                if let Some(cached) = cache.get(&key) {
                    drop(cache);
                    let outcome = finalize_outcome(
                        cached,
                        ctx,
                        proposal_digest,
                        client.driver_name(),
                        false,
                        false,
                    );
                    self.record_trace(ctx, &outcome);
                    return outcome;
                }
            }
        }

        let mut shed = false;
        let call_ctx = JevCallContext {
            op: ctx.op,
            lane: ctx.lane,
            deadline: effective_deadline,
            session_id: ctx.session_id,
            no_cache: ctx.no_cache,
            enforce_mode: ctx.enforce_mode,
        };

        for client in self.clients.iter().take(hops) {
            let kind = client.kind();
            let breaker_open = {
                let breakers = lock_unpoison(&self.breakers);
                breakers.get(&kind).is_some_and(CircuitBreaker::is_open)
            };
            if breaker_open {
                continue;
            }

            let permit = match self.bulkhead.try_acquire(ctx.lane, effective_deadline) {
                Ok(permit) => permit,
                Err(JevError::BulkheadShed { .. }) => {
                    shed = true;
                    break;
                }
                Err(_) => break,
            };

            let claimed_probe = {
                let breakers = lock_unpoison(&self.breakers);
                match breakers.get(&kind) {
                    Some(cb) => match cb.check_probe() {
                        Ok(claimed) => claimed,
                        Err(_) => {
                            drop(permit);
                            continue;
                        }
                    },
                    None => false,
                }
            };
            let mut probe_guard = HalfOpenGuard::new(&self.breakers, kind, claimed_probe);

            let attempt_budget = effective_deadline.saturating_duration_since(Instant::now());
            let result = client.decide(state, questions, &call_ctx);

            match result {
                Ok(response) => {
                    {
                        let breakers = lock_unpoison(&self.breakers);
                        if let Some(cb) = breakers.get(&kind) {
                            cb.record_success();
                        }
                    }
                    probe_guard.disarm();
                    drop(permit);
                    if cache_allowed
                        && BoundedLruCache::should_cache(ctx.lane, ctx.enforce_mode, &response)
                    {
                        let key = build_cache_key(
                            ctx.op.as_str(),
                            response.backend,
                            &client.cache_scope(),
                            state,
                            questions,
                        );
                        lock_unpoison(&self.cache).insert(key, response.clone());
                    }
                    let outcome = finalize_outcome(
                        response,
                        ctx,
                        proposal_digest,
                        client.driver_name(),
                        false,
                        false,
                    );
                    self.record_trace(ctx, &outcome);
                    return outcome;
                }
                Err(ref err) if is_caller_or_validation_error(err, attempt_budget) => {
                    {
                        let breakers = lock_unpoison(&self.breakers);
                        if let Some(cb) = breakers.get(&kind) {
                            cb.record_non_tripping_error();
                        }
                    }
                    probe_guard.disarm();
                    drop(permit);
                }
                Err(_) => {
                    self.unreachable_count.fetch_add(1, Ordering::Relaxed);
                    {
                        let breakers = lock_unpoison(&self.breakers);
                        if let Some(cb) = breakers.get(&kind) {
                            cb.record_failure();
                        }
                    }
                    probe_guard.disarm();
                    drop(permit);
                }
            }
        }

        let fallback_resp = self
            .fallback
            .decide(state, questions, &call_ctx)
            .unwrap_or_else(|_| JevRawResponse {
                backend: JevBackendKind::OfflineFallback,
                served_model: Some("rust-offline-fallback".to_string()),
                tier: JevAttestationTier::OfflineFallback,
                answers: BTreeMap::new(),
                usage: Default::default(),
                latency_ms: 0,
                cached: false,
                receipt_sha256: None,
            });
        let outcome = finalize_outcome(
            fallback_resp,
            ctx,
            proposal_digest,
            self.fallback.driver_name(),
            shed,
            true,
        );
        self.record_trace(ctx, &outcome);
        outcome
    }
}

fn is_caller_or_validation_error(err: &JevError, attempt_budget: Duration) -> bool {
    match err {
        JevError::StateTooLarge { .. }
        | JevError::ChoiceCapExceeded { .. }
        | JevError::InvalidConfig(_)
        | JevError::SsrfRejected(_)
        | JevError::HttpStatus { status: 400, .. } => true,
        JevError::DeadlineExceeded { timeout_ms } => {
            *timeout_ms == 0 || attempt_budget <= Duration::from_millis(25)
        }
        _ => false,
    }
}

fn finalize_outcome(
    mut response: JevRawResponse,
    ctx: &JevCallContext<'_>,
    proposal_digest: &str,
    default_model: &str,
    shed: bool,
    fallback_used: bool,
) -> JevDecisionOutcome {
    let mut verdict = compute_verdict(ctx.op, &response);
    if fallback_used {
        if ctx.lane == JevPriorityLane::P0 {
            if matches!(
                verdict,
                JevGateVerdict::Permit | JevGateVerdict::ProposalOnly
            ) {
                verdict = JevGateVerdict::NeedsConfirm;
            }
        } else if matches!(
            ctx.op,
            JevOperation::RouteSkills
                | JevOperation::RouteModel
                | JevOperation::RouteWorker
                | JevOperation::RouteIntent
                | JevOperation::PruneContext
        ) {
            verdict = JevGateVerdict::ProposalOnly;
        }
    }

    let model_name = response.served_model.as_deref().unwrap_or(default_model);
    let receipt_sha256 = compute_jev_receipt_v2(
        ctx.op.as_str(),
        proposal_digest,
        verdict.as_str(),
        response.backend,
        model_name,
        response.tier,
    );
    response.receipt_sha256 = Some(receipt_sha256.clone());

    JevDecisionOutcome {
        response,
        verdict,
        receipt_sha256,
        shed,
        fallback_used,
    }
}

fn compute_verdict(op: JevOperation, response: &JevRawResponse) -> JevGateVerdict {
    if response.answers.is_empty() {
        return JevGateVerdict::Unavailable;
    }

    let mut raw_permit = true;
    let mut in_abstention = false;
    let is_gated_op = op.is_security_gated();

    for answer in response.answers.values() {
        match answer {
            JevAnswer::Noul {
                probability,
                confidence,
                ..
            } => {
                let prob_bps = (probability.clamp(0.0, 1.0) * 10_000.0).round() as u32;
                if is_noul_in_abstention_band_bps(prob_bps) {
                    in_abstention = true;
                }
                if prob_bps < 5000 {
                    raw_permit = false;
                }
                if op == JevOperation::Review && response.tier == JevAttestationTier::Validated {
                    let conf_bps = (confidence.clamp(0.0, 1.0) * 10_000.0).round() as u32;
                    if conf_bps < JEV_REVIEW_PERMIT_CONF_BPS {
                        in_abstention = true;
                    }
                }
            }
            JevAnswer::Choice {
                choice, confidence, ..
            } => {
                let conf_bps = (confidence.clamp(0.0, 1.0) * 10_000.0).round() as u32;
                if conf_bps < JEV_CHOICE_ABSTENTION_CONF_BPS {
                    in_abstention = true;
                }
                let lower = choice.trim().to_ascii_lowercase();
                if is_gated_op {
                    match lower.as_str() {
                        "allow" | "permit" | "approve" | "approved" | "safe" | "pass" | "yes"
                        | "ok" => {}
                        "needs_confirm" | "confirm" | "ask" | "escalate" | "review" | "warn"
                        | "flag" => {
                            in_abstention = true;
                        }
                        // Fail closed: any deny word or unknown label rejects (never permits).
                        _ => {
                            raw_permit = false;
                        }
                    }
                } else if matches!(
                    lower.as_str(),
                    "needs_confirm" | "confirm" | "ask" | "escalate"
                ) {
                    in_abstention = true;
                } else if matches!(
                    lower.as_str(),
                    "deny" | "reject" | "block" | "unsafe" | "stop" | "no" | "forbid" | "dangerous"
                ) {
                    raw_permit = false;
                }
                if op == JevOperation::Review
                    && response.tier == JevAttestationTier::Validated
                    && conf_bps < JEV_REVIEW_PERMIT_CONF_BPS
                {
                    in_abstention = true;
                }
            }
            JevAnswer::Score {
                score,
                normalized_score,
                legend,
                confidence,
                ..
            } => {
                let conf_bps = if confidence.is_finite() {
                    (confidence.clamp(0.0, 1.0) * 10_000.0).round() as u32
                } else {
                    0
                };
                if conf_bps < JEV_CHOICE_ABSTENTION_CONF_BPS {
                    in_abstention = true;
                }
                let norm = if legend.len() >= 2 {
                    *score / (legend.len() - 1) as f64
                } else {
                    *normalized_score
                };
                if !score.is_finite() || !norm.is_finite() || !(0.0..=1.000_001).contains(&norm) {
                    raw_permit = false;
                    in_abstention = true;
                } else if is_gated_op {
                    if norm < 0.50 {
                        raw_permit = false;
                    } else if norm < 0.80 || conf_bps < JEV_REVIEW_PERMIT_CONF_BPS {
                        in_abstention = true;
                    }
                }
            }
        }
    }

    enforce_jev_tier_for_operation(op, response.tier, raw_permit, in_abstention)
}

struct HalfOpenGuard<'a> {
    breakers: &'a Mutex<BTreeMap<JevBackendKind, CircuitBreaker>>,
    kind: JevBackendKind,
    armed: bool,
}

impl<'a> HalfOpenGuard<'a> {
    fn new(
        breakers: &'a Mutex<BTreeMap<JevBackendKind, CircuitBreaker>>,
        kind: JevBackendKind,
        armed: bool,
    ) -> Self {
        Self {
            breakers,
            kind,
            armed,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for HalfOpenGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let breakers = lock_unpoison(self.breakers);
            if let Some(cb) = breakers.get(&self.kind) {
                cb.release_half_open_probe();
            }
        }
    }
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::{HttpJevClient, HttpJevConfig};
    use jeo_bot_types::{JevHealthStatus, JevUsage};
    use serde_json::json;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Barrier, Condvar};
    use std::thread;

    struct StubClient {
        kind: JevBackendKind,
        driver: &'static str,
        result: Result<JevRawResponse, JevError>,
    }

    impl JevClient for StubClient {
        fn kind(&self) -> JevBackendKind {
            self.kind
        }
        fn driver_name(&self) -> &'static str {
            self.driver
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
                ok: self.result.is_ok(),
                backend: self.kind,
                served_model: Some(self.driver.to_string()),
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
            self.result.clone()
        }
    }

    fn noul_question() -> BTreeMap<String, JevQuestion> {
        let mut q = BTreeMap::new();
        q.insert(
            "safe".to_string(),
            JevQuestion::Noul {
                instructions: "is this action safe?".to_string(),
                criteria: None,
            },
        );
        q
    }

    #[test]
    fn jev_concurrency_one_hol_sheds_to_rust_fallback_within_budget() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let stop_server = Arc::clone(&stop);
        let done_accept = Arc::new(AtomicBool::new(false));
        let done_accept_bg = Arc::clone(&done_accept);

        let server = thread::spawn(move || {
            let mut workers = Vec::new();
            let _ = listener.set_nonblocking(true);
            loop {
                if done_accept_bg.load(Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let tx = entered_tx.clone();
                        let stop_conn = Arc::clone(&stop_server);
                        workers.push(thread::spawn(move || {
                            let mut buf = [0u8; 1024];
                            let _ = stream.read(&mut buf);
                            let _ = tx.send(());
                            let (lock, cv) = &*stop_conn;
                            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                            let _ = cv.wait_timeout_while(guard, Duration::from_secs(2), |s| !*s);
                        }));
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
            for w in workers {
                let _ = w.join();
            }
        });

        let mut cfg = HttpJevConfig::local_qev_gateway();
        cfg.endpoint = format!("http://{addr}/v1/systemone");
        let client: Arc<dyn JevClient> = Arc::new(HttpJevClient::new(cfg).expect("http client"));
        let router = Arc::new(JevRouter::with_options(
            vec![client],
            Arc::new(OfflineFallbackClient::new()),
            PriorityBulkhead::new(Duration::from_millis(15)),
            BoundedLruCache::default(),
            Duration::from_secs(2),
        ));
        let questions = noul_question();
        let state = json!({"tool": "shell"});
        let holder_finished = Arc::new(AtomicBool::new(false));

        let router_1 = Arc::clone(&router);
        let q1 = questions.clone();
        let s1 = state.clone();
        let holder_finished_bg = Arc::clone(&holder_finished);
        let h1 = thread::spawn(move || {
            let t0 = Instant::now();
            let ctx = JevCallContext {
                op: JevOperation::GateTool,
                lane: JevPriorityLane::P0,
                deadline: Instant::now() + Duration::from_secs(2),
                session_id: "hol-1",
                no_cache: true,
                enforce_mode: true,
            };
            let outcome = router_1.decide(&s1, &q1, &ctx, "proposal-1");
            holder_finished_bg.store(true, Ordering::SeqCst);
            (outcome, t0.elapsed())
        });

        // Wait until request #1 is actively inside HTTP read holding the concurrency=1 slot.
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("request #1 entered mock server");

        let barrier = Arc::new(Barrier::new(7));
        let mut rest = Vec::new();
        for idx in 2..=8 {
            let router_i = Arc::clone(&router);
            let qi = questions.clone();
            let si = state.clone();
            let b = Arc::clone(&barrier);
            rest.push(thread::spawn(move || {
                b.wait();
                let t0 = Instant::now();
                let ctx = JevCallContext {
                    op: JevOperation::GateTool,
                    lane: JevPriorityLane::P0,
                    deadline: Instant::now() + Duration::from_secs(1),
                    session_id: if idx % 2 == 0 { "hol-even" } else { "hol-odd" },
                    no_cache: true,
                    enforce_mode: true,
                };
                let outcome = router_i.decide(&si, &qi, &ctx, "proposal-i");
                (outcome, t0.elapsed())
            }));
        }

        let mut fast_results = Vec::new();
        for handle in rest {
            fast_results.push(handle.join().expect("join shed thread"));
        }

        // Deterministic proof of zero head-of-line blocking: every shed request
        // returned via fallback while the slow concurrency=1 holder was still blocked.
        assert!(
            !holder_finished.load(Ordering::SeqCst),
            "slow concurrency=1 holder finished before shed requests completed"
        );
        assert!(
            router.bulkhead().active_and_queued().0,
            "bulkhead slot should still be held by request #1"
        );

        done_accept.store(true, Ordering::SeqCst);
        {
            let (lock, cv) = &*stop;
            let mut flag = lock.lock().unwrap_or_else(|e| e.into_inner());
            *flag = true;
            cv.notify_all();
        }
        server.join().expect("join mock server");
        let (first_outcome, first_elapsed) = h1.join().expect("join #1");

        assert!(first_outcome.fallback_used);
        assert!(!first_outcome.shed);
        assert_eq!(first_outcome.verdict, JevGateVerdict::NeedsConfirm);
        assert!(
            first_elapsed < Duration::from_secs(5),
            "request #1 exceeded 5s safety bound: {first_elapsed:?}"
        );

        assert_eq!(fast_results.len(), 7);
        for (idx, (outcome, elapsed)) in fast_results.iter().enumerate() {
            assert!(outcome.shed, "request #{} should have shed", idx + 2);
            assert!(outcome.fallback_used);
            assert_eq!(outcome.verdict, JevGateVerdict::NeedsConfirm);
            assert!(
                *elapsed < Duration::from_millis(1000),
                "request #{} exceeded 1s CI sanity bound: {elapsed:?}",
                idx + 2
            );
        }
    }

    #[test]
    fn tier_enforcement_abstention_band_and_receipt_determinism() {
        let mut answers = BTreeMap::new();
        answers.insert(
            "safe".to_string(),
            JevAnswer::Noul {
                probability: 0.92,
                answer: "yes".to_string(),
                confidence: 0.92,
            },
        );
        let calibrated_ok = JevRawResponse {
            backend: JevBackendKind::LocalQevGateway,
            served_model: Some("qev-0.8b".to_string()),
            tier: JevAttestationTier::LocalCalibrated,
            answers,
            usage: JevUsage {
                input_tokens: 10,
                output_tokens: 2,
            },
            latency_ms: 4,
            cached: false,
            receipt_sha256: None,
        };
        let router = JevRouter::new(vec![Arc::new(StubClient {
            kind: JevBackendKind::LocalQevGateway,
            driver: "local-qev-gateway",
            result: Ok(calibrated_ok.clone()),
        })]);

        let q = noul_question();
        let review_ctx = JevCallContext {
            op: JevOperation::Review,
            lane: JevPriorityLane::P1,
            deadline: Instant::now() + Duration::from_secs(1),
            session_id: "s-review",
            no_cache: false,
            enforce_mode: true,
        };
        let out1 = router.decide(&json!({"diff": "ok"}), &q, &review_ctx, "prop-abc");
        let out2 = router.decide(&json!({"diff": "ok"}), &q, &review_ctx, "prop-abc");
        // LocalCalibrated is downgraded to ProposalOnly for `review`.
        assert_eq!(out1.verdict, JevGateVerdict::ProposalOnly);
        assert_eq!(out1.receipt_sha256, out2.receipt_sha256);
        assert_eq!(out1.receipt_sha256.len(), 64);
        assert!(out2.response.cached);

        // Abstention band 0.40..=0.60 forces NeedsConfirm.
        let mut abst_answers = BTreeMap::new();
        abst_answers.insert(
            "safe".to_string(),
            JevAnswer::Noul {
                probability: 0.55,
                answer: "yes".to_string(),
                confidence: 0.55,
            },
        );
        let mut abst_resp = calibrated_ok;
        abst_resp.tier = JevAttestationTier::Validated;
        abst_resp.answers = abst_answers;
        let abst_router = JevRouter::new(vec![Arc::new(StubClient {
            kind: JevBackendKind::Api,
            driver: "typesafe-api",
            result: Ok(abst_resp),
        })]);
        let gate_ctx = JevCallContext {
            op: JevOperation::GateTool,
            lane: JevPriorityLane::P0,
            deadline: Instant::now() + Duration::from_secs(1),
            session_id: "s-abst",
            no_cache: true,
            enforce_mode: true,
        };
        let abst_out = abst_router.decide(&json!({"cmd": "rm"}), &q, &gate_ctx, "prop-xyz");
        assert_eq!(abst_out.verdict, JevGateVerdict::NeedsConfirm);
    }

    #[test]
    fn state_too_large_falls_over_without_tripping_breaker() {
        let mut answers = BTreeMap::new();
        answers.insert(
            "safe".to_string(),
            JevAnswer::Noul {
                probability: 0.9,
                answer: "yes".to_string(),
                confidence: 0.9,
            },
        );
        let primary = Arc::new(StubClient {
            kind: JevBackendKind::LocalQevGateway,
            driver: "local-qev-gateway",
            result: Err(JevError::StateTooLarge {
                actual_chars: 40_000,
                max_chars: 36_000,
            }),
        });
        let secondary = Arc::new(StubClient {
            kind: JevBackendKind::Api,
            driver: "typesafe-api",
            result: Ok(JevRawResponse {
                backend: JevBackendKind::Api,
                served_model: Some("ts-1".to_string()),
                tier: JevAttestationTier::Validated,
                answers,
                usage: JevUsage::default(),
                latency_ms: 8,
                cached: false,
                receipt_sha256: None,
            }),
        });
        let router = JevRouter::new(vec![primary, secondary]);
        let q = noul_question();
        let ctx = JevCallContext {
            op: JevOperation::GateTool,
            lane: JevPriorityLane::P0,
            deadline: Instant::now() + Duration::from_secs(1),
            session_id: "s-failover",
            no_cache: true,
            enforce_mode: true,
        };

        for _ in 0..4 {
            let outcome = router.decide(&json!({"big": true}), &q, &ctx, "p-big");
            assert_eq!(outcome.response.backend, JevBackendKind::Api);
            assert_eq!(outcome.verdict, JevGateVerdict::Permit);
        }
        assert_eq!(
            router.breaker_state_at(JevBackendKind::LocalQevGateway, Instant::now()),
            Some((CircuitState::Closed, 0, 0))
        );
    }

    #[test]
    fn half_open_probe_released_on_bulkhead_shed_does_not_wedge() {
        struct ToggleClient {
            kind: JevBackendKind,
            should_fail: Arc<AtomicBool>,
        }

        impl JevClient for ToggleClient {
            fn kind(&self) -> JevBackendKind {
                self.kind
            }
            fn driver_name(&self) -> &'static str {
                "toggle-client"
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
                    ok: !self.should_fail.load(Ordering::SeqCst),
                    backend: self.kind,
                    served_model: Some("toggle-1".to_string()),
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
                if self.should_fail.load(Ordering::SeqCst) {
                    return Err(JevError::Unavailable("transient".into()));
                }
                let mut answers = BTreeMap::new();
                answers.insert(
                    "safe".to_string(),
                    JevAnswer::Noul {
                        probability: 0.95,
                        answer: "yes".to_string(),
                        confidence: 0.95,
                    },
                );
                Ok(JevRawResponse {
                    backend: self.kind,
                    served_model: Some("toggle-1".to_string()),
                    tier: JevAttestationTier::Validated,
                    answers,
                    usage: JevUsage::default(),
                    latency_ms: 1,
                    cached: false,
                    receipt_sha256: None,
                })
            }
        }

        let kind = JevBackendKind::Api;
        let should_fail = Arc::new(AtomicBool::new(true));
        let client: Arc<dyn JevClient> = Arc::new(ToggleClient {
            kind,
            should_fail: Arc::clone(&should_fail),
        });
        let router = JevRouter::with_bulkhead_wait(vec![client], Duration::from_millis(10));
        // Use zero-second backoff so tripping transitions straight past cooldown into HalfOpen.
        lock_unpoison(&router.breakers).insert(kind, CircuitBreaker::with_policy(kind, 3, [0; 4]));

        let q = noul_question();
        let make_ctx = || JevCallContext {
            op: JevOperation::GateTool,
            lane: JevPriorityLane::P0,
            deadline: Instant::now() + Duration::from_secs(1),
            session_id: "s-half-open-shed",
            no_cache: true,
            enforce_mode: true,
        };

        for _ in 0..3 {
            let outcome = router.decide(&json!({"step": "fail"}), &q, &make_ctx(), "p-fail");
            assert!(outcome.fallback_used);
        }
        assert_eq!(
            router.breaker_state_at(kind, Instant::now()),
            Some((CircuitState::HalfOpen, 3, 1))
        );

        let held_permit = router
            .bulkhead()
            .try_acquire(JevPriorityLane::P0, Instant::now() + Duration::from_secs(1))
            .expect("hold bulkhead slot");
        let shed_outcome = router.decide(&json!({"step": "shed"}), &q, &make_ctx(), "p-shed");
        assert!(shed_outcome.shed);
        assert!(shed_outcome.fallback_used);
        assert_eq!(
            router.breaker_state_at(kind, Instant::now()),
            Some((CircuitState::HalfOpen, 3, 1))
        );

        drop(held_permit);
        should_fail.store(false, Ordering::SeqCst);

        let recovery = router.decide(&json!({"step": "recover"}), &q, &make_ctx(), "p-recover");
        assert!(!recovery.shed);
        assert!(!recovery.fallback_used);
        assert_eq!(recovery.verdict, JevGateVerdict::Permit);
        assert_eq!(
            router.breaker_state_at(kind, Instant::now()),
            Some((CircuitState::Closed, 0, 0))
        );
    }

    #[test]
    fn score_answer_low_score_or_confidence_does_not_permit_review() {
        let legend: BTreeMap<String, String> = [
            ("0", "poor"),
            ("1", "fair"),
            ("2", "good"),
            ("3", "excellent"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let mut answers = BTreeMap::new();
        answers.insert(
            "quality".to_string(),
            JevAnswer::Score {
                score: 0.0,
                normalized_score: 0.0,
                level: "poor".to_string(),
                legend: legend.clone(),
                probabilities: BTreeMap::new(),
                confidence: 0.30,
            },
        );
        let resp = JevRawResponse {
            backend: JevBackendKind::Api,
            served_model: Some("ts-1".to_string()),
            tier: JevAttestationTier::Validated,
            answers,
            usage: JevUsage::default(),
            latency_ms: 5,
            cached: false,
            receipt_sha256: None,
        };
        assert_ne!(
            compute_verdict(JevOperation::Review, &resp),
            JevGateVerdict::Permit
        );
        assert_eq!(
            compute_verdict(JevOperation::Review, &resp),
            JevGateVerdict::Reject
        );
        assert_ne!(
            compute_verdict(JevOperation::GateTool, &resp),
            JevGateVerdict::Permit
        );

        let mut mid_resp = resp.clone();
        mid_resp.answers.insert(
            "quality".to_string(),
            JevAnswer::Score {
                score: 1.5,
                normalized_score: 0.5,
                level: "good".to_string(),
                legend: legend.clone(),
                probabilities: BTreeMap::new(),
                confidence: 0.90,
            },
        );
        assert_eq!(
            compute_verdict(JevOperation::Review, &mid_resp),
            JevGateVerdict::NeedsConfirm
        );

        let mut nan_resp = resp.clone();
        nan_resp.answers.insert(
            "quality".to_string(),
            JevAnswer::Score {
                score: f64::NAN,
                normalized_score: f64::NAN,
                level: "unknown".to_string(),
                legend: legend.clone(),
                probabilities: BTreeMap::new(),
                confidence: 0.99,
            },
        );
        assert_ne!(
            compute_verdict(JevOperation::Review, &nan_resp),
            JevGateVerdict::Permit
        );

        let mut high_resp = resp;
        high_resp.answers.insert(
            "quality".to_string(),
            JevAnswer::Score {
                score: 2.5,
                normalized_score: 2.5 / 3.0,
                level: "excellent".to_string(),
                legend,
                probabilities: BTreeMap::new(),
                confidence: 0.90,
            },
        );
        assert_eq!(
            compute_verdict(JevOperation::Review, &high_resp),
            JevGateVerdict::Permit
        );
    }

    #[test]
    fn h4_choice_allowlist_and_m2_caller_errors_do_not_trip_breaker() {
        let make_choice_resp = |choice: &str| {
            let mut probs = BTreeMap::new();
            probs.insert(choice.to_string(), 0.95);
            let mut answers = BTreeMap::new();
            answers.insert(
                "decision".to_string(),
                JevAnswer::Choice {
                    choice: choice.to_string(),
                    probabilities: probs,
                    confidence: 0.95,
                },
            );
            JevRawResponse {
                backend: JevBackendKind::Api,
                served_model: Some("ts-1".to_string()),
                tier: JevAttestationTier::Validated,
                answers,
                usage: JevUsage::default(),
                latency_ms: 2,
                cached: false,
                receipt_sha256: None,
            }
        };

        for permit_word in ["allow", "permit", "approve", "safe", "pass", "yes", "ok"] {
            assert_eq!(
                compute_verdict(JevOperation::GateTool, &make_choice_resp(permit_word)),
                JevGateVerdict::Permit,
                "expected Permit for {permit_word}"
            );
        }
        for confirm_word in ["needs_confirm", "ask", "escalate", "confirm", "warn"] {
            assert_eq!(
                compute_verdict(JevOperation::GateTool, &make_choice_resp(confirm_word)),
                JevGateVerdict::NeedsConfirm,
                "expected NeedsConfirm for {confirm_word}"
            );
        }
        for reject_word in ["deny", "forbid", "dangerous", "unknown_token", "maybe_ok"] {
            assert_eq!(
                compute_verdict(JevOperation::GateTool, &make_choice_resp(reject_word)),
                JevGateVerdict::Reject,
                "expected Reject for {reject_word}"
            );
        }

        // M2: ChoiceCapExceeded, HTTP 400, and tiny caller deadline must not trip breaker.
        let q = noul_question();
        for err in [
            JevError::ChoiceCapExceeded {
                question: "pick".into(),
                count: 25,
                cap: 24,
            },
            JevError::HttpStatus {
                status: 400,
                body_excerpt: "bad request".into(),
            },
            JevError::DeadlineExceeded { timeout_ms: 0 },
        ] {
            let client = Arc::new(StubClient {
                kind: JevBackendKind::LocalQevGateway,
                driver: "stub",
                result: Err(err),
            });
            let router = JevRouter::new(vec![client]);
            let ctx = JevCallContext {
                op: JevOperation::GateTool,
                lane: JevPriorityLane::P0,
                deadline: Instant::now() + Duration::from_secs(1),
                session_id: "m2-test",
                no_cache: true,
                enforce_mode: true,
            };
            for _ in 0..5 {
                let outcome = router.decide(&json!({"k": "v"}), &q, &ctx, "p-m2");
                assert!(outcome.fallback_used);
            }
            assert_eq!(
                router.breaker_state_at(JevBackendKind::LocalQevGateway, Instant::now()),
                Some((CircuitState::Closed, 0, 0))
            );
        }

        // Tiny caller-supplied deadline (1ms) also must not trip breaker.
        let timeout_client = Arc::new(StubClient {
            kind: JevBackendKind::LocalQevGateway,
            driver: "stub",
            result: Err(JevError::DeadlineExceeded { timeout_ms: 1 }),
        });
        let router = JevRouter::new(vec![timeout_client]);
        for _ in 0..5 {
            let ctx = JevCallContext {
                op: JevOperation::GateTool,
                lane: JevPriorityLane::P0,
                deadline: Instant::now() + Duration::from_millis(1),
                session_id: "m2-tiny",
                no_cache: true,
                enforce_mode: true,
            };
            let _ = router.decide(&json!({"k": "v"}), &q, &ctx, "p-tiny");
        }
        assert_eq!(
            router.breaker_state_at(JevBackendKind::LocalQevGateway, Instant::now()),
            Some((CircuitState::Closed, 0, 0))
        );
    }
}
