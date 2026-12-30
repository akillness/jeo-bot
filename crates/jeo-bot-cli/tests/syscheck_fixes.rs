#![forbid(unsafe_code)]
#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> PathBuf {
    let id = jeo_bot_store::random_hex(6).unwrap();
    let dir = std::env::temp_dir().join(format!("jeo-bot-{tag}-{id}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn tui_help_and_short_h_exit_zero() {
    let exe = env!("CARGO_BIN_EXE_jbs");
    for flag in ["--help", "-h"] {
        let out = Command::new(exe)
            .args(["tui", flag])
            .output()
            .expect("run jbs tui help");
        assert!(
            out.status.success(),
            "flag={flag} rc={:?} stderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout_s = String::from_utf8_lossy(&out.stdout);
        let stderr_s = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr_s.is_empty(),
            "expected empty stderr, got: {stderr_s}"
        );
        assert!(stdout_s.contains("jbs tui"), "{stdout_s}");
        assert!(stdout_s.contains("Alt+1..6"), "{stdout_s}");
        assert!(stdout_s.contains("Ctrl+M"), "{stdout_s}");
        assert!(!stdout_s.contains('@'), "help output must not leak emails");
    }
}

#[test]
fn agy_fallback_discovery_via_home_gemini_bin_and_absent_case() {
    let base = temp_dir("syscheck-agy-fallback");
    let home_with_agy = base.join("home-with-agy");
    let jeo_home_with = base.join("jeo-with");
    let gemini_bin = home_with_agy.join(".gemini").join("bin");
    fs::create_dir_all(&gemini_bin).unwrap();
    fs::create_dir_all(&jeo_home_with).unwrap();

    let mock_agy = gemini_bin.join("agy");
    fs::write(
        &mock_agy,
        "#!/bin/sh\ncase \"${1:-}\" in\n  --version) echo '1.6.4';;\n  login) echo 'Signed in (Google OAuth).';;\n  models) echo 'gemini-4-neon-high  Gemini Neon (High)';;\nesac\n",
    )
    .unwrap();
    fs::set_permissions(&mock_agy, fs::Permissions::from_mode(0o755)).unwrap();

    let exe = env!("CARGO_BIN_EXE_jbs");
    let look = || {
        let found_out = Command::new(exe)
            .env_clear()
            .env("HOME", &home_with_agy)
            .env("JEO_BOT_HOME", &jeo_home_with)
            .env("PATH", "/usr/bin:/bin")
            .args(["auth", "status", "--refresh", "--json"])
            .output()
            .expect("run auth status with fallback agy");
        assert!(
            found_out.status.success(),
            "stderr={}",
            String::from_utf8_lossy(&found_out.stderr)
        );
        let found_stdout = String::from_utf8_lossy(&found_out.stdout);
        assert!(!found_stdout.contains('@'), "{found_stdout}");
        let found_json: Value = serde_json::from_str(&found_stdout).unwrap();
        let agents = found_json["agents"].as_array().unwrap();
        let agy = agents.iter().find(|a| a["agent"] == "agy");
        agy.expect("agy entry missing").clone()
    };
    // JeoBts asks an app only for a few seconds, and a busy machine may need longer to start it.
    let end = Instant::now() + Duration::from_secs(60);
    let mut agy_found = look();
    while agy_found["logged_in"] != true && Instant::now() < end {
        agy_found = look();
    }
    assert_eq!(agy_found["installed"], true, "{agy_found}");
    assert_eq!(agy_found["logged_in"], true, "{agy_found}");
    assert_eq!(agy_found["version"], "1.6.4", "{agy_found}");

    // Empty HOME and minimal PATH must report agy installed=false.
    let home_empty = base.join("home-empty");
    let jeo_home_empty = base.join("jeo-empty");
    fs::create_dir_all(&home_empty).unwrap();
    fs::create_dir_all(&jeo_home_empty).unwrap();

    let missing_out = Command::new(exe)
        .env_clear()
        .env("HOME", &home_empty)
        .env("JEO_BOT_HOME", &jeo_home_empty)
        .env("PATH", "/usr/bin:/bin")
        .args(["auth", "status", "--refresh", "--json"])
        .output()
        .expect("run auth status without agy");
    assert!(
        missing_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&missing_out.stderr)
    );
    let missing_json: Value = serde_json::from_slice(&missing_out.stdout).unwrap();
    let agy_missing = missing_json["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["agent"] == "agy")
        .expect("agy entry missing");
    assert_eq!(agy_missing["installed"], false, "{agy_missing}");
    assert_eq!(agy_missing["logged_in"], false, "{agy_missing}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn evolve_kg_rollback_demo_v1_returns_zero() {
    let base = temp_dir("syscheck-kg-rollback");
    let home = base.join("home");
    let jeo_home = base.join("jeo-home");
    let ws = base.join("ws");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&jeo_home).unwrap();
    fs::create_dir_all(&ws).unwrap();

    let exe = env!("CARGO_BIN_EXE_jbs");
    let create = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", "/usr/bin:/bin")
        .args([
            "create",
            "demo",
            "--slug",
            "demo",
            "--workspace",
            &ws.to_string_lossy(),
            "--access",
            "readonly",
            "--json",
        ])
        .output()
        .expect("create demo bot");
    assert!(
        create.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&create.stderr)
    );

    let onto = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", "/usr/bin:/bin")
        .args(["evolve", "kg", "ontology", "demo", "--json"])
        .output()
        .expect("bootstrap demo ontology");
    assert!(
        onto.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&onto.stderr)
    );

    let rb = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", "/usr/bin:/bin")
        .args([
            "evolve",
            "kg",
            "rollback",
            "demo",
            "--version",
            "1",
            "--json",
        ])
        .output()
        .expect("rollback demo ontology v1");
    assert!(
        rb.status.success(),
        "stderr={} stdout={}",
        String::from_utf8_lossy(&rb.stderr),
        String::from_utf8_lossy(&rb.stdout)
    );
    let rb_json: Value = serde_json::from_slice(&rb.stdout).unwrap();
    assert_eq!(rb_json["bot_slug"], "demo", "{rb_json}");
    assert_eq!(rb_json["created_by"], "rollback", "{rb_json}");
    assert!(
        rb_json["version"].as_i64().unwrap_or(0) >= 2,
        "expected monotonic new version >= 2: {rb_json}"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn zero_provider_setup_and_router_init_are_neutral_in_isolated_env() {
    let base = temp_dir("syscheck-zero-prov");
    let home = base.join("home");
    let jeo_home = base.join("jeo-home");
    let empty_bin = base.join("empty-bin");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&jeo_home).unwrap();
    fs::create_dir_all(&empty_bin).unwrap();

    let exe = env!("CARGO_BIN_EXE_jbs");

    let dry_out = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &empty_bin)
        .args([
            "setup",
            "--yes",
            "--dry-run",
            "--skip-ollama-probe",
            "--claude-config-dir",
            "/tmp/nonexistent-claude-cfg-jeo-test",
            "--json",
        ])
        .output()
        .expect("run zero-provider setup dry-run");
    assert!(
        dry_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&dry_out.stderr)
    );
    let parsed: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    assert_eq!(parsed["providers_ready"], false, "{parsed}");
    assert!(parsed["router_config"].is_null(), "{parsed}");
    let guidance = parsed["guidance"].as_str().unwrap_or("");
    assert!(guidance.contains("auth login"), "{guidance}");
    assert!(guidance.contains("provider set"), "{guidance}");

    let setup_out = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &empty_bin)
        .args([
            "setup",
            "--yes",
            "--skip-ollama-probe",
            "--claude-config-dir",
            "/tmp/nonexistent-claude-cfg-jeo-test",
        ])
        .output()
        .expect("run zero-provider setup");
    assert!(!setup_out.status.success());
    let setup_err = String::from_utf8_lossy(&setup_out.stderr);
    assert!(setup_err.contains("auth login"), "{setup_err}");
    assert!(setup_err.contains("provider set"), "{setup_err}");

    let rinit_out = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", &empty_bin)
        .args(["router", "init", "--skip-ollama-probe"])
        .output()
        .expect("run zero-provider router init");
    assert!(!rinit_out.status.success());
    let rinit_err = String::from_utf8_lossy(&rinit_out.stderr);
    assert!(rinit_err.contains("auth login"), "{rinit_err}");
    assert!(rinit_err.contains("provider set"), "{rinit_err}");

    let _ = fs::remove_dir_all(&base);
}
