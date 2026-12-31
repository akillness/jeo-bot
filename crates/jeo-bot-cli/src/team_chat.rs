//! Team work that a chat message has started, in the TUI and in plain chat.

mod card;

use crate::tui::render::{question_text, sanitize_tui_text};
use crate::tui::state::TuiLang;
use crate::tui::TuiApp;
use crate::ReplHistory;
use jeo_bot_bots::{
    team_not_started, AskOptions, BotOrchestrator, BotsError, ChatOutcome, ChatSubmission,
    SubmitTaskOptions, TaskExecutor, TeamTry,
};
use jeo_bot_store::StoreError;
use jeo_bot_types::{
    DelegationItem, DelegationOrigin, DelegationRun, DelegationState, ItemAction, OwnerQuestion,
    RequestLang, TaskState,
};
use std::collections::BTreeMap;
use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(250);
/// A run counts as waiting for the owner when nothing else has moved for this long.
const QUIET: Duration = Duration::from_millis(1_500);
const TITLE_CHARS: usize = 60;

fn one_line(text: &str) -> String {
    let line = sanitize_tui_text(text);
    let line: Vec<&str> = line.split_whitespace().collect();
    line.join(" ")
}

fn short(text: &str) -> String {
    one_line(text).chars().take(TITLE_CHARS).collect()
}

/// The answer of a run, or of one of its parts, for a person. The sample text of a test repeats
/// what JeoBts itself has asked a bot, so words take its place; a canned reply stays.
pub(crate) fn answer_words(text: &str, dry_run: bool, lang: TuiLang) -> &str {
    if dry_run && text.lines().any(|line| line.starts_with("[dry-run:")) {
        lang.pick(
            "This was a test. No AI was asked, so there is no answer.",
            "시험이었습니다. AI에게 묻지 않았으므로 답변이 없습니다.",
        )
    } else {
        text
    }
}

/// Why an open run, or a part of it, does not move although nobody has to answer anything.
fn troubles(run: &DelegationRun, ko: bool) -> Vec<String> {
    if run.state.is_terminal() {
        return Vec::new();
    }
    // Before a task exists, only such a note is stored as the error of a part.
    let part = |item: &DelegationItem| {
        let error = item.error.as_deref().filter(|_| item.state == "waiting")?;
        let (ordinal, title) = (item.ordinal, short(&item.title));
        let error = one_line(error);
        Some(match ko {
            true => format!("{ordinal}번 \"{title}\": {error}"),
            false => format!("Part {ordinal} \"{title}\": {error}"),
        })
    };
    let whole = run.error.as_deref().map(one_line);
    let parts = run.items.iter().filter_map(part);
    whole.into_iter().chain(parts).collect()
}

/// Why no bot takes a part of `run` that changes files: ` (@dalkak: bot is paused)`. Empty when
/// no part waits for one, or when a bot could take it by now.
pub(crate) fn coders_out(orch: &BotOrchestrator, run: &DelegationRun, ko: bool) -> String {
    let no_worker = Some(OwnerQuestion::NoWorker);
    if run.items.iter().all(|item| item.ask_owner != no_worker) {
        return String::new();
    }
    let lang = if ko {
        RequestLang::Ko
    } else {
        RequestLang::Other
    };
    let out = orch.coders_that_are_out(lang).unwrap_or_default();
    let out = one_line(&out.join(", "));
    match (out.is_empty(), ko) {
        (true, _) => out,
        (_, true) => format!("({out})"),
        (_, false) => format!(" ({out})"),
    }
}

/// What only the owner can decide about a run, besides the confirmation cards of its tasks,
/// each with how to answer. `out`: what `coders_out` found. `approve` and `resolve` start the
/// commands to show.
fn questions(
    run: &DelegationRun,
    ko: bool,
    out: &str,
    approve: &str,
    resolve: &str,
) -> Vec<String> {
    if run.state == DelegationState::AwaitingApproval {
        return vec![match ko {
            true => format!("계획이 준비되었습니다. 시작하려면: {approve}"),
            false => format!("The plan is ready. To start it: {approve}"),
        }];
    }
    let ask = |item: &DelegationItem| {
        let (what, kor, out, answers) = match item.ask_owner? {
            OwnerQuestion::OutcomeUnknown => (
                "may have changed files, and it is unclear whether it worked. Check the workspace",
                "파일을 바꿨을 수 있지만 잘 되었는지 알 수 없습니다. 작업 폴더를 확인하세요",
                "",
                "done|retry|stop",
            ),
            OwnerQuestion::NoWorker => (
                "changes files, and no bot may do that right now",
                "파일을 바꾸는 일인데 지금 맡을 수 있는 봇이 없습니다",
                out,
                "retry|stop",
            ),
        };
        let (ordinal, title) = (item.ordinal, short(&item.title));
        Some(match ko {
            true => {
                format!(
                    "{ordinal}번 \"{title}\": {kor}{out}. 답하려면: {resolve} {ordinal} {answers}"
                )
            }
            false => format!(
                "Part {ordinal} \"{title}\" {what}{out}. Answer with: {resolve} {ordinal} {answers}"
            ),
        })
    };
    run.items.iter().filter_map(ask).collect()
}

/// The reason that is stored when the owner stops a run.
const BY_OWNER: &str = "cancelled by the owner";

fn cancelled(id: &str, ko: bool) -> String {
    if ko {
        format!("취소했습니다: {id}")
    } else {
        format!("Cancelled: {id}")
    }
}

