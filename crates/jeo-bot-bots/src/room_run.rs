//! One `room_post` call: who owns it, and how its bots failed.

use crate::channels::is_permanent_error;
use crate::{BotOrchestrator, BotsError, CancelToken};
use jeo_bot_ai::AiError;
use jeo_bot_policy::redact_secrets;
use jeo_bot_store::{room_run_lease_key, BotHome, StateDb, ROOM_RUN_LEASE_TTL_MS};
use jeo_bot_types::{HandoffStatus, RequestOrigin, RoomHandoff};
use serde_json::json;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

/// How soon a room Stop reaches the agent that is answering.
const STOP_POLL_INTERVAL: Duration = Duration::from_millis(250);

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

    pub fn temporary(message: String) -> Self {
        Self {
            message,
            permanent: false,
        }
    }
}

/// Close a handoff that ended without a reply. One that Stop has already closed keeps that
/// state, and counts as no failure.
pub(crate) fn close_failed_handoff(
    db: &StateDb,
    mut handoff: RoomHandoff,
    err: HandoffError,
    failures: &mut Vec<RoomHandoffFailure>,
) -> Result<RoomHandoff, BotsError> {
    if db.room_handoff_status(&handoff.id)? == Some(HandoffStatus::CancelledByStop) {
        handoff.status = HandoffStatus::CancelledByStop;
        handoff.error = Some("stop_room requested".to_string());
        return Ok(handoff);
    }
    db.fail_handoff(&handoff.id, &err.message)?;
    failures.push(RoomHandoffFailure {
        to_bot: handoff.to_bot.clone(),
        message: err.message.clone(),
        permanent: err.permanent,
    });
    handoff.status = HandoffStatus::DeadMail;
    handoff.error = Some(err.message);
    Ok(handoff)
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
            self.db.end_run_lease(&self.lease_key);
        }
    }
}

/// Stops the agent of one handoff as soon as the handoff is no longer `running`: the owner
/// pressed Stop, in this process or in another one, or removed the room or the bot. The
/// reply would be refused anyway. Watches until it is dropped.
pub(crate) struct HandoffWatch {
    done: Option<Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl HandoffWatch {
    pub fn start(home: &BotHome, handoff_id: &str, turn: CancelToken) -> Self {
        let (done, finished) = channel();
        let (home, id) = (home.clone(), handoff_id.to_string());
        let thread = thread::Builder::new()
            .name("jbs-room-turn".to_string())
            .spawn(move || {
                let mut db = None;
                while finished.recv_timeout(STOP_POLL_INTERVAL) == Err(RecvTimeoutError::Timeout) {
                    if db.is_none() {
                        db = home.open_db().ok();
                    }
                    // A database problem is no reason to throw an answer away.
                    let status = db.as_ref().map(|db| db.room_handoff_status(&id));
                    if status.is_some_and(|s| s.is_ok_and(|s| s != Some(HandoffStatus::Running))) {
                        turn.cancel();
                        return;
                    }
                }
            })
            .ok();
        Self {
            done: Some(done),
            thread,
        }
    }
}

impl Drop for HandoffWatch {
    fn drop(&mut self) {
        self.done.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Who the prompt of a room turn counts as coming from.
///
/// A room turn quotes the messages before it. In a room that Slack or Discord users write
/// to, that text could tell an agent with tools to read files of this machine, also when it
/// is the owner who asks. So every turn in such a room follows the rule for channel users
/// (`RequestOrigin::requires_toolless_chat`), whoever posted the message. It holds for the
/// whole room and for good: replies repeat what strangers wrote, and a removed channel does
/// not remove their messages. Rooms no channel user has written to are not affected.
pub(crate) fn room_turn_origin(
    db: &StateDb,
    room_id: &str,
    posted_by: RequestOrigin,
) -> Result<RequestOrigin, BotsError> {
    if posted_by.requires_toolless_chat() || !db.room_has_channel_messages(room_id)? {
        return Ok(posted_by);
    }
    Ok(RequestOrigin::Channel)
}

/// The owner sees this for their own message, so say what it is about the room.
pub(crate) fn room_turn_error(err: BotsError, posted_by: RequestOrigin) -> HandoffError {
    let refused = matches!(err, BotsError::Ai(AiError::ToollessChatRequired { .. }));
    let mut err = HandoffError::from(err);
    if refused && !posted_by.requires_toolless_chat() {
        err.message = "Slack or Discord users write in this room, and their messages are part of the prompt. The agent of this bot can read files on this computer, so it does not answer here. Ask it in another room or in a direct chat, or give the bot the claude, pi or jeo agent or an API provider".to_string();
    }
    err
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
