//! One `room_post` call: who owns it, and how its bots failed.

use crate::channels::is_permanent_error;
use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::redact_secrets;
use jeo_bot_store::{room_run_lease_key, StateDb, ROOM_RUN_LEASE_TTL_MS};
use jeo_bot_types::RoomHandoff;
use serde_json::json;

/// Why a bot in a room did not answer.
#[derive(Debug, Clone)]
pub struct RoomHandoffFailure {
    pub to_bot: String,
    pub message: String,
    /// Asking again would fail the same way.
    pub permanent: bool,
}

impl RoomHandoffFailure {
    pub(crate) fn permanent(handoff: &RoomHandoff, message: &str) -> Self {
        Self {
            to_bot: handoff.to_bot.clone(),
            message: message.to_string(),
            permanent: true,
        }
    }

    pub(crate) fn temporary(handoff: &RoomHandoff, message: &str) -> Self {
        Self {
            permanent: false,
            ..Self::permanent(handoff, message)
        }
    }
}

/// Error text for the handoff row, plus what a caller needs to decide about a retry.
pub(crate) struct HandoffError {
    pub message: String,
    pub permanent: bool,
}

impl HandoffError {
    pub fn permanent(message: String) -> Self {
        Self {
            message,
            permanent: true,
        }
    }
}

impl From<BotsError> for HandoffError {
    fn from(err: BotsError) -> Self {
        Self {
            message: err.to_string(),
            permanent: is_permanent_error(&err),
        }
    }
}

/// Marks one human room message as being answered by this process. However the run ends,
/// no handoff of that message stays queued or running.
pub(crate) struct RoomRunGuard<'a> {
    db: &'a StateDb,
    room_id: &'a str,
    root_human_seq: u64,
    lease_key: String,
    owned: bool,
}

impl<'a> RoomRunGuard<'a> {
    pub fn start(
        db: &'a StateDb,
        room_id: &'a str,
        root_human_seq: u64,
    ) -> Result<Self, BotsError> {
        let mut guard = Self {
            db,
            room_id,
            root_human_seq,
            lease_key: room_run_lease_key(room_id, root_human_seq),
            owned: true,
        };
        if db.try_acquire_lease(&guard.lease_key, ROOM_RUN_LEASE_TTL_MS)? {
            return Ok(guard);
        }
        guard.owned = false;
        Err(BotsError::RoomHandoff {
            bot: room_id.to_string(),
            message: "this message is still being answered".to_string(),
            permanent: false,
        })
    }

    pub fn keep_alive(&self) {
        let _ = self.db.renew_lease(&self.lease_key, ROOM_RUN_LEASE_TTL_MS);
    }
}

impl Drop for RoomRunGuard<'_> {
    fn drop(&mut self) {
        if self.owned {
            let _ = self.db.fail_open_room_handoffs(
                self.room_id,
                self.root_human_seq,
                "room_post_aborted",
            );
            let _ = self.db.release_lease(&self.lease_key);
        }
    }
}

impl BotOrchestrator {
    /// Fail room handoffs whose process died, so that no room shows a bot as working for
    /// ever. Cheap when there is nothing to do.
    pub fn recover_orphan_room_handoffs(&self) -> Result<usize, BotsError> {
        let db = self.home.open_db()?;
        let recovered = db.recover_orphan_handoffs()?;
        let mut total = 0;
        for (room_id, count) in recovered {
            total += count;
            let _ = db.append_audit_event(
                "room",
                "handoffs_recovered",
                None,
                Some(&room_id),
                json!({ "failed_handoffs": count }),
            );
        }
        Ok(total)
    }

    /// Record that a room post failed after the caller was already told it was accepted.
    pub fn record_room_post_failure(&self, room_id: &str, err: &BotsError) {
        let error = redact_secrets(&err.to_string()).text;
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                "room",
                "post_failed",
                None,
                Some(room_id),
                json!({ "error": error }),
            );
        }
    }
}

#[cfg(all(test, unix))]
#[path = "room_run_tests.rs"]
mod tests;
