//! Schema v10, the limits on team tasks, attempts, work time and questions to the owner.

use super::*;
use jeo_bot_types::{
    Acceptance, AttemptOutcome, GateDecision, ItemAction, OwnerQuestion, RequestShape, RouteMatch,
    RouteRule, WorkerPool,
};

const PID: u32 = 4242;

/// A run in state `running` whose items all went to `ann`, who may change files.
fn coding_run(db: &StateDb, items: usize) -> DelegationRun {
    let mut input = run_input("fix the bugs");
    input.config.workers[0].allow_coding = true;
    let run = db.create_delegation(input).unwrap();
    let plan: Vec<_> = (0..items).map(|i| item(&format!("i{i}"), &[])).collect();
    for it in db.insert_delegation_items(&run.id, &plan).unwrap() {
        db.set_item_route(it.id, "ann", &route()).unwrap();
    }
    go(
        db,
        &run.id,
        DelegationState::Planning,
        DelegationState::Running,
    );
    db.require_delegation(&run.id).unwrap()
}

fn go(db: &StateDb, run: &str, from: DelegationState, to: DelegationState) {
    assert!(db
        .update_delegation_state(run, from, to, None, None)
        .unwrap());
}

fn coding_task(workspace: &str) -> NewTaskInput {
    let mut input = task_for("ann");
    input.execution_options.role = Some(AgentRole::Coding);
    input.execution_options.workspace_override = Some(workspace.into());
    input
}

/// Park a task for item `idx` and let the owner confirm it right away.
fn confirmed(db: &StateDb, run: &DelegationRun, idx: usize, input: NewTaskInput) -> TaskRecord {
    let options = ["Yes".to_string(), "No".to_string()];
    let link = DelegatedTaskLink::Item {
        item_id: run.items[idx].id,
        lane: "claude:work",
    };
    let task = db
        .create_delegated_task(&run.id, link, input, Some(("Run it?", &options)), None)
        .unwrap();
    db.confirm_task(task.id, 0).unwrap()
}

fn claim(db: &StateDb) -> Option<u64> {
    db.claim_next_queued_task_with_lease(PID, 30_000, false)
        .unwrap()
        .map(|t| t.id)
}

fn item_state(db: &StateDb, run: &DelegationRun, idx: usize) -> String {
    states(db, &run.id)[idx].clone()
}

