//! What a bot sees of the conversation so far: the tasks a message follows up on, and the
//! team runs of the same chat. In a chat session the session tells which runs those are.
//! Without one, every message names the last task and the last run before it.

use crate::{estimate_tokens, ChatMessage};
use jeo_bot_policy::clean_written_text;
use jeo_bot_store::StateDb;
use jeo_bot_types::{DelegationRun, DelegationState, RoomMessage, TaskRecord, TaskState};
use std::collections::BTreeSet;

const HISTORY_MAX_MESSAGES: usize = 40;
const HISTORY_MAX_TOKENS: usize = 16_000;
/// Earlier turns a planner or a single worker gets as background.
const CONTEXT_EXCHANGES: usize = 2;
const CONTEXT_MAX_CHARS: usize = 4_000;
/// Longest way back through the messages of a chat without a session.
const MAX_LINKS: usize = 200;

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
        .without_sample(false)
    }

    /// The sample text of a dry run stands where an answer would be, but it is none.
    /// `dry_run`: the answer is known to consist of it.
    fn without_sample(self, dry_run: bool) -> Self {
        match &self.answer {
            Some(text) if dry_run || text.starts_with("[dry-run") => Self {
                answer: None,
                missing: TEST_RUN,
                ..self
            },
            _ => self,
        }
    }

    fn of_run(run: DelegationRun) -> Self {
        Self {
            at: run.created_at,
            request: run.request,
            answer: run.result,
            missing: missing_answer(run.state),
        }
        .without_sample(run.dry_run)
    }

    fn into_messages(self) -> [ChatMessage; 2] {
        let message = |role: &str, content: String| ChatMessage {
            role: role.to_string(),
            content: clean_written_text(&content),
        };
        let answer = self.answer.unwrap_or_else(|| self.missing.to_string());
        [message("user", self.request), message("assistant", answer)]
    }
}

/// The conversation before `task`, oldest turn first, cut to a bounded size from the front.
/// Team runs are not tasks of the session, so their request and result are added by time.
pub(crate) fn load_chat_history(db: &StateDb, task: &TaskRecord) -> Vec<ChatMessage> {
    let after_run = task.execution_options.after_run.as_deref();
    // In a session its own list of runs is complete.
    let after_run = after_run.filter(|_| task.session_id.is_none());
    let mut turns = linked_turns(db, &task.bot_slug, task.parent_task_id, after_run);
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

/// The turns of `bot_slug` from `parent` and `after_run` back to where their chain begins,
/// oldest first.
fn linked_turns(
    db: &StateDb,
    bot_slug: &str,
    parent: Option<u64>,
    after_run: Option<&str>,
) -> Vec<Exchange> {
    let (mut tasks, mut runs) = (BTreeSet::new(), BTreeSet::new());
    let mut turns = Vec::new();
    let mut next_tasks: Vec<u64> = parent.into_iter().collect();
    let mut next_runs: Vec<String> = after_run.map(str::to_string).into_iter().collect();
    while turns.len() < MAX_LINKS {
        if let Some(id) = next_tasks.pop() {
            let task = db.get_task(id).ok().flatten();
            let Some(task) = task.filter(|t| t.bot_slug == bot_slug && tasks.insert(t.id)) else {
                continue;
            };
            next_tasks.extend(task.parent_task_id);
            if task.session_id.is_none() {
                next_runs.extend(task.execution_options.after_run.clone());
            }
            turns.push(Exchange::of_task(task));
        } else if let Some(id) = next_runs.pop() {
            let run = db.get_delegation(&id).ok().flatten();
            let Some(run) = run.filter(|r| r.host_slug == bot_slug && runs.insert(r.id.clone()))
            else {
                continue;
            };
            let chat = db.delegation_chat(&run.id).unwrap_or_default();
            next_tasks.extend(chat.parent_task_id);
            next_runs.extend(chat.after_run);
            turns.push(Exchange::of_run(run));
        } else {
            break;
        }
    }
    turns.reverse();
    if !runs.is_empty() {
        turns.sort_by(|a, b| a.at.cmp(&b.at));
    }
    turns
}

fn missing_answer(state: DelegationState) -> &'static str {
    match state {
        DelegationState::Cancelled => "[No answer: cancelled]",
        DelegationState::Failed | DelegationState::Done => "[No answer: failed]",
        _ => "[No answer yet: the team is at work on it]",
    }
}

/// Team runs of a session that began before `before`, newest first, open ones too.
fn session_runs(db: &StateDb, session: &str, before: &str, limit: usize) -> Vec<Exchange> {
    let runs = db
        .list_session_run_exchanges(session, before, limit)
        .unwrap_or_default();
    runs.into_iter()
        .map(|r| {
            Exchange {
                at: r.created_at,
                request: r.request,
                answer: r.result,
                missing: missing_answer(r.state),
            }
            .without_sample(r.dry_run)
        })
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
    as_context(turns)
}

/// `recent_context` for a message of a chat without a session: what was said before it
/// (`history`, if the screen keeps it itself), or else the messages it is linked to.
pub(crate) fn linked_context(
    db: &StateDb,
    bot_slug: &str,
    history: &[ChatMessage],
    parent: Option<u64>,
    after_run: Option<&str>,
) -> String {
    if history.is_empty() {
        return as_context(linked_turns(db, bot_slug, parent, after_run));
    }
    let mut turns: Vec<Exchange> = Vec::new();
    for message in history {
        match turns.last_mut() {
            Some(turn) if message.role == "assistant" => {
                turn.answer = Some(message.content.clone());
            }
            _ => turns.push(Exchange {
                at: String::new(),
                request: message.content.clone(),
                answer: None,
                missing: "[No answer]",
            }),
        }
    }
    as_context(turns)
}

/// The last of these turns as plain text.
fn as_context(turns: Vec<Exchange>) -> String {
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
