//! Priority bulkhead for System-1 JEV backends.
//! Supports single-flight (`max_in_flight = 1`) via [`PriorityBulkhead::new`] and
//! multi-slot (`max_in_flight = 2..=4`) via [`PriorityBulkhead::multi_slot`] with
//! lane-weighted wait budgets (`P0: 150ms`, `P1: 60ms`, `P2: 0ms`) and shed counters.

use jeo_bot_policy::JEV_BULKHEAD_WAIT_MS;
use jeo_bot_types::{JevError, JevPriorityLane};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const JEV_MULTI_SLOT_DEFAULT: usize = 2;
pub const JEV_MULTI_SLOT_MIN: usize = 2;
pub const JEV_MULTI_SLOT_MAX: usize = 4;
pub const JEV_P0_WAIT_MS: u64 = 150;
pub const JEV_P1_WAIT_MS: u64 = 60;
pub const JEV_P2_WAIT_MS: u64 = 0;

#[derive(Debug, Default)]
struct BulkheadState {
    in_flight: usize,
    high_waiters: usize,
}

#[derive(Debug, Clone)]
pub struct PriorityBulkhead {
    inner: Arc<(Mutex<BulkheadState>, Condvar)>,
    shed_count: Arc<AtomicU64>,
    max_in_flight: usize,
    p0_wait: Duration,
    p1_wait: Duration,
    p2_wait: Duration,
}

impl Default for PriorityBulkhead {
    fn default() -> Self {
        Self::new(Duration::from_millis(JEV_BULKHEAD_WAIT_MS))
    }
}

impl PriorityBulkhead {
    /// Single-flight bulkhead preserving original `max_in_flight = 1` semantics.
    pub fn new(wait_cap: Duration) -> Self {
        Self {
            inner: Arc::new((Mutex::new(BulkheadState::default()), Condvar::new())),
            shed_count: Arc::new(AtomicU64::new(0)),
            max_in_flight: 1,
            p0_wait: wait_cap,
            p1_wait: wait_cap,
            p2_wait: Duration::ZERO,
        }
    }

    /// Multi-slot bulkhead (`max_in_flight` clamped to `2..=4`) with lane-weighted wait budgets
    /// (`P0: 150ms`, `P1: 60ms`, `P2: 0ms`).
    pub fn multi_slot(max_in_flight: usize) -> Self {
        let slots = max_in_flight.clamp(JEV_MULTI_SLOT_MIN, JEV_MULTI_SLOT_MAX);
        Self {
            inner: Arc::new((Mutex::new(BulkheadState::default()), Condvar::new())),
            shed_count: Arc::new(AtomicU64::new(0)),
            max_in_flight: slots,
            p0_wait: Duration::from_millis(JEV_P0_WAIT_MS),
            p1_wait: Duration::from_millis(JEV_P1_WAIT_MS),
            p2_wait: Duration::from_millis(JEV_P2_WAIT_MS),
        }
    }

    pub fn wait_cap(&self) -> Duration {
        self.p0_wait
    }

