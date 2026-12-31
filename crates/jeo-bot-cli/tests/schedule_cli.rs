//! What a schedule has said, and where the owner reads it.

mod common;

use common::Jbs;

const ANSWER: &str =
    "secretary=Three things today:\n- Call Mina\n\n- Pay the rent\n- Water the plants\u{1b}[2J";

/// The id of a job that is due at once.
fn due_job(jbs: &Jbs, name: &str) -> String {
    let add = "schedule add --bot secretary --every-ms 1000 --prompt Plan --name";
    let add: Vec<&str> = add.split(' ').chain([name, "--json"]).collect();
    jbs.json(&add)["id"].as_str().unwrap().to_string()
}

#[test]
fn the_answers_of_a_schedule_can_be_read() {
    let jbs = Jbs::new("schedule-runs");
    jbs.ok(&["init"]);
    jbs.ok(&["create", "secretary"]);
    let id = due_job(&jbs, "morning");
    let show = ["schedule", "show", id.as_str()];
    let list = jbs.ok(&["schedule", "list"]);
    assert!(list.ends_with("  No run yet.\n"), "{list}");
    assert!(jbs.ok(&show).ends_with("\nNo run yet.\n"));
    let json = jbs.json(&["schedule", "list", "--json"]);
    assert!(json["rules"][0]["last_run"].is_null(), "{json}");

    jbs.ok(&["schedule", "tick", "--dry-run", "--mock-reply", ANSWER]);
    let list = jbs.ok(&["schedule", "list"]);
    assert!(list.contains("  Last run: 20"), "{list}");
    let short = format!(
        " UTC, done\n  | Three things today:\n  | - Call Mina\n  | - Pay the rent\n  \
         All of it: jbs schedule show {id}\n"
    );
    assert!(list.ends_with(&short), "{list}");
    let whole =
        "done:\nThree things today:\n- Call Mina\n\n- Pay the rent\n- Water the plants[2J\n";
    let shown = jbs.ok(&show);
    assert!(shown.contains("morning (@secretary)\nPrompt: Plan\n"));
    assert!(shown.ends_with(whole), "{shown:?}");
    let json = jbs.json(&["schedule", "list", "--json"]);
    let last = &json["rules"][0]["last_run"];
    assert_eq!(json["rules"][0]["id"], id.as_str());
    assert_eq!(last["status"], "ok");
    assert!(last["output"].as_str().unwrap().contains("Water"));

    // A second run: the newest comes first, the older one only when asked for.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let quiet = "secretary=NO_REPLY";
    jbs.ok(&["schedule", "tick", "--dry-run", "--mock-reply", quiet]);
    for shown in [jbs.ok(&["schedule", "list"]), jbs.ok(&show)] {
        assert!(shown.contains("done, nothing to report"), "{shown}");
        assert!(!shown.contains("NO_REPLY"), "{shown}");
    }
    let json = [&show[..], &["--json"]].concat();
    assert_eq!(jbs.json(&json)["runs"].as_array().unwrap().len(), 1);
    let both = jbs.json(&[&json[..], &["--limit", "5"]].concat());
    assert_eq!(both["rule"]["id"], id.as_str());
    assert_eq!(both["runs"].as_array().unwrap().len(), 2);
    assert_eq!(both["runs"][1], *last);

    let unknown = jbs.fails(&["schedule", "show", "nothing"]);
    assert!(unknown.contains("no schedule 'nothing'"), "{unknown}");
}

#[test]
fn a_new_schedule_says_where_its_answers_are() {
    let jbs = Jbs::new("schedule-add");
    jbs.ok(&["init"]);
    jbs.ok(&["create", "secretary"]);
    let add = "schedule add --bot secretary --prompt Plan --every-ms 60000";
    let add: Vec<&str> = add.split(' ').collect();
    let said = jbs.ok(&add);
    let id = said.split('\'').nth(1).unwrap();
    let here = format!(
        "Its answers stay on this computer. Read the last one with: jbs schedule show {id}\n"
    );
    assert!(said.ends_with(&here), "{said}");
    let said = jbs.ok(&[&add[..], &["--delivery", "slack", "--channel", "C0123456"]].concat());
    assert!(
        said.contains("Its answers go to Slack (C0123456)."),
        "{said}"
    );
}

/// Nobody watches a job at a fixed time, so it asks even where the owner may skip the question.
#[test]
fn a_job_that_changes_files_waits_for_the_owner() {
    let jbs = Jbs::new("schedule-waits");
    jbs.ok(&["init"]);
    jbs.let_codex_change_files();
    let code = jbs.base.join("code");
    std::fs::create_dir_all(&code).unwrap();
    let folder = code.to_str().unwrap();
    let create = "create dev --role coding --agent codex --access full --coding-workspace";
    let create: Vec<&str> = create.split(' ').chain([folder]).collect();
    jbs.ok(&create);
    let changed = code.join("changed.txt");
    // At the keyboard this bot does not ask.
    jbs.ok(&["ask", "dev", "Tidy up"]);
    assert!(changed.exists());
    std::fs::remove_file(&changed).unwrap();

    let add = "schedule add --bot dev --name tidy --prompt Tidy --every-ms 1000 --json";
    let add: Vec<&str> = add.split(' ').collect();
    let rule = jbs.json(&add)["id"].as_str().unwrap().to_string();
    let said = jbs.ok(&["schedule", "tick"]);
    assert!(!changed.exists(), "{said}");
    let waiting = jbs.json(&["tasks", "list", "--state", "needs_confirm", "--json"]);
    assert_eq!(waiting["tasks"].as_array().unwrap().len(), 1, "{waiting}");
    let task = waiting["tasks"][0]["id"].to_string();
    let answer = format!(
        "Task #{task}: answer on the page (jbs ui), or allow it with: jbs tasks confirm {task} 1\n"
    );
    assert!(
        said.ends_with(&format!("\n@dev waits for your OK. {answer}")),
        "{said}"
    );
    for args in [&["schedule", "list"][..], &["schedule", "show", &rule]] {
        let shown = jbs.ok(args);
        assert!(shown.contains(" UTC, waits for your OK"), "{shown}");
        assert!(
            shown.contains(&answer) && !shown.contains("done"),
            "{shown}"
        );
        let last = "Until then this job does not start again.\n";
        assert!(shown.ends_with(last), "{shown}");
    }
    let json = jbs.json(&["schedule", "list", "--json"]);
    let run = &json["rules"][0]["last_run"];
    assert_eq!(run["status"], "needs_confirm", "{json}");
    let text = format!("Task #{task} asks for your OK first.");
    assert_eq!(run["output"], text.as_str());

    // Its time comes again, but one question at a time is enough.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let said = jbs.ok(&["schedule", "tick"]);
    let open = format!("The job \"tidy\" (@dev) did not start again: task #{task} is still open.");
    assert!(said.contains("ran=0"), "{said}");
    assert!(said.ends_with(&format!("\n{open}\n{answer}")), "{said}");
    let report = jbs.json(&["schedule", "tick", "--json"]);
    assert_eq!(report["waiting"][0]["task_id"].to_string(), task);
    let waiting = jbs.json(&["tasks", "list", "--state", "needs_confirm", "--json"]);
    assert_eq!(waiting["tasks"].as_array().unwrap().len(), 1, "{waiting}");

    // After the answer the list no longer says that it waits.
    jbs.ok(&["tasks", "confirm", &task, "3"]);
    let shown = jbs.ok(&["schedule", "list"]);
    let state =
        format!("asked for your OK\n  | Task #{task} is cancelled. See: jbs tasks show {task}\n");
    assert!(shown.ends_with(&state), "{shown}");
}
