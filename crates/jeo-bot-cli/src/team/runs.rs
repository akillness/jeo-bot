//! Try, start, follow and answer team runs.

use super::words::{self, indented, one_line, print_table, short, Names};
use super::{number, print_json, text, waiting_runs, CliResult, LISTED_RUNS};
use crate::team_chat::{answer_words, coders_out};
use crate::tui::render::question_text;
use crate::tui::state::TuiLang;
use crate::{first_positional, flag_value, has_flag, positionals, validate_flags};
use jeo_bot_bots::{BotOrchestrator, StartRunParams, TaskExecutor};
use jeo_bot_types::{
    DelegationItem, DelegationOrigin, DelegationRun, DelegationState, ItemAction, OwnerQuestion,
    RequestShape, RouteReason, TaskState,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(300);
/// A run counts as waiting for the owner when nothing else has moved for this long.
const QUIET: Duration = Duration::from_secs(2);

fn run_id(args: &[String], usage: &str) -> Result<String, String> {
    first_positional(args).ok_or_else(|| format!("usage: jbs team {usage}"))
}

fn request_text(args: &[String], usage: &str) -> Result<String, String> {
    let request = positionals(args).join(" ");
    if request.trim().is_empty() {
        return Err(format!("usage: jbs team {usage}"));
    }
    Ok(request)
}

/// Who a decision ends with. The pick leads the candidates, unless the host steps in.
fn picked<'a>(route: &'a RouteReason, host: &'a str) -> &'a str {
    let nobody = route.flags.iter().any(|f| f == "nobody");
    match route.candidates.first() {
        Some(first) if route.source != "fallback_host" && !nobody => &first.slug,
        _ => host,
    }
}

/// `when` heads the column that says what each bot could do: now, or when the pick was made.
fn print_candidates(route: &RouteReason, names: &Names, when: &str) {
    if route.candidates.is_empty() {
        return;
    }
    let rows: Vec<Vec<String>> = route
        .candidates
        .iter()
        .map(|c| vec![names.bot(&c.slug), words::fit(c), one_line(&c.reason)])
        .collect();
    println!();
    print_table(&["BOT", "WORDS FIT", when], &rows);
}

pub(super) fn route(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let request = request_text(args, "route \"<text>\" [--json]")?;
    let preview = orch.preview_team_route(&request, None).map_err(text)?;
    if has_flag(args, "--json") {
        print_json(&json!(preview));
        return Ok(());
    }
    let cfg = orch.team_config().map_err(text)?;
    let names = Names::load(orch);
    let host = cfg.host_slug.as_deref().unwrap_or("host");
    let gate = &preview.gate;
    let route = gate.route.as_ref().unwrap_or(&preview.route);
    let why = match gate.shape {
        RequestShape::Direct => {
            println!("{} answers this itself.", names.bot(host));
            // When a bot was wanted and nobody can take it, only the route knows why.
            match gate.source.as_str() {
                "mention" | "rule" | "nobody_matches" | "one_job" | "jev"
                    if route.source == "fallback_host" =>
                {
                    words::why(route, host, host) + " " + &words::gate_parts(gate)
                }
                _ => words::gate(gate),
            }
        }
        RequestShape::Team => {
            println!("{} plans it for the team.", names.bot(host));
            words::gate(gate)
        }
        RequestShape::Single => {
            let pick = picked(route, host);
            println!("{} takes it.", names.bot(pick));
            // The reason of the pick names the rule or the mention already.
            let gate_why = match gate.source.as_str() {
                "rule" | "mention" => String::new(),
                _ => words::gate(gate) + " ",
            };
            gate_why + &words::why(route, pick, host)
        }
    };
    println!("{}", why.trim());
    // When the host answers, the others matter only if one of them came close.
    if gate.shape != RequestShape::Direct || route.candidates.iter().any(|c| c.score > 0.0) {
        print_candidates(route, &names, "NOW");
    }
    let reasons = route.candidates.iter().map(|c| c.reason.as_str());
    if let Some(help) = words::ai_help(orch, reasons) {
        println!("\nAI: {help}");
    }
    if !cfg.enabled {
        println!("\nThe team is off, so nothing goes this way yet: jbs team enable");
    }
    Ok(())
}

pub(super) fn run(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--dry-run", "--no-wait", "--json"], &["--session"])?;
    let usage = "run \"<text>\" [--session <id>] [--dry-run] [--no-wait] [--json]";
    let started = orch
        .start_team_run(StartRunParams {
            request: request_text(args, usage)?,
            session_id: flag_value(args, "--session"),
            origin: DelegationOrigin::Cli,
            dry_run: has_flag(args, "--dry-run"),
            mock_replies: BTreeMap::new(),
            gate: None,
        })
        .map_err(text)?;
    if has_flag(args, "--no-wait") {
        return finish(orch, &started, args);
    }
    note(args, &format!("{} started.", started.id));
    finish(orch, &follow(orch, &started.id, args)?, args)
}

/// Progress goes to stderr when stdout carries JSON.
fn note(args: &[String], line: &str) {
    if has_flag(args, "--json") {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
}

/// Work on a run until it is over or needs the owner. Another JeoBts process may work on it at
/// the same time: the database gives every step to one of them.
fn follow(orch: &BotOrchestrator, id: &str, args: &[String]) -> Result<DelegationRun, String> {
    let names = Names::load(orch);
    let engine =
        TaskExecutor::start(BotOrchestrator::new(orch.home.clone()), None).map_err(text)?;
    let mut shown: BTreeMap<u32, String> = BTreeMap::new();
    let mut run_shown = "";
    let mut quiet_since = Instant::now();
    let last = loop {
        let run = orch.show_team_run(id).map_err(text)?;
        let mut moved = false;
        let now = words::run_state(&run, &waiting_runs(orch)?);
        if now != run_shown {
            moved = true;
            if !run.state.is_terminal() {
                note(args, &format!("  {} {now}", names.bot(&run.host_slug)));
            }
            run_shown = now;
        }
        for item in &run.items {
            let line = item_line(item, &names);
            if shown.get(&item.ordinal) != Some(&line) {
                moved = true;
                note(args, &format!("  {line}"));
                shown.insert(item.ordinal, line);
            }
        }
        if moved {
            quiet_since = Instant::now();
        }
        if run.state.is_terminal() {
            break run;
        }
        // Parts that need nothing from the owner may still start or finish.
        if quiet_since.elapsed() >= QUIET && waits_for_owner(orch, &run) {
            break run;
        }
        thread::sleep(POLL);
    };
    // Lets work that has begun end properly.
    engine.shutdown_and_join();
    Ok(last)
}

fn item_line(item: &DelegationItem, names: &Names) -> String {
    let who = item.worker_slug.as_deref().map(|slug| names.bot(slug));
    let mut line = format!("{}. {}", item.ordinal, short(&item.title, 60));
    if let Some(who) = who {
        line.push_str(&format!(" - {who}"));
    }
    line.push_str(&format!(": {}", words::item_state(&item.state)));
    if item.attempt > 1 {
        line.push_str(&format!(" (try {})", item.attempt));
    }
    line
}

/// The tasks of a run that wait for the owner's confirmation, with their item if any.
fn parked_tasks(run: &DelegationRun) -> Vec<(u64, Option<&DelegationItem>)> {
    let own = match run.state {
        DelegationState::Planning => run.plan_task_id,
        DelegationState::Synthesizing => run.synthesis_task_id,
        _ => None,
    };
    let items = run.items.iter().filter(|i| i.state == "needs_confirm");
    own.map(|id| (id, None))
        .into_iter()
        .chain(items.filter_map(|i| Some((i.task_id?, Some(i)))))
        .collect()
}

fn waits_for_owner(orch: &BotOrchestrator, run: &DelegationRun) -> bool {
    if run.state == DelegationState::AwaitingApproval {
        return true;
    }
    let busy = |i: &DelegationItem| i.state == "queued" || i.state == "running";
    if run.items.iter().any(busy) {
        return false;
    }
    run.items.iter().any(|i| i.ask_owner.is_some())
        || parked_tasks(run).into_iter().any(|(id, _)| {
            orch.show_task(id, 0)
                .is_ok_and(|(task, _)| task.state == TaskState::NeedsConfirm)
        })
}

/// An answer of `run` as the owner reads it.
fn said(answer: &str, run: &DelegationRun) -> String {
    indented(answer_words(answer, run.dry_run, TuiLang::En), 0)
}

/// Print how a run stands now. A run that did not work out ends the command with an error.
fn finish(orch: &BotOrchestrator, run: &DelegationRun, args: &[String]) -> CliResult {
    if has_flag(args, "--json") {
        print_json(&json!({ "run": run }));
    } else if run.state == DelegationState::Done {
        if let Some(answer) = &run.result {
            println!("\n{}", said(answer, run));
        }
        if run.partial {
            println!("\nNot every part worked out: jbs team show {}", run.id);
        }
        // Stdout is for the answer, which a script may read.
        if let Some(note) = &run.error {
            eprintln!("\nNote: {}", one_line(note));
        }
    } else if !run.state.is_terminal() {
        print_open(orch, run)?;
    }
    let error = || {
        let why = run.error.as_deref().map(one_line).unwrap_or_default();
        match why.is_empty() {
            true => String::new(),
            false => format!(": {why}"),
        }
    };
    match run.state {
        DelegationState::Failed => Err(format!("the team could not finish {}{}", run.id, error())),
        DelegationState::Cancelled => Err(format!("{} was cancelled{}", run.id, error())),
        _ => Ok(()),
    }
}

/// What an open run needs next, with the exact commands.
fn print_open(orch: &BotOrchestrator, run: &DelegationRun) -> CliResult {
    let id = &run.id;
    let names = Names::load(orch);
    let mut asked = false;
    if run.state == DelegationState::AwaitingApproval {
        println!("\nThis plan waits for your OK.");
        println!("  Start it:   jbs team approve {id} --wait");
        println!("  Or stop it: jbs team cancel {id}");
        return Ok(());
    }
    for (task_id, item) in parked_tasks(run) {
        let Ok((task, _)) = orch.show_task(task_id, 0) else {
            continue;
        };
        if task.state != TaskState::NeedsConfirm {
            continue;
        }
        asked = true;
        match item {
            Some(item) => println!("\nPart {} needs your OK.", item.ordinal),
            None => println!("\n{} needs your OK.", names.bot(&task.bot_slug)),
        }
        if let Some(question) = &task.confirm_question {
            println!("{}", question_text("  ", question));
        }
        for (i, option) in task.confirm_options.iter().enumerate() {
            println!(
                "  jbs tasks confirm {task_id} {}   {}",
                i + 1,
                one_line(option)
            );
        }
    }
    for item in &run.items {
        let Some(question) = item.ask_owner else {
            continue;
        };
        asked = true;
        let (text, answers): (String, &[(&str, &str)]) = match question {
            OwnerQuestion::OutcomeUnknown => (
                "It is unclear whether this worked, and files may have changed. Please look \
                 before you decide."
                    .to_string(),
                &[
                    ("done", "It worked"),
                    ("retry", "Try again"),
                    ("stop", "Leave it"),
                ],
            ),
            OwnerQuestion::NoWorker => (
                format!(
                    "This part changes files, and no bot may do that right now{}.",
                    coders_out(orch, run, false)
                ),
                &[("retry", "Try again"), ("stop", "Leave it")],
            ),
        };
        println!("\nPart {}: {}", item.ordinal, short(&item.title, 80));
        println!("  {text}");
        let task = item.task_id.and_then(|id| orch.show_task(id, 0).ok());
        if let Some(error) = task.and_then(|(task, _)| task.error_text) {
            println!("  Reported: {}", short(&error, 400));
        }
        for (action, label) in answers {
            println!(
                "  jbs team resolve {id} {} {action:<5}   {label}",
                item.ordinal
            );
        }
    }
    if asked {
        println!("\nThen go on with: jbs team show {id} --wait");
    } else {
        println!(
            "\n{id} is open ({}). It goes on while JeoBts is running (jbs ui), or now with:",
            words::run_state(run, &waiting_runs(orch)?)
        );
        println!("  jbs team show {id} --wait");
    }
    Ok(())
}

pub(super) fn print_runs(list: &[DelegationRun], waiting: &[String], names: &Names) {
    let rows: Vec<Vec<String>> = list
        .iter()
        .map(|r| {
            let done = r.items.iter().filter(|i| i.state == "done").count();
            let parts = match r.items.len() {
                0 => "-".to_string(),
                all => format!("{done} of {all}"),
            };
            let test = if r.dry_run { " (test)" } else { "" };
            vec![
                one_line(&r.id),
                format!("{}{test}", words::run_state(r, waiting)),
                parts,
                names.bot(&r.host_slug),
                r.created_at
                    .get(..16)
                    .unwrap_or(&r.created_at)
                    .replace('T', " "),
                short(&r.request, 60),
            ]
        })
        .collect();
    print_table(
        &["RUN", "STATE", "PARTS", "HOST", "STARTED (UTC)", "REQUEST"],
        &rows,
    );
}

pub(super) fn runs(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &["--limit"])?;
    let limit = number(args, "--limit")?.unwrap_or(LISTED_RUNS);
    let list = orch.list_team_runs(limit).map_err(text)?;
    if has_flag(args, "--json") {
        print_json(&json!({ "runs": list }));
    } else if list.is_empty() {
        println!("No runs yet. Start one with: jbs team run \"<text>\"");
    } else {
        print_runs(&list, &waiting_runs(orch)?, &Names::load(orch));
    }
    Ok(())
}

pub(super) fn show(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json", "--full", "--wait"], &[])?;
    let id = run_id(args, "show <run> [--full] [--wait] [--json]")?;
    let run = orch.show_team_run(&id).map_err(text)?;
    if has_flag(args, "--wait") && !run.state.is_terminal() {
        return finish(orch, &follow(orch, &id, args)?, args);
    }
    if has_flag(args, "--json") {
        print_json(&json!({ "run": run }));
        return Ok(());
    }
    let names = Names::load(orch);
    let full = has_flag(args, "--full");
    let part = |label: &str, value: &str| {
        if full && value.trim().contains('\n') {
            println!(
                "{}",
                question_text(&format!("     {label}:\n"), value.trim())
            );
        } else {
            let max = if full { usize::MAX } else { 200 };
            println!("     {label}: {}", short(value, max));
        }
    };
    let test = if run.dry_run { ", test run" } else { "" };
    let state = words::run_state(&run, &waiting_runs(orch)?);
    println!("{}  {state}{test}", run.id);
    println!("Host:    {}", names.bot(&run.host_slug));
    let max = if full { usize::MAX } else { 300 };
    println!("Request: {}", short(&run.request, max));
    for item in &run.items {
        println!("\n  {}", item_line(item, &names));
        if let (Some(route), Some(worker)) = (&item.route, &item.worker_slug) {
            println!("     {}", words::why(route, worker, &run.host_slug));
        }
        // Something to read before the plan starts, and while it runs.
        if !run.state.is_terminal() && item.prompt.trim() != item.title.trim() {
            part("Asked to do", &item.prompt);
        }
        if !item.depends_on.is_empty() {
            let after: Vec<String> = item.depends_on.iter().map(u32::to_string).collect();
            println!("     Starts after part {}", after.join(", "));
        }
        if let Some(checks) = item.acceptance {
            println!("     Checks: {}", words::checks(checks));
        }
        if let Some(slug) = &item.owner_worker {
            println!("     Should have been: {}", names.bot(slug));
        }
        if let Some(result) = &item.result {
            part("Result", answer_words(result, run.dry_run, TuiLang::En));
        }
        if let Some(error) = &item.error {
            part("Problem", words::problem(error));
        }
    }
    if let Some(answer) = &run.result {
        println!("\nAnswer:\n{}", said(answer, &run));
    }
    if let Some(error) = &run.error {
        let label = match run.state {
            DelegationState::Done => "Note",
            _ => "Problem",
        };
        println!("\n{label}: {}", one_line(error));
    }
    if !run.state.is_terminal() {
        print_open(orch, &run)?;
    }
    Ok(())
}

fn part_number(raw: &str) -> Result<u32, String> {
    raw.trim_start_matches('#')
        .parse()
        .map_err(|_| "the part is a number, as `jbs team show <run>` lists it".to_string())
}

pub(super) fn why(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let pos = positionals(args);
    let id = run_id(args, "why <run> [item] [--json]")?;
    let wanted = pos.get(1).map(|raw| part_number(raw)).transpose()?;
    let run = orch.show_team_run(&id).map_err(text)?;
    let items: Vec<&DelegationItem> = run
        .items
        .iter()
        .filter(|i| wanted.is_none_or(|n| n == i.ordinal))
        .collect();
    if let (Some(n), true) = (wanted, items.is_empty()) {
        return Err(format!("{} has no part {n}", run.id));
    }
    if has_flag(args, "--json") {
        let list: Vec<Value> = items
            .iter()
            .map(|i| {
                json!({
                    "ordinal": i.ordinal, "title": i.title, "worker_slug": i.worker_slug,
                    "owner_worker": i.owner_worker, "route": i.route,
                })
            })
            .collect();
        print_json(&json!({ "run": run.id, "gate": run.gate, "items": list }));
        return Ok(());
    }
    let names = Names::load(orch);
    println!(
        "{}  {}",
        run.id,
        run.gate
            .as_ref()
            .map_or("You started the team yourself.".to_string(), words::gate)
    );
    if items.is_empty() {
        println!("There is no plan yet.");
    }
    for item in &items {
        println!("\n{}", item_line(item, &names));
        match (&item.route, &item.worker_slug) {
            (Some(route), Some(worker)) => {
                println!("{}", words::why(route, worker, &run.host_slug));
                if let Some(slug) = &item.owner_worker {
                    println!("You said it should have been {}.", names.pick(slug, &run));
                }
                if wanted.is_some() {
                    print_candidates(route, &names, "THEN");
                }
            }
            _ => println!("No bot was picked yet."),
        }
    }
    if wanted.is_none() && !items.is_empty() {
        println!("\nHow every bot compared: jbs team why {} <item>", run.id);
        println!(
            "Wrong bot? Say so: jbs team correct {} <item> <bot|host>",
            run.id
        );
    }
    Ok(())
}

/// After an answer from the owner: go on right here, or say how it goes on.
fn go_on(orch: &BotOrchestrator, run: DelegationRun, args: &[String], done: &str) -> CliResult {
    if !has_flag(args, "--json") {
        println!("{done}");
    }
    let run = if has_flag(args, "--wait") && !run.state.is_terminal() {
        follow(orch, &run.id, args)?
    } else {
        run
    };
    finish(orch, &run, args)
}

pub(super) fn approve(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json", "--wait"], &[])?;
    let id = run_id(args, "approve <run> [--wait] [--json]")?;
    let run = orch.approve_team_run(&id).map_err(text)?;
    go_on(orch, run, args, "The plan may start.")
}

pub(super) fn resolve(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json", "--wait"], &[])?;
    let pos = positionals(args);
    let [id, part, action] = pos.as_slice() else {
        return Err(
            "usage: jbs team resolve <run> <item> <done|retry|stop> [--wait] [--json]".to_string(),
        );
    };
    let part = part_number(part)?;
    let action = ItemAction::parse(action)?;
    let run = orch.resolve_team_item(id, part, action).map_err(text)?;
    let done = match action {
        ItemAction::Done => format!("Part {part} counts as done."),
        ItemAction::Retry => format!("Part {part} is tried again."),
        ItemAction::Stop => format!("Part {part} is left as it is."),
    };
    go_on(orch, run, args, &done)
}

/// "Should have been": the bot the owner would have picked. Runs nothing again.
pub(super) fn correct(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let pos = positionals(args);
    let [id, part, bot] = pos.as_slice() else {
        return Err("usage: jbs team correct <run> <item> <bot|host> [--json]".to_string());
    };
    let part = part_number(part)?;
    let bot = bot.trim_start_matches('@');
    let run = orch.label_team_item(id, part, bot).map_err(text)?;
    if has_flag(args, "--json") {
        print_json(&json!({ "run": run }));
        return Ok(());
    }
    let right = Names::load(orch).pick(bot, &run);
    println!("Noted: part {part} should have been {right}. Nothing runs again.");
    if run.dry_run {
        println!("This was a test run, so the report does not count it.");
    } else {
        println!("How well the picks work: jbs team report");
    }
    Ok(())
}

pub(super) fn cancel(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &["--reason"])?;
    let id = run_id(args, "cancel <run> [--reason <text>] [--json]")?;
    let reason = flag_value(args, "--reason").unwrap_or("cancelled by the owner".to_string());
    let run = orch.cancel_team_run(&id, Some(&reason)).map_err(text)?;
    if has_flag(args, "--json") {
        print_json(&json!({ "run": run }));
    } else {
        println!("{} is {}.", run.id, words::run_state(&run, &[]));
    }
    Ok(())
}
