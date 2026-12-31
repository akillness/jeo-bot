//! `jbs team` and the profile flags of `jbs create` and `jbs edit`, run as a separate process on
//! a temp home. No model, no gateway: runs are dry and are moved through the store.

mod common;

use common::Jbs;
use jeo_bot_store::{
    BotHome, DelegatedTaskLink, NewDelegationInput, NewDelegationItem, NewTaskInput, StateDb,
    BOT_REMOVED,
};
use jeo_bot_types::{
    AgentRole, AttemptOutcome, DelegationOrigin, DelegationRun, DelegationState, OwnerQuestion,
    RouteReason, TaskExecutionOptions, ThinkingLevel, WorkerScore, MAX_OUTLIER_REST_SECS,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::process::{Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

impl Jbs {
    /// All starter bots on the team, and the team switched on.
    fn with_team(tag: &str) -> Self {
        let jbs = Self::new(tag);
        jbs.ok(&["team", "templates", "install", "--all"]);
        jbs.ok(&["team", "enable"]);
        jbs
    }

    /// What the owner gets who named this AI in the setup, whether or not it can answer.
    fn set_up_for(&self, provider: &str) {
        let args = "setup --yes --force --skip-ollama-probe --providers";
        let args: Vec<&str> = args.split(' ').chain([provider]).collect();
        self.ok(&args);
    }

    fn db(&self) -> StateDb {
        BotHome::new(self.base.join("home")).open_db().unwrap()
    }

    /// Start a command that keeps working, move the run the way the engine would, and wait for
    /// the command. The engine of the command may be faster, so refused steps are fine.
    fn while_running(&self, args: &[&str], step: impl Fn(&StateDb, &DelegationRun)) -> Output {
        let child = self
            .command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let db = self.db();
        let started = Instant::now();
        let done = thread::spawn(move || child.wait_with_output().unwrap());
        while !done.is_finished() {
            assert!(started.elapsed() < Duration::from_secs(60), "{args:?}");
            for run in db.list_delegations(1).unwrap() {
                step(&db, &run);
            }
            thread::sleep(Duration::from_millis(100));
        }
        done.join().unwrap()
    }
}

fn part(title: &str) -> NewDelegationItem {
    NewDelegationItem {
        title: title.into(),
        prompt: title.into(),
        ..NewDelegationItem::default()
    }
}

fn matched(slug: &str, words: &str) -> RouteReason {
    RouteReason {
        source: "skills".into(),
        confidence: 0.67,
        detail: format!("@{slug} matches {words}"),
        candidates: vec![WorkerScore {
            slug: slug.into(),
            score: 0.67,
            eligible: true,
            reason: "ready".into(),
        }],
        ..RouteReason::default()
    }
}

#[test]
fn settings_are_changed_step_by_step() {
    let jbs = Jbs::new("settings");
    let empty = jbs.ok(&["team"]);
    assert!(empty.contains("off, every bot answers alone"), "{empty}");
    assert!(empty.contains("No one is on the team yet"), "{empty}");
    assert!(jbs.fails(&["team", "enable"]).contains("jbs team host"));
    assert!(jbs
        .ok(&["team", "templates"])
        .contains("Kkom (꼼)       Reviewer        not installed"));

    let installed = jbs.ok(&["team", "templates", "install", "jeo", "kkom", "memo"]);
    assert!(installed.contains("Kkom (@kkom)"), "{installed}");
    assert!(installed.contains("jbs team enable"), "{installed}");
    assert!(jbs.ok(&["team", "enable"]).contains("The team is on."));
    assert!(jbs
        .fails(&["team", "templates", "install"])
        .contains("--all"));

    // A bot of the owner's own, with settings, and again with one of them changed.
    jbs.ok(&["create", "mimi", "--name", "Mimi"]);
    let added = jbs.ok(&[
        "team",
        "add",
        "@mimi",
        "--skills",
        "invoice, tax",
        "--title",
        "Bookkeeper",
        "--priority",
        "7",
        "--allow-coding",
    ]);
    assert!(added.contains("On the team: Mimi (@mimi)"), "{added}");
    assert!(
        added.contains("jbs edit mimi --access worktree-write"),
        "a read-only bot cannot change files: {added}"
    );
    let saved = jbs.json(&["team", "add", "mimi", "--off", "--no-coding", "--json"]);
    let mimi = &saved["config"]["workers"][2];
    assert_eq!(mimi["slug"], "mimi");
    assert_eq!(mimi["skills"], serde_json::json!(["invoice", "tax"]));
    assert_eq!(
        (&mimi["priority"], &mimi["enabled"], &mimi["allow_coding"]),
        (&7.into(), &false.into(), &false.into())
    );
    assert!(jbs
        .fails(&["team", "add", "mimi", "--on", "--off"])
        .contains("either --on or --off"));
    assert!(jbs
        .fails(&["team", "add", "mimi", "--priority", "11"])
        .contains("10"));
    assert!(jbs.fails(&["team", "add", "nobody"]).contains("not exist"));
    assert!(jbs.fails(&["team", "add", "jeo"]).contains("leads"));

    let status = jbs.ok(&["team", "status"]);
    for text in [
        "Host:       Jeo (@jeo)",
        "JEV:        assist, not asked in the last 30 days",
        "Bookkeeper",
        "switched off in the team",
        "invoice, tax",
    ] {
        assert!(status.contains(text), "{text}: {status}");
    }
    let json = jbs.json(&["team", "--json"]);
    assert_eq!(json["config"]["host_slug"], "jeo");
    assert_eq!(json["workers"].as_array().unwrap().len(), 4);

    // A member that becomes the host leaves the roster.
    let host = jbs.ok(&["team", "host", "mimi"]);
    assert!(host.contains("Mimi (@mimi) leads the team."), "{host}");
    assert!(jbs
        .fails(&["team", "host", "none"])
        .contains("team disable"));
    assert!(jbs
        .fails(&["team", "remove", "mimi"])
        .contains("not on the team"));
    jbs.ok(&["team", "remove", "@kkom"]);
    let json = jbs.json(&["team", "disable", "--json"]);
    assert_eq!(json["config"]["enabled"], false);
    assert_eq!(json["config"]["workers"].as_array().unwrap().len(), 1);
    assert!(jbs.ok(&["list"]).contains("kkom"), "the bot itself stays");
}

#[test]
fn jev_modes_have_plain_names_and_aliases() {
    let jbs = Jbs::with_team("jev");
    for (word, saved, shown) in [
        ("watch", "shadow", "JEV: watch"),
        ("enforce", "enforce", "JEV: strict"),
        ("advisory", "advisory", "JEV: assist"),
        ("shadow", "shadow", "JEV: watch"),
    ] {
        let out = jbs.ok(&["team", "jev", word]);
        assert!(out.starts_with(shown), "{word}: {out}");
        let cfg = &jbs.json(&["team", "--json"])["config"];
        assert_eq!(
            (&cfg["jev_mode"], &cfg["use_jev"]),
            (&saved.into(), &true.into())
        );
    }
    assert!(jbs.ok(&["team", "jev", "off"]).contains("off"));
    let json = jbs.json(&["team", "jev", "--json"]);
    assert_eq!(json["jev"]["effective"], "off");
    assert_eq!(json["jev"]["mode"], "shadow", "kept for switching on again");
    assert!(jbs
        .fails(&["team", "jev", "loud"])
        .contains("off, watch, assist or strict"));
}

#[test]
fn a_request_can_be_tried_without_running_it() {
    let jbs = Jbs::with_team("route");
    jbs.sign_in_codex();
    jbs.ok(&["team", "jev", "off"]);
    let named = jbs.ok(&["team", "route", "@memo please have a look"]);
    assert!(named.starts_with("Memo (@memo) takes it.\nYou asked for @memo."));
    let matched = jbs.ok(&["team", "route", "Summarize the meeting notes"]);
    assert!(matched.contains("Picked @memo: matches '"), "{matched}");
    assert!(matched.contains("WORDS FIT"), "{matched}");
    assert!(matched.contains("ready") && !matched.contains("AI: "));
    let list = jbs.ok(&[
        "team",
        "route",
        "1. Fix the login bug\n2. Write the news mail",
    ]);
    assert!(list.contains("Jeo (@jeo) plans it for the team."), "{list}");
    let json = jbs.json(&["team", "route", "thanks!", "--json"]);
    assert_eq!(json["gate"]["shape"], "direct");
    assert!(jbs.fails(&["team", "route"]).contains("usage"));
    assert!(jbs.ok(&["team", "runs"]).contains("No runs yet"));

    jbs.ok(&["edit", "memo", "--pause"]);
    let away = jbs.ok(&["team", "route", "@memo please have a look"]);
    assert!(
        away.contains("You asked for @memo, but it cannot take work now (bot is paused)"),
        "{away}"
    );
    jbs.ok(&["edit", "tok", "--pause"]);
    let both = jbs.ok(&["team", "route", "@memo @tok please have a look"]);
    assert!(
        both.contains(
            "You asked for @memo (bot is paused) and @tok (bot is paused), but they cannot take \
             work now, so the host @jeo does it."
        ),
        "{both}"
    );
    jbs.ok(&["edit", "jeo", "--pause"]);
    let status = jbs.ok(&["team"]);
    assert!(status.contains("jbs edit jeo --resume"), "{status}");
}

/// A task that the engine would create for a run.
fn team_task(bot: &str, title: &str) -> NewTaskInput {
    NewTaskInput {
        bot_slug: bot.into(),
        title: title.into(),
        prompt: title.into(),
        mode: "auto".into(),
        requested_thinking: ThinkingLevel::Auto,
        parent_task_id: None,
        execution_options: TaskExecutionOptions {
            role: Some(AgentRole::Chat),
            ..TaskExecutionOptions::default()
        },
    }
}

#[test]
fn a_try_says_that_the_fitting_bot_is_resting() {
    let jbs = Jbs::with_team("resting");
    jbs.sign_in_codex();
    jbs.ok(&["team", "jev", "off"]);
    let home = BotHome::new(jbs.base.join("home"));
    let mut cfg = home.load_team_config().unwrap().unwrap();
    cfg.outlier.rest_secs = MAX_OUTLIER_REST_SECS;
    home.save_team_config(&cfg, None).unwrap();
    let request = ["team", "route", "research cheap cars"];
    let ready = jbs.ok(&request);
    assert!(ready.starts_with("Nubi (@nubi) takes it."), "{ready}");

    // Two bad results in a row.
    let run = seeded_run(&jbs, false);
    let db = jbs.db();
    let item = run.items[1].id;
    db.set_item_route(item, "nubi", &matched("nubi", "'research'"))
        .unwrap();
    for attempt in 1..=2 {
        let link = DelegatedTaskLink::Item {
            item_id: item,
            lane: "auto",
        };
        let task = db
            .create_delegated_task(&run.id, link, team_task("nubi", "Look"), None, None)
            .unwrap();
        db.cancel_task(task.id, None).unwrap();
        db.finish_attempt(item, attempt, AttemptOutcome::BadResult, None, None)
            .unwrap();
    }
    let resting = jbs.ok(&request);
    assert!(
        resting.starts_with(
            "Jeo (@jeo) answers this itself.\n@nubi fits best, but it cannot take work now \
             (resting after bad results), so the host @jeo does it."
        ),
        "{resting}"
    );
}

#[test]
fn labelled_sets_are_measured_against_the_team() {
    let jbs = Jbs::with_team("eval");
    let all = jbs.json(&["team", "eval", "--json"]);
    assert_eq!(all["sets"].as_array().unwrap().len(), 3);
    assert_eq!(all["sets"][0]["report"]["right"], 47);
    assert_eq!(all["sets"][0]["report"]["jev_asked"], 0);
    assert_eq!(all["not_on_the_team"], serde_json::json!([]));

    let file = jbs.base.join("set.tsv");
    fs::write(&file, "memo\t회의록 요약해줘\nzoe\tSay hello to the moon\n").unwrap();
    let path = file.to_str().unwrap();
    let own = jbs.ok(&["team", "eval", "--file", path]);
    assert!(own.contains("file  2         1"), "{own}");
    assert!(own.contains("not on this team: zoe"), "{own}");
    assert!(jbs
        .fails(&["team", "eval", "--file", "missing.tsv"])
        .contains("cannot read"));
}

#[test]
fn a_run_is_followed_to_its_end() {
    let jbs = Jbs::with_team("run");
    let args = ["team", "run", "Summarize the board minutes", "--dry-run"];
    let out = jbs.while_running(&args, |db, run| {
        let _ = db.update_delegation_state(
            &run.id,
            DelegationState::Planning,
            DelegationState::Done,
            Some("Three decisions were made."),
            None,
        );
    });
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("run-"), "{text}");
    let run = jbs.db().list_delegations(1).unwrap().remove(0);
    assert_eq!(run.origin, DelegationOrigin::Cli);
    assert!(run.dry_run && run.state == DelegationState::Done);
    // The engine may have been faster than the test, and its answer is sample text.
    let answer = match run.result.as_deref().unwrap() {
        sample if sample.starts_with("[dry-run:") => "This was a test.",
        answer => answer,
    };
    assert!(text.contains(answer), "{text}");

    // With --json, stdout holds only the run.
    let args = ["team", "run", "Write a poem", "--dry-run", "--json"];
    let out = jbs.while_running(&args, |db, run| {
        let _ = db.update_delegation_state(
            &run.id,
            DelegationState::Planning,
            DelegationState::Failed,
            None,
            Some("no plan"),
        );
    });
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let failed = json["run"]["state"] == "failed";
    assert_eq!(out.status.success(), !failed, "a failed run is an error");
}

/// Nobody is asked in a test, and the sample text of the bots repeats what JeoBts itself wrote
/// for them. That is no answer for the owner.
#[test]
fn a_test_run_says_that_it_was_a_test() {
    let jbs = Jbs::with_team("test-only");
    let test = "This was a test. No AI was asked, so there is no answer.";
    let one = "Summarize the board minutes";
    let several = "1. Compare the park and the lake\n2. Write the invitation mail";
    for request in [one, several] {
        let said = jbs.ok(&["team", "run", request, "--dry-run"]);
        assert!(said.ends_with(&format!(": done\n\n{test}\n")), "{said}");
        let run = jbs.db().list_delegations(1).unwrap().remove(0);
        let shown = jbs.ok(&["team", "show", &run.id, "--full"]);
        for text in [&said, &shown] {
            assert!(
                !text.contains("[dry-run") && !text.contains("final"),
                "{text}"
            );
        }
        assert!(shown.contains(&format!("     Result: {test}\n")), "{shown}");
        // A script gets what is stored.
        let json = jbs.json(&["team", "show", &run.id, "--json"]);
        let stored = json["run"]["result"].as_str().unwrap();
        assert!(stored.starts_with("[dry-run:"), "{stored}");
    }
}

/// The planner answers with a sentence instead of a plan, so one bot gets everything.
#[test]
fn a_finished_run_says_what_jeobts_noted_about_it() {
    let jbs = Jbs::with_team("note");
    jbs.set_up_for("codex-cli");
    jbs.sign_in_codex();
    jbs.ok(&["team", "jev", "off"]);
    let request = "Compare the two offers, then write a reply to the customer";
    let note = "Note: @jeo could not plan this request, so one bot got all of it.";
    let is_noted = |args: &[&str]| {
        let out = jbs.output(args);
        let (said, noted) = (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        );
        assert!(out.status.success(), "{said} {noted}");
        assert!(said.contains("High at noon."), "{said}");
        assert!(!said.contains("could not plan"), "{said}");
        assert!(noted.contains(note), "{noted}");
    };
    is_noted(&["team", "run", request]);
    jbs.ok(&["team", "run", request, "--no-wait"]);
    let id = jbs.db().list_delegations(1).unwrap().remove(0).id;
    is_noted(&["team", "show", &id, "--wait"]);
    let shown = jbs.ok(&["team", "show", &id]);
    assert!(
        shown.contains(note) && !shown.contains("Problem:"),
        "{shown}"
    );
}

#[test]
fn a_run_that_asks_in_the_planning_step_waits_for_the_owner() {
    let jbs = Jbs::with_team("plan-asks");
    let text = jbs.ok(&["team", "run", "Tidy up", "--dry-run", "--no-wait"]);
    assert!(text.contains("is open (planning)"), "{text}");
    let db = jbs.db();
    let run = db.list_delegations(1).unwrap().remove(0);
    let options = ["Proceed", "Cancel"].map(String::from);
    let confirm = Some(("Is `rm -rf` fine?", &options[..]));
    let plan = team_task("jeo", "Plan");
    db.create_delegated_task(&run.id, DelegatedTaskLink::Plan, plan, confirm, None)
        .unwrap();
    let head = format!("{}  waiting for you", run.id);
    for args in [&["team"][..], &["team", "runs"], &["team", "show", &run.id]] {
        let seen = jbs.ok(args);
        assert!(seen.contains(&head), "{args:?}: {seen}");
    }
}

#[test]
fn removing_the_host_says_what_goes_with_it() {
    let jbs = Jbs::with_team("rm-host");
    let runs = |jbs: &Jbs| jbs.json(&["team", "runs", "--json"])["runs"].clone();
    for _ in 0..2 {
        seeded_run(&jbs, false);
    }
    // Nobody is there to ask.
    for args in [&["rm", "jeo"][..], &["bot", "rm", "jeo", "--json"]] {
        let refused = jbs.fails(args);
        for part in [
            "the team will be turned off",
            "2 team runs and their answers will be deleted",
            "--yes",
        ] {
            assert!(refused.contains(part), "{part}: {refused}");
        }
    }
    assert_eq!(runs(&jbs).as_array().unwrap().len(), 2);

    // The runs still go with the bot that led them when another one leads now.
    jbs.ok(&["team", "host", "memo"]);
    let refused = jbs.fails(&["rm", "jeo"]);
    let runs_only = "This bot has led team work: 2 team runs and their answers will be deleted.";
    assert!(refused.contains(runs_only), "{refused}");
    jbs.ok(&["team", "host", "jeo"]);

    // A worker leaves its results behind, so nothing has to be asked.
    assert_eq!(jbs.ok(&["rm", "tok"]), "Removed bot 'tok'\n");
    let gone = jbs.ok(&["rm", "jeo", "--yes"]);
    assert!(gone.contains("2 team runs and their answers"), "{gone}");
    assert!(gone.contains("The team is off"), "{gone}");
    assert_eq!(runs(&jbs), json!([]));
    assert!(jbs.ok(&["rm", "--help"]).contains("--yes"));

    // Without runs there is nothing to agree to.
    jbs.ok(&["team", "host", "memo"]);
    jbs.ok(&["team", "enable"]);
    let gone = jbs.ok(&["rm", "memo"]);
    assert!(
        gone.starts_with("Removed bot 'memo'\nThe team is off"),
        "{gone}"
    );

    // The team was off before.
    jbs.ok(&["team", "host", "nubi"]);
    assert_eq!(jbs.ok(&["rm", "nubi"]), "Removed bot 'nubi'\n");
}

#[test]
fn a_plan_waits_for_the_owner_and_goes_on_after_the_ok() {
    let jbs = Jbs::with_team("approve");
    let mut cfg = BotHome::new(jbs.base.join("home"))
        .load_team_config()
        .unwrap()
        .unwrap();
    cfg.approval = jeo_bot_types::TeamApproval::Plan;
    BotHome::new(jbs.base.join("home"))
        .save_team_config(&cfg, None)
        .unwrap();

    let request = "1. Summarize the minutes\n2. Review the contract";
    let out = jbs.while_running(&["team", "run", request, "--dry-run"], |db, run| {
        if run.state == DelegationState::Planning && run.items.is_empty() {
            let _ = db.insert_delegation_items(&run.id, &[part("Summarize the minutes")]);
        } else {
            let _ = db.update_delegation_state(
                &run.id,
                DelegationState::Planning,
                DelegationState::AwaitingApproval,
                None,
                None,
            );
        }
    });
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "waiting is not an error: {text}");
    let run = jbs.db().list_delegations(1).unwrap().remove(0);
    let next = format!("jbs team approve {} --wait", run.id);
    assert!(text.contains(&next), "{text}");
    assert!(text.contains("1. Summarize the minutes"), "{text}");
    assert!(jbs.ok(&["team"]).contains("waiting for you"));

    let out = jbs.while_running(&["team", "approve", &run.id, "--wait"], |db, run| {
        let _ = db.update_delegation_state(
            &run.id,
            DelegationState::Running,
            DelegationState::Done,
            Some("All read."),
            None,
        );
    });
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("The plan may start."), "{text}");
    let again = jbs.fails(&["team", "approve", &run.id]);
    assert!(again.contains("not waiting for approval"), "{again}");
}

