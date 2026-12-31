//! `jbs team`: settings, starter bots, runs and the report of the bot team. Rules and groups are
//! edited in the Web UI or in `team.json`.

mod quality;
mod runs;
mod words;

use crate::{first_positional, flag_value, has_flag, positionals, validate_flags};
use jeo_bot_bots::{parse_team_jev_mode, BotOrchestrator, BotsError};
use jeo_bot_store::StoreError;
use jeo_bot_types::{
    team_template, team_templates, AccessMode, DelegationRun, JevRuntimeMode, RequestLang,
    TeamApproval, TeamConfigFile, TeamWorker,
};
use serde_json::{json, Value};
use words::{count, one_line, print_table, short, Names};

const HELP: &str = "jbs team — one bot leads, the others each do what they are good at

SETTINGS:
  jbs team [status] [--json]              Members, what they can do right now, open runs
  jbs team enable | disable               Turn the team on or off
  jbs team host <bot|none>                Choose the bot you talk to; it plans and answers
  jbs team add <bot>... [options]         Add bots, or change their settings on the team
      --skills <a,b>                      Words from a request that point to this bot
      --title <text>                      Job title
      --use-when <text> --avoid-when <text>
      --priority <0-10> --max-parallel <1-3>
      --allow-coding | --no-coding        May change files (you confirm every change first)
      --on | --off                        Gets work or not
      --mode <mode>                       How its work runs, such as router:fast
  jbs team remove <bot>...                Take bots off the team (the bots stay)
  jbs team templates [install <id>... | install --all] [--korean] [--json]
                                          Ready-made starter bots (--korean: Korean names)
  jbs team jev [off|watch|assist|strict]  How much JEV counts (also: shadow, advisory, enforce)
                                          JEV runs on this computer. If you set it up to use an
                                          online model, your requests are sent there

RUNS:
  jbs team route \"<text>\" [--json]        Show who would take a request; nothing runs
  jbs team run \"<text>\" [--session <id>] [--dry-run] [--no-wait] [--json]
                                          Let the team do it and wait until it is done or needs you
  jbs team runs [--limit <n>] [--json]    Newest runs
  jbs team show <run> [--full] [--wait] [--json]
                                          One run; --wait keeps working on it
  jbs team why <run> [item] [--json]      Why each bot was picked
  jbs team approve <run> [--wait] [--json]
  jbs team resolve <run> <item> <done|retry|stop> [--wait] [--json]
  jbs team cancel <run> [--reason <text>] [--json]

QUALITY:
  jbs team correct <run> <item> <bot|host> [--json]
                                          Say who should have had a part; nothing runs again
  jbs team report [--json]                How well the picks work
  jbs team eval [--file <tsv>] [--jev] [--json]
                                          Try a labelled set of requests against this team

Rules, groups, limits and instructions are edited in the Web UI (jbs ui) under
Settings > Team, or in team.json.";

const LISTED_RUNS: usize = 20;
/// Saves by other processes to work around before giving up.
const SAVE_TRIES: usize = 4;

type CliResult = Result<(), String>;

pub fn handle_team(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    if ["-h", "--help"].iter().any(|f| has_flag(args, f)) {
        println!("{HELP}");
        return Ok(());
    }
    // `jbs team --json` means the status as well.
    let (sub, rest) = match args.split_first() {
        Some((first, rest)) if !first.starts_with('-') => (first.as_str(), rest),
        _ => ("status", args),
    };
    match sub {
        "status" => status(orch, rest),
        "enable" | "on" => switch(orch, rest, true),
        "disable" | "off" => switch(orch, rest, false),
        "host" => host(orch, rest),
        "add" | "set" => add(orch, rest),
        "remove" | "rm" => remove(orch, rest),
        "templates" => templates(orch, rest),
        "jev" => jev(orch, rest),
        "route" => runs::route(orch, rest),
        "run" => runs::run(orch, rest),
        "runs" => runs::runs(orch, rest),
        "show" => runs::show(orch, rest),
        "why" => runs::why(orch, rest),
        "approve" => runs::approve(orch, rest),
        "resolve" => runs::resolve(orch, rest),
        "correct" => runs::correct(orch, rest),
        "cancel" => runs::cancel(orch, rest),
        "report" => quality::report(orch, rest),
        "eval" => quality::eval(orch, rest),
        "help" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!(
            "unknown team command '{}'; see `jbs team help`",
            one_line(other)
        )),
    }
}