#[test]
fn a_v9_database_keeps_its_runs_and_the_v10_step_runs_twice() {
    let dir = std::env::temp_dir().join(format!("jeo-bot-store-v10-{}", random_hex(6).unwrap()));
    fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("state.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE state_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL);
             CREATE TABLE tasks (id INTEGER PRIMARY KEY AUTOINCREMENT, bot_slug TEXT NOT NULL, title TEXT NOT NULL, prompt TEXT NOT NULL, state TEXT NOT NULL, mode TEXT NOT NULL, provider TEXT, model TEXT, requested_thinking TEXT NOT NULL DEFAULT 'auto', effective_thinking TEXT, thinking_note TEXT, stage TEXT NOT NULL DEFAULT 'queued', route_summary TEXT, fallback_count INTEGER NOT NULL DEFAULT 0, latency_ms INTEGER, result_text TEXT, error_text TEXT, confirm_question TEXT, confirm_options_json TEXT NOT NULL DEFAULT '[]', confirm_choice_index INTEGER, confirm_choice_label TEXT, parent_task_id INTEGER, owner_pid INTEGER, options_json TEXT, created_at TEXT NOT NULL, started_at TEXT, updated_at TEXT NOT NULL, finished_at TEXT, session_id TEXT);
             CREATE TABLE task_events (id INTEGER PRIMARY KEY AUTOINCREMENT, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE, event_kind TEXT NOT NULL, stage TEXT, message TEXT NOT NULL, payload_json TEXT, created_at TEXT NOT NULL);",
        )
        .unwrap();
        create_v9_schema(&conn).unwrap();
        conn.execute_batch(
            r#"INSERT INTO delegations(id, host_bot_slug, origin, request_text, state, config_json, created_at, updated_at)
                   VALUES ('run-old', 'host', 'web', 'plan my week', 'running',
                           '{"enabled":true,"host_slug":"host","workers":[{"slug":"ann"}],"max_items":3}',
                           '2026-12-30T00:00:00Z', '2026-12-30T00:00:00Z');
               INSERT INTO delegation_items(delegation_id, ordinal, title, prompt, worker_slug, route_json, attempt, final_state, result_text, created_at, updated_at)
                   VALUES ('run-old', 1, 'one', 'do one', 'ann', '{"source":"skills","confidence":0.5}', 1, 'done', 'kept', '2026-12-30T00:00:00Z', '2026-12-30T00:00:00Z'),
                          ('run-old', 2, 'two', 'do two', NULL, NULL, 0, NULL, NULL, '2026-12-30T00:00:00Z', '2026-12-30T00:00:00Z');
               ALTER TABLE delegations ADD COLUMN gate_json TEXT;
               PRAGMA user_version = 9;"#,
        )
        .unwrap();
    }
    for _ in 0..2 {
        let db = StateDb::open(&db_path).unwrap();
        let version = |db: &StateDb| -> i64 {
            db.conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(version(&db), SCHEMA_VERSION);
        for (table, column) in [
            ("delegations", "work_secs"),
            ("delegations", "work_at"),
            ("delegation_items", "done_when_json"),
            ("delegation_items", "acceptance"),
            ("delegation_items", "ask_owner"),
            ("delegation_items", "owner_worker"),
            ("delegation_attempts", "cool_until"),
        ] {
            assert!(
                table_has_column(&db.conn, table, column).unwrap(),
                "{table}.{column}"
            );
        }
        let run = db.require_delegation("run-old").unwrap();
        assert_eq!((run.config.max_items, run.gate.clone()), (3, None));
        assert_eq!(run.items[0].result.as_deref(), Some("kept"));
        assert_eq!(run.items[0].route.as_ref().unwrap().source, "skills");
        assert_eq!(states(&db, &run.id), ["done", "waiting"]);
        assert_eq!(db.run_work_secs(&run.id).unwrap(), 0);

        // The step itself does not mind tables that are already there.
        create_v10_schema(&db.conn).unwrap();
        db.conn.execute_batch("PRAGMA user_version = 9;").unwrap();
        db.migrate().unwrap();
        assert_eq!(version(&db), SCHEMA_VERSION);
    }

    // The upgraded run goes on, and the new constraints hold.
    let db = StateDb::open(&db_path).unwrap();
    let run = db.require_delegation("run-old").unwrap();
    db.set_item_route(run.items[1].id, "ann", &route()).unwrap();
    start_item(&db, &run, 1);
    assert_eq!(db.list_delegation_attempts(&run.id).unwrap().len(), 1);
    for bad in ["acceptance", "ask_owner"] {
        let sql = format!("UPDATE delegation_items SET {bad} = 'nonsense'");
        assert!(db.conn.execute(&sql, []).is_err(), "{bad}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn at_most_three_team_tasks_are_created_over_all_runs() {
    let t = TempHome::with_team("cap-create");
    let db = t.home.open_db().unwrap();
    let first = running(&db, &[item("a", &[]), item("b", &[]), item("c", &[])]);
    let a = start_item(&db, &first, 0);
    set_running(&db, &a);
    start_item(&db, &first, 1);
    let second = db.create_delegation(run_input("another request")).unwrap();
    let plan = |run: &DelegationRun| {
        db.create_delegated_task(
            &run.id,
            DelegatedTaskLink::Plan,
            task_for("host"),
            None,
            None,
        )
    };
    plan(&second).expect("a third task of another run still fits");

    let third = coding_run(&db, 1);
    let link = DelegatedTaskLink::Item {
        item_id: third.items[0].id,
        lane: "auto",
    };
    let before = db.list_tasks(None, None, 100).unwrap().len();
    for refused in [
        db.create_delegated_task(&third.id, link, task_for("ann"), None, None),
        plan(&db.create_delegation(run_input("one more")).unwrap()),
    ] {
        let err = refused.unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)), "{err}");
        assert!(err.to_string().contains("team is busy"), "{err}");
    }
    assert_eq!(db.list_tasks(None, None, 100).unwrap().len(), before);
    assert_eq!(db.list_delegation_attempts(&third.id).unwrap(), []);

    // A direct chat and a task that waits for the owner are not held up.
    db.create_task(task_for("bob")).unwrap();
    let options = ["Yes".to_string()];
    let parked = db
        .create_delegated_task(
            &third.id,
            link,
            coding_task("/tmp/ws"),
            Some(("Run it?", &options)),
            None,
        )
        .unwrap();
    assert_eq!(parked.state, TaskState::NeedsConfirm);

    finish(&db, &a, "ok");
    start_item(&db, &first, 2);
}