/// A run with a done part, a part that needs an answer and text that tries to move the cursor.
fn seeded_run(jbs: &Jbs, dry_run: bool) -> DelegationRun {
    let db = jbs.db();
    let home = BotHome::new(jbs.base.join("home"));
    let run = db
        .create_delegation(NewDelegationInput {
            host_slug: "jeo".into(),
            session_id: None,
            origin: DelegationOrigin::Web,
            dry_run,
            request: "Rename the photos\u{1b}[2J and tell the team".into(),
            config: home.load_team_config().unwrap().unwrap(),
            gate: None,
            mock_replies: BTreeMap::new(),
        })
        .unwrap();
    let parts = [part("Rename the photos"), part("Tell the team")];
    let items = db.insert_delegation_items(&run.id, &parts).unwrap();
    db.set_item_route(
        items[0].id,
        "dalkak",
        &matched("dalkak", "'rename', 'file'"),
    )
    .unwrap();
    db.set_item_route(items[1].id, "tok", &matched("tok", "'tell'"))
        .unwrap();
    db.update_delegation_state(
        &run.id,
        DelegationState::Planning,
        DelegationState::Running,
        None,
        None,
    )
    .unwrap();
    db.set_item_owner_question(items[0].id, Some(OwnerQuestion::OutcomeUnknown))
        .unwrap();
    db.require_delegation(&run.id).unwrap()
}