fn text(e: BotsError) -> String {
    e.to_string()
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_default()
    );
}

/// Bots may be written with or without `@`.
fn slugs(args: &[String]) -> Vec<String> {
    let bare = |s: String| s.trim().trim_start_matches('@').to_string();
    positionals(args).into_iter().map(bare).collect()
}

fn number<T: std::str::FromStr>(args: &[String], flag: &str) -> Result<Option<T>, String> {
    flag_value(args, flag)
        .map(|v| {
            v.trim()
                .parse::<T>()
                .map_err(|_| format!("{flag} needs a number"))
        })
        .transpose()
}

/// Change the saved settings. When another process saves in between, the change is applied
/// again to the newer settings. Also returns what left the groups and rules with a bot.
fn change_team(
    orch: &BotOrchestrator,
    edit: impl Fn(&mut TeamConfigFile) -> Result<Vec<String>, String>,
) -> Result<(TeamConfigFile, Vec<String>), String> {
    let mut tries = 1;
    loop {
        let mut cfg = orch.team_config().map_err(text)?;
        let stamp = cfg.updated_at.clone();
        let mut gone = edit(&mut cfg)?;
        match orch.save_team_config_and_clean(cfg, Some(&stamp)) {
            Ok((saved, cleaned)) => {
                gone.extend(cleaned);
                return Ok((saved, gone));
            }
            Err(BotsError::Store(StoreError::Conflict(_))) if tries < SAVE_TRIES => tries += 1,
            Err(e) => return Err(text(e)),
        }
    }
}

fn print_saved(args: &[String], saved: &TeamConfigFile, removed: &[String], done: &str) {
    if has_flag(args, "--json") {
        print_json(&json!({ "config": saved, "removed": removed }));
        return;
    }
    println!("{done}");
    if !removed.is_empty() {
        println!(
            "Also removed from groups and rules: {}",
            one_line(&removed.join(", "))
        );
    }
}

/// Every open run, newest first, however many finished runs came after it.
pub(crate) fn open_runs(orch: &BotOrchestrator) -> Result<Vec<DelegationRun>, String> {
    let db = orch.home.open_db().map_err(|e| e.to_string())?;
    let mut open = db.list_active_delegations().map_err(|e| e.to_string())?;
    open.reverse();
    Ok(open)
}

/// The ids of the open runs that only the owner can move.
fn waiting_runs(orch: &BotOrchestrator) -> Result<Vec<String>, String> {
    let db = orch.home.open_db().map_err(|e| e.to_string())?;
    let waiting = db.list_delegations_waiting_for_owner();
    waiting.map_err(|e| e.to_string())
}

/// What goes with a bot when it is removed.
pub(crate) struct HostLoss {
    /// The team is on, and this bot leads it.
    pub(crate) ends_team: bool,
    /// Runs that the bot has led, open or finished, whoever leads the team now.
    runs: usize,
}

pub(crate) fn lost_with(orch: &BotOrchestrator, slug: &str) -> Result<HostLoss, String> {
    // A bot can be removed although `team.json` cannot be read.
    let cfg = orch.team_config();
    let ends_team = cfg.is_ok_and(|cfg| cfg.enabled && cfg.is_host(slug));
    let db = orch.home.open_db().map_err(|e| e.to_string())?;
    let led = db.count_delegations_by_host().map_err(|e| e.to_string())?;
    let runs = led.get(slug).copied().unwrap_or(0);
    Ok(HostLoss { ends_team, runs })
}

impl HostLoss {
    /// What the owner has to agree to, if anything is lost for good.
    pub(crate) fn warning(&self) -> Option<String> {
        let runs = match self.runs {
            0 => return None,
            1 => "1 team run and its answer will be deleted".to_string(),
            n => format!("{n} team runs and their answers will be deleted"),
        };
        Some(if self.ends_team {
            format!("This bot is the team's host: the team will be turned off, and {runs}.")
        } else {
            format!("This bot has led team work: {runs}.")
        })
    }
}

