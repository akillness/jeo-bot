//! In-process pub/sub `BroadcastHub` (`Arc<(Mutex<BroadcastInner>, Condvar)>`) replacing
//! 200ms SQLite polling in `handle_ui_sse`. SQLite is reserved for initial snapshots and
//! reconnect replay on a reused read-only WAL connection.

use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const BROADCAST_RING_CAP: usize = 512;

#[derive(Debug, Clone)]
pub(crate) struct BroadcastEnvelope {
    pub(crate) seq: u64,
    pub(crate) event: String,
    pub(crate) data: Arc<str>,
}

struct BroadcastInner {
    next_seq: u64,
    wake_epoch: u64,
    closed: bool,
    ring: VecDeque<BroadcastEnvelope>,
}

#[derive(Clone)]
pub(crate) struct BroadcastHub {
    shared: Arc<(Mutex<BroadcastInner>, Condvar)>,
}

impl Default for BroadcastHub {
    fn default() -> Self {
        Self::new()
    }
}

impl BroadcastHub {
    pub(crate) fn new() -> Self {
        Self {
            shared: Arc::new((
                Mutex::new(BroadcastInner {
                    next_seq: 1,
                    wake_epoch: 0,
                    closed: false,
                    ring: VecDeque::with_capacity(BROADCAST_RING_CAP),
                }),
                Condvar::new(),
            )),
        }
    }

    pub(crate) fn current_seq(&self) -> u64 {
        let guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.next_seq.saturating_sub(1)
    }

    pub(crate) fn publish_json(&self, event: &str, payload: &Value) -> u64 {
        let serialized = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
        self.publish_raw(event, Arc::<str>::from(serialized))
    }

    pub(crate) fn publish_raw(&self, event: &str, data: Arc<str>) -> u64 {
        let (lock, cv) = &*self.shared;
        let mut inner = lock.lock().unwrap_or_else(|e| e.into_inner());
        let seq = inner.next_seq;
        inner.next_seq = inner.next_seq.saturating_add(1);
        while inner.ring.len() >= BROADCAST_RING_CAP {
            inner.ring.pop_front();
        }
        inner.ring.push_back(BroadcastEnvelope {
            seq,
            event: event.to_string(),
            data,
        });
        cv.notify_all();
        seq
    }

    pub(crate) fn notify_all(&self) {
        let (lock, cv) = &*self.shared;
        let mut inner = lock.lock().unwrap_or_else(|e| e.into_inner());
        inner.wake_epoch = inner.wake_epoch.saturating_add(1);
        cv.notify_all();
    }

    pub(crate) fn close(&self) {
        let (lock, cv) = &*self.shared;
        let mut inner = lock.lock().unwrap_or_else(|e| e.into_inner());
        inner.closed = true;
        cv.notify_all();
    }

    /// Block up to `timeout` waiting for envelopes with `seq > after_seq`.
    /// Returns `(envelopes, closed)`.
    pub(crate) fn wait_since(
        &self,
        after_seq: u64,
        timeout: Duration,
    ) -> (Vec<BroadcastEnvelope>, bool) {
        let (lock, cv) = &*self.shared;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let start_wake = guard.wake_epoch;
        let (guard, _) = cv
            .wait_timeout_while(guard, timeout, |inner| {
                !inner.closed
                    && inner.wake_epoch == start_wake
                    && inner.next_seq.saturating_sub(1) <= after_seq
            })
            .unwrap_or_else(|e| e.into_inner());
        let out: Vec<BroadcastEnvelope> = guard
            .ring
            .iter()
            .filter(|e| e.seq > after_seq)
            .cloned()
            .collect();
        (out, guard.closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::thread;

    #[test]
    fn broadcast_hub_wakes_subscribers_immediately_and_replays() {
        let hub = BroadcastHub::new();
        let start = hub.current_seq();
        let hub_tx = hub.clone();
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            hub_tx.publish_json("agent_step_started", &json!({ "run_id": "arun_1" }));
        });
        let (evs, closed) = hub.wait_since(start, Duration::from_secs(2));
        handle.join().unwrap();
        assert!(!closed);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].event, "agent_step_started");
        assert!(evs[0].data.contains("arun_1"));
    }
}