#[test]
fn an_open_question_shows_the_commands_that_answer_it() {
    let jbs = Jbs::with_team("resolve");
    let id = seeded_run(&jbs, true).id;
    let shown = jbs.ok(&["team", "show", &id]);
    for text in [
        "waiting for you, test run".to_string(),
        "1. Rename the photos - Dalkak (@dalkak): needs your answer".into(),
        "Picked @dalkak: matches 'rename', 'file'.".into(),
        "files may have changed".into(),
        format!("jbs team resolve {id} 1 done "),
        format!("jbs team show {id} --wait"),
    ] {
        assert!(shown.contains(&text), "{text}: {shown}");
    }
    assert!(!shown.contains('\u{1b}'), "{shown:?}");
    // Newer runs do not hide one that waits for an answer.
    let db = jbs.db();
    let config = db.require_delegation(&id).unwrap().config;
    for n in 0..21 {
        let newer = db
            .create_delegation(NewDelegationInput {
                host_slug: "jeo".into(),
                session_id: None,
                origin: DelegationOrigin::Cli,
                dry_run: true,
                request: format!("newer {n}"),
                config: config.clone(),
                gate: None,
                mock_replies: BTreeMap::new(),
            })
            .unwrap();
        db.cancel_delegation(&newer.id, None).unwrap();
    }
    let status = jbs.json(&["team", "--json"]);
    assert_eq!(status["open_runs"].as_array().unwrap().len(), 1);
    assert_eq!(status["open_runs"][0]["id"], json!(id));

    let why = jbs.ok(&["team", "why", &id, "2"]);
    assert!(why.contains("Picked @tok: matches 'tell'."), "{why}");
    assert!(why.contains("Tok (@tok)  67%        ready"), "{why}");
    assert!(!why.contains("Dalkak"), "{why}");
    let json = jbs.json(&["team", "why", &id, "--json"]);
    assert_eq!(json["items"][0]["route"]["source"], "skills");
    assert!(jbs
        .fails(&["team", "why", &id, "9"])
        .contains("has no part 9"));

    assert!(jbs
        .fails(&["team", "resolve", &id, "1", "maybe"])
        .contains("done, retry, stop"));
    let answered = jbs.ok(&["team", "resolve", &id, "1", "done"]);
    assert!(answered.starts_with("Part 1 counts as done."), "{answered}");
    assert_eq!(
        jbs.json(&["team", "show", &id, "--json"])["run"]["items"][0]["state"],
        "done"
    );
    let twice = jbs.fails(&["team", "resolve", &id, "1", "done"]);
    assert!(!twice.is_empty());

    let gone = jbs.ok(&["team", "cancel", &id, "--reason", "not needed"]);
    assert_eq!(gone.trim(), format!("{id} is cancelled."));
    let runs = jbs.ok(&["team", "runs", "--limit", "5"]);
    assert!(runs.contains("cancelled (test)"), "{runs}");
    assert!(jbs.ok(&["team", "report"]).contains("Nothing recorded yet"));
}

