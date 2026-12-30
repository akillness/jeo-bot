//! Small persisted engine state that lives next to the main tables: which process works on
//! a room message, which room message belongs to a channel event, and which Slack threads
//! are followed. Uses `bot_leases` and `state_meta` only, so it needs no schema change.

use crate::{in_proc_leases, is_pid_alive, now_iso, now_ms, table_exists, StateDb, StoreError};
use jeo_bot_types::{HandoffStatus, RoomHandoff, RoomMessage};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Which queued tasks may start. A follow-up waits while its parent is queued or running,
/// because it is asked in the light of the parent's answer. It does not wait for a parent
/// that failed, was cancelled or deleted, or that waits for the owner: nobody may ever
/// decide that one, and the history says that the answer is missing. Parents are always
/// older; checking that keeps a damaged row from blocking itself.
pub(crate) const STARTABLE_TASK_SQL: &str = "tasks.state = 'queued' AND NOT EXISTS (
    SELECT 1 FROM tasks parent
    WHERE parent.id = tasks.parent_task_id AND parent.id < tasks.id
      AND parent.state IN ('queued', 'running'))";

/// How long the heartbeat of a task in another live process may stay away while this
/// process watches. Longer than the 10-second heartbeat of the executor.
pub const STALE_OWNER_GRACE: Duration = Duration::from_secs(15);

/// Owner, last update and lease expiry of a running task. Any heartbeat changes it.
type HeartbeatMark = (Option<i64>, String, Option<i64>);
type Sightings = BTreeMap<(PathBuf, i64), (HeartbeatMark, Instant)>;

fn sightings() -> MutexGuard<'static, Sightings> {
    static SEEN: OnceLock<Mutex<Sightings>> = OnceLock::new();
    SEEN.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Tasks found without a valid lease although their process is alive, across recovery
/// passes. Uses the monotonic clock, which stands still while the machine sleeps.
#[derive(Default)]
pub(crate) struct SilentOwners {
    tasks: Vec<i64>,
}

impl SilentOwners {
    /// Whether the task was already seen with the same mark at least `grace` ago.
    pub fn is_silent_for(
        &mut self,
        db: &StateDb,
        task_id: i64,
        mark: HeartbeatMark,
        grace: Duration,
    ) -> bool {
        self.tasks.push(task_id);
        let mut seen = sightings();
        let entry = seen
            .entry((db.instance_key.clone(), task_id))
            .or_insert_with(|| (mark.clone(), Instant::now()));
        if entry.0 != mark {
            *entry = (mark, Instant::now());
        }
        entry.1.elapsed() >= grace
    }

    /// Forget tasks that were fine, or gone, in this pass.
    pub fn finish(self, db: &StateDb) {
        sightings().retain(|(key, id), _| *key != db.instance_key || self.tasks.contains(id));
    }
}

/// How long a room run is trusted without a sign of life. A dead owner is noticed by its
/// PID at once; this only bounds a reused PID, so it is far above the longest single turn.
pub const ROOM_RUN_LEASE_TTL_MS: i64 = 60 * 60 * 1_000;
/// Open handoffs without any run lease (written by an older version) count as abandoned
/// after this time.
pub(crate) const HANDOFF_STALE_MINUTES: i64 = 10;
const ROOM_EVENT_PREFIX: &str = "room_event:";
const ROOM_EVENT_KEEP_DAYS: i64 = 7;
const SLACK_THREADS_PREFIX: &str = "slack_threads:";

/// Key of the lease held by the process that answers one human room message.
pub fn room_run_lease_key(room_id: &str, root_human_seq: u64) -> String {
    format!("room-run:{room_id}:{root_human_seq}")
}

