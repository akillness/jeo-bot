//! What a bot sees of the conversation so far: the chain of tasks a message follows up on,
//! and the team runs of the same chat session.

use crate::{estimate_tokens, ChatMessage};
use jeo_bot_store::StateDb;
use jeo_bot_types::{DelegationState, RoomMessage, TaskRecord, TaskState};
use std::collections::BTreeSet;

const HISTORY_MAX_MESSAGES: usize = 40;
const HISTORY_MAX_TOKENS: usize = 16_000;
/// Earlier turns a planner or a single worker gets as background.
const CONTEXT_EXCHANGES: usize = 2;
const CONTEXT_MAX_CHARS: usize = 4_000;

/// Stands where a dry run left its sample text, which is no answer.
const TEST_RUN: &str = "[No answer: this was a test run]";

/// The last messages of a room for a prompt, without the sample text of dry runs.
pub(crate) fn load_room_history(db: &StateDb, room_id: &str, limit: usize) -> Vec<RoomMessage> {
    let mut messages = db.recent_room_messages(room_id, limit).unwrap_or_default();
    for message in &mut messages {
        // Sample text names the bot that sent it, so nothing that the owner wrote matches.
        let sample = format!("[dry-run:{}", message.sender);
        if message.text.starts_with(&sample) {
            message.text = TEST_RUN.to_string();
        }
    }
    messages
}

/// One question and its answer.
struct Exchange {
    /// ISO time of the question; sorts as text.
    at: String,
    request: String,
    answer: Option<String>,
    /// Stands in for a missing answer, or the agent would take the open question as new.
    missing: &'static str,
}

impl Exchange {
    fn of_task(task: TaskRecord) -> Self {
        Self {
            missing: match task.state {
                TaskState::NeedsConfirm => "[No answer yet: waiting for the owner's confirmation]",
                TaskState::Cancelled => "[No answer: cancelled]",
                TaskState::Failed => "[No answer: failed]",
                _ => "[No answer yet]",
            },
            at: task.created_at,
            request: task.prompt,
            answer: task.result_text,
        }
        .without_sample()
    }

    /// The sample text of a dry run stands where an answer would be, but it is none.
    fn without_sample(self) -> Self {
        match &self.answer {
            Some(text) if text.starts_with("[dry-run") => Self {
                answer: None,
                missing: TEST_RUN,
                ..self
            },
            _ => self,
        }
    }

    fn into_messages(self) -> [ChatMessage; 2] {
        let message = |role: &str, content: String| ChatMessage {
            role: role.to_string(),
            content,
        };
        let answer = self.answer.unwrap_or_else(|| self.missing.to_string());
        [message("user", self.request), message("assistant", answer)]
    }
}

/// The conversation before `task`, oldest turn first, cut to a bounded size from the front.
/// Team runs are not tasks of the session, so their request and result are added by time.
pub(crate) fn load_chat_history(db: &StateDb, task: &TaskRecord) -> Vec<ChatMessage> {
    let mut turns = match task.parent_task_id {
        Some(parent) => parent_chain(db, &task.bot_slug, parent),
        None => Vec::new(),
    };
    if let Some(session) = &task.session_id {
        let limit = HISTORY_MAX_MESSAGES / 2;
        turns.extend(session_runs(db, session, &task.created_at, limit));
        // Stable, so turns of the chain keep their order whatever the clock did.
        turns.sort_by(|a, b| a.at.cmp(&b.at));
    }

    let turns: Vec<[ChatMessage; 2]> = turns.into_iter().map(Exchange::into_messages).collect();
    let mut messages = 0;
    let mut tokens = 0;
    let mut keep = 0;
    for turn in turns.iter().rev() {
        messages += turn.len();
        tokens += turn
            .iter()
            .map(|m| estimate_tokens(&m.content))
            .sum::<usize>();
        // The last turn always stays, however long it is.
        if keep > 0 && (messages > HISTORY_MAX_MESSAGES || tokens > HISTORY_MAX_TOKENS) {
            break;
        }
        keep += 1;
    }
    let skip = turns.len() - keep;
    turns.into_iter().skip(skip).flatten().collect()
}

/// The turns from `parent` back to the start of its chain, oldest first.
fn parent_chain(db: &StateDb, bot_slug: &str, parent: u64) -> Vec<Exchange> {
    let mut seen = BTreeSet::new();
    let mut turns = Vec::new();
    let mut cursor = Some(parent);
    while let Some(id) = cursor.filter(|id| seen.insert(*id)) {
        let Some(task) = db.get_task(id).ok().flatten() else {
            break;
        };
        if task.bot_slug != bot_slug {
            break;
        }
        cursor = task.parent_task_id;
        turns.push(Exchange::of_task(task));
    }
    turns.reverse();
    turns
}

/// Finished team runs of a session that began before `before`, newest first.
fn session_runs(db: &StateDb, session: &str, before: &str, limit: usize) -> Vec<Exchange> {
    let runs = db
        .list_session_run_exchanges(session, limit)
        .unwrap_or_default();
    runs.into_iter()
        .filter(|r| r.created_at.as_str() < before)
        .map(|r| Exchange {
            at: r.created_at,
            request: r.request,
            answer: r.result,
            missing: match r.state {
                DelegationState::Cancelled => "[No answer: cancelled]",
                _ => "[No answer: failed]",
            },
        })
        .map(Exchange::without_sample)
        .collect()
}

/// The last turns of a session before `before`, as plain text for a `<team-context>` block.
/// Empty when there are none.
pub(crate) fn recent_context(db: &StateDb, session: &str, before: &str) -> String {
    let limit = CONTEXT_EXCHANGES * 4;
    let mut turns = session_runs(db, session, before, CONTEXT_EXCHANGES);
    let tasks = db.list_tasks_by_session(session, limit).unwrap_or_default();
    turns.extend(
        tasks
            .into_iter()
            .filter(|t| t.created_at.as_str() < before && t.result_text.is_some())
            .map(Exchange::of_task),
    );
    turns.sort_by(|a, b| a.at.cmp(&b.at));
    let skip = turns.len().saturating_sub(CONTEXT_EXCHANGES);
    let turns: Vec<Exchange> = turns.into_iter().skip(skip).collect();
    // Every part gets the same share, so a long answer does not push out the question.
    let share = CONTEXT_MAX_CHARS / (turns.len().max(1) * 2) - "\nAnswer: ".len();
    let mut out = Vec::new();
    for turn in turns {
        let answer = turn.answer.as_deref().unwrap_or(turn.missing);
        out.push(format!("Owner: {}", cut(&turn.request, share)));
        out.push(format!("Answer: {}", cut(answer, share)));
    }
    out.join("\n")
}

/// `text` without surrounding space, at most `max` characters, with a mark where it was cut.
pub(crate) fn cut(text: &str, max: usize) -> String {
    const MARK: &str = " [cut]";
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(MARK.len());
    let end = text.char_indices().nth(keep).map_or(text.len(), |(i, _)| i);
    format!("{}{MARK}", text[..end].trim_end())
}
