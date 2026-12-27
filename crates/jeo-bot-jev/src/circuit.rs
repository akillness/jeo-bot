//! Per-backend circuit breaker with escalating backoff and half-open single-probe recovery.

use jeo_bot_policy::{JEV_CIRCUIT_BACKOFF_SECS, JEV_CIRCUIT_BREAKER_THRESHOLD};
use jeo_bot_types::{JevBackendKind, JevError};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug, Default)]
struct BreakerState {
    consecutive_failures: u32,
    backoff_step: usize,
    open_until: Option<Instant>,
    half_open_in_flight: bool,
}

#[derive(Debug)]
pub struct CircuitBreaker {
    backend: JevBackendKind,
    threshold: u32,
    backoff_secs: [u64; 4],
    state: Mutex<BreakerState>,
}

impl CircuitBreaker {
    pub fn new(backend: JevBackendKind) -> Self {
        Self::with_policy(
            backend,
            JEV_CIRCUIT_BREAKER_THRESHOLD,
            JEV_CIRCUIT_BACKOFF_SECS,
        )
    }

    pub fn with_policy(backend: JevBackendKind, threshold: u32, backoff_secs: [u64; 4]) -> Self {
        Self {
            backend,
            threshold: threshold.max(1),
            backoff_secs,
            state: Mutex::new(BreakerState::default()),
        }
    }

    pub fn backend(&self) -> JevBackendKind {
        self.backend
    }

    pub fn is_open(&self) -> bool {
        self.is_open_at(Instant::now())
    }

    pub fn is_open_at(&self, now: Instant) -> bool {
        let state = lock_unpoison(&self.state);
        match state.open_until {
            None => false,
            Some(until) if now < until => true,
            Some(_) => state.half_open_in_flight,
        }
    }

    pub fn check(&self) -> Result<(), JevError> {
        self.check_at(Instant::now())
    }

    pub fn check_at(&self, now: Instant) -> Result<(), JevError> {
        self.check_at_probe(now).map(|_| ())
    }

    /// Checks whether a call may proceed and returns `Ok(true)` if this caller
    /// claimed the half-open probe slot (which must be released or resolved).
    pub fn check_probe(&self) -> Result<bool, JevError> {
        self.check_at_probe(Instant::now())
    }

    fn check_at_probe(&self, now: Instant) -> Result<bool, JevError> {
        let mut state = lock_unpoison(&self.state);
        match state.open_until {
            None => Ok(false),
            Some(until) if now < until => {
                let remaining = until.duration_since(now);
                let retry_after_secs = remaining
                    .as_secs()
                    .saturating_add(u64::from(remaining.subsec_nanos() > 0))
                    .max(1);
                Err(JevError::CircuitOpen {
                    backend: self.backend,
                    retry_after_secs,
                })
            }
            Some(_) => {
                if state.half_open_in_flight {
                    return Err(JevError::CircuitOpen {
                        backend: self.backend,
                        retry_after_secs: 1,
                    });
                }
                state.half_open_in_flight = true;
                Ok(true)
            }
        }
    }

    /// Releases an acquired half-open probe slot without changing `open_until` or
    /// failure counters, allowing the next eligible caller to probe.
    pub fn release_half_open_probe(&self) {
        let mut state = lock_unpoison(&self.state);
        if state.open_until.is_some() {
            state.half_open_in_flight = false;
        }
    }

    pub fn record_success(&self) {
        let mut state = lock_unpoison(&self.state);
        state.consecutive_failures = 0;
        state.backoff_step = 0;
        state.open_until = None;
        state.half_open_in_flight = false;
    }

    pub fn record_failure(&self) {
        self.record_failure_at(Instant::now());
    }

    pub fn record_failure_at(&self, now: Instant) {
        let mut state = lock_unpoison(&self.state);
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        if state.half_open_in_flight || state.consecutive_failures >= self.threshold {
            let idx = state.backoff_step.min(self.backoff_secs.len() - 1);
            let secs = self.backoff_secs[idx];
            state.open_until = Some(now + Duration::from_secs(secs));
            state.half_open_in_flight = false;
            state.backoff_step = (state.backoff_step + 1).min(self.backoff_secs.len() - 1);
        }
    }

    /// Caller/validation errors (HTTP 400, state-too-large, choice cap, invalid config,
    /// SSRF rejection, or tiny caller-supplied deadline) are never backend outages:
    /// release any claimed half-open probe without incrementing `consecutive_failures`
    /// or tripping the breaker.
    pub fn record_non_tripping_error(&self) {
        let mut state = lock_unpoison(&self.state);
        if state.half_open_in_flight {
            state.half_open_in_flight = false;
        }
    }

    /// HTTP 400 / pre-I/O state-too-large errors are caller-budget issues, never backend outages:
    /// they must not increment `consecutive_failures` or trip the breaker.
    pub fn record_state_too_large(&self) {
        self.record_non_tripping_error();
    }