#[test]
fn at_most_three_team_tasks_run_however_many_the_owner_confirms() {
    let t = TempHome::with_team("cap-claim");
    let db = t.home.open_db().unwrap();
    let run = coding_run(&db, 4);
    let tasks: Vec<TaskRecord> = (0..4)
        .map(|i| confirmed(&db, &run, i, coding_task(&format!("/tmp/ws{i}"))))
        .collect();
    let chat = db.create_task(task_for("bob")).unwrap();

    // The newer direct chat passes the fourth team task and takes the free slot.
    let claimed: Vec<_> = (0..5).map(|_| claim(&db)).collect();
    assert_eq!(
        claimed,
        [
            Some(tasks[0].id),
            Some(tasks[1].id),
            Some(tasks[2].id),
            Some(chat.id),
            None
        ]
    );
    finish(&db, &chat, "hello");
    assert_eq!(claim(&db), None, "a free slot alone is not enough");
    finish(&db, &tasks[1], "ok");
    assert_eq!(claim(&db), Some(tasks[3].id));
}

#[test]
fn one_coder_per_workspace() {
    let t = TempHome::with_team("one-coder");
    let db = t.home.open_db().unwrap();
    let run = coding_run(&db, 4);
    let same = confirmed(&db, &run, 0, coding_task("/tmp/ws"));
    let same_again = confirmed(&db, &run, 1, coding_task("/tmp/ws/"));
    let elsewhere = confirmed(&db, &run, 2, coding_task("/tmp/ws2"));
    let chat = confirmed(&db, &run, 3, task_for("ann"));
    assert_eq!(claim(&db), Some(same.id));
    assert_eq!(claim(&db), Some(elsewhere.id));
    assert_eq!(claim(&db), Some(chat.id), "chat work shares a workspace");
    assert_eq!(claim(&db), None);
    finish(&db, &chat, "ok");
    assert_eq!(claim(&db), None, "the folder is still taken");
    finish(&db, &same, "ok");
    assert_eq!(claim(&db), Some(same_again.id));
    finish(&db, &same_again, "ok");
    finish(&db, &elsewhere, "ok");

    // A direct coding task that names its workspace holds up the team, not the reverse.
    let direct = db.create_task(coding_task("/tmp/ws")).unwrap();
    assert_eq!(claim(&db), Some(direct.id));
    let run = coding_run(&db, 1);
    let team = confirmed(&db, &run, 0, coding_task("/tmp/ws"));
    assert_eq!(claim(&db), None);
    finish(&db, &direct, "ok");
    assert_eq!(claim(&db), Some(team.id));
    let direct = db.create_task(coding_task("/tmp/ws")).unwrap();
    assert_eq!(claim(&db), Some(direct.id));
}

#[test]
fn two_writers_never_count_the_same_work_time_twice() {
    let t = TempHome::with_team("work-time");
    let (a, b) = (t.home.open_db().unwrap(), t.home.open_db().unwrap());
    let run = a.create_delegation(run_input("hi")).unwrap().id;
    let total = |db: &StateDb, now| db.add_run_work_time(&run, now).unwrap();
    assert_eq!(total(&a, 1_000), 0, "the first call only starts the clock");
    assert_eq!(total(&b, 1_002), 0);
    assert_eq!(total(&a, 1_005), 5);
    assert_eq!(total(&b, 1_005), 5);
    assert_eq!(total(&b, 1_009), 5);
    assert_eq!(total(&b, 1_012), 12);
    assert_eq!(total(&a, 1_011), 12, "a late writer changes nothing");
    // Four hours of waiting for the owner, or a closed laptop, count as one tick.
    assert_eq!(total(&a, 15_412), 22);
    assert_eq!(b.run_work_secs(&run).unwrap(), 22);

    let run = b.create_delegation(run_input("again")).unwrap().id;
    std::thread::scope(|s| {
        for _ in 0..2 {
            let (home, run) = (t.home.clone(), run.clone());
            s.spawn(move || {
                let db = home.open_db().unwrap();
                for now in 2_000..=2_100 {
                    db.add_run_work_time(&run, now).unwrap();
                }
            });
        }
    });
    let counted = a.run_work_secs(&run).unwrap();
    assert!((95..=100).contains(&counted), "{counted}");
    assert!(matches!(
        a.add_run_work_time("run-none", 1),
        Err(StoreError::DelegationNotFound(_))
    ));
}

