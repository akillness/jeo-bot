//! Team work that a chat message has started, in the TUI and in plain chat.

mod card;

use crate::tui::render::sanitize_tui_text;
use crate::tui::state::TuiLang;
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
fn questions(run: &DelegationRun, ko: bool, approve: &str, resolve: &str) -> Vec<String> {
    if run.state == DelegationState::AwaitingApproval {
        return vec![match ko {
            true => format!("계획이 준비되었습니다. 시작하려면: {approve}"),
            false => format!("The plan is ready. To start it: {approve}"),
        }];
    }
    let ask = |item: &DelegationItem| {
        let (what, kor, answers) = match item.ask_owner? {
            OwnerQuestion::OutcomeUnknown => (
                "may have changed files, and it is unclear whether it worked. Check the workspace",
                "파일을 바꿨을 수 있지만 잘 되었는지 알 수 없습니다. 작업 폴더를 확인하세요",
                "done|retry|stop",
            ),
            OwnerQuestion::NoWorker => (
                "changes files, and no bot may do that right now",
                "파일을 바꾸는 일인데 지금 맡을 수 있는 봇이 없습니다",
                "retry|stop",
            ),
        };
        let (ordinal, title) = (item.ordinal, short(&item.title));
        Some(match ko {
            true => {
                format!("{ordinal}번 \"{title}\": {kor}. 답하려면: {resolve} {ordinal} {answers}")
            }
            false => format!(
                "Part {ordinal} \"{title}\" {what}. Answer with: {resolve} {ordinal} {answers}"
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

const TEAM_USAGE: &str = "usage /team [approve | cancel | <part> done|retry|stop]";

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
        app.notice = Some(match app.lang {
            TuiLang::Ko => format!("팀이 일을 시작했습니다: {}", run.id),
            TuiLang::En => format!("The team works on it ({})", run.id),
        });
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
            let ko = app.lang == TuiLang::Ko;
            let ask = questions(&run, ko, "/team approve", "/team").join(" ");
            if !ask.is_empty() && self.said.get(id) != Some(&ask) {
                // The line is short; the whole question is on the card.
                app.notice = Some(match (run.state, ko) {
                    (DelegationState::AwaitingApproval, _) => ask.clone(),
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
    }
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
            true if over => format!("팀 작업이 취소되었습니다({id}): {error}"),
            true => format!("팀이 일을 끝내지 못했습니다({id}): {error}"),
            false => format!("Team run {id} {}: {error}", run.state),
        };
    };
    let mut done = run.items.iter().rev().filter(|i| i.state == "done");
    let task = run
        .synthesis_task_id
        .or_else(|| done.find_map(|i| i.task_id))
        .or(run.plan_task_id);
    let Some(task) = task else {
        return match ko {
            true => format!("팀이 일을 마쳤습니다: {id}"),
            false => format!("Team run {id} is done."),
        };
    };
    let mut text = answer.clone();
    if !error.is_empty() {
        text += &format!("\n\n{error}");
    }
    app.team_answers.insert(task, text);
    match ko {
        true => format!("팀이 일을 마쳤습니다: 답변은 #{task}에 있습니다"),
        false => format!("The team is done: #{task} has the answer"),
    }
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
                DelegationState::Cancelled => writeln!(out, "  The team run is over: {error}"),
                state => writeln!(out, "error: the team run is {state}: {error}"),
            };
        }
    }

    /// `/team`, `/team approve`, `/team cancel` and `/team <part> done|retry|stop`.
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
            words => match Answer::parse(words) {
                Some(answer) => answer.give(orch, &id),
                None => Err(TEAM_USAGE.to_string()),
            },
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
        && (!questions(run, false, "", "").is_empty() || !parked_tasks(orch, run).is_empty())
}

fn print_questions(orch: &BotOrchestrator, run: &DelegationRun, out: &mut impl Write) {
    for task in parked_tasks(orch, run) {
        let question = task.confirm_question.as_deref().unwrap_or("Confirm?");
        let _ = writeln!(out, "{}", sanitize_tui_text(question));
        for (i, option) in task.confirm_options.iter().enumerate() {
            let _ = writeln!(out, "  /confirm {} {}  {option}", task.id, i + 1);
        }
    }
    for question in questions(run, false, "/team approve", "/team") {
        let _ = writeln!(out, "  {question}");
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use jeo_bot_store::{random_hex, BotHome};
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
        assert!(at("/confirm 1 1  Proceed") < at("(@nubi): done"));
        assert!(at("(@nubi): done") < at("Tides follow the moon."));
        assert!(!out.contains("still open"), "{out}");
        assert_eq!(home.1.list_team_runs(5).unwrap().len(), 1);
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
            "research the tides\n/team cancle\n/team cancel\n/quit\n",
            dry(&[]),
        );
        assert!(
            out.contains("error: usage /team [approve | cancel"),
            "{out}"
        );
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
        let ask = questions(&run, false, "", "/team");
        assert!(ask[0].starts_with("Part 2 \"Fix the bug\" may have changed files"));
        assert!(ask[0].ends_with("Answer with: /team 2 done|retry|stop"));
        run.items[0].ask_owner = Some(OwnerQuestion::NoWorker);
        let ask = questions(&run, false, "", "/team run-1");
        assert!(ask[0].ends_with("/team run-1 2 retry|stop"));
        let ask = questions(&run, true, "", "/team");
        assert!(ask[0].starts_with("2번 \"Fix the bug\":"), "{ask:?}");
        assert!(ask[0].ends_with("답하려면: /team 2 retry|stop"));
        run.state = DelegationState::AwaitingApproval;
        assert_eq!(
            questions(&run, false, "/team approve", ""),
            ["The plan is ready. To start it: /team approve"]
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
        let end = Instant::now() + Duration::from_secs(20);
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
        let notice = app.notice.unwrap();
        assert_eq!(notice, format!("The team is done: #{task} has the answer"));
        assert!(runs.open.is_empty() && app.team_card.is_none());
        exec.shutdown_and_join();
    }
}