const TEAM_USAGE: &str = "usage /team [<run>] [approve | cancel | <part> done|retry|stop]";

/// What the owner can say behind `/team`.
#[derive(Clone, Copy)]
enum Answer {
    Approve,
    Cancel,
    Part(u32, ItemAction),
}

impl Answer {
    fn parse(words: &[&str]) -> Option<Self> {
        match words {
            ["approve"] => Some(Self::Approve),
            ["cancel"] => Some(Self::Cancel),
            [part, action] => {
                let part = part.trim_start_matches('#').parse().ok()?;
                Some(Self::Part(part, ItemAction::parse(action).ok()?))
            }
            _ => None,
        }
    }

    /// Whether the run waits for this answer.
    fn fits(self, run: &DelegationRun) -> bool {
        match self {
            Self::Approve => run.state == DelegationState::AwaitingApproval,
            Self::Cancel => true,
            Self::Part(part, _) => {
                let asks = |i: &DelegationItem| i.ordinal == part && i.ask_owner.is_some();
                run.items.iter().any(asks)
            }
        }
    }

    fn give(self, orch: &BotOrchestrator, id: &str) -> Result<(), String> {
        let done = match self {
            Self::Approve => orch.approve_team_run(id),
            Self::Cancel => orch.cancel_team_run(id, Some(BY_OWNER)),
            Self::Part(part, action) => orch.resolve_team_item(id, part, action),
        };
        done.map(drop).map_err(|e| e.to_string())
    }
}

/// The conversation of a TUI session. It has no chat session, so every message says itself
/// which task and which team run came before it.
#[derive(Default)]
pub(crate) struct TuiChat {
    last_task: Option<u64>,
    last_run: Option<String>,
    pub(crate) runs: TuiRuns,
}

impl TuiChat {
    /// Put a message behind what was said so far.
    pub(crate) fn link(&self, opts: &mut SubmitTaskOptions) {
        opts.parent_task_id = self.last_task;
        opts.ask.after_run = self.last_run.clone();
    }

    pub(crate) fn said(&mut self, task: u64) {
        self.last_task = Some(task);
    }

    /// The owner goes on from `task`, or starts over with `None`.
    pub(crate) fn restart(&mut self, task: Option<u64>) {
        (self.last_task, self.last_run) = (task, None);
    }

    /// Send a message to the active bot, or to the team if it is one for it.
    pub(crate) fn submit(
        &mut self,
        orch: &BotOrchestrator,
        exec: &TaskExecutor,
        app: &mut TuiApp,
        (prompt, ask): (String, AskOptions),
    ) -> Result<(), String> {
        let mut opts = SubmitTaskOptions {
            ask,
            mode: Some(app.mode.clone()),
            ..SubmitTaskOptions::default()
        };
        self.link(&mut opts);
        let chat = ChatSubmission {
            bot_slug: app.active_bot.clone(),
            prompt,
            opts,
            origin: DelegationOrigin::Tui,
            auto_parent: true,
        };
        let outcome = orch.submit_chat_or_team(Some(exec), chat);
        match outcome.map_err(|e| e.to_string())? {
            ChatOutcome::Task { task, notice } => {
                self.said(task.id);
                app.show_sent(&task);
                let (id, title) = (task.id, &task.title);
                let queued = app.lang.pick(
                    format!("Queued #{id} {title}"),
                    format!("대기열에 넣었습니다: #{id} {title}"),
                );
                app.notice = Some(notice.unwrap_or(queued));
            }
            ChatOutcome::Run(run) => {
                self.runs.add(&run, app);
                self.last_run = Some(run.id);
            }
        }
        Ok(())
    }
}

/// Runs that this TUI session has started or shown.
#[derive(Default)]
pub(crate) struct TuiRuns {
    open: Vec<String>,
    /// What was said last about each run, so that a notice appears once.
    said: BTreeMap<String, String>,
}

impl TuiRuns {
    /// Follow a run that has just started, and say that it has.
    pub(crate) fn add(&mut self, run: &DelegationRun, app: &mut TuiApp) {
        self.open.push(run.id.clone());
        app.follow_newest();
        app.notice = Some(match app.lang {
            TuiLang::Ko => format!("팀이 일을 시작했습니다: {}", run.id),
            TuiLang::En => format!("The team works on it ({})", run.id),
        });
    }

    /// Put finished answers on the screen, and say what the owner must decide or why a run
    /// does not move.
    pub(crate) fn refresh(&mut self, orch: &BotOrchestrator, app: &mut TuiApp) {
        let mut open = std::mem::take(&mut self.open);
        let mut answered = None;
        open.retain(|id| {
            let run = match orch.show_team_run(id) {
                Ok(run) => run,
                Err(BotsError::Store(StoreError::DelegationNotFound(_))) => return false,
                // Another process may hold the database; the next look decides.
                Err(_) => return true,
            };
            if run.state.is_terminal() {
                app.notice = Some(finished(&run, app));
                answered = answer_task(&run).or(answered);
                return false;
            }
            let ko = app.lang == TuiLang::Ko;
            let mut ask = questions(&run, ko, "", "/team approve", "/team");
            let must_answer = !ask.is_empty();
            ask.extend(troubles(&run, ko));
            let ask = ask.join(" ");
            if !ask.is_empty() && self.said.get(id) != Some(&ask) {
                // The line is short; a whole question is on the card.
                let is_short = !must_answer || run.state == DelegationState::AwaitingApproval;
                app.notice = Some(match (is_short, ko) {
                    (true, _) => ask.clone(),
                    (_, true) => {
                        "팀이 답을 기다립니다. /team을 입력하면 볼 수 있습니다.".to_string()
                    }
                    (_, false) => "The team needs your answer. Type /team to see it.".to_string(),
                });
                self.said.insert(id.clone(), ask);
            }
            true
        });
        self.open = open;
        self.refresh_card(orch, app);
        if let Some(task) = answered {
            app.show_unless_busy(task);
        }
    }
}

