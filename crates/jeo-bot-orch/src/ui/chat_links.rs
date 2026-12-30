//! Which team run came before a message of a chat without a session. The page only knows
//! which task a message continues, and a run is no task.

use jeo_bot_store::{BotHome, StateDb, StoreError};

/// The last run before a message to `bot` that continues `parent`. `after_task`: the newest
/// task when the owner reset this chat. `picked`: the owner chose `parent`; then its own
/// chain counts and nothing else.
pub(super) fn last_run(
    home: &BotHome,
    bot: &str,
    parent: Option<u64>,
    picked: bool,
    after_task: u64,
) -> Option<String> {
    let db = home.open_db().ok()?;
    find(&db, bot, parent, picked, after_task).ok().flatten()
}

fn find(
    db: &StateDb,
    bot: &str,
    parent: Option<u64>,
    picked: bool,
    after_task: u64,
) -> Result<Option<String>, StoreError> {
    let Some(run) = db.latest_chat_run(bot, after_task)? else {
        return Ok(None);
    };
    let answer = db.latest_chat_answer(bot, after_task)?;
    let belongs = match (parent, answer) {
        (Some(parent), Some(answer)) if picked => parent == answer.id,
        (Some(_), _) => !picked,
        // The page continues the last answer unless the owner said not to.
        (None, Some(answer)) => answer.created_at < run.created_at,
        (None, None) => true,
    };
    Ok(belongs.then_some(run.id))
}