fn status(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let cfg = orch.team_config().map_err(text)?;
    let workers = orch.team_worker_overview().map_err(text)?;
    let jev = orch.team_jev_status().map_err(text)?;
    let open = open_runs(orch)?;
    if has_flag(args, "--json") {
        print_json(&json!({ "config": cfg, "workers": workers, "jev": jev, "open_runs": open }));
        return Ok(());
    }

    let names = Names::load(orch);
    let on = if cfg.enabled {
        "on"
    } else {
        "off, every bot answers alone"
    };
    println!("Team:       {on}");
    match &cfg.host_slug {
        Some(host) => {
            println!("Host:       {}", names.bot(host));
            if orch.show_bot(host).is_ok_and(|bot| bot.paused) {
                println!(
                    "            is paused, so the team cannot start: jbs edit {host} --resume"
                );
            }
        }
        None => println!("Host:       none yet; choose one with `jbs team host <bot>`"),
    }
    let reasons = workers.iter().filter(|w| w.in_team);
    if let Some(help) = words::ai_help(orch, reasons.map(|w| w.reason.as_str())) {
        println!("AI:         {help}");
    }
    if cfg.enabled && !cfg.auto_delegate {
        println!("In chat:    the host answers alone; the team works when you start a run");
    }
    println!(
        "JEV:        {}",
        words::jev_status(&jev, &orch.team_route_report().map_err(text)?)
    );
    println!(
        "Asks first: {}",
        match cfg.approval {
            TeamApproval::CodingOnly => "only before files are changed",
            TeamApproval::Plan => "before every plan starts",
            TeamApproval::EveryItem => "before every single step",
        }
    );
    if !cfg.rules.is_empty() || !cfg.pools.is_empty() {
        println!(
            "Rules:      {}, {}",
            count(cfg.rules.len(), "rule", "rules"),
            count(cfg.pools.len(), "group", "groups")
        );
    }
    println!();
    if cfg.workers.is_empty() {
        println!("No one is on the team yet. Add starter bots with");
        println!("`jbs team templates install --all`, or your own with `jbs team add <bot>`.");
    } else {
        let rows: Vec<Vec<String>> = cfg
            .workers
            .iter()
            .map(|w| {
                let seen = workers.iter().find(|s| s.slug == w.slug);
                let borrowed = seen.and_then(|s| s.borrowed_role.as_deref());
                let read_only = seen.is_some_and(|s| s.access == AccessMode::Readonly);
                vec![
                    names.bot(&w.slug),
                    short(&w.title, 24),
                    seen.map_or("bot no longer exists".into(), words::member_status),
                    match (w.allow_coding, read_only) {
                        (true, true) => "no, read-only".into(),
                        (true, false) => "yes, asks first".into(),
                        (false, _) => "no".into(),
                    },
                    skills(w, borrowed),
                ]
            })
            .collect();
        print_table(&["BOT", "JOB", "NOW", "CHANGES FILES", "GOOD AT"], &rows);
    }
    if !open.is_empty() {
        println!("\nOpen runs:");
        runs::print_runs(&open, &waiting_runs(orch)?, &names);
    }
    Ok(())
}

/// The first skill words of a member, or those borrowed from a starter bot.
fn skills(worker: &TeamWorker, borrowed: Option<&str>) -> String {
    let own: Vec<&str> = worker.skills.iter().map(String::as_str).collect();
    let (words, note) = match borrowed.and_then(team_template) {
        Some(template) if own.is_empty() => (template.skills, " (suggested)"),
        _ => (own, ""),
    };
    if words.is_empty() {
        return "its description is compared".to_string();
    }
    let more = match words.len().saturating_sub(4) {
        0 => String::new(),
        n => format!(" +{n}"),
    };
    let first = &words[..words.len().min(4)];
    format!("{}{more}{note}", short(&first.join(", "), 60))
}

fn switch(orch: &BotOrchestrator, args: &[String], on: bool) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let open = open_runs(orch)?.len();
    let (saved, removed) = change_team(orch, |cfg| {
        if on && cfg.host_slug.is_none() {
            return Err("choose a host first: jbs team host <bot>".to_string());
        }
        cfg.enabled = on;
        Ok(Vec::new())
    })?;
    let done = match (on, open) {
        (true, _) => "The team is on.".to_string(),
        (false, 0) => "The team is off. Every bot answers alone.".to_string(),
        (false, n) => format!(
            "The team is off. This also cancels {}.",
            count(n, "open run", "open runs")
        ),
    };
    print_saved(args, &saved, &removed, &done);
    if on && saved.workers.is_empty() && !has_flag(args, "--json") {
        println!("No one is on it yet: jbs team templates install --all, or jbs team add <bot>");
    }
    Ok(())
}

