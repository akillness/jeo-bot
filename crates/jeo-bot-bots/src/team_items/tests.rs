use super::*;
use serde_json::json;

const OBJECTIVE: &str = "Compare the prices of three hotels in Busan";

fn task(state: &str, change: impl FnOnce(&mut TaskRecord)) -> TaskRecord {
    let mut task: TaskRecord = serde_json::from_value(json!({
        "id": 1, "bot_slug": "nubi", "title": "t", "prompt": "the brief", "state": state,
        "stage": state, "mode": "auto", "requested_thinking": "auto", "fallback_count": 0,
        "dry_run": false, "confirm_options": [], "created_at": "", "updated_at": "",
    }))
    .unwrap();
    change(&mut task);
    task
}

fn coding(task: &mut TaskRecord) {
    task.execution_options.role = Some(AgentRole::Coding);
}

/// The table in design 3.6.
#[test]
fn every_way_a_chat_task_ends_has_its_outcome() {
    use AttemptOutcome::{BadResult, Ok, Unavailable};
    let judged = |failure: &str| judge(&task("failed", |_| {}), OBJECTIVE, Some(failure));
    for (code, outcome, cool) in [
        ("bad_response", BadResult, None),
        ("timeout", BadResult, None),
        ("http_429", Unavailable, Some(60)),
        ("http_503", Unavailable, Some(60)),
        ("transport_error", Unavailable, Some(60)),
        ("cli_retryable", Unavailable, Some(60)),
        ("cli_login", Unavailable, Some(300)),
        ("cli_limit", Unavailable, Some(300)),
        ("http_401", Unavailable, Some(300)),
        ("http_402", Unavailable, Some(300)),
        ("http_403", Unavailable, Some(300)),
        ("not_authenticated", Unavailable, Some(300)),
        ("not_installed", Unavailable, Some(300)),
        ("missing_api_key", Unavailable, Some(300)),
        ("no_provider", Unavailable, Some(300)),
        ("router_error", Unavailable, None),
        ("cli_error", Unavailable, None),
        ("http_400", Unavailable, None),
        ("bot_paused", Unavailable, None),
    ] {
        let got = judged(code);
        assert_eq!((got.outcome, got.cool_secs), (outcome, cool), "{code}");
        assert_eq!(got.code.as_deref(), Some(code));
    }
    let restarted = task("failed", |t| t.stage = "recovered".into());
    let got = judge(&restarted, OBJECTIVE, None);
    assert_eq!((got.outcome, got.cool_secs), (Unavailable, None));
    for (answer, outcome) in [("Hotel A.", Ok), ("...", BadResult), (OBJECTIVE, BadResult)] {
        let done = task("done", |t| t.result_text = Some(answer.into()));
        assert_eq!(judge(&done, OBJECTIVE, None).outcome, outcome, "{answer}");
    }
}

#[test]
fn coding_that_went_wrong_is_uncertain_once_it_was_started() {
    let uncertain = |t: TaskRecord, code: Option<&str>| {
        judge(&t, OBJECTIVE, code).outcome == AttemptOutcome::Uncertain
    };
    assert!(uncertain(task("failed", coding), Some("timeout")));
    assert!(uncertain(task("failed", coding), Some("cli_error")));
    assert!(uncertain(task("failed", coding), None));
    assert!(uncertain(task("done", coding), None), "it said nothing");
    let restarted = task("failed", |t| {
        coding(t);
        t.stage = "recovered".into();
    });
    assert!(uncertain(restarted, None));
    // These stop the task before an agent starts.
    assert!(!uncertain(task("failed", coding), Some(code::NOT_ALLOWED)));
    assert!(!uncertain(task("failed", coding), Some("bot_paused")));
    assert!(!uncertain(task("failed", coding), Some(code::NOT_STARTED)));
    for code in ["not_installed", "not_authenticated"] {
        let got = judge(&task("failed", coding), OBJECTIVE, Some(code));
        assert_eq!(got.outcome, AttemptOutcome::Unavailable, "{code}");
        assert!(got.cool_secs.is_some(), "{code}: its login gets a rest");
    }
    // A dry run changes nothing, so it cannot leave anything behind.
    let dry = task("failed", |t| {
        coding(t);
        t.confirm_choice_label = Some(CONFIRM_OPT_DRY_RUN.into());
    });
    assert!(!uncertain(dry, Some("cli_error")));
}

#[test]
fn a_cancelled_task_names_who_ended_it() {
    for (reason, code) in [
        ("by me", code::CANCELLED),
        (reason::NO_TIME.en, code::NO_TIME),
    ] {
        let cancelled = task("cancelled", |t| t.error_text = Some(reason.into()));
        let got = judge(&cancelled, OBJECTIVE, None);
        assert_eq!(got.outcome, AttemptOutcome::Owner);
        assert_eq!(got.code.as_deref(), Some(code));
    }
}

#[test]
fn a_dry_run_answer_is_the_owners_no() {
    let dry = |state: &str, change: fn(&mut TaskRecord)| {
        let chosen = task(state, |t| {
            change(t);
            t.result_text = Some("[dry-run] would do it".into());
            t.confirm_choice_label = Some(CONFIRM_OPT_DRY_RUN.into());
        });
        let got = judge(&chosen, OBJECTIVE, Some("not_authenticated"));
        (got.outcome, got.code, got.cool_secs)
    };
    let no = Some(code::DRY_RUN_CONFIRMED.to_string());
    let no = (AttemptOutcome::Owner, no, None);
    for change in [coding, |_: &mut TaskRecord| {}] {
        assert_eq!(dry("done", change), no);
        assert_eq!(dry("failed", change), no, "nobody tries it again");
    }
    // In a run that is a test from the start, sample text is what counts.
    let test_run = dry("done", |t| t.dry_run = true);
    assert_eq!(test_run, (AttemptOutcome::Ok, None, None));
}

#[test]
fn only_a_real_login_cools() {
    let tired = Judgement {
        outcome: AttemptOutcome::Unavailable,
        code: Some("http_429".into()),
        cool_secs: Some(60),
    };
    assert_eq!(cool_until(&tired, "codex:default", 1_000), Some(1_060));
    assert_eq!(cool_until(&tired, AUTO_LANE, 1_000), None);
    let fine = Judgement {
        cool_secs: None,
        ..tired
    };
    assert_eq!(cool_until(&fine, "codex:default", 1_000), None);
}