    pub fn wait_budget_for(&self, lane: JevPriorityLane) -> Duration {
        match lane {
            JevPriorityLane::P0 => self.p0_wait,
            JevPriorityLane::P1 => self.p1_wait,
            JevPriorityLane::P2 => self.p2_wait,
        }
    }

    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight
    }

    pub fn in_flight_count(&self) -> usize {
        lock_unpoison(&self.inner.0).in_flight
    }

    pub fn shed_count(&self) -> u64 {
        self.shed_count.load(Ordering::Relaxed)
    }

    pub fn active_and_queued(&self) -> (bool, usize) {
        let state = lock_unpoison(&self.inner.0);
        (state.in_flight > 0, state.high_waiters)
    }

    pub fn try_acquire(
        &self,
        lane: JevPriorityLane,
        deadline: Instant,
    ) -> Result<BulkheadPermit, JevError> {
        let (lock, cv) = &*self.inner;
        let mut state = lock_unpoison(lock);

        if lane == JevPriorityLane::P2 {
            if state.in_flight >= self.max_in_flight || state.high_waiters > 0 {
                self.shed_count.fetch_add(1, Ordering::Relaxed);
                return Err(JevError::BulkheadShed {
                    lane,
                    reason: "yielded to interactive lane or busy slot".into(),
                });
            }
            state.in_flight = state.in_flight.saturating_add(1);
            return Ok(BulkheadPermit {
                inner: Arc::clone(&self.inner),
            });
        }

        if state.in_flight < self.max_in_flight {
            state.in_flight = state.in_flight.saturating_add(1);
            return Ok(BulkheadPermit {
                inner: Arc::clone(&self.inner),
            });
        }

        let remaining_deadline = deadline.saturating_duration_since(Instant::now());
        let wait_budget = self.wait_budget_for(lane).min(remaining_deadline);
        if wait_budget.is_zero() {
            self.shed_count.fetch_add(1, Ordering::Relaxed);
            return Err(JevError::BulkheadShed {
                lane,
                reason: format!("concurrency={} slots busy", self.max_in_flight),
            });
        }

        state.high_waiters = state.high_waiters.saturating_add(1);
        let mut waiter = WaiterGuard { state: Some(state) };
        let wait_deadline = Instant::now() + wait_budget;

        loop {
            let guard = waiter.state.take().expect("bulkhead mutex must be held");
            if guard.in_flight < self.max_in_flight {
                let mut acquired = guard;
                acquired.high_waiters = acquired.high_waiters.saturating_sub(1);
                acquired.in_flight = acquired.in_flight.saturating_add(1);
                drop(acquired);
                return Ok(BulkheadPermit {
                    inner: Arc::clone(&self.inner),
                });
            }

            let now = Instant::now();
            if now >= wait_deadline {
                waiter.state = Some(guard);
                self.shed_count.fetch_add(1, Ordering::Relaxed);
                return Err(JevError::BulkheadShed {
                    lane,
                    reason: format!("concurrency={} slots busy", self.max_in_flight),
                });
            }

            let remaining = wait_deadline.saturating_duration_since(now);
            let (next_guard, timeout_res) = cv
                .wait_timeout(guard, remaining)
                .unwrap_or_else(|poison| poison.into_inner());
            waiter.state = Some(next_guard);

            if timeout_res.timed_out() {
                let guard = waiter.state.as_mut().expect("bulkhead mutex must be held");
                if guard.in_flight < self.max_in_flight {
                    guard.high_waiters = guard.high_waiters.saturating_sub(1);
                    guard.in_flight = guard.in_flight.saturating_add(1);
                    let _ = waiter.state.take();
                    return Ok(BulkheadPermit {
                        inner: Arc::clone(&self.inner),
                    });
                }
                self.shed_count.fetch_add(1, Ordering::Relaxed);
                return Err(JevError::BulkheadShed {
                    lane,
                    reason: format!("concurrency={} slots busy", self.max_in_flight),
                });
            }
        }
    }
}

struct WaiterGuard<'a> {
    state: Option<MutexGuard<'a, BulkheadState>>,
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        if let Some(mut state) = self.state.take() {
            state.high_waiters = state.high_waiters.saturating_sub(1);
        }
    }
}

#[derive(Debug)]
pub struct BulkheadPermit {
    inner: Arc<(Mutex<BulkheadState>, Condvar)>,
}

impl Drop for BulkheadPermit {
    fn drop(&mut self) {
        let (lock, cv) = &*self.inner;
        let mut state = lock_unpoison(lock);
        state.in_flight = state.in_flight.saturating_sub(1);
        cv.notify_all();
    }
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn default_wait_cap_matches_policy_constant() {
        let bh = PriorityBulkhead::default();
        assert_eq!(bh.wait_cap(), Duration::from_millis(JEV_BULKHEAD_WAIT_MS));
        assert_eq!(bh.max_in_flight(), 1);
        assert_eq!(bh.active_and_queued(), (false, 0));
        assert_eq!(bh.shed_count(), 0);
    }