    pub fn snapshot_at(&self, now: Instant) -> (CircuitState, u32, usize) {
        let state = lock_unpoison(&self.state);
        let status = match state.open_until {
            None => CircuitState::Closed,
            Some(until) if now < until => CircuitState::Open,
            Some(_) => CircuitState::HalfOpen,
        };
        (status, state.consecutive_failures, state.backoff_step)
    }
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trips_after_threshold_and_escalates_backoff_30_60_120_300() {
        let cb = CircuitBreaker::new(JevBackendKind::LocalQevGateway);
        let t0 = Instant::now();

        cb.record_failure_at(t0);
        cb.record_failure_at(t0);
        assert!(cb.check_at(t0).is_ok());
        assert_eq!(cb.snapshot_at(t0).0, CircuitState::Closed);

        // 3rd failure opens with 30s backoff.
        cb.record_failure_at(t0);
        assert_eq!(
            cb.check_at(t0),
            Err(JevError::CircuitOpen {
                backend: JevBackendKind::LocalQevGateway,
                retry_after_secs: 30,
            })
        );

        // Probe at +30s fails -> 60s backoff.
        let t1 = t0 + Duration::from_secs(30);
        assert!(cb.check_at(t1).is_ok());
        cb.record_failure_at(t1);
        assert_eq!(
            cb.check_at(t1),
            Err(JevError::CircuitOpen {
                backend: JevBackendKind::LocalQevGateway,
                retry_after_secs: 60,
            })
        );

        // Probe at +60s fails -> 120s backoff.
        let t2 = t1 + Duration::from_secs(60);
        assert!(cb.check_at(t2).is_ok());
        cb.record_failure_at(t2);
        assert_eq!(
            cb.check_at(t2),
            Err(JevError::CircuitOpen {
                backend: JevBackendKind::LocalQevGateway,
                retry_after_secs: 120,
            })
        );

        // Probe at +120s fails -> 300s backoff.
        let t3 = t2 + Duration::from_secs(120);
        assert!(cb.check_at(t3).is_ok());
        cb.record_failure_at(t3);
        assert_eq!(
            cb.check_at(t3),
            Err(JevError::CircuitOpen {
                backend: JevBackendKind::LocalQevGateway,
                retry_after_secs: 300,
            })
        );

        // Probe at +300s fails -> capped at 300s.
        let t4 = t3 + Duration::from_secs(300);
        assert!(cb.check_at(t4).is_ok());
        cb.record_failure_at(t4);
        assert_eq!(
            cb.check_at(t4),
            Err(JevError::CircuitOpen {
                backend: JevBackendKind::LocalQevGateway,
                retry_after_secs: 300,
            })
        );
    }

    #[test]
    fn state_too_large_does_not_increment_or_trip_breaker() {
        let cb = CircuitBreaker::new(JevBackendKind::Api);
        let t0 = Instant::now();

        for _ in 0..10 {
            cb.record_state_too_large();
        }
        assert_eq!(cb.snapshot_at(t0), (CircuitState::Closed, 0, 0));
        assert!(cb.check_at(t0).is_ok());

        // Also releases half-open slot without tripping or incrementing count.
        cb.record_failure_at(t0);
        cb.record_failure_at(t0);
        cb.record_failure_at(t0);
        let t1 = t0 + Duration::from_secs(30);
        assert!(cb.check_at(t1).is_ok());
        cb.record_state_too_large();
        assert_eq!(cb.snapshot_at(t1), (CircuitState::HalfOpen, 3, 1));
        assert!(cb.check_at(t1).is_ok());
    }

    #[test]
    fn half_open_allows_single_probe_and_closes_on_success() {
        let cb = CircuitBreaker::new(JevBackendKind::LocalDirectLlama);
        let t0 = Instant::now();

        for _ in 0..3 {
            cb.record_failure_at(t0);
        }
        let t1 = t0 + Duration::from_secs(30);
        assert!(cb.check_at(t1).is_ok());
        assert!(matches!(
            cb.check_at(t1),
            Err(JevError::CircuitOpen {
                backend: JevBackendKind::LocalDirectLlama,
                ..
            })
        ));

        cb.record_success();
        assert_eq!(cb.snapshot_at(t1), (CircuitState::Closed, 0, 0));
        assert!(cb.check_at(t1).is_ok());
    }

    #[test]
    fn release_half_open_probe_preserves_open_until_and_allows_retry() {
        let cb = CircuitBreaker::new(JevBackendKind::LocalQevGateway);
        let t0 = Instant::now();

        cb.release_half_open_probe();
        assert_eq!(cb.snapshot_at(t0), (CircuitState::Closed, 0, 0));

        for _ in 0..3 {
            cb.record_failure_at(t0);
        }
        assert!(cb.is_open_at(t0));
        cb.release_half_open_probe();
        assert!(cb.is_open_at(t0));

        let t1 = t0 + Duration::from_secs(30);
        assert!(!cb.is_open_at(t1));
        assert_eq!(cb.check_at_probe(t1), Ok(true));
        assert!(cb.is_open_at(t1));

        cb.release_half_open_probe();
        assert!(!cb.is_open_at(t1));
        assert_eq!(cb.snapshot_at(t1), (CircuitState::HalfOpen, 3, 1));
        assert_eq!(cb.check_at_probe(t1), Ok(true));
        cb.record_success();
        assert_eq!(cb.snapshot_at(t1), (CircuitState::Closed, 0, 0));
    }
}
