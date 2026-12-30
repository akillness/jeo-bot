//! Steps of a team run that fail for a reason nobody planned for: a settings file that cannot
//! be read, a missing folder, a full disk. They are tried again for a while. Then the item,
//! or the run, ends and says why, instead of waiting forever.

use crate::team_run::AdvanceOutcome;
use crate::team_text;
use crate::{BotOrchestrator, BotsError};
use jeo_bot_store::{StateDb, StoreError};
use jeo_bot_types::{DelegationRun, DelegationState};
use serde_json::json;
use std::collections::BTreeMap;

/// How long, and how often at least, a failing step is tried. Both must be used up, so a
/// computer that slept does not cost a run its second try.
const PATIENCE_SECS: i64 = 120;
const MIN_TRIES: u32 = 5;
const AUDIT_CATEGORY: &str = "team";

#[derive(Debug, Clone, Copy)]
struct Trouble {
    since: i64,
    last: i64,
    tries: u32,
}

/// What does not work right now, by run and item. `None` is the run itself. Kept in memory:
/// after a restart everything gets a fresh chance.
#[derive(Debug, Default)]
pub(crate) struct TroubleLog(BTreeMap<(String, Option<i64>), Trouble>);

impl TroubleLog {
    /// Count another failure and return how it stands with this step now.
    fn count(&mut self, key: (String, Option<i64>), now: i64) -> Trouble {
        // What has not failed for a while works again, or its run is gone.
        self.0.retain(|_, t| now - t.last <= PATIENCE_SECS);
        let trouble = self.0.entry(key).or_insert(Trouble {
            since: now,
            last: now,
            tries: 0,
        });
        trouble.last = now;
        trouble.tries += 1;
        *trouble
    }

    fn get(&self, key: &(String, Option<i64>)) -> Option<Trouble> {
        self.0.get(key).copied()
    }
}

impl Trouble {
    fn is_over(self, now: i64) -> bool {
        self.tries >= MIN_TRIES && now - self.since >= PATIENCE_SECS
    }
}

/// Somebody else was faster, there is no room, or the database is in use. The next look
/// decides; this is no trouble.
pub(crate) fn is_passing(e: &BotsError) -> bool {
    match e {
        BotsError::Store(StoreError::Conflict(_)) => true,
        BotsError::Store(e) => e.is_busy(),
        _ => false,
    }
}

/// Trying the same thing again cannot help.
fn is_final(e: &BotsError) -> bool {
    matches!(
        e,
        BotsError::InvalidArg(_) | BotsError::Store(StoreError::InvalidArg(_))
    )
}

/// An error without the technical words in front of it.
pub(crate) fn plain_error(text: &str) -> &str {
    let mut text = text.trim();
    while let Some(rest) = ["store error: ", "invalid argument: ", "conflict: "]
        .iter()
        .find_map(|head| text.strip_prefix(head))
    {
        text = rest.trim_start();
    }
    text
}

impl BotOrchestrator {
    /// The error in words, with the name of the file when a settings file is the cause.
    fn explain_trouble(&self, e: &BotsError) -> String {
        let broken = [
            ("team.json", self.team_config().err()),
            (
                "router.json",
                self.home.load_router_config().err().map(BotsError::from),
            ),
        ];
        let text = e.to_string();
        let same = |cause: &BotsError| cause.to_string() == text;
        let file = broken.iter().find(|(_, e)| e.as_ref().is_some_and(same));
        let text = plain_error(&text);
        match file {
            Some((file, _)) => format!("{file} cannot be used ({text})"),
            None => text.to_string(),
        }
    }

    /// Whether one more failure of this step is the last one. Counts nothing.
    pub(crate) fn is_last_try(&self, run_id: &str, e: &BotsError, now: i64) -> bool {
        if is_passing(e) {
            return false;
        }
        let known = self
            .runtime_hub()
            .team
            .troubles()
            .get(&(run_id.to_string(), None));
        let next = |t: Trouble| Trouble {
            tries: t.tries + 1,
            ..t
        };
        is_final(e) || known.is_some_and(|t| next(t).is_over(now))
    }

    /// A step for `item`, or for the whole run, has failed. Says so on the run and returns
    /// `None` while it is worth trying on, and the reason once it is not. With `keep` it is
    /// never the last try.
    pub(crate) fn step_failed(
        &self,
        db: &StateDb,
        (run, item): (&DelegationRun, Option<i64>),
        e: &BotsError,
        keep: bool,
        now: i64,
    ) -> Option<String> {
        let why = self.explain_trouble(e);
        let key = (run.id.clone(), item);
        let trouble = self.runtime_hub().team.troubles().count(key, now);
        let ordinal = item.and_then(|id| run.items.iter().find(|i| i.id == id));
        let ordinal = ordinal.map(|i| i.ordinal);
        let log = |action: &str| {
            let detail = json!({
                "run": run.id, "item": ordinal, "tries": trouble.tries, "error": why,
            });
            let host = Some(run.host_slug.as_str());
            let _ = db.append_audit_event(AUDIT_CATEGORY, action, host, None, detail);
        };
        if !keep && (is_final(e) || trouble.is_over(now)) {
            log("step_given_up");
            return Some(why);
        }
        if trouble.tries == 1 {
            log("step_failed");
        }
        let note = team_text::trying_again(run, &why);
        let _ = db.note_run_trouble(&run.id, item, Some(&note));
        None
    }

    /// A visit to a run has failed as a whole. The run ends once that has lasted too long and
    /// nothing of it is at work any more.
    pub(crate) fn visit_failed(
        &self,
        id: &str,
        e: &BotsError,
        now: i64,
    ) -> Result<AdvanceOutcome, BotsError> {
        if is_passing(e) {
            return Ok(AdvanceOutcome::Idle);
        }
        let db = self.home.open_db()?;
        let Some(run) = db.get_delegation(id)?.filter(|r| !r.state.is_terminal()) else {
            return Ok(AdvanceOutcome::Finished);
        };
        // What a bot is doing right now can still be saved, also when this run cannot move.
        let live = db.list_live_team_tasks()?;
        let working = live.iter().any(|t| t.run_id == id && !t.queued);
        let Some(why) = self.step_failed(&db, (&run, None), e, working, now) else {
            return Ok(AdvanceOutcome::Idle);
        };
        let error = team_text::could_not_go_on(&run, &why);
        let end = DelegationState::Failed;
        db.update_delegation_state(id, run.state, end, None, Some(&error))?;
        Ok(AdvanceOutcome::Finished)
    }
}