fn iso_before(age: chrono::Duration) -> String {
    (chrono::Utc::now() - age).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Optional cleanup, so a damaged database without the table must not fail the caller.
pub(crate) fn delete_slack_threads_in_conn(
    conn: &Connection,
    channel_name: &str,
) -> Result<(), StoreError> {
    if table_exists(conn, "state_meta")? {
        conn.execute(
            "DELETE FROM state_meta WHERE key = ?1",
            params![format!("{SLACK_THREADS_PREFIX}{channel_name}")],
        )?;
    }
    Ok(())
}

/// See `delete_slack_threads_in_conn`.
pub(crate) fn delete_room_events_in_conn(
    conn: &Connection,
    room_id: &str,
) -> Result<(), StoreError> {
    if table_exists(conn, "state_meta")? {
        conn.execute(
            "DELETE FROM state_meta WHERE substr(key, 1, length(?1)) = ?1",
            params![format!("{ROOM_EVENT_PREFIX}{room_id}:")],
        )?;
    }
    Ok(())
}

impl StateDb {
    /// `Some(true)`: a live process works on this message. `Some(false)`: it died or lost
    /// its lease. `None`: no run was ever registered.
    fn room_run_alive_in_conn(
        &self,
        conn: &Connection,
        room_id: &str,
        root_human_seq: u64,
    ) -> Result<Option<bool>, StoreError> {
        let key = room_run_lease_key(room_id, root_human_seq);
        let lease: Option<(i64, i64)> = conn
            .query_row(
                "SELECT owner_pid, expires_at FROM bot_leases WHERE lease_key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(lease.map(|(owner_pid, expires_at)| {
            if owner_pid == i64::from(std::process::id()) {
                // The in-process entry goes away with the run; the wall clock may have
                // jumped over a sleep, so the expiry says nothing here.
                self.is_lease_held_in_proc_for_db(&key)
            } else {
                expires_at > now_ms() && u32::try_from(owner_pid).is_ok_and(is_pid_alive)
            }
        }))
    }

    /// `release_lease` for a task or room run that has ended. When the database cannot be
    /// written, the row stays, but this process stops counting as the one that works on it:
    /// recovery trusts that sign and would otherwise leave the run open until a restart.
    pub fn end_run_lease(&self, lease_key: &str) {
        if self.release_lease(lease_key).is_err() {
            in_proc_leases()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&(self.instance_key.clone(), lease_key.to_string()));
        }
    }

    /// Dead-mail handoffs of other messages in this room that nobody works on any more.
    /// The caller's own message is left alone: its waiting handoffs are about to run.
    pub(crate) fn reap_abandoned_handoffs_in_conn(
        &self,
        conn: &Connection,
        room_id: &str,
        own_root_human_seq: u64,
        ts: &str,
    ) -> Result<(), StoreError> {
        let cutoff = iso_before(chrono::Duration::minutes(HANDOFF_STALE_MINUTES));
        let roots: Vec<u64> = {
            let mut stmt = conn.prepare(
                "SELECT root_human_seq FROM bot_room_handoffs
                 WHERE room_id = ?1 AND root_human_seq != ?2 AND status IN ('queued', 'running')
                 GROUP BY root_human_seq
                 HAVING MAX(updated_at) < ?3",
            )?;
            let rows =
                stmt.query_map(params![room_id, own_root_human_seq, cutoff], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for root in roots {
            if self.room_run_alive_in_conn(conn, room_id, root)? == Some(true) {
                continue;
            }
            conn.execute(
                "UPDATE bot_room_handoffs
                 SET status = 'dead_mail', error = 'stale_' || status || '_handoff_reaped',
                     updated_at = ?3
                 WHERE room_id = ?1 AND root_human_seq = ?2 AND status IN ('queued', 'running')",
                params![room_id, root, ts],
            )?;
        }
        Ok(())
    }

    /// Dead-mail everything still open for one human message. Returns how many handoffs.
    pub fn fail_open_room_handoffs(
        &self,
        room_id: &str,
        root_human_seq: u64,
        error: &str,
    ) -> Result<usize, StoreError> {
        Ok(self.conn.execute(
            "UPDATE bot_room_handoffs
             SET status = 'dead_mail', error = ?3, updated_at = ?4
             WHERE room_id = ?1 AND root_human_seq = ?2 AND status IN ('queued', 'running')",
            params![room_id, root_human_seq, error, now_iso()],
        )?)
    }

    /// Dead-mail handoffs whose process died, in every room. Takes no write lock when there
    /// is nothing to do, so an idle executor can call it. Returns `(room_id, handoffs)`.
    pub fn recover_orphan_handoffs(&self) -> Result<Vec<(String, usize)>, StoreError> {
        let open: Vec<(String, u64, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT room_id, root_human_seq, MAX(updated_at) FROM bot_room_handoffs
                 WHERE status IN ('queued', 'running')
                 GROUP BY room_id, root_human_seq",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let cutoff = iso_before(chrono::Duration::minutes(HANDOFF_STALE_MINUTES));
        let mut recovered = Vec::new();
        for (room_id, root, updated_at) in open {
            let is_orphan = |alive: Option<bool>| alive.map_or(updated_at < cutoff, |a| !a);
            if !is_orphan(self.room_run_alive_in_conn(&self.conn, &room_id, root)?) {
                continue;
            }
            let failed = self.with_savepoint("sp_recover_handoffs", |conn| {
                // A retry may have picked the message up since the check above.
                if !is_orphan(self.room_run_alive_in_conn(conn, &room_id, root)?) {
                    return Ok(0);
                }
                let failed =
                    self.fail_open_room_handoffs(&room_id, root, "room_run_interrupted")?;
                conn.execute(
                    "DELETE FROM bot_leases WHERE lease_key = ?1",
                    params![room_run_lease_key(&room_id, root)],
                )?;
                Ok(failed)
            })?;
            if failed > 0 {
                recovered.push((room_id, failed));
            }
        }
        Ok(recovered)
    }

    /// Queue the failed handoffs of one human message again; answered ones stay as they are.
    pub fn requeue_failed_room_handoffs(
        &self,
        room_id: &str,
        root_human_seq: u64,
    ) -> Result<usize, StoreError> {
        Ok(self.conn.execute(
            "UPDATE bot_room_handoffs
             SET status = 'queued', error = NULL, updated_at = ?3
             WHERE room_id = ?1 AND root_human_seq = ?2 AND status = 'dead_mail'",
            params![room_id, root_human_seq, now_iso()],
        )?)
    }

    /// The human message that an earlier delivery of this channel event posted, if any.
    pub fn room_message_for_event(
        &self,
        room_id: &str,
        event_key: &str,
    ) -> Result<Option<RoomMessage>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT m.sequence, m.room_id, m.sender, m.text, m.root_human_seq, m.hop, m.created_at
                 FROM state_meta s JOIN bot_room_messages m
                   ON m.sequence = CAST(s.value AS INTEGER) AND m.room_id = ?2
                 WHERE s.key = ?1",
                params![format!("{ROOM_EVENT_PREFIX}{room_id}:{event_key}"), room_id],
                map_room_message,
            )
            .optional()?)
    }

    /// Remember which message a channel event became, so that a retry does not post it again.
    pub fn remember_room_event(
        &self,
        room_id: &str,
        event_key: &str,
        sequence: u64,
    ) -> Result<(), StoreError> {
        let cutoff = iso_before(chrono::Duration::days(ROOM_EVENT_KEEP_DAYS));
        self.with_savepoint("sp_room_event", |conn| {
            conn.execute(
                "DELETE FROM state_meta WHERE key GLOB ?1 AND updated_at < ?2",
                params![format!("{ROOM_EVENT_PREFIX}*"), cutoff],
            )?;
            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![
                    format!("{ROOM_EVENT_PREFIX}{room_id}:{event_key}"),
                    sequence.to_string(),
                    now_iso()
                ],
            )?;
            Ok(())
        })
    }

    /// Replies that bots already gave to one human message, oldest first.
    pub fn room_replies_to(
        &self,
        room_id: &str,
        root_human_seq: u64,
    ) -> Result<Vec<RoomMessage>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT sequence, room_id, sender, text, root_human_seq, hop, created_at
             FROM bot_room_messages
             WHERE room_id = ?1 AND root_human_seq = ?2 AND sequence != ?2
             ORDER BY sequence ASC",
        )?;
        let rows = stmt.query_map(params![room_id, root_human_seq], map_room_message)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Handoffs of one human message.
    pub fn room_handoffs_for(
        &self,
        room_id: &str,
        root_human_seq: u64,
    ) -> Result<Vec<RoomHandoff>, StoreError> {
        Ok(self
            .room_handoffs(room_id)?
            .into_iter()
            .filter(|h| h.root_human_seq == root_human_seq)
            .collect())
    }

    /// State of one handoff; `None` when it is gone, together with its room.
    pub fn room_handoff_status(
        &self,
        handoff_id: &str,
    ) -> Result<Option<HandoffStatus>, StoreError> {
        let status: Option<String> = self
            .conn
            .query_row(
                "SELECT status FROM bot_room_handoffs WHERE id = ?1",
                params![handoff_id],
                |r| r.get(0),
            )
            .optional()?;
        status
            .map(|s| s.parse().map_err(StoreError::InvalidArg))
            .transpose()
    }

    /// Whether a Slack or Discord user has ever written in this room. Their messages are
    /// stored under `slack:<user>` and `discord:<user>`.
    pub fn room_has_channel_messages(&self, room_id: &str) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM bot_room_messages
             WHERE room_id = ?1 AND (sender GLOB 'slack:*' OR sender GLOB 'discord:*'))",
            params![room_id],
            |r| r.get(0),
        )?)
    }

    /// Followed Slack threads of a channel, as the JSON the poller saved.
    pub fn slack_threads_json(&self, channel_name: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = ?1",
                params![format!("{SLACK_THREADS_PREFIX}{channel_name}")],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn save_slack_threads_json(
        &self,
        channel_name: &str,
        json: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![format!("{SLACK_THREADS_PREFIX}{channel_name}"), json, now_iso()],
        )?;
        Ok(())
    }
}

