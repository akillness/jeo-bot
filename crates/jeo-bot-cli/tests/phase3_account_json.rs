#![forbid(unsafe_code)]

use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn account_add_json_redirects_child_stdout_and_masks_email_label() {
    let base =
        std::env::temp_dir().join(format!("jeo-bot-phase3-acct-json-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home_dir = base.join("home");
    let bin_dir = base.join("bins");
    fs::create_dir_all(&home_dir).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();

    // Emit noisy banner to stdout during login; --json must keep stdout pure JSON.
    let fake_jeo = bin_dir.join("jeo");
    fs::write(
        &fake_jeo,
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "0.9.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  echo "NOISY_STDOUT_BANNER_SHOULD_GO_TO_STDERR"
  mkdir -p "$JEO_CONFIG_DIR"
  echo "${3:-none}" > "$JEO_CONFIG_DIR/prov.txt"
  exit 0
fi
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  echo '{"version":"0.9.0","defaultModel":"anthropic/claude-sonnet-4-6","providers":[{"name":"anthropic","ready":true,"authKind":"oauth","loggedIn":true}]}'
  exit 0
fi
exit 0
"#,
    )
    .unwrap();
    fs::set_permissions(&fake_jeo, fs::Permissions::from_mode(0o755)).unwrap();

    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let bin = env!("CARGO_BIN_EXE_jeo-bot");
    let out = Command::new(bin)
        .args([
            "account",
            "add",
            "--agent",
            "jeo",
            "--provider",
            "anthropic",
            "--label",
            "ops@example.test",
            "--no-sync",
            "--json",
        ])
        .env("HOME", &home_dir)
        .env("JEO_BOT_HOME", home_dir.join(".jeo-bot"))
        .env("PATH", &path_env)
        .output()
        .expect("run jeo-bot account add");

    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout_s = String::from_utf8_lossy(&out.stdout);
    let stderr_s = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr_s.contains("NOISY_STDOUT_BANNER_SHOULD_GO_TO_STDERR"),
        "expected banner on stderr, got: {stderr_s}"
    );
    assert!(!stdout_s.contains("NOISY_STDOUT_BANNER"), "{stdout_s}");
    assert!(!stdout_s.contains("ops@example.test"), "{stdout_s}");
    let parsed: Value = serde_json::from_str(&stdout_s).expect("stdout must be valid JSON");
    assert_eq!(parsed["account"]["agent"], "jeo");
    assert_eq!(parsed["account"]["jeo_provider"], "anthropic");
    assert_eq!(parsed["account"]["label"], "o***@example.test");
    assert_eq!(parsed["account"]["applies_to_direct_cli"], true);

    let acct_id = parsed["account"]["id"].as_str().unwrap().to_string();
    // rm without --confirm-owner must fail closed.
    let rm_denied = Command::new(bin)
        .args(["account", "rm", "--agent", "jeo", "--account", &acct_id])
        .env("HOME", &home_dir)
        .env("JEO_BOT_HOME", home_dir.join(".jeo-bot"))
        .env("PATH", &path_env)
        .output()
        .expect("run account rm without confirm");
    assert!(!rm_denied.status.success());

    let rm_ok = Command::new(bin)
        .args([
            "account",
            "rm",
            "--agent",
            "jeo",
            "--account",
            &acct_id,
            "--confirm-owner",
            "--json",
        ])
        .env("HOME", &home_dir)
        .env("JEO_BOT_HOME", home_dir.join(".jeo-bot"))
        .env("PATH", &path_env)
        .output()
        .expect("run account rm with confirm");
    assert!(
        rm_ok.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&rm_ok.stderr)
    );

    let _ = fs::remove_dir_all(&base);
}
