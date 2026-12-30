//! Slack threads the bot takes part in.
//!
//! `conversations.history` returns only top-level messages newer than the channel cursor.
//! Once a message is answered, the cursor is past it and answers in its thread would never
//! be seen again. So the poller remembers recent threads with their own progress marker and
//! asks for their replies directly.

use crate::channels::parse_slack_ts_key;
use crate::BotsError;
use jeo_bot_store::StateDb;
use serde::{Deserialize, Serialize};

const MAX_THREADS: usize = 20;
const MAX_IDLE_SECS: i64 = 7 * 24 * 60 * 60;
/// Slack allows about 50 `conversations.replies` calls a minute and channels are polled
/// every 5 seconds at most, so each poll reads only a few threads.
const MAX_READS_PER_POLL: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Thread {
    /// Timestamp of the parent message, which is the id of the thread.
    root: String,
    /// Newest reply that is done with.
    seen: String,
    /// Unix seconds of the last message.
    active_at: i64,
}

/// Followed threads of one channel, most recently active first.
#[derive(Debug, Default)]
pub(crate) struct SlackThreads {
    threads: Vec<Thread>,
    changed: bool,
}

impl SlackThreads {
    pub fn load(db: &StateDb, channel: &str, now: i64) -> Result<Self, BotsError> {
        let mut threads: Vec<Thread> = db
            .slack_threads_json(channel)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        threads.retain(|t| now - t.active_at <= MAX_IDLE_SECS);
        Ok(Self {
            threads,
            changed: false,
        })
    }

    pub fn save_if_changed(&mut self, db: &StateDb, channel: &str) -> Result<(), BotsError> {
        if self.changed {
            let json = serde_json::to_string(&self.threads).unwrap_or_else(|_| "[]".into());
            db.save_slack_threads_json(channel, &json)?;
            self.changed = false;
        }
        Ok(())
    }

    /// Follow a thread. `seen` is where to start reading when the thread is new.
    pub fn follow(&mut self, root: &str, seen: &str, now: i64) {
        let thread = match self.threads.iter().position(|t| t.root == root) {
            Some(i) => {
                let mut t = self.threads.remove(i);
                t.active_at = now;
                t
            }
            None => Thread {
                root: root.to_string(),
                seen: seen.to_string(),
                active_at: now,
            },
        };
        self.threads.insert(0, thread);
        self.threads.truncate(MAX_THREADS);
        self.changed = true;
    }

    /// Everything in this thread up to `ts` is done with.
    pub fn mark_seen(&mut self, root: &str, ts: &str) {
        if let Some(t) = self.threads.iter_mut().find(|t| t.root == root) {
            if parse_slack_ts_key(ts) > parse_slack_ts_key(&t.seen) {
                t.seen = ts.to_string();
                self.changed = true;
            }
        }
    }

    pub fn forget(&mut self, root: &str) {
        let before = self.threads.len();
        self.threads.retain(|t| t.root != root);
        self.changed |= self.threads.len() != before;
    }

    /// Threads to read in this poll as `(root, seen)`: the most recently active ones, plus
    /// one of the others in turn.
    pub fn due(&self, turn: u64) -> Vec<(String, String)> {
        let latest = self.threads.iter().take(MAX_READS_PER_POLL - 1);
        let rest = self.threads.get(MAX_READS_PER_POLL - 1..).unwrap_or(&[]);
        let index = usize::try_from(turn % rest.len().max(1) as u64).unwrap_or(0);
        latest
            .chain(rest.get(index))
            .map(|t| (t.root.clone(), t.seen.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_followed_thread_gets_its_turn_and_old_ones_are_dropped() {
        let db = StateDb::open_in_memory().unwrap();
        let mut threads = SlackThreads::default();
        for i in 0..30 {
            let ts = format!("{i}.000100");
            threads.follow(&ts, &ts, i);
        }
        threads.save_if_changed(&db, "eng").unwrap();
        let threads = SlackThreads::load(&db, "eng", MAX_IDLE_SECS + 15).unwrap();
        assert_eq!(threads.threads.len(), 15);
        assert_eq!(threads.threads[0].root, "29.000100");

        let mut read = std::collections::BTreeSet::new();
        for turn in 0..13 {
            let due = threads.due(turn);
            assert_eq!(due.len(), MAX_READS_PER_POLL);
            assert_eq!(due[0].0, "29.000100");
            read.extend(due);
        }
        assert_eq!(read.len(), 15);
    }

    #[test]
    fn progress_only_moves_forward() {
        let mut threads = SlackThreads::default();
        threads.follow("9.000100", "9.000100", 1);
        threads.mark_seen("9.000100", "10.000100");
        threads.mark_seen("9.000100", "9.000200");
        threads.follow("9.000100", "9.000100", 2);
        assert_eq!(threads.due(0), [("9.000100".into(), "10.000100".into())]);
        threads.forget("9.000100");
        assert!(threads.due(0).is_empty());
    }
}
