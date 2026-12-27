#![forbid(unsafe_code)]

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

fn bin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_jeo-bot"))
}

fn run_cli(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(bin_path())
        .env("JEO_BOT_HOME", home)
        .args(args)
        .output()
        .expect("spawn jeo-bot binary")
}

#[test]
fn multiprocess_room_post_separate_and_same_room_zero_locked_errors() {
    let base = std::env::temp_dir().join(format!(
        "jeo-bot-mp-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let home = base.join("home");
    let ws = base.join("ws");
    fs::create_dir_all(&ws).unwrap();

    let out = run_cli(&home, &["init", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let ws_s = ws.to_string_lossy().to_string();
    let out = run_cli(
        &home,
        &[
            "create",
            "sec",
            "--name",
            "Secretary",
            "--workspace",
            &ws_s,
            "--access",
            "readonly",
            "--json",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let created: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(created["slug"], "sec");
    assert_eq!(created["name"], "Secretary");

    // 1. L1 check: unknown typo flag --dryrun must fail non-zero
    let bad = run_cli(&home, &["ask", "sec", "hi", "--dryrun"]);
    assert!(!bad.status.success(), "--dryrun must be rejected");
    assert!(String::from_utf8_lossy(&bad.stderr).contains("unknown option '--dryrun'"));

    // 2. Separate rooms: 8 parallel x 2 rounds = 16 concurrent processes
    let mut room_ids = Vec::new();
    for i in 0..8 {
        let name = format!("sep-{i}");
        let r = run_cli(
            &home,
            &["room", "create", &name, "--members", "sec", "--json"],
        );
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let rv: Value = serde_json::from_slice(&r.stdout).unwrap();
        room_ids.push(rv["id"].as_str().unwrap().to_string());
    }
    for round in 0..2 {
        let mut handles = Vec::new();
        for (i, rid) in room_ids.iter().enumerate() {
            let h = home.clone();
            let rid = rid.clone();
            let msg = format!("sep round {round} worker {i} @sec");
            handles.push(thread::spawn(move || {
                run_cli(
                    &h,
                    &[
                        "room",
                        "post",
                        &rid,
                        &msg,
                        "--dry-run",
                        "--mock-reply",
                        "sec=ack",
                        "--json",
                    ],
                )
            }));
        }
        for handle in handles {
            let res = handle.join().unwrap();
            let stderr = String::from_utf8_lossy(&res.stderr);
            assert!(res.status.success(), "separate room failed: {stderr}");
            assert!(!stderr.contains("database is locked"), "locked: {stderr}");
        }
    }

    // 3. Same room: 12 parallel processes
    let same = run_cli(
        &home,
        &["room", "create", "shared", "--members", "sec", "--json"],
    );
    assert!(same.status.success());
    let shared_id = serde_json::from_slice::<Value>(&same.stdout).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut same_handles = Vec::new();
    for i in 0..12 {
        let h = home.clone();
        let rid = shared_id.clone();
        let msg = format!("shared msg {i} @sec");
        same_handles.push(thread::spawn(move || {
            run_cli(
                &h,
                &[
                    "room",
                    "post",
                    &rid,
                    &msg,
                    "--dry-run",
                    "--mock-reply",
                    "sec=ok",
                    "--json",
                ],
            )
        }));
    }
    for handle in same_handles {
        let res = handle.join().unwrap();
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(res.status.success(), "same room failed: {stderr}");
        assert!(!stderr.contains("database is locked"), "locked: {stderr}");
    }

    // Verify 0 stuck 'running' handoffs across all rooms
    for rid in room_ids.iter().chain(std::iter::once(&shared_id)) {
        let hist = run_cli(&home, &["room", "history", rid, "--limit", "100", "--json"]);
        assert!(hist.status.success());
        let hv: Value = serde_json::from_slice(&hist.stdout).unwrap();
        let handoffs = hv["handoffs"].as_array().unwrap();
        let stuck = handoffs.iter().filter(|h| h["status"] == "running").count();
        assert_eq!(stuck, 0, "room {rid} has stuck running handoffs");
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn multiprocess_tasks_submit_list_cancel_and_atomic_confirm() {
    let base = std::env::temp_dir().join(format!(
        "jeo-bot-mp-tasks-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let home = base.join("home");
    let ws = base.join("ws");
    fs::create_dir_all(&ws).unwrap();
    let ws_s = ws.to_string_lossy().to_string();

    assert!(run_cli(&home, &["init", "--json"]).status.success());
    assert!(run_cli(
        &home,
        &[
            "create",
            "sec",
            "--workspace",
            &ws_s,
            "--provider",
            "mock",
            "--thinking",
            "medium",
            "--json"
        ]
    )
    .status
    .success());

    // 12 concurrent task submissions + list checks with zero SQLite lock errors.
    let mut handles = Vec::new();
    for i in 0..12 {
        let h = home.clone();
        handles.push(thread::spawn(move || {
            let prompt = format!("parallel task {i}");
            let out = run_cli(&h, &["tasks", "submit", "sec", &prompt, "--json"]);
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(out.status.success(), "submit {i} failed: {stderr}");
            assert!(!stderr.contains("database is locked"), "locked: {stderr}");
            let v: Value = serde_json::from_slice(&out.stdout).unwrap();
            let id = v["id"].as_u64().unwrap();
            let listed = run_cli(&h, &["tasks", "list", "--json"]);
            assert!(listed.status.success());
            id
        }));
    }
    let ids: Vec<u64> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(ids.len(), 12);

    // Concurrent cancellations on the same task: exactly 1 succeeds, others return conflict.
    let victim = ids[0].to_string();
    let mut cancel_handles = Vec::new();
    for _ in 0..4 {
        let h = home.clone();
        let v = victim.clone();
        cancel_handles.push(thread::spawn(move || {
            let out = run_cli(&h, &["tasks", "cancel", &v, "--json"]);
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(!stderr.contains("database is locked"), "locked: {stderr}");
            out.status.success()
        }));
    }
    let mut winners = 0usize;
    for h in cancel_handles {
        if h.join().unwrap() {
            winners += 1;
        }
    }
    assert_eq!(winners, 1, "exactly one concurrent cancel should win");

    let _ = fs::remove_dir_all(&base);
}