fn host(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let slug = slugs(args)
        .into_iter()
        .next()
        .ok_or("usage: jbs team host <bot|none> [--json]")?;
    let none = slug == "none";
    let (saved, removed) = change_team(orch, |cfg| {
        if none && cfg.enabled {
            return Err("turn the team off first: jbs team disable".to_string());
        }
        cfg.host_slug = (!none).then(|| slug.clone());
        // The host leads and cannot be a member at the same time.
        Ok(cfg.remove_worker(&slug))
    })?;
    let done = if none {
        "The team has no host now.".to_string()
    } else {
        format!("{} leads the team.", Names::load(orch).bot(&slug))
    };
    print_saved(args, &saved, &removed, &done);
    if !saved.enabled && !none && !has_flag(args, "--json") {
        println!("The team is still off: jbs team enable");
    }
    Ok(())
}

fn add(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(
        args,
        &["--allow-coding", "--no-coding", "--on", "--off", "--json"],
        &[
            "--title",
            "--skills",
            "--use-when",
            "--avoid-when",
            "--priority",
            "--max-parallel",
            "--mode",
        ],
    )?;
    let bots = slugs(args);
    if bots.is_empty() {
        return Err("usage: jbs team add <bot>... [options]; see `jbs team help`".to_string());
    }
    let either = |yes: &str, no: &str| match (has_flag(args, yes), has_flag(args, no)) {
        (true, true) => Err(format!("use either {yes} or {no}")),
        (true, false) => Ok(Some(true)),
        (false, true) => Ok(Some(false)),
        (false, false) => Ok(None),
    };
    let allow_coding = either("--allow-coding", "--no-coding")?;
    let enabled = either("--on", "--off")?;
    let priority: Option<u8> = number(args, "--priority")?;
    let max_parallel: Option<u8> = number(args, "--max-parallel")?;
    let skills = flag_value(args, "--skills")
        .map(|list| list.split(',').map(|s| s.trim().to_string()).collect());
    let title = flag_value(args, "--title");
    let use_when = flag_value(args, "--use-when");
    let avoid_when = flag_value(args, "--avoid-when");
    let mode = flag_value(args, "--mode");

    fn set<T: Clone>(field: &mut T, value: &Option<T>) {
        if let Some(value) = value {
            field.clone_from(value);
        }
    }
    let (saved, removed) = change_team(orch, |cfg| {
        for slug in &bots {
            if cfg.is_host(slug) {
                return Err(format!(
                    "@{slug} leads the team and cannot also be a member"
                ));
            }
            if cfg.worker(slug).is_none() {
                cfg.workers.push(TeamWorker {
                    slug: slug.clone(),
                    ..TeamWorker::default()
                });
            }
            for w in cfg.workers.iter_mut().filter(|w| &w.slug == slug) {
                set(&mut w.allow_coding, &allow_coding);
                set(&mut w.enabled, &enabled);
                set(&mut w.priority, &priority);
                set(&mut w.max_parallel, &max_parallel);
                set(&mut w.skills, &skills);
                set(&mut w.title, &title);
                set(&mut w.use_when, &use_when);
                set(&mut w.avoid_when, &avoid_when);
                if mode.is_some() {
                    w.mode.clone_from(&mode);
                }
            }
        }
        Ok(Vec::new())
    })?;
    let names = Names::load(orch);
    let list: Vec<String> = bots.iter().map(|slug| names.bot(slug)).collect();
    print_saved(
        args,
        &saved,
        &removed,
        &format!("On the team: {}", list.join(", ")),
    );
    if has_flag(args, "--json") {
        return Ok(());
    }
    // Only the access counts here, so nobody waits for a login check.
    for seen in orch.team_worker_overview_for(true).map_err(text)? {
        let may_change = saved.worker(&seen.slug).is_some_and(|w| w.allow_coding);
        if bots.contains(&seen.slug) && may_change && seen.access == AccessMode::Readonly {
            println!(
                "{} is read-only and cannot change files yet: jbs edit {} --access worktree-write",
                names.bot(&seen.slug),
                seen.slug
            );
        }
    }
    Ok(())
}