fn map_room_message(r: &rusqlite::Row<'_>) -> rusqlite::Result<RoomMessage> {
    Ok(RoomMessage {
        sequence: r.get(0)?,
        room_id: r.get(1)?,
        sender: r.get(2)?,
        text: r.get(3)?,
        root_human_seq: r.get(4)?,
        hop: r.get(5)?,
        created_at: r.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(db: &StateDb) -> String {
        let members = ["a".to_string(), "b".to_string()];
        db.create_room("r", &members, 4, 8).unwrap().id
    }

    fn post(db: &StateDb, room: &str) -> u64 {
        let mentions = ["a".to_string(), "b".to_string()];
        db.post_human_message_and_reserve(room, "human", "@a @b hi", &mentions)
            .unwrap()
            .0
            .sequence
    }

    /// Pretend the handoffs of this message were last touched an hour ago.
    fn age(db: &StateDb, root: u64) {
        let old = iso_before(chrono::Duration::hours(1));
        db.conn
            .execute(
                "UPDATE bot_room_handoffs SET updated_at = ?2 WHERE root_human_seq = ?1",
                params![root, old],
            )
            .unwrap();
    }

    fn lease(db: &StateDb, room: &str, root: u64, pid: u32, expires_at: i64) {
        db.conn
            .execute(
                "INSERT INTO bot_leases(lease_key, owner_pid, expires_at) VALUES (?1, ?2, ?3)",
                params![room_run_lease_key(room, root), pid, expires_at],
            )
            .unwrap();
    }

    fn statuses(db: &StateDb, room: &str, root: u64) -> Vec<HandoffStatus> {
        let handoffs = db.room_handoffs_for(room, root).unwrap();
        handoffs.into_iter().map(|h| h.status).collect()
    }

    fn dead_pid() -> u32 {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        child.wait().unwrap();
        child.id()
    }

    #[test]
    fn a_long_turn_does_not_dead_mail_the_bots_waiting_behind_it() {
        use HandoffStatus::{Done, Running};
        let db = StateDb::open_in_memory().unwrap();
        let room = room(&db);
        let root = post(&db, &room);
        let first = db.claim_next_handoff(&room, root).unwrap().unwrap();
        db.append_bot_reply_and_complete(&first, "slow answer", false)
            .unwrap();
        age(&db, root);
        let second = db.claim_next_handoff(&room, root).unwrap();
        assert_eq!(second.map(|h| h.to_bot).as_deref(), Some("b"));
        assert_eq!(statuses(&db, &room, root), [Done, Running]);
    }

    #[test]
    fn claiming_reaps_other_messages_only_when_nobody_works_on_them() {
        use HandoffStatus::{DeadMail, Queued, Running};
        let db = StateDb::open_in_memory().unwrap();
        let room = room(&db);
        let mut other = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let later = now_ms() + 60_000;
        let (live, own_live, crashed, expired, legacy) = (
            post(&db, &room),
            post(&db, &room),
            post(&db, &room),
            post(&db, &room),
            post(&db, &room),
        );
        lease(&db, &room, live, other.id(), later);
        // Held by this process; expired on the wall clock, as after a sleep.
        let own_key = room_run_lease_key(&room, own_live);
        assert!(db.try_acquire_lease(&own_key, -60_000).unwrap());
        lease(&db, &room, crashed, dead_pid(), later);
        lease(&db, &room, expired, other.id(), 1);
        for root in [live, own_live, crashed, expired, legacy] {
            age(&db, root);
        }
        let mine = post(&db, &room);
        db.claim_next_handoff(&room, mine).unwrap().unwrap();
        let _ = other.kill();
        let _ = other.wait();

        assert_eq!(statuses(&db, &room, live), [Queued, Queued]);
        assert_eq!(statuses(&db, &room, own_live), [Queued, Queued]);
        for root in [crashed, expired, legacy] {
            assert_eq!(statuses(&db, &room, root), [DeadMail, DeadMail]);
        }
        assert_eq!(statuses(&db, &room, mine), [Running, Queued]);
        db.release_lease(&own_key).unwrap();
    }

    #[test]
    fn handoffs_of_a_dead_process_are_recovered_at_once() {
        use HandoffStatus::{DeadMail, Queued, Running};
        let db = StateDb::open_in_memory().unwrap();
        let room = room(&db);
        let later = now_ms() + 60_000;
        let crashed = post(&db, &room);
        db.claim_next_handoff(&room, crashed).unwrap().unwrap();
        lease(&db, &room, crashed, dead_pid(), later);
        let working = post(&db, &room);
        db.claim_next_handoff(&room, working).unwrap().unwrap();
        let key = room_run_lease_key(&room, working);
        assert!(db.try_acquire_lease(&key, 60_000).unwrap());
        let just_posted = post(&db, &room);

        assert_eq!(db.recover_orphan_handoffs().unwrap(), [(room.clone(), 2)]);
        assert_eq!(statuses(&db, &room, crashed), [DeadMail, DeadMail]);
        assert_eq!(statuses(&db, &room, working), [Running, Queued]);
        assert_eq!(statuses(&db, &room, just_posted), [Queued, Queued]);
        assert!(db.recover_orphan_handoffs().unwrap().is_empty());
        // The crashed run may be repeated by its sender.
        let key = room_run_lease_key(&room, crashed);
        assert!(db.try_acquire_lease(&key, 60_000).unwrap());

        age(&db, just_posted);
        assert_eq!(db.recover_orphan_handoffs().unwrap().len(), 1);
        assert_eq!(statuses(&db, &room, just_posted), [DeadMail, DeadMail]);
    }

    fn task(db: &StateDb, parent: Option<u64>) -> u64 {
        db.create_task(crate::NewTaskInput {
            bot_slug: "ops".into(),
            title: "t".into(),
            prompt: "work".into(),
            mode: "auto".into(),
            requested_thinking: jeo_bot_types::ThinkingLevel::Auto,
            parent_task_id: parent,
            execution_options: Default::default(),
        })
        .unwrap()
        .id
    }

    #[test]
    fn a_follow_up_waits_for_the_answer_before_it() {
        let db = StateDb::open_in_memory().unwrap();
        let me = std::process::id();
        let claim = |leased: bool| {
            if leased {
                db.claim_next_queued_task_with_lease(me, 60_000, false)
            } else {
                db.claim_next_queued_task(me)
            }
            .unwrap()
            .map(|t| t.id)
        };
        let answer = || crate::CompleteTaskInput {
            provider: None,
            model: None,
            effective_thinking: None,
            thinking_note: None,
            route_summary: None,
            fallback_count: 0,
            latency_ms: None,
            result_text: "answer".into(),
        };
        for leased in [true, false] {
            let first = task(&db, None);
            let second = task(&db, Some(first));
            let third = task(&db, Some(second));
            assert_eq!(claim(leased), Some(first));
            // Nothing can start, so an idle worker must not try to claim over and over.
            assert!(!db.has_queued_task().unwrap());
            assert_eq!(claim(leased), None);
            let unrelated = task(&db, None);
            assert_eq!(claim(leased), Some(unrelated));

            db.complete_task(first, answer()).unwrap();
            assert_eq!(claim(leased), Some(second));
            assert_eq!(claim(leased), None);
            db.request_task_confirmation(second, "Go on?", &["Yes".into(), "No".into()], None)
                .unwrap();
            assert_eq!(claim(leased), Some(third), "does not wait for the owner");
            db.fail_task(third, "boom", None).unwrap();
            db.cancel_task(second, None).unwrap();
            for parent in [second, third] {
                let child = task(&db, Some(parent));
                assert_eq!(claim(leased), Some(child));
                db.fail_task(child, "x", None).unwrap();
            }
            db.fail_task(unrelated, "x", None).unwrap();
        }
    }

    #[test]
    fn a_task_of_a_live_process_survives_waking_from_sleep() {
        let db = StateDb::open_in_memory().unwrap();
        let me = std::process::id();
        let id = task(&db, None);
        db.claim_next_queued_task_with_lease(me, 60_000, false)
            .unwrap()
            .unwrap();
        let sleep = || {
            let old = iso_before(chrono::Duration::hours(1));
            db.conn
                .execute("UPDATE tasks SET updated_at = ?1", params![old])
                .unwrap();
            db.conn
                .execute("UPDATE bot_leases SET expires_at = 1", [])
                .unwrap();
        };
        let recover = |pid: u32, grace: Duration| {
            db.recover_stale_running_tasks_after(pid, 120, grace)
                .unwrap()
                .len()
        };
        sleep();
        // Our own worker is known to be alive.
        assert_eq!(recover(me, Duration::ZERO), 0);
        assert_eq!(recover(me, Duration::ZERO), 0);

        // Another process sees only the old marks: it waits for a heartbeat first.
        let other = me.wrapping_add(1);
        let grace = Duration::from_millis(60);
        assert_eq!(recover(other, grace), 0);
        std::thread::sleep(grace);
        assert!(db.renew_task_lease_and_touch(id, 60_000).unwrap());
        assert_eq!(recover(other, grace), 0);
        // A second sleep starts a new grace period.
        sleep();
        assert_eq!(recover(other, grace), 0);
        // No heartbeat for the whole period: the worker is gone.
        std::thread::sleep(grace);
        assert_eq!(recover(other, grace), 1);
        let task = db.get_task(id).unwrap().unwrap();
        assert_eq!(task.stage, "recovered");
        db.release_lease(&format!("task-run:{id}")).unwrap();
    }

    #[test]
    fn a_run_that_could_not_write_its_end_is_recovered() {
        let db = StateDb::open_in_memory().unwrap();
        let me = std::process::id();
        let id = task(&db, None);
        db.claim_next_queued_task_with_lease(me, 60_000, false)
            .unwrap()
            .unwrap();
        let room = room(&db);
        let root = post(&db, &room);
        let room_key = room_run_lease_key(&room, root);
        assert!(db.try_acquire_lease(&room_key, 60_000).unwrap());
        assert!(db.recover_stale_running_tasks(me, 120).unwrap().is_empty());
        assert!(db.recover_orphan_handoffs().unwrap().is_empty());

        // The disk is full or locked while the worker wants to finish.
        db.conn.execute_batch("PRAGMA query_only = ON").unwrap();
        assert!(db.fail_task(id, "x", None).is_err());
        db.end_run_lease(&format!("task-run:{id}"));
        db.end_run_lease(&room_key);
        db.conn.execute_batch("PRAGMA query_only = OFF").unwrap();

        let recovered = db.recover_stale_running_tasks(me, 120).unwrap();
        assert_eq!(recovered.iter().map(|t| t.id).collect::<Vec<_>>(), [id]);
        assert_eq!(db.recover_orphan_handoffs().unwrap(), [(room, 2)]);
    }

    #[test]
    fn channel_state_goes_away_with_the_channel_cursor() {
        let db = StateDb::open_in_memory().unwrap();
        db.save_slack_threads_json("eng", "[]").unwrap();
        assert_eq!(db.slack_threads_json("eng").unwrap().as_deref(), Some("[]"));
        db.reset_channel_cursor("eng").unwrap();
        assert_eq!(db.slack_threads_json("eng").unwrap(), None);
        db.save_slack_threads_json("eng", "[]").unwrap();
        db.remove_channel("eng").unwrap();
        assert_eq!(db.slack_threads_json("eng").unwrap(), None);
    }
}
