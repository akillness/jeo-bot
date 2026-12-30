#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> PathBuf {
    let id = jeo_bot_store::random_hex(6).unwrap();
    let dir = std::env::temp_dir().join(format!("jeo-bot-{tag}-{id}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn is_alive(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn n1_sigint_watchdog_kills_coding_agent_and_descendant() {
    let base = temp_dir("n1-sigint");
    let home = base.join("home");
    let jeo_home = base.join("jeo-bot-home");
    let bin_dir = base.join("bin");
    let ws = base.join("ws");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&jeo_home).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&ws).unwrap();

    // Mock codex CLI: reports logged in for probe, spawns a descendant on exec, writes both
    // PIDs to READY, and then neither of them ends on its own for a long time.
    let mock_codex = bin_dir.join("codex");
    let ready = ws.join("READY");
    let script = format!(
        r#"#!/bin/sh
case "$1" in
  --version) echo "codex-mock 1.0.0"; exit 0 ;;
  login)
    if [ "$2" = "status" ]; then
      echo "Logged in using ChatGPT"
      exit 0
    fi
    exit 0
    ;;
  exec)
    (sleep 300; exit 0) &
    echo "$$ $!" > '{ready}.new'
    mv '{ready}.new' '{ready}'
    sleep 300
    exit 0
    ;;
esac
exit 0
"#,
        ready = ready.display(),
    );
    fs::write(&mock_codex, script).unwrap();
    fs::set_permissions(&mock_codex, fs::Permissions::from_mode(0o755)).unwrap();

    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string())
    );
    // Tests that a script starts in the background ignore SIGINT, and so would JeoBts. A
    // process that is started while there is a handler gets the default action back.
    signal_hook::flag::register_conditional_default(
        signal_hook::consts::SIGINT,
        Arc::new(AtomicBool::new(true)),
    )
    .unwrap();
    let exe = env!("CARGO_BIN_EXE_jbs");
    let mut child = Command::new(exe)
        .process_group(0)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &path_env)
        .args([
            "code",
            "--agent",
            "codex",
            "--workspace",
            &ws.to_string_lossy(),
            "--confirm-owner",
            "slow edit",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn jbs code");

    let start = Instant::now();
    while !ready.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "mock codex never signaled READY"
        );
        thread::sleep(Duration::from_millis(25));
    }
    let pids = fs::read_to_string(&ready).unwrap();
    let pids: Vec<_> = pids.split_whitespace().collect();
    assert_eq!(pids.len(), 2, "{pids:?}");
    assert!(pids.iter().all(|pid| is_alive(pid)), "{pids:?}");

    // Simulate terminal Ctrl-C targeting JeoBts's foreground process group.
    let kill_bin = ["/bin/kill", "/usr/bin/kill"]
        .into_iter()
        .find(|candidate| std::path::Path::new(candidate).is_file())
        .unwrap_or("kill");
    let pgid = format!("-{}", child.id());
    let kill_output = Command::new(kill_bin)
        .env("LC_ALL", "C")
        .args(["-s", "INT", "--", &pgid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("send SIGINT");
    assert!(
        kill_output.status.success(),
        "{kill_bin} -s INT -- {pgid} failed: {} ({})",
        kill_output.status,
        String::from_utf8_lossy(&kill_output.stderr).trim()
    );

    let asked = Instant::now();
    let wait_for = |what: &str, gone: &mut dyn FnMut() -> bool| {
        while !gone() {
            assert!(
                asked.elapsed() < Duration::from_secs(120),
                "{what} survived SIGINT"
            );
            thread::sleep(Duration::from_millis(25));
        }
    };
    wait_for("JeoBts", &mut || child.try_wait().unwrap().is_some());
    wait_for("coding agent main process", &mut || !is_alive(pids[0]));
    wait_for("coding agent descendant", &mut || !is_alive(pids[1]));

    let _ = fs::remove_dir_all(&base);
}