/// The task that wrote the last step of a run with an answer.
fn answer_task(run: &DelegationRun) -> Option<u64> {
    run.result.as_ref()?;
    let mut done = run.items.iter().rev().filter(|i| i.state == "done");
    run.synthesis_task_id
        .or_else(|| done.find_map(|i| i.task_id))
        .or(run.plan_task_id)
}

/// Keep the answer with the task that wrote the last step, and say where it is.
fn finished(run: &DelegationRun, app: &mut TuiApp) -> String {
    let error = run.error.as_deref().map(sanitize_tui_text);
    let error = error.unwrap_or_default().replace('\n', " ");
    let (id, ko) = (&run.id, app.lang == TuiLang::Ko);
    let Some(answer) = run.result.as_ref() else {
        let over = run.state == DelegationState::Cancelled;
        return match ko {
            _ if over && error == BY_OWNER => cancelled(id, ko),
            // The engine adds to the reason that a bot was changing files.
            true if over && error.starts_with(BY_OWNER) => {
                cancelled(id, ko) + ". 코딩 중이었으니 파일이 바뀌었을 수 있습니다"
            }
            true if over => format!("팀 작업이 취소되었습니다({id}): {error}"),
            true => format!("팀이 일을 끝내지 못했습니다({id}): {error}"),
            false => format!("Team run {id} {}: {error}", run.state),
        };
    };
    let Some(task) = answer_task(run) else {
        return match ko {
            true => format!("팀이 일을 마쳤습니다: {id}"),
            false => format!("Team run {id} is done."),
        };
    };
    let mut text = answer_words(answer, run.dry_run, app.lang).to_string();
    if !error.is_empty() {
        text += &format!("\n\n{error}");
    }
    app.team_answers.insert(task, text);
    match ko {
        true => format!("팀이 일을 마쳤습니다: 답변은 #{task}에 있습니다"),
        false => format!("The team is done: #{task} has the answer"),
    }
}

/// A run of plain chat whose answer is still missing.
struct OpenRun {
    /// The owner's short name for it. Numbers are never used twice in one chat.
    no: usize,
    id: String,
    slug: String,
    prompt: String,
    /// The owner has started a new conversation since.
    is_old: bool,
    /// What was said last about what it waits for.
    said: Vec<String>,
}

impl OpenRun {
    fn name(&self) -> String {
        format!("{}. \"{}\" ({})", self.no, short(&self.prompt), self.id)
    }
}

/// The team in plain chat. The bots work in this process, so it starts an executor with the
/// first run and keeps it until the chat ends.
#[derive(Default)]
pub(crate) struct PlainTeam {
    exec: Option<TaskExecutor>,
    open: Vec<OpenRun>,
    /// Runs this chat has started. From the second one on, a command names its run.
    started: usize,
}

