//! Single-flight (`--concurrency 1`) priority bulkhead for System-1 JEV backends.

use jeo_bot_policy::JEV_BULKHEAD_WAIT_MS;
use jeo_bot_types::{JevError, JevPriorityLane};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
struct BulkheadState {
    in_flight: bool,
    high_waiters: usize,
}

#[derive(Debug, Clone)]
pub struct PriorityBulkhead {
    inner: Arc<(Mutex<BulkheadState>, Condvar)>,
    wait_cap: Duration,
}

impl Default for PriorityBulkhead {
    fn default() -> Self {
        Self::new(Duration::from_millis(JEV_BULKHEAD_WAIT_MS))
    }
}

impl PriorityBulkhead {
    pub fn new(wait_cap: Duration) -> Self {
        Self {
            inner: Arc::new((Mutex::new(BulkheadState::default()), Condvar::new())),
            wait_cap,
        }
    }

    pub fn wait_cap(&self) -> Duration {
        self.wait_cap
    }

    pub fn active_and_queued(&self) -> (bool, usize) {
        let state = lock_unpoison(&self.inner.0);
        (state.in_flight, state.high_waiters)
    }

    pub fn try_acquire(
        &self,
        lane: JevPriorityLane,
        deadline: Instant,
    ) -> Result<BulkheadPermit, JevError> {
        let (lock, cv) = &*self.inner;
        let mut state = lock_unpoison(lock);

        if lane == JevPriorityLane::P2 {
            if state.in_flight || state.high_waiters > 0 {
                return Err(JevError::BulkheadShed {
                    lane,
                    reason: "yielded to interactive lane or busy slot".into(),
                });
            }
            state.in_flight = true;
            return Ok(BulkheadPermit {
                inner: Arc::clone(&self.inner),
            });
        }

        if !state.in_flight {
            state.in_flight = true;
            return Ok(BulkheadPermit {
                inner: Arc::clone(&self.inner),
            });
        }

        let remaining_deadline = deadline.saturating_duration_since(Instant::now());
        let wait_budget = self.wait_cap.min(remaining_deadline);
        if wait_budget.is_zero() {
            return Err(JevError::BulkheadShed {
                lane,
                reason: "concurrency=1 slot busy".into(),
            });
        }

        state.high_waiters = state.high_waiters.saturating_add(1);
        let mut waiter = WaiterGuard { state: Some(state) };
        let wait_deadline = Instant::now() + wait_budget;

        loop {
            let guard = waiter.state.take().expect("bulkhead mutex must be held");
            if !guard.in_flight {
                let mut acquired = guard;
                acquired.high_waiters = acquired.high_waiters.saturating_sub(1);
                acquired.in_flight = true;
                drop(acquired);
                return Ok(BulkheadPermit {
                    inner: Arc::clone(&self.inner),
                });
            }

            let now = Instant::now();
            if now >= wait_deadline {
                waiter.state = Some(guard);
                return Err(JevError::BulkheadShed {
                    lane,
                    reason: "concurrency=1 slot busy".into(),
                });
            }

            let remaining = wait_deadline.saturating_duration_since(now);
            let (next_guard, timeout_res) = cv
                .wait_timeout(guard, remaining)
                .unwrap_or_else(|poison| poison.into_inner());
            waiter.state = Some(next_guard);

            if timeout_res.timed_out() {
                let guard = waiter.state.as_mut().expect("bulkhead mutex must be held");
                if !guard.in_flight {
                    guard.high_waiters = guard.high_waiters.saturating_sub(1);
                    guard.in_flight = true;
                    let _ = waiter.state.take();
                    return Ok(BulkheadPermit {
                        inner: Arc::clone(&self.inner),
                    });
                }
                return Err(JevError::BulkheadShed {
                    lane,
                    reason: "concurrency=1 slot busy".into(),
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
        state.in_flight = false;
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
        assert_eq!(bh.active_and_queued(), (false, 0));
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
    }
}
