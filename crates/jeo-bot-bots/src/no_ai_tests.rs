//! A live request without any AI fails and says what to do. It never gets sample text.

use crate::orchestrate::tests::{params, TempOrch};
use crate::{AskOptions, BotOrchestrator, SubmitTaskOptions, TaskExecutor};
use jeo_bot_ai::AgentBinaryOverrides;
use jeo_bot_types::{CliAgentKind, DelegationState, TaskRecord, TaskState};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const SAYS: &str = "no AI is connected";

/// The starter team on a machine without API keys, where every agent is missing its login.
fn without_ai(tag: &str) -> TempOrch {
    let mut t = TempOrch::with_team(tag);
    let agent = t.orch.home.root.join("signed-out");
    fs::write(&agent, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).unwrap();
    let agent = agent.to_string_lossy().into_owned();
    let bins = CliAgentKind::ALL
        .into_iter()
        .fold(AgentBinaryOverrides::default(), |bins, kind| {
            bins.with_bin(kind, agent.clone())
        });
    t.orch = engine(&t, bins);
    t
}

fn engine(t: &TempOrch, bins: AgentBinaryOverrides) -> BotOrchestrator {
    let mut orch = BotOrchestrator::new(t.orch.home.clone()).with_binary_overrides(bins);
    orch.ai = orch.ai.clone().with_test_env(BTreeMap::new());
    orch
}

fn executor(t: &TempOrch) -> TaskExecutor {
    TaskExecutor::start(engine(t, t.orch.binary_overrides.clone()), None).unwrap()
}

fn wait<T>(mut ready: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(40);
    loop {
        if let Some(got) = ready() {
            return got;
        }
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_task(t: &TempOrch, id: u64) -> TaskRecord {
    wait(|| {
        let task = t.db().get_task(id).unwrap().unwrap();
        task.state.is_terminal().then_some(task)
    })
}

#[test]
fn ask_fails_and_only_a_dry_run_gets_sample_text() {
    let t = without_ai("no-ai-ask");
    let err = t.orch.ask("jeo", "hello", &AskOptions::default());
    let err = err.unwrap_err().to_string();
    assert!(err.starts_with(SAYS) && err.contains("jbs login"), "{err}");

    let dry = AskOptions {
        dry_run: true,
        ..AskOptions::default()
    };
    let got = t.orch.ask("jeo", "the tide is high", &dry).unwrap();
    assert!(got.text.starts_with("[dry-run:jeo]"), "{}", got.text);
    // The bot remembers no sample text as something it said.
    let kg = t.orch.open_kg().unwrap();
    assert_eq!(kg.stats(Some("jeo")).unwrap().episodes, 0);
    let turns = kg.search_episodic_turns("jeo", "tide", 5).unwrap();
    assert!(turns.is_empty());
}

#[test]
fn a_model_without_its_provider_is_not_called_no_ai() {
    let t = without_ai("no-ai-model");
    let ask = AskOptions {
        model: Some("some-model".into()),
        ..AskOptions::default()
    };
    let err = t.orch.ask("jeo", "hello", &ask).unwrap_err().to_string();
    assert!(err.starts_with(SAYS), "{err}");

    let codex = t.orch.home.root.join("codex");
    fs::write(&codex, "#!/bin/sh\necho 'Logged in using ChatGPT'\n").unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o755)).unwrap();
    let bins = t.orch.binary_overrides.clone();
    let orch = engine(
        &t,
        bins.with_bin(CliAgentKind::Codex, codex.to_string_lossy()),
    );
    let err = orch.ask("jeo", "hello", &ask).unwrap_err().to_string();
    assert!(err.contains("jbs edit jeo --provider"), "{err}");
}

#[test]
fn a_task_fails_with_a_stable_code() {
    let t = without_ai("no-ai-task");
    let exec = executor(&t);
    let task = t
        .orch
        .submit_task_headless("nubi", "look it up", SubmitTaskOptions::default())
        .unwrap();
    let task = wait_task(&t, task.id);
    assert_eq!((task.state, task.result_text), (TaskState::Failed, None));
    let error = task.error_text.unwrap();
    assert!(error.contains(SAYS), "{error}");
    let events = t.db().list_task_events(task.id, 0, 50).unwrap();
    let codes: Vec<_> = events
        .iter()
        .filter_map(|e| e.payload_json.as_ref()?.get("code")?.as_str())
        .collect();
    assert_eq!(codes, ["no_provider"]);
    exec.shutdown_and_join();
}

#[test]
fn a_team_run_ends_and_says_why() {
    let t = without_ai("no-ai-run");
    let exec = executor(&t);
    for known in [false, true] {
        if known {
            // The Team page has looked at the logins: nobody is even tried.
            let _ = t.orch.auth_status(true, None);
        }
        for text in [
            "Look up the tides, then write a poem",
            "Fix the bug in main.rs",
        ] {
            let mut live = params(text);
            live.dry_run = false;
            let id = t.orch.start_team_run(live).unwrap().id;
            let run = wait(|| {
                let run = t.orch.show_team_run(&id).unwrap();
                run.state.is_terminal().then_some(run)
            });
            assert_eq!(run.state, DelegationState::Failed, "{run:#?}");
            assert_eq!(run.result, None);
            let error = run.error.unwrap();
            assert!(error.contains(SAYS), "{known} {text}: {error}");
        }
    }
    exec.shutdown_and_join();
}

#[test]
fn the_overview_says_so() {
    let t = without_ai("no-ai-overview");
    let rows = t.orch.team_worker_overview().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        assert_eq!((row.eligible, row.reason.as_str()), (false, SAYS));
    }
    let rows = t.orch.team_worker_overview_for(true).unwrap();
    assert!(rows.iter().any(|r| r.eligible), "a dry run needs no AI");

    // Any AI the bots could use ends it.
    let ollama = [("OLLAMA_HOST".to_string(), "http://127.0.0.1:9".to_string())];
    let mut orch = engine(&t, t.orch.binary_overrides.clone());
    orch.ai = orch.ai.clone().with_test_env(BTreeMap::from(ollama));
    let rows = orch.team_worker_overview().unwrap();
    assert!(rows.iter().all(|r| r.reason != SAYS), "{rows:?}");
}

#[test]
fn sample_text_is_no_answer_in_a_later_chat() {
    let t = without_ai("no-ai-history");
    let exec = executor(&t);
    let mut dry = SubmitTaskOptions::default();
    dry.ask.dry_run = true;
    let first = t.orch.submit_task_headless("nubi", "first question", dry);
    let first = wait_task(&t, first.unwrap().id);
    assert!(first.result_text.unwrap().starts_with("[dry-run"));
    let mut next = t.db().get_task(first.id).unwrap().unwrap();
    next.parent_task_id = Some(first.id);
    let history = crate::chat_history::load_chat_history(&t.db(), &next);
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].content, "[No answer: this was a test run]");
    exec.shutdown_and_join();
}