#[test]
fn attempts_are_logged_and_closed_once() {
    let t = TempHome::with_team("attempts");
    let db = t.home.open_db().unwrap();
    let run = running(&db, &[item("a", &[]), item("b", &[])]);
    let id = run.items[0].id;
    let first = start_item(&db, &run, 0);
    set_running(&db, &first);
    db.fail_task(first.id, "no answer", None).unwrap();
    let close = |attempt, outcome, code| db.finish_attempt(id, attempt, outcome, code, Some(99));
    assert!(close(1, AttemptOutcome::Unavailable, Some("http_429")).unwrap());
    assert!(
        !close(1, AttemptOutcome::Ok, None).unwrap(),
        "first one wins"
    );
    assert!(!close(7, AttemptOutcome::Ok, None).unwrap());

    db.set_item_route(id, "bob", &route()).unwrap();
    let link = DelegatedTaskLink::Item {
        item_id: id,
        lane: " ",
    };
    let second = db
        .create_delegated_task(&run.id, link, task_for("bob"), None, None)
        .unwrap();
    let log = db.list_delegation_attempts(&run.id).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!((log[0].attempt, log[0].worker_slug.as_str()), (1, "ann"));
    assert_eq!(log[0].outcome, Some(AttemptOutcome::Unavailable));
    assert_eq!(log[0].code.as_deref(), Some("http_429"));
    assert_eq!(log[0].cool_until, Some(99));
    assert!(log[0].ended_at.unwrap() >= log[0].started_at);
    assert_eq!((log[1].attempt, log[1].worker_slug.as_str()), (2, "bob"));
    assert_eq!((log[1].lane.as_str(), log[1].outcome), ("auto", None));
    assert_eq!(log[1].task_id, Some(second.id));

    // The end of a run closes what is still open; so does removing a bot.
    start_item(&db, &run, 1);
    t.home.remove_bot("ann").unwrap();
    db.cancel_delegation(&run.id, None).unwrap();
    let log = db.list_delegation_attempts(&run.id).unwrap();
    let ends: Vec<_> = log.iter().map(|a| (a.outcome, a.code.as_deref())).collect();
    assert_eq!(
        ends,
        [
            (Some(AttemptOutcome::Unavailable), Some("http_429")),
            (Some(AttemptOutcome::Owner), Some("cancelled")),
            (Some(AttemptOutcome::Unavailable), Some(BOT_REMOVED)),
        ]
    );
}

#[test]
fn recent_attempts_are_limited_per_worker_and_skip_dry_runs() {
    let t = TempHome::with_team("recent");
    let db = t.home.open_db().unwrap();
    let log = |run: &DelegationRun, item: usize, attempt: u32, slug: &str| {
        db.conn
            .execute(
                "INSERT INTO delegation_attempts(delegation_id, item_id, attempt, worker_slug, lane, started_at)
                 VALUES (?1, ?2, ?3, ?4, 'auto', 1)",
                params![run.id, run.items[item].id, attempt, slug],
            )
            .unwrap();
    };
    let live = running(&db, &[item("a", &[]), item("b", &[])]);
    for attempt in 1..=5 {
        log(&live, 0, attempt, "ann");
    }
    log(&live, 1, 1, "bob");
    db.cancel_delegation(&live.id, None).unwrap();
    let mut input = run_input("rehearsal");
    input.dry_run = true;
    let mut dry = db.create_delegation(input).unwrap();
    dry.items = db
        .insert_delegation_items(&dry.id, &[item("a", &[])])
        .unwrap();
    log(&dry, 0, 1, "ann");

    let got: Vec<(String, u32)> = db
        .recent_attempts(2)
        .unwrap()
        .into_iter()
        .map(|a| (a.worker_slug, a.attempt))
        .collect();
    let expected = [("bob", 1), ("ann", 5), ("ann", 4)].map(|(s, n)| (s.to_string(), n));
    assert_eq!(got, expected);
    let all = db.recent_attempts(crate::RECENT_ATTEMPTS_PER_WORKER);
    assert_eq!(all.unwrap().len(), 6);
}