    #[test]
    fn p2_sheds_immediately_when_busy_and_permit_drop_releases() {
        let bh = PriorityBulkhead::new(Duration::from_millis(15));
        let deadline = Instant::now() + Duration::from_secs(60);
        let permit = bh
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect("initial acquire");
        assert_eq!(bh.active_and_queued(), (true, 0));

        let err = bh
            .try_acquire(JevPriorityLane::P2, deadline)
            .expect_err("P2 must shed when busy");
        assert!(matches!(
            err,
            JevError::BulkheadShed {
                lane: JevPriorityLane::P2,
                ..
            }
        ));
        assert_eq!(bh.shed_count(), 1);

        drop(permit);
        assert_eq!(bh.active_and_queued(), (false, 0));
        let _p2 = bh
            .try_acquire(JevPriorityLane::P2, deadline)
            .expect("P2 acquires idle slot");
    }

    #[test]
    fn p0_waits_and_acquires_when_released_within_cap() {
        let bh = PriorityBulkhead::new(Duration::from_secs(30));
        let deadline = Instant::now() + Duration::from_secs(60);
        let permit = bh
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect("first permit");

        let bh_bg = bh.clone();
        let waiter = thread::spawn(move || {
            bh_bg
                .try_acquire(
                    JevPriorityLane::P1,
                    Instant::now() + Duration::from_secs(60),
                )
                .expect("waiter should acquire after release")
        });

        let poll_deadline = Instant::now() + Duration::from_secs(20);
        while bh.active_and_queued() != (true, 1) && Instant::now() < poll_deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(bh.active_and_queued(), (true, 1));
        drop(permit);
        let second = waiter.join().expect("join waiter");
        assert_eq!(bh.active_and_queued(), (true, 0));
        drop(second);
        assert_eq!(bh.active_and_queued(), (false, 0));
    }

    #[test]
    fn p0_sheds_after_wait_cap_expires() {
        let bh = PriorityBulkhead::new(Duration::from_millis(10));
        let deadline = Instant::now() + Duration::from_secs(60);
        let _permit = bh
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect("first permit");

        let start = Instant::now();
        let err = bh
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect_err("should shed after wait cap");
        assert!(matches!(
            err,
            JevError::BulkheadShed {
                lane: JevPriorityLane::P0,
                ..
            }
        ));
        assert!(start.elapsed() >= Duration::from_millis(8));
        assert_eq!(bh.active_and_queued(), (true, 0));
        assert_eq!(bh.shed_count(), 1);
    }

    #[test]
    fn multi_slot_allows_two_concurrent_p0_and_enforces_lane_waits() {
        let bh = PriorityBulkhead::multi_slot(2);
        assert_eq!(bh.max_in_flight(), 2);
        assert_eq!(
            bh.wait_budget_for(JevPriorityLane::P0),
            Duration::from_millis(150)
        );
        assert_eq!(
            bh.wait_budget_for(JevPriorityLane::P1),
            Duration::from_millis(60)
        );
        assert_eq!(bh.wait_budget_for(JevPriorityLane::P2), Duration::ZERO);

        let deadline = Instant::now() + Duration::from_secs(10);
        let p1 = bh
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect("slot 1");
        let p2 = bh
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect("slot 2");
        assert_eq!(bh.in_flight_count(), 2);

        let err_p2 = bh
            .try_acquire(JevPriorityLane::P2, deadline)
            .expect_err("P2 sheds immediately");
        assert!(matches!(
            err_p2,
            JevError::BulkheadShed {
                lane: JevPriorityLane::P2,
                ..
            }
        ));
        assert_eq!(bh.shed_count(), 1);

        let start_p1 = Instant::now();
        let err_p1 = bh
            .try_acquire(JevPriorityLane::P1, deadline)
            .expect_err("P1 sheds after ~60ms");
        assert!(matches!(
            err_p1,
            JevError::BulkheadShed {
                lane: JevPriorityLane::P1,
                ..
            }
        ));
        assert!(start_p1.elapsed() >= Duration::from_millis(45));
        assert_eq!(bh.shed_count(), 2);

        drop(p1);
        assert_eq!(bh.in_flight_count(), 1);
        let p3 = bh
            .try_acquire(JevPriorityLane::P0, deadline)
            .expect("acquires freed slot");
        assert_eq!(bh.in_flight_count(), 2);
        drop(p3);
        drop(p2);
        assert_eq!(bh.in_flight_count(), 0);
    }
}