/// The database keeps the code; a person reads a sentence.
#[test]
fn a_part_whose_bot_was_removed_says_so_in_words() {
    let jbs = Jbs::with_team("bot-gone");
    let db = jbs.db();
    let run = seeded_run(&jbs, false);
    let link = DelegatedTaskLink::Item {
        item_id: run.items[1].id,
        lane: "auto",
    };
    db.create_delegated_task(&run.id, link, team_task("tok", "Tell"), None, None)
        .unwrap();
    jbs.ok(&["rm", "tok", "--yes"]);
    let show = ["team", "show", run.id.as_str()];
    let json = jbs.json(&[&show[..], &["--json"]].concat());
    assert_eq!(json["run"]["items"][1]["error"], BOT_REMOVED);
    for shown in [jbs.ok(&show), jbs.ok(&[&show[..], &["--full"]].concat())] {
        let words = "     Problem: This bot no longer exists.\n";
        assert!(shown.contains(words), "{shown}");
        assert!(!shown.contains(BOT_REMOVED), "{shown}");
    }
}

#[test]
fn the_question_about_a_part_without_a_worker_says_why_the_coder_is_out() {
    let jbs = Jbs::with_team("coder-out");
    jbs.ok(&["team", "add", "dalkak", "--allow-coding"]);
    let run = seeded_run(&jbs, false);
    let db = jbs.db();
    db.set_item_owner_question(run.items[0].id, None).unwrap();
    db.set_item_owner_question(run.items[0].id, Some(OwnerQuestion::NoWorker))
        .unwrap();
    let asked = |out: &str| {
        let shown = jbs.ok(&["team", "show", &run.id]);
        let text = format!("This part changes files, and no bot may do that right now{out}.\n");
        assert!(shown.contains(&text), "{text}: {shown}");
    };
    asked(" (@dalkak: may not change files)");
    jbs.ok(&["edit", "dalkak", "--access", "worktree-write"]);
    asked("");
    jbs.ok(&["edit", "dalkak", "--pause"]);
    asked(" (@dalkak: bot is paused)");
}