fn remove(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let bots = slugs(args);
    if bots.is_empty() {
        return Err("usage: jbs team remove <bot>... [--json]".to_string());
    }
    let (saved, removed) = change_team(orch, |cfg| {
        let mut gone = Vec::new();
        for slug in &bots {
            if cfg.worker(slug).is_none() {
                return Err(format!("@{} is not on the team", one_line(slug)));
            }
            gone.extend(cfg.remove_worker(slug));
        }
        Ok(gone)
    })?;
    let names = Names::load(orch);
    let list: Vec<String> = bots.iter().map(|slug| names.bot(slug)).collect();
    let done = format!("Off the team: {}. The bots stay.", list.join(", "));
    print_saved(args, &saved, &removed, &done);
    Ok(())
}

fn templates(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json", "--all", "--korean"], &[])?;
    let pos = positionals(args);
    let json_out = has_flag(args, "--json");
    match pos.first().map(String::as_str) {
        None | Some("list") => {
            let cfg = orch.team_config().map_err(text)?;
            let bots = orch.list_bots().map_err(text)?;
            let place = |id: &str| {
                if cfg.is_host(id) {
                    "leads the team"
                } else if cfg.worker(id).is_some() {
                    "on the team"
                } else if bots.iter().any(|b| b.slug == id) {
                    "bot exists, not on the team"
                } else {
                    "not installed"
                }
            };
            let all = team_templates();
            if json_out {
                let list: Vec<Value> = all
                    .iter()
                    .map(|t| {
                        json!({
                            "id": t.id, "avatar": t.avatar, "name_en": t.name_en,
                            "name_ko": t.name_ko, "title_en": t.title_en,
                            "title_ko": t.title_ko, "description": t.description,
                            "skills": t.skills, "status": place(t.id),
                        })
                    })
                    .collect();
                print_json(&json!({ "templates": list }));
                return Ok(());
            }
            let rows: Vec<Vec<String>> = all
                .iter()
                .map(|t| {
                    vec![
                        t.id.into(),
                        format!("{} ({})", t.name_en, t.name_ko),
                        t.title_en.into(),
                        place(t.id).into(),
                    ]
                })
                .collect();
            print_table(&["ID", "NAME", "JOB", "NOW"], &rows);
            println!("\nInstall: jbs team templates install <id>...  or  install --all");
            Ok(())
        }
        Some("install") => {
            let ids: Vec<String> = if has_flag(args, "--all") {
                team_templates().iter().map(|t| t.id.into()).collect()
            } else {
                slugs(args).split_off(1)
            };
            if ids.is_empty() {
                return Err("name the starter bots, or use --all: jbs team templates".to_string());
            }
            let lang = if has_flag(args, "--korean") {
                RequestLang::Ko
            } else {
                RequestLang::Other
            };
            let saved = orch.install_team_templates_in(&ids, lang).map_err(text)?;
            let names = Names::load(orch);
            let list: Vec<String> = ids.iter().map(|id| names.bot(id)).collect();
            let done = format!("Ready on the team: {}", list.join(", "));
            print_saved(args, &saved, &[], &done);
            if !saved.enabled && !json_out {
                println!("The team is still off: jbs team enable");
            }
            Ok(())
        }
        Some(_) => Err("usage: jbs team templates [list | install <id>... | install --all]".into()),
    }
}

fn jev(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    if let Some(raw) = first_positional(args) {
        let mode = parse_team_jev_mode(&raw)?;
        change_team(orch, |cfg| {
            cfg.use_jev = mode != JevRuntimeMode::Off;
            // Switching off keeps the way it counted, as in the Web UI.
            if cfg.use_jev {
                cfg.jev_mode = mode;
            }
            Ok(Vec::new())
        })?;
    }
    let now = orch.team_jev_status().map_err(text)?;
    if has_flag(args, "--json") {
        print_json(&json!({ "jev": now }));
    } else {
        println!(
            "JEV: {}",
            words::jev_status(&now, &orch.team_route_report().map_err(text)?)
        );
    }
    Ok(())
}
