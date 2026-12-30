//! Messages without a session know the team run before them, over HTTP.

use super::*;

#[test]
fn a_message_knows_the_run_before_it_until_the_chat_is_reset() {
    let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home("chat-links");
    chat_to_team::switch_team_on(&home);
    let csrf = fetch_csrf_bearer(addr, &token);
    let post = |path: &str, body: Value| {
        let resp = post_json_with_csrf(addr, path, &token, &csrf, &body);
        (http_status(&resp), http_json_body(&resp))
    };
    let db = home.open_db().unwrap();
    let say = |mut body: Value| {
        body["bot"] = json!("jeo");
        let (status, answer) = post("/api/ui/tasks", body);
        assert_eq!(status, 201, "the host answers: {answer}");
        let id = answer["task"]["id"].as_u64().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let task = db.get_task(id).unwrap().unwrap();
            if task.state == jeo_bot_types::TaskState::Done {
                return (id, task.execution_options.after_run);
            }
            assert!(Instant::now() < end, "{task:#?}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    let team = |body: Value| {
        let (status, answer) = post("/api/ui/tasks", body);
        assert_eq!(status, 202, "{answer}");
        let id = answer["run"]["id"].as_str().unwrap().to_string();
        chat_to_team::wait_for_run(&home, &id);
        id
    };
    let two_jobs = "- research the tides\n- write meeting notes about them";

    let (first, after) = say(json!({"prompt": "hi", "auto_parent": true}));
    assert_eq!(after, None);
    let run = team(
        json!({"bot": "jeo", "prompt": two_jobs, "auto_parent": true,
                          "parent_task_id": first}),
    );
    assert_eq!(
        db.delegation_chat(&run).unwrap().parent_task_id,
        Some(first)
    );

    // The next message continues the last answer and comes after the run.
    let next = json!({"prompt": "thanks", "auto_parent": true, "parent_task_id": first});
    let (second, after) = say(next);
    assert_eq!(after.as_ref(), Some(&run));
    // The owner picked an older answer, or none although there is a newer one.
    let picked = json!({"prompt": "hi", "auto_parent": false, "parent_task_id": first});
    assert_eq!(say(picked).1, None);
    let cleared = json!({"prompt": "hi", "auto_parent": true});
    assert_eq!(say(cleared).1, None);

    // The next run knows both.
    let again = team(
        json!({"bot": "jeo", "prompt": two_jobs, "auto_parent": true,
                            "parent_task_id": second}),
    );
    let chat = db.delegation_chat(&again).unwrap();
    assert_eq!(chat.after_run.as_ref(), Some(&run));
    assert!(chat.context.contains("thanks"), "{}", chat.context);

    // A message right after a run, and the same after a reset.
    let (_, after) = say(json!({"prompt": "ok", "auto_parent": true}));
    assert_eq!(after.as_ref(), Some(&again));
    let last = team(json!({"bot": "jeo", "prompt": two_jobs, "auto_parent": true}));
    let (status, _) = post("/api/ui/bots/jeo/reset-chat", json!({}));
    assert_eq!(status, 200);
    let (_, after) = say(json!({"prompt": "hi", "auto_parent": true}));
    assert_eq!(after, None, "not {last}");

    shutdown.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(addr);
    handle.join().unwrap();
    exec.shutdown_and_join();
    let _ = fs::remove_dir_all(&base);
}