#[test]
fn the_owner_says_who_should_have_had_a_part() {
    let jbs = Jbs::with_team("correct");
    let id = seeded_run(&jbs, false).id;
    let why = jbs.ok(&["team", "why", &id]);
    assert!(why.contains(&format!("jbs team correct {id} ")), "{why}");

    let said = jbs.ok(&["team", "correct", &id, "2", "@memo"]);
    assert!(
        said.contains("part 2 should have been Memo (@memo)"),
        "{said}"
    );
    assert!(said.contains("jbs team report"), "{said}");
    let report = jbs.json(&["team", "report", "--json"]);
    assert_eq!(report["corrected"], 1, "{report}");

    // Both names of the host mean the same.
    for host in ["host", "jeo"] {
        let json = jbs.json(&["team", "correct", &id, "1", host, "--json"]);
        assert_eq!(json["run"]["items"][0]["owner_worker"], "host");
        assert_eq!(json["run"]["items"][0]["state"], "needs_owner");
    }
    let why = jbs.ok(&["team", "why", &id, "1"]);
    assert!(
        why.contains("You said it should have been Jeo (@jeo)."),
        "{why}"
    );

    for (args, reason) in [
        (["9", "memo"], "no item 9"),
        (["1", "nobody"], "nobody"),
        (["one", "memo"], "a number"),
    ] {
        let err = jbs.fails(&["team", "correct", &id, args[0], args[1]]);
        assert!(err.contains(reason), "{err}");
    }
    assert!(jbs.fails(&["team", "correct", &id]).contains("usage:"));

    let test = seeded_run(&jbs, true).id;
    let said = jbs.ok(&["team", "correct", &test, "1", "memo"]);
    assert!(said.contains("This was a test run"), "{said}");
}

