//! Team work that a chat message has started, in the TUI and in plain chat.

use crate::tui::render::sanitize_tui_text;
use crate::tui::TuiApp;
use crate::ReplHistory;
use jeo_bot_bots::{
    AskOptions, BotOrchestrator, ChatSubmission, SubmitTaskOptions, TaskExecutor, TeamTry,
};
use jeo_bot_types::{
    DelegationItem, DelegationOrigin, DelegationRun, DelegationState, ItemAction, OwnerQuestion,
    TaskState,
};
use std::collections::BTreeMap;
use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(250);
/// A run counts as waiting for the owner when nothing else has moved for this long.
const QUIET: Duration = Duration::from_millis(1_500);
const TITLE_CHARS: usize = 60;

fn short(text: &str) -> String {
    let line = sanitize_tui_text(text);
    let line: Vec<&str> = line.split_whitespace().collect();
    line.join(" ").chars().take(TITLE_CHARS).collect()
}

/// What only the owner can decide about a run, besides the confirmation cards of its tasks,
/// each with how to answer. `approve` and `resolve` start the commands to show.
fn questions(run: &DelegationRun, approve: &str, resolve: &str) -> Vec<String> {
    if run.state == DelegationState::AwaitingApproval {
        return vec![format!("The plan is ready. To start it: {approve}")];
    }
    let ask = |item: &DelegationItem| {
        let (what, answers) = match item.ask_owner? {
            OwnerQuestion::OutcomeUnknown => (
                "may have changed files, and it is unclear whether it worked. Check the workspace",
                "done|retry|stop",
            ),
            OwnerQuestion::NoWorker => (
                "changes files, and no bot may do that right now",
                "retry|stop",
            ),
        };
        let (ordinal, title) = (item.ordinal, short(&item.title));
        Some(format!(
            "Part {ordinal} \"{title}\" {what}. Answer with: {resolve} {ordinal} {answers}"
        ))
    };
    run.items.iter().filter_map(ask).collect()
}

/// Runs that this TUI session has started.
#[derive(Default)]
pub(crate) struct TuiRuns {
    open: Vec<String>,
    /// What was said last about each run, so that a notice appears once.
    said: BTreeMap<String, String>,
}

impl TuiRuns {
    pub(crate) fn add(&mut self, run: &DelegationRun) {
        self.open.push(run.id.clone());
    }

    /// Put finished answers on the screen and say what the owner must decide.
    pub(crate) fn refresh(&mut self, orch: &BotOrchestrator, app: &mut TuiApp) {
        let mut open = std::mem::take(&mut self.open);
        open.retain(|id| {
            let Ok(run) = orch.show_team_run(id) else {
                return false;
            };
            if run.state.is_terminal() {
                app.notice = Some(finished(&run, app));
                return false;
            }
            let approve = format!("jbs team approve {id}");
            let resolve = format!("jbs team resolve {id}");
            let ask = questions(&run, &approve, &resolve).join(" ");
            if !ask.is_empty() && self.said.get(id) != Some(&ask) {
                app.notice = Some(ask.clone());
                self.said.insert(id.clone(), ask);
            }
            true
        });
        self.open = open;
    }
}

/// Keep the answer with the task that wrote the last step, and say where it is.
fn finished(run: &DelegationRun, app: &mut TuiApp) -> String {
    let error = run.error.as_deref().map(sanitize_tui_text);
    let error = error.unwrap_or_default().replace('\n', " ");
    let Some(answer) = run.result.as_ref() else {
        return format!("Team run {} {}: {error}", run.id, run.state);
    };
    let mut done = run.items.iter().rev().filter(|i| i.state == "done");
    let task = run
        .synthesis_task_id
        .or_else(|| done.find_map(|i| i.task_id))
        .or(run.plan_task_id);
    let Some(task) = task else {
        return format!("Team run {} is done.", run.id);
    };
    let mut text = answer.clone();
    if !error.is_empty() {
        text += &format!("\n\n{error}");
    }
    app.team_answers.insert(task, text);
    format!("The team is done: #{task} has the answer")
}

/// The team in plain chat. The bots work in this process, so it starts an executor with the
/// first run and keeps it until the chat ends.
#[derive(Default)]
pub(crate) struct PlainTeam {
    exec: Option<TaskExecutor>,
    /// Run, bot and message whose answer is still missing.
    open: Option<(String, String, String)>,
}

impl PlainTeam {
    /// Give a message to the team if it is one for it, and print what comes of it. Returns
    /// `false` when the bot answers itself.
    pub(crate) fn take(
        &mut self,
        orch: &BotOrchestrator,
        history: &mut ReplHistory,
        (slug, prompt): (&str, &str),
        ask: &AskOptions,
        out: &mut impl Write,
    ) -> bool {
        let chat = ChatSubmission {
            bot_slug: slug.to_string(),
            prompt: prompt.to_string(),
            opts: SubmitTaskOptions {
                ask: ask.clone(),
                ..SubmitTaskOptions::default()
            },
            origin: DelegationOrigin::Cli,
            auto_parent: true,
        };
        let run = match orch.offer_to_team(self.exec.as_ref(), &chat) {
            TeamTry::Started(run) => run,
            TeamTry::HostAnswers(notice) => {
                if let Some(notice) = notice {
                    let _ = writeln!(out, "  {}", sanitize_tui_text(&notice));
                }
                return false;
            }
        };
        if self.exec.is_none() {
            let engine = BotOrchestrator::new(orch.home.clone());
            match TaskExecutor::start_with_options(engine, None, ask.dry_run) {
                Ok(exec) => self.exec = Some(exec),
                Err(e) => {
                    let _ = orch.cancel_team_run(&run.id, Some("the team could not start"));
                    let _ = writeln!(out, "  The team could not start: {e}");
                    return false;
                }
            }
        }
        let _ = writeln!(out, "  The team works on it ({}).", run.id);
        self.open = Some((run.id, slug.to_string(), prompt.to_string()));
        self.follow(orch, history, out);
        true
    }

