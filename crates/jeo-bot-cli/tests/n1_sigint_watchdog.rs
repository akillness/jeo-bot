#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("jeo-bot-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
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

    // Mock codex CLI: reports logged in for probe, spawns a slow-writing descendant on exec,
    // touches READY, then sleeps before writing LATE_MAIN.
    let mock_codex = bin_dir.join("codex");
    let ready = ws.join("READY");
    let late_main = ws.join("LATE_MAIN");
    let late_desc = ws.join("LATE_DESC");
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
    (sleep 1.2; echo LATE_DESC > '{late_desc}') &
    echo ready > '{ready}'
    sleep 1.2
    echo LATE_MAIN > '{late_main}'
    echo '{{"type":"item.completed","item":{{"type":"agent_message","text":"done"}}}}'
    exit 0
    ;;
esac
exit 0
"#,
        late_desc = late_desc.display(),
        ready = ready.display(),
        late_main = late_main.display(),
    );
    fs::write(&mock_codex, script).unwrap();
    fs::set_permissions(&mock_codex, fs::Permissions::from_mode(0o755)).unwrap();

    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string())
    );
    let exe = env!("CARGO_BIN_EXE_jeo-bot");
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
        .expect("spawn jeo-bot code");

    let start = Instant::now();
    while !ready.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "mock codex never signaled READY"
        );
        thread::sleep(Duration::from_millis(25));
    }

    // Simulate terminal Ctrl-C targeting jeo-bot's foreground process group.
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

    let _ = child.wait().expect("wait jeo-bot");
    thread::sleep(Duration::from_millis(1800));

    assert!(
        !late_main.exists(),
        "coding agent main process survived SIGINT and wrote LATE_MAIN"
    );
    assert!(
        !late_desc.exists(),
        "coding agent descendant survived SIGINT and wrote LATE_DESC"
    );

    let _ = fs::remove_dir_all(&base);
}