#[test]
fn an_item_with_a_question_waits_for_the_owner() {
    let t = TempHome::with_team("question");
    let db = t.home.open_db().unwrap();
    let run = coding_run(&db, 3);
    let ask = |idx: usize, q| db.set_item_owner_question(run.items[idx].id, q).unwrap();
    let unknown = Some(OwnerQuestion::OutcomeUnknown);
    let answer = |idx: usize, action| db.resolve_item_question(run.items[idx].id, action);

    // Not while it runs; then the question comes before the state of the task.
    let task = confirmed(&db, &run, 0, coding_task("/tmp/ws"));
    assert_eq!(claim(&db), Some(task.id));
    assert!(!ask(0, unknown));
    db.fail_task(task.id, "timed out", None).unwrap();
    assert!(ask(0, unknown));
    assert!(!ask(0, unknown), "somebody asked already");
    assert_eq!(item_state(&db, &run, 0), "needs_owner");
    assert_eq!(
        db.list_delegations_waiting_for_owner().unwrap(),
        [run.id.as_str()]
    );

    // Nothing can start the item again behind the owner's back.
    let id = run.items[0].id;
    let link = DelegatedTaskLink::Item {
        item_id: id,
        lane: "auto",
    };
    let again = db.create_delegated_task(&run.id, link, task_for("ann"), None, None);
    assert!(matches!(again, Err(StoreError::Conflict(_))));
    let reroute = db.set_item_route(id, "bob", &route());
    assert!(matches!(reroute, Err(StoreError::Conflict(_))));

    // Try again: free to be routed, and the first attempt no longer counts.
    answer(0, ItemAction::Retry).unwrap();
    let got = db.require_delegation(&run.id).unwrap().items.remove(0);
    assert_eq!((got.state.as_str(), got.ask_owner), ("waiting", None));
    assert_eq!((got.worker_slug, got.task_id), (None, None));
    assert_eq!((got.attempt, got.cleared_attempts), (1, 1));
    assert!(matches!(
        answer(0, ItemAction::Retry),
        Err(StoreError::Conflict(_))
    ));
    db.set_item_route(id, "ann", &route()).unwrap();
    let task = confirmed(&db, &run, 0, coding_task("/tmp/ws"));
    assert_eq!(claim(&db), Some(task.id));
    db.fail_task(task.id, "timed out", None).unwrap();
    assert!(ask(0, unknown));
    answer(0, ItemAction::Done).unwrap();
    let got = db.require_delegation(&run.id).unwrap().items.remove(0);
    assert_eq!((got.state.as_str(), got.attempt), ("done", 2));
    assert_eq!(got.result.as_deref(), Some("Confirmed by you"));
    // `0.0.4` stored "unverified" also where nobody wanted a check. Only a check leaves an event.
    assert_eq!(got.acceptance, None);
    db.set_item_acceptance(id, Acceptance::Unverified).unwrap();
    let said = || db.require_delegation(&run.id).unwrap().items[0].acceptance;
    assert_eq!(said(), None);
    db.append_task_event(task.id, "eval_run", None, "nobody answered", None)
        .unwrap();
    assert_eq!(said(), Some(Acceptance::Unverified));
    for late in [ItemAction::Done, ItemAction::Stop] {
        assert!(matches!(answer(0, late), Err(StoreError::Conflict(_))));
    }
    assert!(!ask(0, unknown), "finished items ask nothing");

    // Nobody may take it: there is no work that could have been fine.
    assert!(ask(1, Some(OwnerQuestion::NoWorker)));
    assert!(matches!(
        answer(1, ItemAction::Done),
        Err(StoreError::InvalidArg(_))
    ));
    answer(1, ItemAction::Stop).unwrap();
    let got = db.require_delegation(&run.id).unwrap().items.remove(1);
    assert_eq!(got.state, "failed");
    assert_eq!(got.error.as_deref(), Some("left unfinished by you"));

    // A run that has ended waits for nobody.
    assert!(ask(2, Some(OwnerQuestion::NoWorker)));
    db.cancel_delegation(&run.id, None).unwrap();
    assert_eq!(states(&db, &run.id), ["done", "failed", "cancelled"]);
    assert!(matches!(
        answer(2, ItemAction::Retry),
        Err(StoreError::Conflict(_))
    ));
    assert!(db.list_delegations_waiting_for_owner().unwrap().is_empty());
}