    /// Show the open run until it is over or needs the owner.
    pub(crate) fn follow(
        &mut self,
        orch: &BotOrchestrator,
        history: &mut ReplHistory,
        out: &mut impl Write,
    ) {
        let Some((id, slug, prompt)) = self.open.clone() else {
            return;
        };
        let mut shown: BTreeMap<u32, String> = BTreeMap::new();
        let mut moved_at = Instant::now();
        let mut state = None;
        let run = loop {
            let Ok(run) = orch.show_team_run(&id) else {
                self.open = None;
                return;
            };
            for item in &run.items {
                let line = item_line(item);
                if shown.get(&item.ordinal) != Some(&line) {
                    let _ = writeln!(out, "  {line}");
                    shown.insert(item.ordinal, line);
                    moved_at = Instant::now();
                }
            }
            if state != Some(run.state) {
                state = Some(run.state);
                moved_at = Instant::now();
            }
            if run.state.is_terminal() {
                break run;
            }
            if moved_at.elapsed() >= QUIET && needs_owner(orch, &run) {
                break run;
            }
            thread::sleep(POLL);
        };
        if !run.state.is_terminal() {
            print_questions(orch, &run, out);
            return;
        }
        self.open = None;
        if let Some(answer) = &run.result {
            let _ = writeln!(out, "{}", sanitize_tui_text(answer));
            history.record(&slug, &prompt, answer);
        }
        if let Some(error) = &run.error {
            let error = sanitize_tui_text(error);
            let _ = match run.state {
                DelegationState::Done => writeln!(out, "  note: {error}"),
                state => writeln!(out, "error: the team run is {state}: {error}"),
            };
        }
    }

    /// `/team`, `/team approve` and `/team <part> done|retry|stop`.
    pub(crate) fn command(
        &mut self,
        orch: &BotOrchestrator,
        history: &mut ReplHistory,
        arg: &str,
        out: &mut impl Write,
    ) {
        let Some((id, ..)) = self.open.clone() else {
            let _ = writeln!(out, "  no team run is open in this chat");
            return;
        };
        let words: Vec<&str> = arg.split_whitespace().collect();
        let answered = match words.as_slice() {
            [] => Ok(()),
            ["approve"] => orch
                .approve_team_run(&id)
                .map(drop)
                .map_err(|e| e.to_string()),
            [part, action] => match (part.parse::<u32>(), ItemAction::parse(action)) {
                (Ok(part), Ok(action)) => orch
                    .resolve_team_item(&id, part, action)
                    .map(drop)
                    .map_err(|e| e.to_string()),
                _ => Err("usage /team [approve | <part> done|retry|stop]".to_string()),
            },
            _ => Err("usage /team [approve | <part> done|retry|stop]".to_string()),
        };
        match answered {
            Ok(()) => self.follow(orch, history, out),
            Err(e) => {
                let _ = writeln!(out, "error: {e}");
            }
        }
    }

    /// Say what is left when the chat ends.
    pub(crate) fn close(&self, out: &mut impl Write) {
        if let Some((id, ..)) = &self.open {
            let _ = writeln!(
                out,
                "  {id} is still open. It goes on when JeoBts runs again."
            );
        }
    }
}

fn item_line(item: &DelegationItem) -> String {
    let title = short(&item.title);
    let who = item.worker_slug.as_deref().unwrap_or("-");
    let state = match item.state.as_str() {
        "needs_confirm" => "needs your OK",
        "needs_owner" => "needs your answer",
        other => other,
    };
    format!("{}. {title} (@{who}): {state}", item.ordinal)
}

fn parked_tasks(orch: &BotOrchestrator, run: &DelegationRun) -> Vec<jeo_bot_types::TaskRecord> {
    let items = run.items.iter().filter_map(|i| i.task_id);
    let ids = items.chain(run.plan_task_id).chain(run.synthesis_task_id);
    ids.filter_map(|id| orch.show_task(id, 0).ok())
        .map(|(task, _)| task)
        .filter(|t| t.state == TaskState::NeedsConfirm)
        .collect()
}

/// Nothing is queued or running, and the owner has something to decide.
fn needs_owner(orch: &BotOrchestrator, run: &DelegationRun) -> bool {
    let at_work = |i: &DelegationItem| i.state == "queued" || i.state == "running";
    !run.items.iter().any(at_work)
        && (!questions(run, "", "").is_empty() || !parked_tasks(orch, run).is_empty())
}

fn print_questions(orch: &BotOrchestrator, run: &DelegationRun, out: &mut impl Write) {
    for task in parked_tasks(orch, run) {
        let question = task.confirm_question.as_deref().unwrap_or("Confirm?");
        let _ = writeln!(out, "{}", sanitize_tui_text(question));
        for (i, option) in task.confirm_options.iter().enumerate() {
            let _ = writeln!(out, "  /confirm {} {}  {option}", task.id, i + 1);
        }
    }
    for question in questions(run, "/team approve", "/team") {
        let _ = writeln!(out, "  {question}");
    }
}
