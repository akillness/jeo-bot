//! `jbs ui` and `jbs serve` stop cleanly on SIGTERM and SIGINT, and `jbs service` drives the
//! system's service manager. The service tests put stand-ins for `launchctl` and `systemctl` on
//! a `PATH` that has nothing else, so a real service can never be touched.
#![cfg(unix)]

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

struct TempHome(PathBuf);

impl TempHome {
    fn new(tag: &str) -> Self {
        let id = jeo_bot_store::random_hex(6).unwrap();
        let dir = std::env::temp_dir().join(format!("jbs 호스트 {tag} {id}"));
        fs::create_dir_all(dir.join("home")).unwrap();
        fs::create_dir_all(dir.join("bin")).unwrap();
        Self(dir)
    }

    fn bot_home(&self) -> PathBuf {
        self.0.join("home/.jeo-bot")
    }

    fn jbs(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_jbs"));
        cmd.env_clear()
            .env("HOME", self.0.join("home"))
            .env("JEO_BOT_HOME", self.bot_home())
            // Never the Tailscale of the person who runs this.
            .env("JEO_BOT_TAILSCALE", self.0.join("no-tailscale"))
            .env("PATH", "/usr/bin:/bin");
        cmd
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// launchd and systemd kill a host that has not stopped by itself after this time.
const KILLED_AFTER: Duration = Duration::from_secs(30);

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A port for a server that a test starts later. A program that asks the system for any port
/// gets a higher one, so it cannot take this port in the meantime, and no other test of this file
/// gets the same one.
fn free_port() -> u16 {
    static FIRST: OnceLock<u16> = OnceLock::new();
    static TAKEN: AtomicU16 = AtomicU16::new(0);
    let first = *FIRST
        .get_or_init(|| u16::from_str_radix(&jeo_bot_store::random_hex(2).unwrap(), 16).unwrap());
    loop {
        let next = first.wrapping_add(TAKEN.fetch_add(1, Ordering::Relaxed));
        let port = 20_000 + next % 10_000;
        let place = (Ipv4Addr::LOCALHOST, port);
        // A program that another test starts at this moment has the listener for a while too, and
        // the server would not get the port. Then somebody still takes connections there.
        if TcpListener::bind(place).is_ok() && TcpStream::connect(place).is_err() {
            return port;
        }
    }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        thread::sleep(Duration::from_millis(30));
    }
}

fn healthy(port: u16) -> bool {
    let Ok(mut s) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else {
        return false;
    };
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let _ = write!(s, "GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    let mut reply = String::new();
    let _ = s.read_to_string(&mut reply);
    reply.starts_with("HTTP/1.1 200")
}

fn signal(child: &Running, name: &str) {
    let ok = Command::new("/bin/kill")
        .args([name, &child.0.id().to_string()])
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn ui_and_serve_exit_zero_on_sigterm_and_sigint() {
    let home = TempHome::new("stop");
    for (args, sig) in [
        (vec!["ui"], "-TERM"),
        (vec!["ui", "--no-executor"], "-INT"),
        (vec!["serve"], "-TERM"),
        (vec!["serve", "--ui"], "-INT"),
    ] {
        let port = free_port();
        let mut child = Running(
            home.jbs()
                .args(&args)
                .args(["--port", &port.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        wait_until("server start", || healthy(port));
        let asked = Instant::now();
        signal(&child, sig);
        let mut status = None;
        wait_until("server stop", || {
            status = child.0.try_wait().unwrap();
            status.is_some()
        });
        assert_eq!(status.unwrap().code(), Some(0), "{args:?} {sig}");
        // Nothing is running, so the time that a request may take is not used up.
        assert!(asked.elapsed() < jeo_bot_orch::STOP_GRACE, "{args:?} {sig}");
    }
}

#[test]
fn a_running_task_is_cancelled_when_the_stop_time_is_over() {
    let home = TempHome::new("cancel");
    // A coding agent that never finishes on its own.
    let agent = home.0.join("bin/codex");
    let started = home.0.join("agent-started");
    script(
        &agent,
        &format!(
            r#"case "$1" in
  login) echo "Logged in using ChatGPT"; exit 0 ;;
  # It does not react to a polite request to stop either.
  exec) trap '' TERM; echo $$ > '{0}.new'; mv '{0}.new' '{0}'; sleep 200 ;;
esac
echo "codex 1.0.0""#,
            started.display()
        ),
    );
    let path = format!("{}:/usr/bin:/bin", home.0.join("bin").display());
    let ws = home.0.join("ws");
    fs::create_dir_all(&ws).unwrap();
    let run = |args: &[&str]| {
        let out = home.jbs().env("PATH", &path).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", text(&out));
        String::from_utf8(out.stdout).unwrap()
    };
    run(&["init"]);
    run(&[
        "create",
        "coder",
        "--provider",
        "codex-cli",
        "--agent",
        "codex",
        "--workspace",
        ws.to_str().unwrap(),
    ]);
    let port = free_port();
    let mut child = Running(
        home.jbs()
            .env("PATH", &path)
            // As the background service, where a second stop signal must not become an error
            // exit: launchd would start the host again.
            .env("JEO_BOT_SERVICE", "1")
            .args(["ui", "--port", &port.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_until("server start", || healthy(port));
    run(&["tasks", "submit", "coder", "wait forever"]);
    wait_until("agent start", || started.exists());
    let asked = Instant::now();
    signal(&child, "-TERM");
    thread::sleep(Duration::from_millis(500));
    signal(&child, "-TERM");
    let mut status = None;
    wait_until("server stop", || {
        status = child.0.try_wait().unwrap();
        status.is_some()
    });
    assert_eq!(status.unwrap().code(), Some(0));
    assert!(asked.elapsed() < KILLED_AFTER);
    let tasks = run(&["tasks", "list", "--json"]);
    assert!(tasks.contains("cancelled"), "{tasks}");
    assert!(!is_alive(&started), "the agent outlived the host");
}

/// Is the process alive whose PID an agent wrote to `file`?
fn is_alive(file: &Path) -> bool {
    let pid = fs::read_to_string(file).unwrap();
    assert!(!pid.trim().is_empty());
    Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Answers in a room, in Slack and to another program are no tasks. They end with the host as
/// well.
#[test]
fn answers_in_rooms_and_channels_end_with_the_host() {
    thread::scope(|s| {
        s.spawn(|| stop_while_answering("room", "-TERM"));
        s.spawn(|| stop_while_answering("slack", "-INT"));
        s.spawn(|| stop_while_answering("proxy", "-TERM"));
    });
}

fn stop_while_answering(from: &str, sig: &str) {
    const SECRET: &str = "slack-test-secret-0123456789";
    let host = if from == "room" { "ui" } else { "serve" };
    let home = TempHome::new(from);
    let started = home.0.join("agent-started");
    // An agent without tools, as channel users need. It never answers and ignores SIGTERM.
    script(
        &home.0.join("bin/jeo"),
        &format!(
            r#"case "$1 $2" in
  --version*) echo "jeo 1.0.0"; exit 0 ;;
  "status --json") echo '{{"providers":[{{"name":"fake","ready":true,"authKind":"oauth"}}]}}'; exit 0 ;;
  "provider list") exit 0 ;;
esac
trap '' TERM; echo $$ > '{0}.new'; mv '{0}.new' '{0}'
sleep 200"#,
            started.display()
        ),
    );
    let jbs = || {
        let mut cmd = home.jbs();
        let path = format!("{}:/usr/bin:/bin", home.0.join("bin").display());
        cmd.env("PATH", path).env("TEST_SLACK_SECRET", SECRET);
        cmd
    };
    let run = |args: &[&str]| {
        let out = jbs().args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", text(&out));
        String::from_utf8(out.stdout).unwrap()
    };
    let ws = home.0.join("ws");
    fs::create_dir_all(&ws).unwrap();
    run(&["init"]);
    let bot = "create ops --provider jeo-cli --agent jeo --workspace";
    let bot: Vec<_> = bot.split(' ').chain([ws.to_str().unwrap()]).collect();
    run(&bot);
    let room: serde_json::Value =
        serde_json::from_str(&run(&["room", "create", "r", "--members", "ops", "--json"])).unwrap();
    let room = room["id"].as_str().unwrap();
    let channel = "channel add in --kind slack --bot ops --signing-secret-env TEST_SLACK_SECRET \
                   --channel-id C111111 --allowed-channels C111111 --allowed-users U111111";
    run(&channel.split_whitespace().collect::<Vec<_>>());

    let port = free_port();
    let token_file = home.bot_home().join("daemon.token");
    let mut child = Running(
        jbs()
            .args([host, "--port", &port.to_string()])
            .args((host == "ui").then_some("--token-file"))
            .args((host == "ui").then_some(&token_file))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_until("server start", || healthy(port));
    let token = fs::read_to_string(&token_file).unwrap();
    let auth = format!("Authorization: Bearer {}\r\n", token.trim());
    let request = match from {
        "room" => {
            let state = http(port, "GET", "/api/ui/state", &auth, "");
            let csrf = state.split("\"csrf_token\":\"").nth(1).unwrap();
            let csrf = csrf.split('"').next().unwrap();
            let path = format!("/api/ui/rooms/{room}/post");
            let headers = format!("{auth}X-Jeo-Csrf-Token: {csrf}\r\n");
            (path, headers, r#"{"text":"@ops wait forever"}"#)
        }
        "slack" => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                .to_string();
            let event = r#"{"type":"event_callback","event_id":"Ev1","event":{"type":"app_mention","channel":"C111111","user":"U111111","ts":"1700000001.000100","text":"<@UBOT> wait forever"}}"#;
            let signature = jeo_bot_policy::compute_slack_signature(SECRET, &now, event.as_bytes());
            let headers =
                format!("X-Slack-Request-Timestamp: {now}\r\nX-Slack-Signature: {signature}\r\n");
            ("/v1/channels/slack/events".into(), headers, event)
        }
        _ => {
            let body = r#"{"model":"bot:ops","messages":[{"role":"user","content":"wait"}]}"#;
            ("/v1/chat/completions".into(), auth, body)
        }
    };
    // Rooms and Slack are answered later; the other program waits for the answer.
    let reply = thread::spawn(move || http(port, "POST", &request.0, &request.1, request.2));
    wait_until("agent start", || started.exists());

    let asked = Instant::now();
    signal(&child, sig);
    let mut status = None;
    wait_until("server stop", || {
        status = child.0.try_wait().unwrap();
        status.is_some()
    });
    assert_eq!(status.unwrap().code(), Some(0));
    assert!(asked.elapsed() < KILLED_AFTER);
    assert!(!is_alive(&started), "the agent outlived the host");
    let reply = reply.join().unwrap();
    if from == "proxy" {
        assert!(reply.contains("cancel"), "{reply}");
        return;
    }
    assert!(reply.starts_with("HTTP/1.1 20"), "{reply}");
    // The host noticed the end of the answer and wrote it down before it ended itself.
    let db = jeo_bot_store::BotHome::new(home.bot_home())
        .open_db()
        .unwrap();
    let audit = db.list_audit_events(20).unwrap();
    let action = if from == "room" {
        "post_failed"
    } else {
        "ingress_error"
    };
    let event = audit.iter().find(|e| e.action == action).unwrap();
    assert!(
        event.detail.to_string().contains("cancel"),
        "{}",
        event.detail
    );
}

fn http(port: u16, method: &str, path: &str, headers: &str, body: &str) -> String {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{headers}\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reply = String::new();
    let _ = s.read_to_string(&mut reply);
    reply
}

#[test]
fn token_file_keeps_the_sign_in_across_restarts_and_is_not_printed() {
    let home = TempHome::new("token");
    let token_file = home.bot_home().join("daemon.token");
    let mut seen = Vec::new();
    for _ in 0..2 {
        let port = free_port();
        let child = home
            .jbs()
            .args(["ui", "--no-executor", "--port", &port.to_string()])
            .arg("--token-file")
            .arg(&token_file)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut child = Running(child);
        wait_until("server start", || healthy(port));
        let token = fs::read_to_string(&token_file).unwrap();
        signal(&child, "-TERM");
        child.0.wait().unwrap();
        let mut output = String::new();
        let mut err = child.0.stderr.take().unwrap();
        err.read_to_string(&mut output).unwrap();
        assert!(!output.contains(token.trim()), "{output}");
        seen.push(token);
    }
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn proxy_key_prints_only_the_key_and_rotates() {
    let home = TempHome::new("proxy");
    let key = |args: &[&str]| {
        let out = home.jbs().arg("proxy-key").args(args).output().unwrap();
        assert!(out.status.success(), "{}", text(&out));
        String::from_utf8(out.stdout).unwrap()
    };
    let first = key(&["show"]);
    assert_eq!(first.trim().len(), 64, "{first}");
    assert_eq!(key(&[]), first);
    assert_ne!(key(&["rotate"]), first);
    let mode = fs::metadata(home.bot_home().join("proxy.token"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// `jbs service …` with stand-ins for the system tools, which write down how they were called.
fn service(home: &TempHome, args: &[&str]) -> Output {
    let bin = home.0.join("bin");
    let calls = home.0.join("calls");
    let log = format!("echo \"${{0##*/}} $*\" >> '{}'", calls.display());
    script(&bin.join("launchctl"), &log);
    script(&bin.join("systemctl"), &log);
    script(&bin.join("id"), "echo 501");
    home.jbs()
        .env("PATH", &bin)
        .arg("service")
        .args(args)
        .output()
        .unwrap()
}

fn unit_path(home: &TempHome) -> PathBuf {
    home.0.join(if cfg!(target_os = "macos") {
        "home/Library/LaunchAgents/com.jeobts.host.plist"
    } else {
        "home/.config/systemd/user/jeobts.service"
    })
}

#[test]
fn service_dry_run_changes_nothing() {
    let home = TempHome::new("dry");
    for action in ["install", "uninstall", "start", "stop", "status"] {
        let out = service(&home, &[action, "--dry-run", "--port", "4790"]);
        assert!(out.status.success(), "{action}: {}", text(&out));
        assert!(!text(&out).trim().is_empty(), "{action}");
        assert!(!home.0.join("calls").exists(), "{action} ran a command");
        assert!(!unit_path(&home).exists(), "{action} wrote the unit");
        assert!(!home.bot_home().join("daemon.token").exists());
    }
    let out = service(&home, &["logs"]);
    assert!(!out.status.success());
    let said = text(&out);
    assert!(said.contains("has not written a log yet"), "{said}");
    assert!(said.contains("jbs service install"), "{said}");
    let out = text(&service(&home, &["install", "--dry-run", "--port", "4790"]));
    assert!(out.contains("4790"), "{out}");
    assert!(out.contains("--token-file"), "{out}");
    assert!(out.contains(env!("CARGO_BIN_EXE_jbs")), "{out}");
}

#[test]
fn service_install_start_stop_and_uninstall() {
    let home = TempHome::new("install");
    let port = free_port();
    let port_s = port.to_string();
    for action in ["start", "stop", "uninstall"] {
        let out = service(&home, &[action]);
        assert!(!out.status.success());
        assert!(text(&out).contains("jbs service install"), "{}", text(&out));
    }
    assert!(text(&service(&home, &["status"])).contains("Installed: no"));
    // Another program on the port is reported before anything is written.
    let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    let out = service(&home, &["install", "--port", &port_s]);
    assert!(text(&out).contains("already in use"), "{}", text(&out));
    assert!(!unit_path(&home).exists());
    drop(busy);

    // The stand-in starts nothing, so this thread answers for the service once it is loaded.
    let calls = home.0.join("calls");
    let installed = Arc::new(AtomicBool::new(false));
    let answer = thread::spawn({
        let calls = calls.clone();
        let installed = Arc::clone(&installed);
        let ours = jeo_bot_store::BotHome::new(home.bot_home());
        move || {
            wait_until("service load", || {
                fs::read_to_string(&calls)
                    .is_ok_and(|c| c.contains("bootstrap") || c.contains("restart"))
            });
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
            for s in listener.incoming() {
                let mut s = s.unwrap();
                if installed.load(Ordering::SeqCst) {
                    break;
                }
                let mut part = [0u8; 1024];
                let n = s.read(&mut part).unwrap();
                let request = String::from_utf8_lossy(&part[..n]);
                let nonce = request.split_once("nonce=").unwrap().1;
                let proof = jeo_bot_orch::home_proof::home_proof(&ours, port, &nonce[..64]);
                let body = format!(
                    r#"{{"service":"jeo-bot","status":"ok","proof":"{}"}}"#,
                    proof.unwrap()
                );
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        }
    });
    let out = service(&home, &["install", "--port", &port_s]);
    assert!(out.status.success(), "{}", text(&out));
    installed.store(true, Ordering::SeqCst);
    drop(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap());
    answer.join().unwrap();

    let unit = unit_path(&home);
    let written = fs::read_to_string(&unit).unwrap();
    let token = fs::read_to_string(home.bot_home().join("daemon.token")).unwrap();
    let recorded = fs::read_to_string(&calls).unwrap();
    for (what, haystack) in [
        ("unit", &written),
        ("output", &text(&out)),
        ("argv", &recorded),
    ] {
        assert!(!haystack.contains(token.trim()), "token in the {what}");
    }
    for private in [unit.clone(), home.bot_home().join("logs/host.log")] {
        let mode = fs::metadata(&private).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", private.display());
    }

    fs::remove_file(&calls).unwrap();
    let out = service(&home, &["stop"]);
    assert!(out.status.success(), "{}", text(&out));
    let recorded = fs::read_to_string(&calls).unwrap();
    assert!(
        recorded.contains("kill SIGTERM gui/501/com.jeobts.host")
            || recorded.contains("--user stop jeobts.service"),
        "{recorded}"
    );
    let status = text(&service(&home, &["status"]));
    assert!(status.contains("Installed: yes"), "{status}");
    assert!(
        status.contains(&format!("127.0.0.1:{port} (not answering)")),
        "{status}"
    );
    assert!(!status.contains("another jbs"), "{status}");
    // Somebody else on the port is not taken for the service.
    let other = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    let says = thread::spawn(move || {
        let (mut s, _) = other.accept().unwrap();
        let _ = s.read(&mut [0u8; 1024]);
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n{\"service\":\"jeo-bot\"}");
    });
    let status = text(&service(&home, &["status"]));
    assert!(status.contains("(another program answers, or"), "{status}");
    says.join().unwrap();

    fs::write(home.bot_home().join("logs/host.log"), "one\ntwo\nthree\n").unwrap();
    let logs = service(&home, &["logs", "--lines", "2"]);
    assert_eq!(String::from_utf8(logs.stdout).unwrap(), "two\nthree\n");

    // `jbs mobile` finds the service on the port that it was installed with, and its token.
    let host = home
        .jbs()
        .args(["ui", "--no-executor", "--port", &port_s, "--token-file"])
        .arg(home.bot_home().join("daemon.token"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let host = Running(host);
    wait_until("server start", || healthy(port));
    let out = home.jbs().args(["mobile", "status"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let said = text(&out);
    assert!(said.contains("Tailscale is missing"), "{said}");
    drop(host);
    // There is one service for all folders, so another one must not take it over.
    let mobile = |folder: PathBuf| {
        let mut jbs = home.jbs();
        jbs.env("JEO_BOT_HOME", folder)
            .args(["mobile", "--port", &port_s]);
        text(&jbs.output().unwrap())
    };
    let said = mobile(home.0.join("another"));
    assert!(said.contains("belongs to another folder"), "{said}");
    assert!(!said.contains("service install"), "{said}");
    let said = mobile(home.bot_home());
    assert!(said.contains("jbs service install "), "{said}");

    let out = service(&home, &["uninstall"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!unit.exists());
    assert!(home.bot_home().join("daemon.token").exists());
    assert!(!text(&out).contains("jbs mobile"), "{}", text(&out));

    // Phones do not go away with the service.
    let hosting = r#"{"version":1,"public_origin":"https://my-mac.example.ts.net","phone":{"host":"my-mac.example.ts.net","https_port":443,"local_port":4789,"made_here":true,"only_me":false,"owner":""}}"#;
    fs::write(home.bot_home().join("hosting.json"), hosting).unwrap();
    fs::write(&unit, written).unwrap();
    let out = text(&service(&home, &["uninstall"]));
    let hint = "Phone access is still on. To switch it off: jbs mobile off\n";
    assert!(out.ends_with(hint), "{out}");
}