#[test]
fn a_sixth_open_run_is_refused_and_names_what_waits() {
    let t = TempHome::with_team("open-runs");
    let db = t.home.open_db().unwrap();
    let runs: Vec<DelegationRun> = (0..5)
        .map(|i| db.create_delegation(run_input(&format!("r{i}"))).unwrap())
        .collect();
    let refused = || {
        let err = db.create_delegation(run_input("one more")).unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)), "{err}");
        err.to_string()
    };
    assert!(refused().contains("wait for one to finish"));
    go(
        &db,
        &runs[3].id,
        DelegationState::Planning,
        DelegationState::AwaitingApproval,
    );
    let text = refused();
    assert!(text.contains(&runs[3].id) && !text.contains(&runs[0].id));
    assert_eq!(db.list_delegations(10).unwrap().len(), 5);
    db.cancel_delegation(&runs[3].id, None).unwrap();
    db.create_delegation(run_input("one more")).unwrap();
}

#[test]
fn gate_checks_and_corrections_are_stored_with_the_run() {
    let t = TempHome::with_team("labels");
    let db = t.home.open_db().unwrap();
    let secret = "sk-ant-api03-SUPERSECRETVALUE123456";
    let gate = GateDecision {
        shape: RequestShape::Single,
        source: "one_job".into(),
        parts: Some(0.25),
        route: Some(route()),
    };
    let mut input = run_input("hi");
    input.gate = Some(gate.clone());
    let run = db.create_delegation(input).unwrap();
    assert_eq!(run.gate, Some(gate));
    let checked = NewDelegationItem {
        done_when: vec!["three sources".into(), secret.into()],
        ..item("a", &[])
    };
    let items = db
        .insert_delegation_items(&run.id, &[checked, item("b", &[])])
        .unwrap();
    assert_eq!(items[0].done_when[0], "three sources");
    assert!(!items[0].done_when[1].contains("SUPERSECRET"));
    assert!(items[1].done_when.is_empty());

    go(
        &db,
        &run.id,
        DelegationState::Planning,
        DelegationState::Running,
    );
    let (a, b) = (items[0].id, items[1].id);
    db.snapshot_item_result(a, "done", Some("ok"), None)
        .unwrap();
    db.snapshot_item_result(b, "failed", None, Some("no"))
        .unwrap();
    assert!(db.set_item_acceptance(a, Acceptance::Holds).unwrap());
    assert!(!db.set_item_acceptance(a, Acceptance::Holds).unwrap());
    assert!(!db.require_delegation(&run.id).unwrap().partial);
    go(
        &db,
        &run.id,
        DelegationState::Running,
        DelegationState::Done,
    );

    // Corrections come after the fact.
    db.set_item_owner_worker(a, "bob").unwrap();
    db.set_item_owner_worker(b, "host").unwrap();
    assert!(matches!(
        db.set_item_owner_worker(a, "mallory"),
        Err(StoreError::InvalidArg(_))
    ));
    let got = db.require_delegation(&run.id).unwrap();
    assert!(got.partial, "done, but one item is not");
    assert_eq!(got.items[0].acceptance, Some(Acceptance::Holds));
    assert_eq!(got.items[0].owner_worker.as_deref(), Some("bob"));
    assert_eq!(got.items[1].owner_worker.as_deref(), Some("host"));
    assert_eq!(got.items[0].state, "done", "a correction re-runs nothing");
}

