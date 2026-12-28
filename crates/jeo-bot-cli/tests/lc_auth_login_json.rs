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
    let exe = env!("CARGO_BIN_EXE_jbs");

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

#[test]
fn plain_repl_piped_stdin_api_command_exits_without_deadlock() {
    use std::io::Write;
    use std::process::Stdio;

    let base = temp_dir("repl-piped-stdin");
    let home = base.join("home");
    let jeo_home = base.join("jeo-bot-home");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&jeo_home).unwrap();
    let exe = env!("CARGO_BIN_EXE_jbs");

    let mut child = Command::new(exe)
        .env_clear()
        .env("HOME", &home)
        .env("JEO_BOT_HOME", &jeo_home)
        .env("PATH", "/usr/bin:/bin")
        .args(["--plain"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn jbs --plain");
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(b"/api llama-cpp --local --model local-qwen\n/quit\n")
            .unwrap();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("jbs --plain deadlocked on piped stdin /api");
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    assert!(status.success(), "exit status: {status:?}");
    let creds_raw = fs::read_to_string(jeo_home.join("credentials.json")).unwrap();
    let creds: Value = serde_json::from_str(&creds_raw).unwrap();
    assert_eq!(creds["providers"]["llama-cpp"]["auth_source"], "local");
    assert_eq!(
        creds["providers"]["llama-cpp"]["default_model"],
        "local-qwen"
    );
    let _ = fs::remove_dir_all(&base);
}

/// Serves one `/v1/models` request and returns the raw request head.
fn serve_models_once(srv: std::net::TcpListener) -> std::thread::JoinHandle<String> {
    use std::io::{Read, Write};
    srv.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut stream = loop {
            match srv.accept() {
                Ok((s, _)) => break s,
                Err(_) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("provider list never probed the server: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            head.extend_from_slice(&buf[..n]);
        }
        let body = r#"{"object":"list","data":[{"id":"m"}]}"#;
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        String::from_utf8_lossy(&head).to_ascii_lowercase()
    })
}

#[test]
fn provider_list_probe_only_sends_stored_key_to_its_saved_origin() {
    use std::io::Write;
    use std::process::Stdio;

    let exe = env!("CARGO_BIN_EXE_jbs");
    for (provider, base_env) in [
        ("vllm", "VLLM_BASE_URL"),
        ("llama-cpp", "LLAMA_CPP_BASE_URL"),
    ] {
        for save_base_url in [false, true] {
            let base = temp_dir("list-origin");
            let home = base.join("home");
            let jeo_home = base.join("jeo-bot-home");
            fs::create_dir_all(&home).unwrap();
            fs::create_dir_all(&jeo_home).unwrap();
            let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://127.0.0.1:{}/v1", srv.local_addr().unwrap().port());
            let command = || {
                let mut c = Command::new(exe);
                c.env_clear()
                    .env("HOME", &home)
                    .env("JEO_BOT_HOME", &jeo_home)
                    .env("PATH", "/usr/bin:/bin");
                c
            };

            let mut set = command();
            set.args(["provider", "set", provider, "--api-key-stdin", "--json"]);
            if save_base_url {
                set.args(["--base-url", &url]);
            }
            let mut child = set
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"dummy-stored-key-000111\n")
                .unwrap();
            assert!(child.wait().unwrap().success());

            let server = serve_models_once(srv);
            let listed = command()
                .env(base_env, &url)
                .args(["provider", "list", "--json"])
                .output()
                .unwrap();
            assert!(listed.status.success());
            let head = server.join().unwrap();
            assert!(head.starts_with("get /v1/models"), "{head}");
            assert_eq!(
                head.contains("dummy-stored-key-000111"),
                save_base_url,
                "{provider} save_base_url={save_base_url}: {head}"
            );
            let _ = fs::remove_dir_all(&base);
        }
    }
}
