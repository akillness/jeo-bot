//! A chat message for the host goes to the team, over HTTP.

use super::*;

/// The starter team, switched on, with `jeo` as its host.
pub(super) fn switch_team_on(home: &BotHome) {
    let orch = BotOrchestrator::new(home.clone());
    let ids = ["jeo", "nubi", "memo"].map(String::from);
    let mut cfg = orch.install_team_templates(&ids).unwrap();
    cfg.enabled = true;
    cfg.use_jev = false;
    orch.save_team_config(cfg, None).unwrap();
}

pub(super) fn wait_for_run(home: &BotHome, id: &str) -> jeo_bot_types::DelegationRun {
    let orch = BotOrchestrator::new(home.clone());
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let run = orch.show_team_run(id).unwrap();
        if run.state.is_terminal() {
            return run;
        }
        assert!(Instant::now() < end, "{run:#?}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_message_for_the_host_starts_a_run_and_others_stay_chat() {
    let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home("to-team");
    switch_team_on(&home);
    let csrf = fetch_csrf_bearer(addr, &token);
    let post = |path: &str, body: Value| {
        let resp = post_json_with_csrf(addr, path, &token, &csrf, &body);
        (http_status(&resp), http_json_body(&resp))
    };
    let two_jobs = "- research the tides\n- write meeting notes about them";

    let body = json!({"bot": "jeo", "prompt": two_jobs});
    let (status, answer) = post("/api/ui/tasks", body);
    assert_eq!(status, 202, "{answer}");
    assert!(answer.get("task").is_none());
    let run = &answer["run"];
    assert_eq!(run["state"], "planning");
    assert_eq!(run["origin"], "web");
    assert_eq!(run["dry_run"], true, "the server runs dry");
    let done = wait_for_run(&home, run["id"].as_str().unwrap());
    assert_eq!(done.state, jeo_bot_types::DelegationState::Done);
    assert_eq!(done.items.len(), 2, "{done:#?}");

    // A session keeps its place: the run belongs to it, and a task the server follows up on
    // by itself does not keep the message from the team.
    let (status, answer) = post(
        "/api/ui/sessions",
        json!({"title": "Chat", "kind": "direct", "bot": "jeo"}),
    );
    assert_eq!(status, 201, "{answer}");
    let sid = answer["session"]["id"].as_str().unwrap().to_string();
    let dispatch = format!("/api/ui/sessions/{sid}/dispatch");
    let (status, answer) = post(&dispatch, json!({"prompt": "hi"}));
    assert_eq!(status, 201, "small talk stays with the host: {answer}");
    let parent = answer["task"]["id"].as_u64().unwrap();
    let (status, answer) = post(&dispatch, json!({"prompt": two_jobs}));
    assert_eq!(status, 202, "{answer}");
    assert_eq!(answer["kind"], "direct");
    assert_eq!(answer["session"]["id"], sid.as_str());
    assert_eq!(answer["run"]["session_id"], sid.as_str());
    wait_for_run(&home, answer["run"]["id"].as_str().unwrap());

    // A parent the owner chose, a pinned model or another bot: today's chat.
    for body in [
        json!({"bot": "jeo", "prompt": two_jobs, "parent_task_id": parent}),
        json!({"bot": "jeo", "prompt": two_jobs, "mode": "pinned:mock"}),
        json!({"bot": "sec", "prompt": two_jobs}),
    ] {
        let (status, answer) = post("/api/ui/tasks", body.clone());
        assert_eq!(status, 201, "{body}: {answer}");
        assert!(answer["task"]["id"].is_u64());
        assert!(answer.get("notice").is_none());
    }
    let (status, _) = post(
        "/api/ui/tasks",
        json!({"bot": "jeo", "prompt": two_jobs, "parent_task_id": parent, "auto_parent": true}),
    );
    assert_eq!(status, 202, "the page filled this parent in by itself");

    // A named bot that cannot work: the host answers, and the page can say why.
    let orch = BotOrchestrator::new(home.clone());
    let pause = EditBotParams {
        paused: Some(true),
        ..EditBotParams::default()
    };
    orch.edit_bot("nubi", pause).unwrap();
    let (status, answer) = post(
        "/api/ui/tasks",
        json!({"bot": "jeo", "prompt": "@nubi look up the tides"}),
    );
    assert_eq!(status, 201, "{answer}");
    let notice = answer["notice"].as_str().unwrap();
    assert!(
        notice.contains("@nubi") && notice.contains("@jeo"),
        "{notice}"
    );

    shutdown.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(addr);
    handle.join().unwrap();
    exec.shutdown_and_join();
    let _ = fs::remove_dir_all(&base);
}