impl PlainTeam {
    /// When a task runs that the owner has confirmed here. Without a team, a plain chat has no
    /// executor.
    pub(crate) fn runs_tasks(&self) -> &'static str {
        match self.exec {
            Some(_) => "It runs now.",
            None => "It does not run in this chat, only while `jbs tui` or `jbs ui` is open.",
        }
    }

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
                ask: AskOptions {
                    history: history.turns(slug),
                    after_channel_text: history.has_channel_text(slug),
                    ..ask.clone()
                },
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
                    let _ = orch.cancel_team_run(&run.id, Some(team_not_started(&run)));
                    let _ = writeln!(out, "  The team could not start: {e}");
                    return false;
                }
            }
        }
        let _ = writeln!(out, "  The team works on it ({}).", run.id);
        self.started += 1;
        self.open.push(OpenRun {
            no: self.started,
            id: run.id.clone(),
            slug: slug.to_string(),
            prompt: prompt.to_string(),
            is_old: false,
            said: Vec::new(),
        });
        self.follow(orch, history, &run.id, out);
        true
    }

    /// The run as it is now. It leaves the list when it is over or gone.
    fn look(
        &mut self,
        orch: &BotOrchestrator,
        id: &str,
        out: &mut impl Write,
    ) -> Option<DelegationRun> {
        match orch.show_team_run(id) {
            Ok(run) => Some(run),
            Err(e) => {
                if matches!(e, BotsError::Store(StoreError::DelegationNotFound(_))) {
                    self.open.retain(|r| r.id != id);
                }
                let _ = writeln!(out, "error: {e}");
                None
            }
        }
    }

    /// Show an open run until it is over, needs the owner or cannot go on.
    pub(crate) fn follow(
        &mut self,
        orch: &BotOrchestrator,
        history: &mut ReplHistory,
        id: &str,
        out: &mut impl Write,
    ) {
        if !self.open.iter().any(|r| r.id == id) {
            return;
        }
        let mut shown: BTreeMap<u32, String> = BTreeMap::new();
        let mut moved_at = Instant::now();
        let mut state = None;
        let run = loop {
            let Some(run) = self.look(orch, id, out) else {
                return;
            };
            for item in &run.items {
                let line = item_line(item, false);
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
            let stuck = || needs_owner(orch, &run) || !troubles(&run, false).is_empty();
            if moved_at.elapsed() >= QUIET && stuck() {
                break run;
            }
            thread::sleep(POLL);
        };
        if run.state.is_terminal() {
            self.finish(history, &run, out);
        } else {
            self.tell(orch, &run, out);
        }
    }

    /// Print the answer of a run that is over, and keep it for the next message.
    fn finish(&mut self, history: &mut ReplHistory, run: &DelegationRun, out: &mut impl Write) {
        let Some(at) = self.open.iter().position(|r| r.id == run.id) else {
            return;
        };
        let known = self.open.remove(at);
        if let Some(answer) = &run.result {
            let shown = answer_words(answer, run.dry_run, TuiLang::En);
            let _ = writeln!(out, "{}", sanitize_tui_text(shown));
            if !known.is_old {
                history.record(&known.slug, &known.prompt, answer);
            }
        }
        if let Some(error) = &run.error {
            let error = sanitize_tui_text(error);
            let _ = match run.state {
                DelegationState::Done => writeln!(out, "  note: {error}"),
                DelegationState::Cancelled => writeln!(out, "  The team run is over: {error}"),
                state => writeln!(out, "error: the team run is {state}: {error}"),
            };
        }
    }

    /// Print what a run waits for.
    fn tell(&mut self, orch: &BotOrchestrator, run: &DelegationRun, out: &mut impl Write) {
        let several = self.started > 1;
        if let Some(open) = self.open.iter_mut().find(|r| r.id == run.id) {
            open.said = open_points(orch, run, several.then_some(open.no));
            for line in &open.said {
                let _ = writeln!(out, "  {line}");
            }
        }
    }

    /// Say what has become of the open runs since the last prompt.
    pub(crate) fn catch_up(
        &mut self,
        orch: &BotOrchestrator,
        history: &mut ReplHistory,
        out: &mut impl Write,
    ) {
        let several = self.started > 1;
        let runs = self.open.iter();
        let runs: Vec<_> = runs.map(|r| (r.id.clone(), r.no, r.name())).collect();
        for (id, no, name) in runs {
            // Another process may hold the database; the next prompt looks again.
            let Ok(run) = orch.show_team_run(&id) else {
                continue;
            };
            if run.state.is_terminal() {
                let _ = writeln!(out, "  Team run {name} is {}:", run.state);
                self.finish(history, &run, out);
                continue;
            }
            let points = open_points(orch, &run, several.then_some(no));
            let said = self.open.iter().find(|r| r.id == id).map(|r| &r.said);
            if !points.is_empty() && said != Some(&points) {
                let _ = writeln!(out, "  Team run {name}:");
                self.tell(orch, &run, out);
            }
        }
    }

    /// `/team`, `/team <run>`, `/team [<run>] approve|cancel` and
    /// `/team [<run>] <part> done|retry|stop`. `<run>` is its number or its id; it can be left
    /// out while only one run is open.
    pub(crate) fn command(
        &mut self,
        orch: &BotOrchestrator,
        history: &mut ReplHistory,
        arg: &str,
        out: &mut impl Write,
    ) {
        if self.open.is_empty() {
            let _ = writeln!(out, "  no team run is open in this chat");
            return;
        }
        let words: Vec<&str> = arg.split_whitespace().collect();
        let (name, answer) = match words.as_slice() {
            [] | ["approve" | "cancel"] | [_, "done" | "retry" | "stop"] => {
                (None, words.as_slice())
            }
            [name, answer @ ..] => (Some(*name), answer),
        };
        let is_named = |r: &&OpenRun| match name {
            Some(name) => name == r.id || name.trim_start_matches('#') == r.no.to_string(),
            None => self.open.len() == 1,
        };
        let Some(id) = self.open.iter().find(is_named).map(|r| r.id.clone()) else {
            if let Some(name) = name {
                let _ = writeln!(out, "error: no open team run '{name}'");
            } else if !answer.is_empty() {
                let _ = writeln!(out, "error: say which run: /team <run> {}", words.join(" "));
            }
            self.list(orch, out);
            return;
        };
        let answered = match answer {
            [] => Ok(()),
            words => match Answer::parse(words) {
                Some(answer) => answer.give(orch, &id),
                None => Err(TEAM_USAGE.to_string()),
            },
        };
        match answered {
            Ok(()) => self.follow(orch, history, &id, out),
            Err(e) => {
                let _ = writeln!(out, "error: {e}");
            }
        }
    }

    fn list(&mut self, orch: &BotOrchestrator, out: &mut impl Write) {
        let runs = self.open.iter();
        let runs: Vec<_> = runs.map(|r| (r.id.clone(), r.name())).collect();
        for (id, name) in runs {
            if let Some(run) = self.look(orch, &id, out) {
                let _ = writeln!(out, "  {name}: {}", run.state);
                self.tell(orch, &run, out);
            }
        }
    }

    /// A new conversation starts. Open runs go on, but their answers do not belong to it.
    pub(crate) fn new_conversation(&mut self) {
        for run in &mut self.open {
            run.is_old = true;
        }
    }

    /// Say what is left when the chat ends.
    pub(crate) fn close(&self, out: &mut impl Write) {
        for OpenRun { id, .. } in &self.open {
            let _ = writeln!(
                out,
                "  {id} is still open. It goes on when JeoBts runs again."
            );
        }
    }
}

