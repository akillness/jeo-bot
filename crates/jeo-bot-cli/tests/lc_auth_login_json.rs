#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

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
fn lc_auth_login_json_emits_pure_json_stdout_and_le_coding_workspace_and_ld_opaque_account() {
    let base = temp_dir("lc-le-ld");
    let home = base.join("home");
    let jeo_home = base.join("jeo-bot-home");
    let bin_dir = base.join("bin");
    let ws = base.join("ws-cli");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&jeo_home).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&ws).unwrap();

    let mock_agy = bin_dir.join("agy");
    fs::write(
        &mock_agy,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'agy 1.6.4'; exit 0; fi\nif [ \"$1\" = \"login\" ]; then echo 'Signed in as alice@example.test'; exit 0; fi\nif [ \"$1\" = \"models\" ]; then echo 'gemini-4-neon-high'; exit 0; fi\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&mock_agy, fs::Permissions::from_mode(0o755)).unwrap();

    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string())
    );
    let exe = env!("CARGO_BIN_EXE_jeo-bot");

    // L-c: auth login --json stdout must be pure JSON with no leading native CLI text.
    let login_out = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &path_env)
        .args(["auth", "login", "agy", "--no-sync", "--json"])
        .output()
        .expect("run auth login --json");
    assert!(
        login_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&login_out.stderr)
    );
    let stdout_s = String::from_utf8_lossy(&login_out.stdout);
    let stderr_s = String::from_utf8_lossy(&login_out.stderr);
    let parsed: Value = serde_json::from_str(&stdout_s)
        .unwrap_or_else(|e| panic!("stdout not pure JSON ({e}): {stdout_s:?}"));
    assert_eq!(parsed["agent"], "agy");
    assert!(!stdout_s.contains("alice@example.test"), "{stdout_s}");
    assert!(stderr_s.contains("Signed in as"), "{stderr_s}");

    // L-d & L-e: create/edit with --orca-account <email> stores opaque ref, and --coding-workspace works.
    let create_out = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &path_env)
        .args([
            "create",
            "devbot",
            "--access",
            "full",
            "--agent",
            "agy",
            "--role",
            "coding",
            "--workspace",
            &ws.to_string_lossy(),
            "--coding-workspace",
            &ws.to_string_lossy(),
            "--orca-account",
            "alice@example.test",
            "--json",
        ])
        .output()
        .expect("run bot create");
    assert!(
        create_out.status.success(),
        "stderr={} stdout={}",
        String::from_utf8_lossy(&create_out.stderr),
        String::from_utf8_lossy(&create_out.stdout)
    );
    let created: Value = serde_json::from_slice(&create_out.stdout).unwrap();
    let acct = created["orca_account"].as_str().unwrap_or("");
    assert!(acct.starts_with("orca-ref:"), "expected opaque ref: {acct}");
    assert!(!created["coding_workspace"].is_null());

    let bot_json = fs::read_to_string(jeo_home.join("bots/devbot/bot.json")).unwrap();
    assert!(!bot_json.contains("alice@example.test"), "{bot_json}");

    let show_out = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &path_env)
        .args(["show", "devbot", "--json"])
        .output()
        .expect("run bot show");
    assert!(show_out.status.success());
    let show_s = String::from_utf8_lossy(&show_out.stdout);
    assert!(!show_s.contains("alice@example.test"), "{show_s}");

    // L-e: edit --coding-workspace rejects forbidden root ($JEO_BOT_HOME).
    let bad_edit = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &path_env)
        .args([
            "edit",
            "devbot",
            "--coding-workspace",
            &jeo_home.to_string_lossy(),
        ])
        .output()
        .expect("run bad edit");
    assert!(!bad_edit.status.success());

    let _ = fs::remove_dir_all(&base);
}
