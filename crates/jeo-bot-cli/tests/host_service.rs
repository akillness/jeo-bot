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
use std::thread;
use std::time::{Duration, Instant};

struct TempHome(PathBuf);

impl TempHome {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("jbs 호스트 {tag} {nanos}"));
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
            .env("PATH", "/usr/bin:/bin");
        cmd
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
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
        assert!(asked.elapsed() < Duration::from_secs(5), "{args:?} {sig}");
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
  exec) echo $$ > '{}'; exec sleep 120 ;;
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
    assert!(asked.elapsed() < Duration::from_secs(20));
    let tasks = run(&["tasks", "list", "--json"]);
    assert!(tasks.contains("cancelled"), "{tasks}");
    // The agent does not outlive the host.
    let pid = fs::read_to_string(&started).unwrap();
    wait_until("agent end", || {
        !Command::new("/bin/kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    });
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
    let answer = thread::spawn({
        let calls = calls.clone();
        move || {
            wait_until("service load", || {
                fs::read_to_string(&calls)
                    .is_ok_and(|c| c.contains("bootstrap") || c.contains("restart"))
            });
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0u8; 1024]);
            let body = r#"{"service":"jeo-bot","status":"ok"}"#;
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let out = service(&home, &["install", "--port", &port_s]);
    assert!(out.status.success(), "{}", text(&out));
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

    fs::write(home.bot_home().join("logs/host.log"), "one\ntwo\nthree\n").unwrap();
    let logs = service(&home, &["logs", "--lines", "2"]);
    assert_eq!(String::from_utf8(logs.stdout).unwrap(), "two\nthree\n");

    let out = service(&home, &["uninstall"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!unit.exists());
    assert!(home.bot_home().join("daemon.token").exists());
}