fn item_line(item: &DelegationItem, ko: bool) -> String {
    let title = short(&item.title);
    let who = item.worker_slug.as_deref().unwrap_or("-");
    let state = match (item.state.as_str(), ko) {
        ("needs_confirm", false) => "needs your OK",
        ("needs_owner", false) => "needs your answer",
        ("waiting", true) => "대기",
        ("queued", true) => "순서 대기",
        ("running", true) => "진행 중",
        ("needs_confirm", true) => "승인 필요",
        ("needs_owner", true) => "답변 필요",
        ("done", true) => "완료",
        ("failed", true) => "끝내지 못함",
        ("cancelled", true) => "취소됨",
        ("skipped", true) => "건너뜀",
        (other, _) => other,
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
        && (!questions(run, false, "", "", "").is_empty() || !parked_tasks(orch, run).is_empty())
}

/// Everything about an open run that the owner should see, a line each. `no`: the number of
/// the run, when its commands must name it.
fn open_points(orch: &BotOrchestrator, run: &DelegationRun, no: Option<usize>) -> Vec<String> {
    let mut points = Vec::new();
    for task in parked_tasks(orch, run) {
        let question = task.confirm_question.as_deref().unwrap_or("Confirm?");
        points.push(question_text("", question));
        let options = task.confirm_options.iter().enumerate();
        points
            .extend(options.map(|(i, option)| format!("/confirm {} {}  {option}", task.id, i + 1)));
    }
    let team = no.map_or("/team".to_string(), |no| format!("/team {no}"));
    let out = coders_out(orch, run, false);
    points.extend(questions(
        run,
        false,
        &out,
        &format!("{team} approve"),
        &team,
    ));
    points.extend(troubles(run, false));
    points
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use jeo_bot_store::{random_hex, BotHome, NewDelegationItem};
    use jeo_bot_types::{ExecutionMode, TeamApproval, ThinkingLevel};
    use std::path::PathBuf;

    pub(super) struct Home(PathBuf, pub(super) BotOrchestrator);

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `jeo` leads `nubi`, who looks things up. The owner confirms every item.
    pub(super) fn home() -> Home {
        let dir = std::env::temp_dir().join(format!("jeo-bot-chat-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        orch.init().unwrap();
        let ids = ["jeo", "nubi"].map(String::from);
        let mut cfg = orch.install_team_templates(&ids).unwrap();
        cfg.enabled = true;
        cfg.use_jev = false;
        cfg.approval = TeamApproval::EveryItem;
        orch.save_team_config(cfg, None).unwrap();
        Home(dir, orch)
    }

    fn dry(replies: &[(&str, &str)]) -> AskOptions {
        let replies = replies.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        AskOptions {
            dry_run: true,
            mock_replies: replies.collect(),
            ..AskOptions::default()
        }
    }

    fn chat(home: &Home, lines: &str, ask: AskOptions) -> String {
        let mut out = Vec::new();
        let mut input = std::io::Cursor::new(lines.to_string());
        crate::run_repl_io(&home.1, Some("jeo"), ask, false, &mut input, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn plain_chat_follows_a_run_and_goes_on_after_a_confirmation() {
        let home = home();
        let ask = dry(&[("nubi", "Tides follow the moon.")]);
        let out = chat(
            &home,
            "/team\nresearch the tides\n/confirm 1 1\n/team\n/quit\n",
            ask,
        );
        let at = |text: &str| out.find(text).unwrap_or_else(|| panic!("{text}: {out}"));
        assert!(at("no team run is open") < at("The team works on it (run-"));
        assert!(at("(@nubi): needs your OK") < at("/confirm 1 1  Proceed as requested"));
        // The text of the part stands behind a bar.
        assert!(at("\n  | ") < at("/confirm 1 1  Proceed as requested"));
        assert!(at("/confirm 1 1  Proceed") < at("(@nubi): done"));
        assert!(at("(@nubi): done") < at("Tides follow the moon."));
        assert!(!out.contains("still open"), "{out}");
        assert_eq!(home.1.list_team_runs(5).unwrap().len(), 1);
    }

    fn context(home: &Home, run: &DelegationRun) -> String {
        let db = home.1.home.open_db().unwrap();
        db.delegation_chat(&run.id).unwrap().context
    }

    #[test]
    fn plain_chat_keeps_every_open_run() {
        let home = home();
        let ask = dry(&[("nubi", "Tides follow the moon.")]);
        // Both wait. The first task belongs to the first run, whatever came after it.
        let lines = "research the tides\nresearch the stars\n/team\n/team approve\n/team 9\n\
                     /confirm 1 1\n/team 2\n/confirm 2 1\nresearch the wind\n/team #3\n/quit\n";
        let out = chat(&home, lines, ask);
        let runs = home.1.list_team_runs(5).unwrap();
        let [third, second, first] = runs.as_slice() else {
            panic!("{runs:?}");
        };
        let at = |text: &str| out.find(text).unwrap_or_else(|| panic!("{text}: {out}"));
        let list = [
            format!("  1. \"research the tides\" ({}): ", first.id),
            format!("  2. \"research the stars\" ({}): ", second.id),
        ];
        assert!(at(&list[0]) < at(&list[1]));
        assert!(out.contains("say which run: /team <run> approve"), "{out}");
        assert!(out.contains("no open team run '9'"), "{out}");
        let (before, _) = out.split_at(at(&third.id));
        assert_eq!(before.matches("Tides follow the moon.").count(), 2, "{out}");
        for run in [first, second] {
            assert_eq!(run.state, DelegationState::Done, "{out}");
        }
        assert!(!third.state.is_terminal());
        assert!(
            out.contains(&format!("{} is still open", third.id)),
            "{out}"
        );

        // The third message knows what was asked and answered before.
        assert_eq!(context(&home, second), "");
        let known = context(&home, third);
        assert!(
            known.contains("Owner: research the tides\nAnswer: Tides"),
            "{known}"
        );
        assert!(known.contains("Owner: research the stars"), "{known}");
    }

    #[test]
    fn plain_chat_prints_a_run_that_ended_meanwhile() {
        let home = home();
        let orch = &home.1;
        let ask = dry(&[("nubi", "Tides follow the moon.")]);
        let (mut team, mut history) = (PlainTeam::default(), ReplHistory::default());
        let mut out = Vec::new();
        for text in ["research the tides", "research the stars"] {
            assert!(team.take(orch, &mut history, ("jeo", text), &ask, &mut out));
        }
        out.clear();
        team.catch_up(orch, &mut history, &mut out);
        assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));

        // Confirmed on another screen.
        let confirm = |task: u64, run: &OpenRun| {
            orch.confirm_task_headless(task, 0).unwrap();
            let end = Instant::now() + Duration::from_secs(60);
            while !orch.show_team_run(&run.id).unwrap().state.is_terminal() {
                assert!(Instant::now() < end);
                thread::sleep(POLL);
            }
        };
        confirm(1, &team.open[0]);
        team.catch_up(orch, &mut history, &mut out);
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.starts_with("  Team run 1. \"research the tides\" ("),
            "{text}"
        );
        assert!(
            text.contains("is done:\nTides follow the moon.\n"),
            "{text}"
        );
        assert_eq!(team.open.len(), 1);
        assert_eq!(history.turns("jeo").len(), 2);

        // An answer from before `/new` is shown, but it is no part of the new conversation.
        history.clear();
        team.new_conversation();
        confirm(2, &team.open[0]);
        let mut out = Vec::new();
        team.catch_up(orch, &mut history, &mut out);
        assert!(!out.is_empty() && team.open.is_empty());
        assert!(history.turns("jeo").is_empty());
    }

    #[test]
    fn plain_chat_knows_what_the_team_asked() {
        let home = home();
        let mut cfg = home.1.team_config().unwrap();
        cfg.approval = TeamApproval::CodingOnly;
        home.1.save_team_config(cfg, None).unwrap();
        let lines = "research the tides\nresearch it for June\n/quit\n";
        let out = chat(&home, lines, dry(&[("nubi", "Which month?")]));
        assert_eq!(out.matches("\nWhich month?\n").count(), 2, "{out}");
        let known = context(&home, &home.1.list_team_runs(1).unwrap()[0]);
        assert_eq!(known, "Owner: research the tides\nAnswer: Which month?");
    }

    #[test]
    fn plain_chat_shows_why_a_run_does_not_move() {
        let home = home();
        let orch = &home.1;
        let mut cfg = orch.team_config().unwrap();
        cfg.approval = TeamApproval::Plan;
        orch.save_team_config(cfg, None).unwrap();
        // The team loses its settings while the plan waits for the owner.
        let settings = orch.home.root.join("team.json");
        let good = std::fs::read(&settings).unwrap();
        let ask = dry(&[("nubi", "Tides follow the moon.")]);
        let (mut team, mut history) = (PlainTeam::default(), ReplHistory::default());
        let mut out = Vec::new();
        assert!(team.take(
            orch,
            &mut history,
            ("jeo", "research the tides"),
            &ask,
            &mut out
        ));
        let id = team.open[0].id.clone();
        out.clear();
        std::fs::write(&settings, "{").unwrap();
        team.command(orch, &mut history, "approve", &mut out);
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(
            text.contains("cannot go on yet, trying again: team.json"),
            "{text}"
        );
        assert_eq!(team.open.len(), 1);

        std::fs::write(&settings, good).unwrap();
        out.clear();
        let end = Instant::now() + Duration::from_secs(60);
        while !team.open.is_empty() {
            assert!(Instant::now() < end);
            team.follow(orch, &mut history, &id, &mut out);
        }
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Tides follow the moon."), "{text}");
    }

    #[test]
    fn an_unanswered_run_stays_open_when_the_chat_ends() {
        let home = home();
        let out = chat(&home, "research the tides\n/quit\n", dry(&[]));
        let run = home.1.list_team_runs(5).unwrap().remove(0);
        assert!(!run.state.is_terminal());
        assert!(out.contains(&format!("{} is still open", run.id)), "{out}");
    }

    #[test]
    fn plain_chat_can_cancel_the_run() {
        let home = home();
        let out = chat(
            &home,
            "research the tides\n/team cancle\n/team 1 cancle\n/team cancel\n/quit\n",
            dry(&[]),
        );
        assert!(out.contains("no open team run 'cancle'"), "{out}");
        assert!(out.contains("usage /team [<run>] [approve | cancel"));
        assert!(out.contains("The team run is over: cancelled by the owner"));
        assert!(!out.contains("still open"), "{out}");
        let run = home.1.list_team_runs(5).unwrap().remove(0);
        assert_eq!(run.state, DelegationState::Cancelled);
    }

    #[test]
    fn plain_chat_says_why_the_host_answers_itself() {
        let home = home();
        let pause = jeo_bot_bots::EditBotParams {
            paused: Some(true),
            ..Default::default()
        };
        home.1.edit_bot("nubi", pause).unwrap();
        // `@nubi ...` alone would ask that bot directly, so the name comes later.
        let out = chat(&home, "please let @nubi research it\n/quit\n", dry(&[]));
        assert!(
            out.contains("@nubi: bot is paused, so @jeo answers"),
            "{out}"
        );
        assert!(home.1.list_team_runs(5).unwrap().is_empty());
    }

    #[test]
    fn questions_name_the_part_and_the_possible_answers() {
        let home = home();
        let start = jeo_bot_bots::StartRunParams {
            request: "fix it".into(),
            session_id: None,
            origin: DelegationOrigin::Tui,
            dry_run: true,
            mock_replies: BTreeMap::new(),
            gate: None,
        };
        let mut run = home.1.start_team_run(start).unwrap();
        run.items = vec![serde_json::from_value(serde_json::json!({
            "id": 1, "run_id": run.id, "ordinal": 2, "title": "Fix\nthe bug", "prompt": "",
            "state": "needs_owner", "ask_owner": "outcome_unknown",
            "created_at": "", "updated_at": "",
        }))
        .unwrap()];
        let ask = questions(&run, false, "", "", "/team");
        assert!(ask[0].starts_with("Part 2 \"Fix the bug\" may have changed files"));
        assert!(ask[0].ends_with("Answer with: /team 2 done|retry|stop"));
        run.items[0].ask_owner = Some(OwnerQuestion::NoWorker);
        let ask = questions(&run, false, "", "", "/team run-1");
        assert!(ask[0].ends_with("/team run-1 2 retry|stop"));
        // Whoever may change files is ready, or nobody on the team may.
        assert_eq!(coders_out(&home.1, &run, true), "");
        let mut cfg = home.1.team_config().unwrap();
        cfg.workers[0].allow_coding = true;
        home.1.save_team_config(cfg, None).unwrap();
        let out = coders_out(&home.1, &run, true);
        assert_eq!(out, "(@nubi: 파일을 바꿀 수 없음)");
        let ask = questions(&run, true, &out, "", "/team");
        assert!(ask[0].contains("봇이 없습니다(@nubi: 파일을 바꿀 수 없음). 답하려면"));
        assert!(ask[0].starts_with("2번 \"Fix the bug\":"), "{ask:?}");
        assert!(ask[0].ends_with("답하려면: /team 2 retry|stop"));
        run.items[0].state = "waiting".into();
        run.items[0].error = Some("disk full".into());
        assert_eq!(troubles(&run, false), ["Part 2 \"Fix the bug\": disk full"]);
        assert_eq!(troubles(&run, true), ["2번 \"Fix the bug\": disk full"]);
        run.state = DelegationState::AwaitingApproval;
        assert_eq!(
            questions(&run, false, "", "/team approve", ""),
            ["The plan is ready. To start it: /team approve"]
        );

        // The engine has added to the owner's own reason.
        run.state = DelegationState::Cancelled;
        run.error = Some(format!("{BY_OWNER}; files may have changed"));
        let level = ThinkingLevel::Auto;
        let mut app = TuiApp::new("jeo", true, ExecutionMode::Auto, level, "default");
        app.lang = TuiLang::Ko;
        let said = finished(&run, &mut app);
        assert!(
            said.contains("파일이 바뀌었을 수 있습니다") && !said.contains(BY_OWNER),
            "{said}"
        );
    }

    #[test]
    fn the_tui_shows_the_final_answer_with_the_task_that_wrote_it() {
        let home = home();
        let orch = &home.1;
        let exec =
            TaskExecutor::start_with_options(BotOrchestrator::new(orch.home.clone()), None, true)
                .unwrap();
        let mut app = TuiApp::new(
            "jeo",
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "default",
        );
        let mut runs = TuiRuns::default();
        let chat = ChatSubmission {
            bot_slug: "jeo".into(),
            prompt: "research the tides".into(),
            opts: SubmitTaskOptions {
                ask: dry(&[("nubi", "Tides follow the moon.")]),
                ..SubmitTaskOptions::default()
            },
            origin: DelegationOrigin::Tui,
            auto_parent: true,
        };
        let TeamTry::Started(run) = orch.offer_to_team(Some(&exec), &chat) else {
            panic!("work for the team");
        };
        app.lang = TuiLang::Ko;
        runs.add(&run, &mut app);
        let started = format!("팀이 일을 시작했습니다: {}", run.id);
        assert_eq!(app.notice.as_deref(), Some(started.as_str()));
        app.lang = TuiLang::En;
        let end = Instant::now() + Duration::from_secs(60);
        let parked = || !parked_tasks(orch, &orch.show_team_run(&run.id).unwrap()).is_empty();
        while !parked() {
            assert!(Instant::now() < end, "a task asks the owner");
            thread::sleep(POLL);
        }
        runs.command(orch, &mut app, "");
        let (_, card) = app.team_card.as_ref().unwrap();
        for part in [run.id.as_str(), "/confirm "] {
            assert!(card.contains(part), "{part}: {card}");
        }
        // The final answer takes the place of the card.
        let until = |ready: &dyn Fn(&TuiApp) -> bool, runs: &mut TuiRuns, app: &mut TuiApp| {
            while !ready(app) {
                assert!(Instant::now() < end, "{:?}", app.notice);
                runs.refresh(orch, app);
                for task in orch.list_tasks(None, None, 10).unwrap() {
                    if task.state == TaskState::NeedsConfirm {
                        exec.confirm_task(task.id, 0).unwrap();
                    }
                }
                thread::sleep(POLL);
            }
        };
        until(
            &|app| app.team_answers.values().any(|t| t.starts_with("Tides")),
            &mut runs,
            &mut app,
        );
        let item = &orch.show_team_run(&run.id).unwrap().items[0];
        let task = item.task_id.unwrap();
        assert_eq!(app.team_answers[&task], "Tides follow the moon.");
        let notice = app.notice.clone().unwrap();
        assert_eq!(notice, format!("The team is done: #{task} has the answer"));
        assert!(runs.open.is_empty() && app.team_card.is_none());
        // The answer comes to the screen, unless the owner has gone to another task.
        app.replace_tasks(orch.list_tasks(None, None, 10).unwrap());
        let mut other = app.tasks[0].clone();
        other.id = 999;
        app.tasks.insert(0, other);
        for (moved, shown) in [(true, 999), (false, task)] {
            (app.selected_task_idx, app.selection_moved) = (0, moved);
            runs.open = vec![run.id.clone()];
            runs.refresh(orch, &mut app);
            assert_eq!(app.selected_task().unwrap().id, shown);
        }
        exec.shutdown_and_join();
    }

    #[test]
    fn the_tui_links_every_message_to_what_was_said_before() {
        let home = home();
        let orch = &home.1;
        let exec =
            TaskExecutor::start_with_options(BotOrchestrator::new(orch.home.clone()), None, true)
                .unwrap();
        let (mode, level) = (ExecutionMode::Auto, ThinkingLevel::Auto);
        let mut app = TuiApp::new("jeo", true, mode, level, "default");
        let mut chat = TuiChat::default();
        let ask = dry(&[("jeo", "Hello."), ("nubi", "Tides follow the moon.")]);
        let say = |chat: &mut TuiChat, app: &mut TuiApp, text: &str| {
            let message = (text.to_string(), ask.clone());
            chat.submit(orch, &exec, app, message).unwrap();
        };
        let newest = || orch.list_tasks(Some("jeo"), None, 1).unwrap().remove(0);

        say(&mut chat, &mut app, "hi");
        let first = newest();
        say(&mut chat, &mut app, "research the tides");
        let run = orch.list_team_runs(1).unwrap().remove(0);
        assert!(app.notice.as_deref().unwrap().contains(&run.id));
        assert!(context(&home, &run).contains("Owner: hi"));
        assert_eq!(chat.runs.open, [run.id.clone()]);

        // The next message comes after both, and so does a coding prompt.
        say(&mut chat, &mut app, "thanks");
        let next = newest();
        assert_eq!(next.parent_task_id, Some(first.id));
        assert_eq!(next.execution_options.after_run.as_ref(), Some(&run.id));
        let mut opts = SubmitTaskOptions::default();
        chat.link(&mut opts);
        assert_eq!(opts.parent_task_id, Some(next.id));
        assert_eq!(opts.ask.after_run.as_ref(), Some(&run.id));

        // A new conversation knows nothing of it.
        chat.restart(None);
        app.lang = TuiLang::Ko;
        say(&mut chat, &mut app, "hello");
        let fresh = newest();
        let queued = format!("대기열에 넣었습니다: #{} hello", fresh.id);
        assert_eq!(app.notice.as_deref(), Some(queued.as_str()));
        assert_eq!(fresh.parent_task_id, None);
        assert_eq!(fresh.execution_options.after_run, None);
        exec.shutdown_and_join();
    }

    #[test]
    fn the_tui_says_why_a_run_does_not_move() {
        let home = home();
        let orch = &home.1;
        let level = ThinkingLevel::Auto;
        let mut app = TuiApp::new("jeo", true, ExecutionMode::Auto, level, "default");
        let request = ChatSubmission {
            bot_slug: "jeo".into(),
            prompt: "research the tides".into(),
            opts: SubmitTaskOptions {
                ask: dry(&[]),
                ..SubmitTaskOptions::default()
            },
            origin: DelegationOrigin::Tui,
            auto_parent: true,
        };
        let TeamTry::Started(run) = orch.offer_to_team(None, &request) else {
            panic!("work for the team");
        };
        let mut runs = TuiRuns::default();
        runs.add(&run, &mut app);
        app.notice = None;
        runs.refresh(orch, &mut app);
        assert_eq!(app.notice, None);
        let db = orch.home.open_db().unwrap();
        let note = Some("cannot go on yet, trying again: disk full");
        db.note_run_trouble(&run.id, None, note).unwrap();
        runs.refresh(orch, &mut app);
        assert_eq!(app.notice.as_deref(), note);
        assert_eq!(runs.open.len(), 1);

        // Only one part is stuck.
        db.note_run_trouble(&run.id, None, None).unwrap();
        let part = NewDelegationItem {
            title: "Tides".into(),
            prompt: "Tides".into(),
            ..NewDelegationItem::default()
        };
        let item = db.insert_delegation_items(&run.id, &[part]).unwrap()[0].id;
        db.note_run_trouble(&run.id, Some(item), Some("disk full"))
            .unwrap();
        app.lang = TuiLang::Ko;
        runs.refresh(orch, &mut app);
        assert_eq!(app.notice.as_deref(), Some("1번 \"Tides\": disk full"));
    }
}
