//! What a team run knows about the chat it came from, and what keeps it from getting stuck.

use super::{bump_team_rev, stored_text, DelegatedTaskLink, NewDelegationInput};
use crate::{redact_json_value, NewTaskInput, StateDb, StoreError};
use jeo_bot_types::{DelegationOrigin, DelegationRun, RouteReason, TaskRecord};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

/// The place of a run in a chat without a session. A run is no task, so nothing else says
/// which messages came before it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunChat {
    /// The last turns before the request, as plain text.
    pub context: String,
    /// The host's own answer before the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_task_id: Option<u64>,
    /// The team run before the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after_run: Option<String>,
}

impl StoreError {
    /// Another process is using the database; the same call may work in a moment.
    pub fn is_busy(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
        let Self::Sqlite(e) = self else { return false };
        matches!(e.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked))
    }
}

impl StateDb {
    /// `create_delegation` for a message of a chat without a session.
    pub fn create_delegation_in_chat(
        &self,
        input: NewDelegationInput,
        chat: &RunChat,
    ) -> Result<DelegationRun, StoreError> {
        let chat = redact_json_value(&serde_json::to_value(chat)?).to_string();
        self.with_savepoint("sp_create_delegation_in_chat", |conn| {
            let run = self.create_delegation(input)?;
            conn.execute(
                "UPDATE delegations SET chat_json = ?2 WHERE id = ?1",
                params![run.id, chat],
            )?;
            Ok(run)
        })
    }

    /// What `create_delegation_in_chat` was given; empty for any other run.
    pub fn delegation_chat(&self, run_id: &str) -> Result<RunChat, StoreError> {
        let raw: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT chat_json FROM delegations WHERE id = ?1",
                params![run_id],
                |r| r.get(0),
            )
            .optional()?;
        match raw.flatten() {
            Some(raw) => Ok(serde_json::from_str(&raw)?),
            None => Ok(RunChat::default()),
        }
    }

    /// The newest run that a chat message to `host` started outside of a session, from the
    /// same kind of screen. Runs from before a chat reset do not count: `after_task` is the
    /// newest task at that time.
    pub fn latest_chat_run(
        &self,
        host: &str,
        origin: DelegationOrigin,
        after_task: u64,
    ) -> Result<Option<String>, StoreError> {
        let after = i64::try_from(after_task).unwrap_or(i64::MAX - 1);
        Ok(self
            .conn
            .query_row(
                "SELECT d.id FROM delegations d
                 WHERE d.host_bot_slug = ?1 AND d.session_id IS NULL AND d.origin = ?2
                   AND d.gate_json IS NOT NULL
                   AND COALESCE((SELECT MIN(t.id) FROM tasks t WHERE t.delegation_id = d.id),
                                ?3 + 1) > ?3
                 ORDER BY d.created_at DESC, d.id DESC LIMIT 1",
                params![host, origin.as_str(), after],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Give an item to a bot and create its task, both or neither. A start that fails leaves
    /// no trace, so it does not count as activity of the run.
    pub fn start_item_task(
        &self,
        run_id: &str,
        (item_id, lane): (i64, &str),
        route: &RouteReason,
        input: NewTaskInput,
        confirm: Option<(&str, &[String])>,
    ) -> Result<TaskRecord, StoreError> {
        self.with_savepoint("sp_start_item_task", |conn| {
            self.set_item_route(item_id, &input.bot_slug, route)?;
            let link = DelegatedTaskLink::Item { item_id, lane };
            let task = self.create_delegated_task(run_id, link, input, confirm, None)?;
            conn.execute(
                "UPDATE delegation_items SET error_text = NULL WHERE id = ?1",
                params![item_id],
            )?;
            Ok(task)
        })
    }

    /// Say why an open run, or one of its open items, does not move, or take that back with
    /// `None`. It shows up as the error of the run or item. This is no progress, so the run's
    /// `updated_at` stays. Returns whether anything changed.
    pub fn note_run_trouble(
        &self,
        run_id: &str,
        item_id: Option<i64>,
        note: Option<&str>,
    ) -> Result<bool, StoreError> {
        let note = note.map(stored_text);
        self.with_savepoint("sp_note_run_trouble", |conn| {
            let changed = match item_id {
                Some(item) => conn.execute(
                    "UPDATE delegation_items SET error_text = ?3
                     WHERE id = ?2 AND delegation_id = ?1 AND final_state IS NULL
                       AND error_text IS NOT ?3",
                    params![run_id, item, note],
                )?,
                None => conn.execute(
                    "UPDATE delegations SET error_text = ?2
                     WHERE id = ?1 AND state NOT IN ('done','failed','cancelled')
                       AND error_text IS NOT ?2",
                    params![run_id, note],
                )?,
            };
            if changed > 0 {
                bump_team_rev(conn)?;
            }
            Ok(changed > 0)
        })
    }
}
