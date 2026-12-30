//! Schema v11: the chat behind a run, atomic starts, notes about trouble and owner retries.

use super::*;
use jeo_bot_types::{GateDecision, ItemAction, OwnerQuestion, RequestShape};

fn chat_input(request: &str) -> NewDelegationInput {
    NewDelegationInput {
        gate: Some(GateDecision {
            shape: RequestShape::Team,
            source: "list".into(),
            parts: None,
            route: None,
        }),
        ..run_input(request)
    }
}

#[test]
fn a_v10_database_gets_the_new_columns_and_the_step_runs_twice() {
    let t = TempHome::with_team("v11");
    let db = t.home.open_db().unwrap();
    let run = running(&db, &[item("a", &[])]);
    for (table, column) in [
        ("delegations", "chat_json"),
        ("delegation_items", "owner_retry"),
    ] {
        db.conn
            .execute_batch(&format!("ALTER TABLE {table} DROP COLUMN {column};"))
            .unwrap();
    }
    db.conn.execute_batch("PRAGMA user_version = 10;").unwrap();
    drop(db);
    let db = t.home.open_db().unwrap();
    let after = db.require_delegation(&run.id).unwrap();
    assert!(!after.items[0].owner_retry);
    assert_eq!(db.delegation_chat(&run.id).unwrap(), RunChat::default());
    create_v11_schema(&db.conn).unwrap();
}

#[test]
fn a_request_that_grows_when_secrets_are_masked_still_makes_a_plan() {
    let t = TempHome::with_team("grow");
    let db = t.home.open_db().unwrap();
    let line = "password=ab\n";
    let request = line.repeat(MAX_TEAM_REQUEST_CHARS / line.len());
    assert!(redact_secrets(&request).text.chars().count() > MAX_TEAM_REQUEST_CHARS);
    let run = db.create_delegation(run_input(&request)).unwrap();
    assert!(run.request.chars().count() <= MAX_TEAM_REQUEST_CHARS);
    assert!(run.request.ends_with("[truncated]"));
    assert!(!run.request.contains("=ab"));
    let whole = NewDelegationItem {
        prompt: run.request.clone(),
        ..item("all of it", &[])
    };
    let items = db.insert_delegation_items(&run.id, &[whole]).unwrap();
    assert_eq!(items.len(), 1);
}

#[test]
fn a_start_that_fails_leaves_the_run_as_it_was() {
    let t = TempHome::with_team("start");
    let db = t.home.open_db().unwrap();
    let run = db.create_delegation(run_input("plan my week")).unwrap();
    let id = db
        .insert_delegation_items(&run.id, &[item("a", &[])])
        .unwrap()[0]
        .id;
    let (from, to) = (DelegationState::Planning, DelegationState::Running);
    assert!(db
        .update_delegation_state(&run.id, from, to, None, None)
        .unwrap());
    db.conn
        .execute("UPDATE delegations SET updated_at = 'long ago'", [])
        .unwrap();
    let coding = NewTaskInput {
        execution_options: TaskExecutionOptions {
            role: Some(AgentRole::Coding),
            ..TaskExecutionOptions::default()
        },
        ..task_for("ann")
    };
    let start = |input| db.start_item_task(&run.id, (id, "auto"), &route(), input, None);
    start(coding).unwrap_err();
    let same = db.require_delegation(&run.id).unwrap();
    assert_eq!(same.updated_at, "long ago");
    assert_eq!(same.items[0].worker_slug, None);
    assert!(db.list_delegation_tasks(&run.id).unwrap().is_empty());

    db.note_run_trouble(&run.id, Some(id), Some("no way in"))
        .unwrap();
    let task = start(task_for("ann")).unwrap();
    let item = &db.require_delegation(&run.id).unwrap().items[0];
    assert_eq!(item.task_id, Some(task.id));
    assert_eq!(item.worker_slug.as_deref(), Some("ann"));
    assert_eq!(item.error, None, "the old note is gone");
}