#[test]
fn a_bot_that_leaves_the_team_also_leaves_pools_and_rules() {
    let t = TempHome::with_team("cleanup");
    let rule = |name: &str, to: &str| RouteRule {
        name: name.into(),
        when: RouteMatch {
            keywords: vec![name.into()],
            ..RouteMatch::default()
        },
        send_to: vec![to.into(), "host".into()],
        ..RouteRule::default()
    };
    let mut cfg = team();
    cfg.pools = vec![WorkerPool {
        name: "duo".into(),
        workers: vec!["ann".into(), "bob".into()],
        ..WorkerPool::default()
    }];
    cfg.rules = vec![rule("mail", "@ann"), rule("math", "duo")];
    cfg.rules[0].send_to.pop();
    let (saved, removed) = t.home.save_team_config_and_clean(&cfg, None).unwrap();
    assert!(removed.is_empty());

    // From the page: the roster shrinks, the rest of the form still names the bot.
    let mut page = saved.clone();
    page.workers.retain(|w| w.slug != "ann");
    let (left, removed) = t
        .home
        .save_team_config_and_clean(&page, Some(&saved.updated_at))
        .unwrap();
    assert_eq!(removed, ["'@ann' in group 'duo'", "rule 'mail'"]);
    assert_eq!(left.pools[0].workers, ["bob"]);
    assert_eq!(left.rules.len(), 1);
    assert_eq!(t.home.load_team_config().unwrap(), Some(left.clone()));

    // Any other unknown name stays an error.
    let mut wrong = left.clone();
    wrong.rules[0].send_to = vec!["@ghost".into()];
    let err = t.home.save_team_config(&wrong, None).unwrap_err();
    assert!(err.to_string().contains("'@ghost' is not on the team"));

    // By deleting the bot.
    t.home.remove_bot("bob").unwrap();
    let left = t.home.load_team_config().unwrap().unwrap();
    assert!(left.workers.is_empty() && left.pools.is_empty());
    assert_eq!(left.rules[0].send_to, ["host"]);
}

#[test]
fn only_an_ended_attempt_can_be_reopened_and_only_once() {
    let t = TempHome::with_team("reopen");
    let db = t.home.open_db().unwrap();
    let run = running(&db, &[item("a", &[]), item("b", &[])]);
    let ids: Vec<i64> = run.items.iter().map(|i| i.id).collect();
    assert!(!db.reopen_item(ids[0], 0).unwrap(), "nothing was started");
    let task = start_item(&db, &run, 0);
    assert!(!db.reopen_item(ids[0], 1).unwrap(), "still queued");
    set_running(&db, &task);
    assert!(!db.reopen_item(ids[0], 1).unwrap(), "still running");
    db.fail_task(task.id, "no answer", None).unwrap();

    // The item looks failed, but nobody has judged it yet.
    assert_eq!(item_state(&db, &run, 0), "failed");
    assert_eq!(
        db.unfrozen_item_ids(&run.id).unwrap(),
        ids.iter().copied().collect()
    );
    assert!(!db.reopen_item(ids[0], 2).unwrap(), "another attempt");
    assert!(db.reopen_item(ids[0], 1).unwrap());
    assert!(!db.reopen_item(ids[0], 1).unwrap(), "a second process");
    assert_eq!(item_state(&db, &run, 0), "waiting");
    let next = start_item(&db, &run, 0);
    set_running(&db, &next);
    db.fail_task(next.id, "no answer", None).unwrap();

    db.snapshot_item_result(ids[0], "failed", None, Some("no answer"))
        .unwrap();
    assert!(!db.reopen_item(ids[0], 2).unwrap(), "frozen is final");
    assert_eq!(db.unfrozen_item_ids(&run.id).unwrap(), [ids[1]].into());
}

#[test]
fn live_team_tasks_show_who_uses_which_slot() {
    let t = TempHome::with_team("live");
    let db = t.home.open_db().unwrap();
    let run = running(&db, &[item("a", &[]), item("b", &[]), item("c", &[])]);
    let in_pool = RouteReason {
        pool: Some("duo".into()),
        ..route()
    };
    db.set_item_route(run.items[1].id, "ann", &in_pool).unwrap();
    let first = start_item(&db, &run, 0);
    set_running(&db, &first);
    start_item(&db, &run, 1);
    let done = start_item(&db, &run, 2);
    finish(&db, &done, "ready");
    db.create_task(task_for("ann")).unwrap();
    let plan = db.create_delegation(run_input("another one")).unwrap();
    db.create_delegated_task(
        &plan.id,
        DelegatedTaskLink::Plan,
        task_for("host"),
        None,
        None,
    )
    .unwrap();

    let live = db.list_live_team_tasks().unwrap();
    let seen: Vec<_> = live
        .iter()
        .map(|t| (t.bot_slug.as_str(), t.queued, t.is_item, t.pool.as_deref()))
        .collect();
    let wanted = [
        ("ann", false, true, None),
        ("ann", true, true, Some("duo")),
        ("host", true, false, None),
    ];
    assert_eq!(seen, wanted, "neither finished work nor plain chat");
    assert_eq!(live[0].run_id, run.id);
}