#[test]
fn a_run_can_be_left_to_the_running_app() {
    let jbs = Jbs::with_team("no-wait");
    let text = jbs.ok(&["team", "run", "Tidy up", "--dry-run", "--no-wait"]);
    assert!(
        text.contains("It goes on while JeoBts is running"),
        "{text}"
    );
    assert!(text.contains("jbs team show run-"), "{text}");
    let list = jbs.json(&["team", "runs", "--json"]);
    assert_eq!(list["runs"][0]["state"], "planning");

    let off = jbs.ok(&["team", "disable"]);
    assert!(off.contains("cancels 1 open run"), "{off}");
    let refused = jbs.fails(&["team", "run", "Tidy up", "--no-wait"]);
    assert!(refused.contains("team mode is off"), "{refused}");
}

#[test]
fn without_an_ai_nothing_is_made_up() {
    let jbs = Jbs::with_team("no-ai");
    // Never set up, set up for a key that is missing, and for an agent that is signed out.
    for provider in [None, Some("openai"), Some("codex-cli")] {
        if let Some(name) = provider {
            jbs.set_up_for(name);
        }
        for (args, line) in [
            (&["team"][..], "AI:         none connected"),
            (&["team", "route", "research the tides"], "\nAI: none"),
        ] {
            let seen = jbs.ok(args);
            assert!(
                seen.contains(line) && seen.contains("jbs login"),
                "{provider:?} {seen}"
            );
            assert!(
                seen.contains("no AI is connected") && !seen.contains("ready"),
                "{provider:?} {seen}"
            );
        }
        let rows = jbs.json(&["team", "--json"]);
        assert_eq!(rows["workers"][0]["reason"], "no AI is connected");
    }

    for args in [
        &["ask", "nubi", "look up the tides"][..],
        &["team", "run", "look up the tides, then write a poem"],
    ] {
        let out = jbs.output(args);
        let (said, err) = (
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        assert!(!out.status.success(), "{args:?}: {said}");
        assert!(!said.contains("[dry-run"), "{said}");
        assert!(
            err.contains("no AI is connected") && err.contains("jbs login"),
            "{err}"
        );
    }
    let sample = jbs.ok(&["ask", "nubi", "look up the tides", "--dry-run"]);
    assert!(sample.contains("[dry-run:nubi]"), "{sample}");
}

#[test]
fn an_ai_that_the_router_leaves_out_is_named() {
    let jbs = Jbs::with_team("left-out");
    jbs.set_up_for("openai");
    jbs.sign_in_codex();
    let cure = "jbs provider select codex-cli";
    for args in [&["team"][..], &["team", "route", "research the tides"]] {
        let seen = jbs.ok(args);
        assert!(
            seen.contains("AI: ") && seen.contains(cure) && !seen.contains("none connected"),
            "{seen}"
        );
        assert!(!seen.contains("ready"), "{seen}");
    }
    let err = jbs.fails(&["ask", "nubi", "when is high tide?"]);
    assert!(
        err.contains(cure) && !err.contains("no AI is connected"),
        "{err}"
    );

    jbs.ok(&["provider", "select", "codex-cli"]);
    let said = jbs.ok(&["ask", "nubi", "when is high tide?"]);
    assert!(said.contains("High at noon."), "{said}");
    let seen = jbs.ok(&["team"]);
    assert!(seen.contains("ready") && !seen.contains("AI: "), "{seen}");
}

#[test]
fn help_and_unknown_words() {
    let jbs = Jbs::new("help");
    for args in [vec!["team", "help"], vec!["team", "--help"]] {
        assert!(jbs.ok(&args).contains("jbs team resolve <run> <item>"));
    }
    assert!(jbs.ok(&["team", "run", "--help"]).contains("--no-wait"));
    let all = jbs.ok(&["--help"]);
    assert!(
        all.contains("  team ") && all.contains(" route, run, runs,"),
        "{all}"
    );
    assert!(jbs.fails(&["team", "dance"]).contains("jbs team help"));
    assert!(jbs
        .fails(&["team", "status", "--colour"])
        .contains("--colour"));
}

#[test]
fn a_bot_gets_a_picture_and_a_personality_from_the_command_line() {
    let jbs = Jbs::new("profile");
    let soul = jbs.base.join("soul.md");
    fs::write(&soul, "# Mimi\nCounts twice.\n").unwrap();
    let soul = soul.to_str().unwrap();
    let bot = jbs.json(&[
        "create",
        "mimi",
        "--avatar",
        "memo",
        "--soul-file",
        soul,
        "--skills",
        "sums, taxes",
        "--tools",
        "read",
        "--json",
    ]);
    assert_eq!(bot["avatar"], "memo");
    assert_eq!(bot["skills_allow"], serde_json::json!(["sums", "taxes"]));
    let stored = jbs.base.join("home/bots/mimi/SOUL.md");
    let stored = || fs::read_to_string(&stored).unwrap();
    assert!(stored().contains("Counts twice."));

    let bot = jbs.json(&["edit", "mimi", "--clear", "avatar,tools,skills", "--json"]);
    for field in ["avatar", "tools_allow", "skills_allow"] {
        assert!(bot[field].is_null(), "{field}: {bot}");
    }
    assert!(stored().contains("Counts twice."), "untouched");
    fs::write(soul, "Counts three times.").unwrap();
    let bot = jbs.json(&[
        "edit",
        "mimi",
        "--avatar",
        "tok",
        "--soul-file",
        soul,
        "--json",
    ]);
    assert_eq!(bot["avatar"], "tok");
    assert!(stored().contains("Counts three times."));

    // A wrong picture is refused before the bot exists.
    let wrong = jbs.fails(&["create", "toto", "--avatar", "dragon"]);
    assert!(wrong.contains("jeo, nubi"), "{wrong}");
    assert!(!jbs.ok(&["list"]).contains("toto"));
    for (args, part) in [
        (vec!["--clear", "name"], "--clear takes any of"),
        (
            vec!["--clear", "avatar", "--avatar", "tok"],
            "either --avatar",
        ),
        (
            vec!["--clear", "skills-dirs", "--skills-dir", "x"],
            "either --skills-dir",
        ),
        (vec!["--soul-file", "missing.md"], "cannot read"),
    ] {
        let mut full = vec!["edit", "mimi"];
        full.extend(args);
        let error = jbs.fails(&full);
        assert!(error.contains(part), "{full:?}: {error}");
    }
    assert_eq!(jbs.json(&["show", "mimi"])["avatar"], "tok");
}