#[test]
fn trouble_is_visible_but_no_activity() {
    let t = TempHome::with_team("trouble");
    let db = t.home.open_db().unwrap();
    let run = running(&db, &[item("a", &[]), item("b", &[])]);
    let id = run.items[0].id;
    let seen = db.latest_delegation_watermark().unwrap();
    assert!(db
        .note_run_trouble(&run.id, Some(id), Some("json error"))
        .unwrap());
    assert!(!db
        .note_run_trouble(&run.id, Some(id), Some("json error"))
        .unwrap());
    assert!(db
        .note_run_trouble(&run.id, None, Some("no settings"))
        .unwrap());
    assert_ne!(db.latest_delegation_watermark().unwrap(), seen);
    let noted = db.require_delegation(&run.id).unwrap();
    assert_eq!(noted.updated_at, run.updated_at);
    assert_eq!(noted.error.as_deref(), Some("no settings"));
    assert_eq!(noted.items[0].error.as_deref(), Some("json error"));
    assert_eq!(noted.items[0].state, "waiting");
    assert_eq!(noted.items[1].error, None);

    // A note is not how the run ended.
    db.snapshot_item_result(id, "done", Some("fine"), None)
        .unwrap();
    let (from, to) = (DelegationState::Running, DelegationState::Done);
    db.update_delegation_state(&run.id, from, to, Some("fine"), None)
        .unwrap();
    let ended = db.require_delegation(&run.id).unwrap();
    assert_eq!((ended.error, ended.items[0].error.clone()), (None, None));
    assert!(!db
        .note_run_trouble(&run.id, None, Some("too late"))
        .unwrap());
}

#[test]
fn try_again_is_remembered_even_if_nothing_had_run() {
    let t = TempHome::with_team("retry");
    let db = t.home.open_db().unwrap();
    let run = running(&db, &[item("a", &[]), item("b", &[])]);
    let id = run.items[0].id;
    db.set_item_owner_question(id, Some(OwnerQuestion::NoWorker))
        .unwrap();
    db.resolve_item_question(id, ItemAction::Retry).unwrap();
    let items = db.require_delegation(&run.id).unwrap().items;
    assert_eq!((items[0].cleared_attempts, items[0].owner_retry), (0, true));
    assert!(!items[1].owner_retry);
}

#[test]
fn the_latest_run_of_a_chat_respects_a_reset() {
    let t = TempHome::with_team("chat-run");
    let db = t.home.open_db().unwrap();
    let latest = |after| db.latest_chat_run("host", after).unwrap().map(|run| run.id);
    assert_eq!(latest(0), None);
    let chat = RunChat {
        context: "Owner: my password=hunter2 is weak\nAnswer: yes".into(),
        channel_text: true,
        parent_task_id: Some(7),
        after_run: Some("run-0".into()),
    };
    let run = db
        .create_delegation_in_chat(chat_input("compare three phones"), &chat)
        .unwrap();
    let stored = db.delegation_chat(&run.id).unwrap();
    assert_eq!(stored.parent_task_id, Some(7));
    assert_eq!(stored.after_run.as_deref(), Some("run-0"));
    assert!(stored.channel_text && db.run_has_channel_text(&run.id).unwrap());
    assert!(stored.context.ends_with("Answer: yes"));
    assert!(!stored.context.contains("hunter2"));
    assert_eq!(latest(100).as_ref(), Some(&run.id), "nothing has run yet");
    let plan = db
        .create_delegated_task(
            &run.id,
            DelegatedTaskLink::Plan,
            task_for("host"),
            None,
            None,
        )
        .unwrap();
    assert_eq!(latest(plan.id - 1).as_ref(), Some(&run.id));
    assert_eq!(latest(plan.id), None, "the chat was reset after the run");
    assert_eq!(db.latest_chat_run("ann", 0).unwrap(), None);

    // The host's own answers: not what it did for the team, and nothing unfinished.
    let answer = |after| db.latest_chat_answer("host", after).unwrap().map(|t| t.id);
    let finish = |id: u64| {
        let claimed = db.claim_next_queued_task_with_lease(1, 60_000, false);
        assert_eq!(claimed.unwrap().unwrap().id, id);
        let result = CompleteTaskInput {
            provider: None,
            model: None,
            effective_thinking: None,
            thinking_note: None,
            route_summary: None,
            fallback_count: 0,
            latency_ms: None,
            result_text: "done".into(),
        };
        db.complete_task(id, result).unwrap();
    };
    finish(plan.id);
    let own = db.create_task(task_for("host")).unwrap();
    assert_eq!(answer(0), None);
    finish(own.id);
    assert_eq!(answer(0), Some(own.id));
    assert_eq!(answer(own.id), None);

    // Nor what it told somebody in a Slack or Discord channel.
    let mut asked = task_for("host");
    asked.execution_options.origin = Some(jeo_bot_types::RequestOrigin::Channel);
    let asked = db.create_task(asked).unwrap();
    finish(asked.id);
    assert_eq!(answer(0), Some(own.id));
}
