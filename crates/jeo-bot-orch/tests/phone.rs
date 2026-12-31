//! Phone access against a stand-in for Tailscale.
//!
//! One file, two programs: started as `tailscale` or `tailscale.exe` it is the stand-in, under
//! its own name it is the test. No shell script, so it runs the same way on Windows. The
//! stand-in keeps its settings in `state.json` next to itself and notes every call in
//! `calls.txt`.
//!
//! The Tailscale of the person who runs this is never started: every case names its stand-in
//! with `JEO_BOT_TAILSCALE` or looks only in folders of its own.

use jeo_bot_orch::tailscale::{close, Ask, Left, Os, Own, PhoneState, PhoneStatus, Tailscale};
use jeo_bot_store::BotHome;
use jeo_bot_types::{HostingConfigFile, PhoneAccess};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "phone/server.rs"]
mod server;

const PROGRAM: &str = if cfg!(windows) {
    "tailscale.exe"
} else {
    "tailscale"
};
const NAME: &str = "my-mac.example.ts.net";
const URL: &str = "https://my-mac.example.ts.net";
const PORT: u16 = 4789;
const LOGIN_LINK: &str = "https://login.tailscale.com/f/serve?node=nExample1";
const ADD: &str = "serve --bg --https=443 http://127.0.0.1:4789";
const OFF: &str = "serve --https=443 --set-path=/ off";

// ---------------------------------------------------------------------------
// The stand-in
// ---------------------------------------------------------------------------

fn append(file: &Path, text: &str) {
    let mut options = std::fs::OpenOptions::new();
    let mut file = options.create(true).append(true).open(file).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// Lives on and shows it, as long as nobody ends it.
fn beat(dir: &Path, chatter: bool) -> ! {
    for _ in 0..3000 {
        append(&dir.join("beat.txt"), ".");
        if chatter {
            println!("still waiting");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::process::exit(1)
}

/// Prints after a while until nobody listens any more, and leaves a note then.
fn talk(dir: &Path) -> ! {
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..3000 {
        if std::io::stdout().write_all(b"still here\n").is_err() {
            append(&dir.join("unheard.txt"), ".");
            std::process::exit(1)
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::process::exit(1)
}

/// What a command does instead of its work, if `state.json` says so.
#[allow(clippy::zombie_processes)] // "stray" is there to be left behind
fn misbehave(dir: &Path, how: &Value) {
    match how.as_str() {
        None => {}
        Some("wait") => beat(dir, false),
        Some("slow") => std::thread::sleep(Duration::from_millis(1500)),
        Some("chatter") => beat(dir, true),
        // Like the script in /usr/local/bin on macOS: the work is in a second program.
        Some("child") => {
            let me = std::env::current_exe().unwrap();
            let _ = std::process::Command::new(me).arg("beat").status();
        }
        // The second program is out of reach: it is in a group of its own and keeps the pipes.
        #[cfg(unix)]
        Some("stray") => {
            use std::os::unix::process::CommandExt;
            let mut other = std::process::Command::new(std::env::current_exe().unwrap());
            other.arg("talk").process_group(0).spawn().unwrap();
        }
        Some("flood") => {
            let mut out = std::io::stdout().lock();
            while out.write_all(b"y\n").is_ok() {}
            std::process::exit(1)
        }
        Some("one line") => {
            let mut out = std::io::stdout().lock();
            while out.write_all(&[b'y'; 4096]).is_ok() {}
            beat(dir, false)
        }
        Some("complaints") => {
            let mut out = std::io::stderr().lock();
            while out.write_all(&[b'y'; 4096]).is_ok() {}
            beat(dir, false)
        }
        Some("nothing") => std::process::exit(0),
        Some(text) => {
            print!("{text}");
            std::process::exit(0)
        }
    }
}

fn stand_in(dir: &Path) -> ! {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["beat"] => beat(dir, false),
        ["talk"] => talk(dir),
        _ => {}
    }
    let file = dir.join("state.json");
    let mut s: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let clean = std::env::vars_os().all(|(name, value)| {
        !format!("{name:?}{value:?}").contains("SECRET") && name != "JEO_BOT_TAILSCALE"
    }) && std::env::var("TAILSCALE_BE_CLI").is_ok_and(|v| v == "1")
        && std::env::current_dir().unwrap().canonicalize().unwrap() == dir.canonicalize().unwrap();
    let mark = if clean { "clean" } else { "DIRTY" };
    append(
        &dir.join("calls.txt"),
        &format!("{mark} {}\n", args.join(" ")),
    );

    let fail = |text: &str| -> ! {
        eprintln!("{text}");
        std::process::exit(1)
    };
    if let Some(text) = s["refuses"].as_str() {
        fail(text)
    }
    // The computer gets another name just before the address is made.
    if args.contains(&"--bg") && !s["renamed"].is_null() {
        s["status"] = s["renamed"].take();
    }
    let host = s["status"]["Self"]["DNSName"].as_str().unwrap_or_default();
    let host = host.trim_end_matches('.').to_string();
    match args.as_slice() {
        ["status", "--json"] => {
            misbehave(dir, &s["on_status"]);
            print!("{}", s["status"]);
        }
        ["serve", "status", "--json"] => {
            misbehave(dir, &s["on_serve_status"]);
            print!("{}", s["serve"]);
            if s["added"] == true && s["hiccup"].take() == true {
                std::fs::write(&file, s.to_string()).unwrap();
                fail("no answer just now");
            }
            // The owner changes the settings right after JeoBts has looked at its new entry.
            if s["added"] == true && !s["then"].is_null() {
                s["serve"] = s["then"].take();
                std::fs::write(&file, s.to_string()).unwrap();
            }
        }
        ["serve", "--bg", https, target] => {
            let https_on = s["status"]["CertDomains"]
                .as_array()
                .is_some_and(|d| !d.is_empty());
            if !https_on && s["old_version"] != true {
                append(&dir.join("beat.txt"), ".");
                let link = s["link"].as_str().unwrap_or(LOGIN_LINK);
                println!("\nServe is not enabled on your tailnet.\nTo enable, visit:\n\n         {link}\n");
                if s["link_ends"] == true {
                    std::process::exit(0);
                }
                beat(dir, false); // the real one waits for the web page
            }
            if s["operator"] == false {
                fail("Access denied: serve config denied\n\nTo not require root, use 'sudo tailscale set --operator=$USER' once.");
            }
            misbehave(dir, &s["on_add"]);
            let port = https.strip_prefix("--https=").unwrap();
            let target = s["other_target"].as_str().unwrap_or(target).to_string();
            let place = format!("{host}:{port}");
            s["serve"]["TCP"][port] = json!({ "HTTPS": true });
            s["serve"]["Web"][&place]["Handlers"]["/"] = json!({ "Proxy": target });
            remove(&mut s["serve"], "AllowFunnel", &place);
            // Somebody else changes something at the same moment.
            for part in ["TCP", "Web", "AllowFunnel"] {
                for (key, value) in s["meanwhile"][part]
                    .as_object()
                    .cloned()
                    .unwrap_or_default()
                {
                    s["serve"][part][key] = value;
                }
            }
            if let Some(path) = s["overwrites"]["file"].as_str() {
                std::fs::write(path, s["overwrites"]["text"].as_str().unwrap()).unwrap();
            }
            s["added"] = json!(true);
            std::fs::write(&file, s.to_string()).unwrap();
            if let Some(text) = s["warns"].as_str() {
                eprintln!("{text}");
            }
            println!("Available within your tailnet:\n\nhttps://{host}/\n|-- proxy {target}\n\nServe started and running in the background.");
        }
        ["serve", https, "--set-path=/", "off"] => {
            misbehave(dir, &s["on_off"]);
            let port = https.strip_prefix("--https=").unwrap().to_string();
            let place = format!("{host}:{port}");
            let handlers = &mut s["serve"]["Web"][&place]["Handlers"];
            match handlers.as_object_mut().map(|h| (h.remove("/"), h.len())) {
                Some((Some(_), 0)) => {
                    for (part, key) in [("Web", &place), ("TCP", &port), ("AllowFunnel", &place)] {
                        remove(&mut s["serve"], part, key);
                    }
                }
                Some((Some(_), _)) => {}
                _ => fail("error: failed to remove web serve: handler does not exist"),
            }
            std::fs::write(&file, s.to_string()).unwrap();
        }
        other => fail(&format!("the stand-in does not know {other:?}")),
    }
    std::process::exit(0)
}

/// Like Tailscale: an empty part disappears.
fn remove(serve: &mut Value, part: &str, key: &str) {
    if let Some(entries) = serve[part].as_object_mut() {
        entries.remove(key);
    }
    if serve[part].as_object().is_none_or(|e| e.is_empty()) {
        serve.as_object_mut().unwrap().remove(part);
    }
}

// ---------------------------------------------------------------------------
// The test
// ---------------------------------------------------------------------------

/// Removes everything at the end, also after a failure.
struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Root {
    fn case(&self, name: &str, state: Value) -> Case {
        let dir = self.0.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let program = self.install(&dir.join("bin"), PROGRAM, state);
        Case {
            home: BotHome::new(dir.join("home")),
            ts: tailscale_at(&program),
            program,
        }
    }

    /// Puts a stand-in into `dir`.
    fn install(&self, dir: &Path, name: &str, state: Value) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let program = dir.join(name);
        let original = self.0.join("original");
        // One file for all: a system that checks new programs does it only once.
        if std::fs::hard_link(&original, &program).is_err() {
            std::fs::copy(&original, &program).unwrap();
        }
        std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
        program
    }
}

fn nobody_answers(_: IpAddr, _: u16) -> bool {
    false
}

/// Only `program` can be found, also if it is missing.
fn tailscale_at(program: &Path) -> Tailscale {
    let program = OsString::from(program);
    Tailscale::new(Os::current(), move |name| match name {
        "JEO_BOT_TAILSCALE" => Some(program.clone()),
        _ => std::env::var_os(name),
    })
    .for_tests(Duration::from_secs(20), nobody_answers)
}

struct Case {
    program: PathBuf,
    home: BotHome,
    ts: Tailscale,
}

fn status_json() -> Value {
    json!({
        "Version": "1.102.2-t0abc",
        "BackendState": "Running",
        "CertDomains": [NAME],
        "Self": { "DNSName": "my-mac.example.ts.net.", "UserID": 7, "OS": "macOS", "TailscaleIPs": ["192.0.2.7"] },
        "User": { "7": { "LoginName": "Owner@example.com" } },
        "Peer": {
            "a": { "OS": "iOS", "Online": true, "UserID": 7 },
            "b": { "OS": "windows", "Online": true, "UserID": 7 },
            "c": { "OS": "android", "Online": false, "UserID": 7 },
        },
    })
}

fn state(serve: Value) -> Value {
    json!({ "status": status_json(), "serve": serve })
}

fn https_off() -> Value {
    let mut s = state(json!({}));
    s["status"]["CertDomains"] = json!(null);
    s
}

fn web(port: u16, path: &str, target: &str) -> Value {
    json!({
        "TCP": { port.to_string(): { "HTTPS": true } },
        "Web": { format!("{NAME}:{port}"): { "Handlers": { path: { "Proxy": target } } } },
    })
}

fn mine(port: u16) -> Value {
    web(port, "/", "http://127.0.0.1:4789")
}

fn ask() -> Ask<'static> {
    Ask {
        port: PORT,
        fixed: None,
        name: NAME,
        replace: None,
        has_devices: false,
    }
}

impl Case {
    fn dir(&self) -> &Path {
        self.program.parent().unwrap()
    }

    fn state(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir().join("state.json")).unwrap()).unwrap()
    }

    fn change(&self, change: impl Fn(&mut Value)) {
        let mut state = self.state();
        change(&mut state);
        std::fs::write(self.dir().join("state.json"), state.to_string()).unwrap();
    }

    /// The commands so far. Only the four that are allowed, and no secret for any of them.
    fn calls(&self) -> Vec<String> {
        let calls = std::fs::read_to_string(self.dir().join("calls.txt")).unwrap_or_default();
        let is_port = |p: &str| ["443", "8443", "9443", "10443"].contains(&p);
        let calls = calls.lines().map(|line| {
            let call = line
                .strip_prefix("clean ")
                .unwrap_or_else(|| panic!("{line}"));
            let allowed = match call.split(' ').collect::<Vec<_>>()[..] {
                ["status", "--json"] | ["serve", "status", "--json"] => true,
                ["serve", "--bg", https, to] => {
                    https.strip_prefix("--https=").is_some_and(is_port)
                        && to.starts_with("http://127.0.0.1:")
                }
                ["serve", https, "--set-path=/", "off"] => {
                    https.strip_prefix("--https=").is_some_and(is_port)
                }
                _ => false,
            };
            assert!(allowed, "{call}");
            call.to_string()
        });
        calls.collect()
    }

    fn changes(&self) -> Vec<String> {
        let mut calls = self.calls();
        calls.retain(|c| !c.ends_with("--json"));
        calls
    }

    fn config(&self) -> HostingConfigFile {
        self.home.load_hosting_config().unwrap().unwrap_or_default()
    }

    /// Asks again, without a remembered answer.
    fn look(&self, port: u16) -> PhoneStatus {
        let own = Own {
            port,
            config: &self.config(),
            fixed: None,
        };
        tailscale_at(&self.program).status(&own)
    }

    #[track_caller]
    fn switch_on(&self, ask: &Ask<'_>) -> PhoneAccess {
        let config = match self.ts.start(&self.home, ask) {
            Ok(config) => config,
            Err(status) => panic!("{status:?}"),
        };
        assert_eq!(config, self.config(), "saved");
        let phone = config.phone.unwrap();
        assert_eq!(config.public_origin, Some(phone.origin()));
        assert_eq!(self.look(ask.port).state, PhoneState::On);
        phone
    }

    /// `start` must end in `state` and save nothing.
    #[track_caller]
    fn refuses(&self, ts: &Tailscale, ask: &Ask<'_>, state: PhoneState) -> PhoneStatus {
        let before = self.config();
        let status = *ts.start(&self.home, ask).unwrap_err();
        assert_eq!(status.state, state, "{status:?}");
        assert_eq!(self.config(), before, "nothing is saved");
        status
    }

    fn switch_off(&self) -> Option<Left> {
        let block = close(&self.home).unwrap();
        let config = self.config();
        assert_eq!((config.public_origin, config.phone), (None, None));
        self.ts.remove(block.as_ref(), PORT)
    }

    /// Nothing that `beat` started is alive any more.
    #[track_caller]
    fn is_quiet(&self) {
        let beats = || std::fs::metadata(self.dir().join("beat.txt")).map_or(0, |m| m.len());
        std::thread::sleep(Duration::from_millis(100));
        let before = beats();
        assert!(before > 0, "it was running");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(beats(), before, "it is still running");
    }
}

fn on_and_off(root: &Root) {
    let c = root.case("on", state(json!({})));
    let phone = c.switch_on(&ask());
    assert_eq!((phone.host.as_str(), phone.https_port), (NAME, 443));
    assert_eq!(
        (phone.local_port, phone.made_here, phone.only_me),
        (PORT, true, true)
    );
    assert_eq!(phone.owner.len(), 32);
    let file = std::fs::read_to_string(c.home.hosting_config_path()).unwrap();
    assert!(!file.to_lowercase().contains("owner@"), "{file}");
    assert_eq!(
        c.calls()[..5],
        [
            "status --json",
            "serve status --json",
            ADD,
            "status --json",
            "serve status --json"
        ]
    );

    // The answer for the page, with the names of the specification.
    let status = serde_json::to_value(c.look(PORT)).unwrap();
    let expected = json!({
        "state": "on", "name": NAME, "url": URL, "port": 443,
        "note": null, "busy_port": null, "adopt": false,
        "old_name": null, "old_port": null, "other": null,
        "platform": Os::current(), "version": "1.102.2",
        "command": null, "in_terminal": false, "link": null, "message": null,
        "made_here": true, "only_me": true, "only_me_possible": true,
        "phones": 2, "phones_online": 1,
    });
    assert_eq!(status, expected);

    // Pressing twice changes nothing.
    c.switch_on(&ask());
    assert_eq!(c.changes(), [ADD]);

    assert_eq!(c.switch_off(), None);
    assert_eq!(c.changes(), [ADD, OFF]);
    assert_eq!(c.state()["serve"].to_string(), "{}", "as it was before");
    assert_eq!(c.look(PORT).state, PhoneState::Ready);
}

fn one_answer_is_enough_for_two_seconds(root: &Root) {
    let c = root.case("cache", state(json!({})));
    let own = Own {
        port: PORT,
        config: &HostingConfigFile::default(),
        fixed: None,
    };
    let start = Instant::now();
    for _ in 0..5 {
        assert_eq!(c.ts.status(&own).state, PhoneState::Ready);
    }
    if start.elapsed() < Duration::from_secs(2) {
        assert_eq!(c.calls().len(), 2);
    }
}

fn the_port_of_somebody_else_stays_as_it_is(root: &Root) {
    let blog = web(443, "/blog", "http://127.0.0.1:3000");
    let mut funnel = web(443, "/", "http://127.0.0.1:3000");
    funnel["AllowFunnel"] = json!({ "my-mac.example.ts.net:443": true });
    let terminal = json!({ "Foreground": { "s1": blog } });
    for (n, serve) in [blog, funnel, terminal].into_iter().enumerate() {
        let c = root.case(&format!("busy-{n}"), state(serve.clone()));
        let status = c.look(PORT);
        assert_eq!((status.port, status.busy_port), (Some(8443), Some(443)));
        assert_eq!(c.switch_on(&ask()).https_port, 8443);
        let mut now = c.state()["serve"].clone();
        for (part, key) in [("TCP", "8443"), ("Web", "my-mac.example.ts.net:8443")] {
            remove(&mut now, part, key);
        }
        assert_eq!(now, serve);
        assert_eq!(c.switch_off(), None);
        assert_eq!(c.state()["serve"], serve);
    }

    // Tailscale knows nothing about it, but a program of the owner answers there.
    let c = root.case("busy-program", state(json!({})));
    let ts = tailscale_at(&c.program).for_tests(Duration::from_secs(20), |ip, port| {
        assert_eq!(ip.to_string(), "192.0.2.7");
        port == 443
    });
    assert_eq!(
        ts.start(&c.home, &ask()).unwrap().phone.unwrap().https_port,
        8443
    );
}

fn an_entry_made_by_hand_is_used_and_stays(root: &Root) {
    for (n, has_devices) in [false, true].into_iter().enumerate() {
        let c = root.case(&format!("hand-{n}"), state(mine(443)));
        assert!(c.look(PORT).adopt);
        let phone = c.switch_on(&Ask {
            has_devices,
            ..ask()
        });
        assert_eq!((phone.made_here, phone.only_me), (false, !has_devices));
        let left = c.switch_off().unwrap();
        assert_eq!(left.command, format!("tailscale {OFF}"));
        assert_eq!(left.message, None);
        assert_eq!(c.changes(), [""; 0], "no command that changes something");
        assert_eq!(c.state()["serve"], mine(443));
        // Somebody who never pressed the button is told about it too.
        assert!(c.ts.remove(None, PORT).is_some());
        assert_eq!(c.ts.remove(None, 4800), None);
    }
}

fn the_link_for_https_is_found_at_once(root: &Root) {
    let c = root.case("link", https_off());
    assert_eq!(c.look(PORT).state, PhoneState::Ready);
    let start = Instant::now();
    let status = c.refuses(&c.ts, &ask(), PhoneState::HttpsOff);
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(status.link.as_deref(), Some(LOGIN_LINK));
    c.is_quiet();
    // It stays the state until somebody has agreed there.
    let config = c.config();
    let own = Own {
        port: PORT,
        config: &config,
        fixed: None,
    };
    let status = c.ts.status(&own);
    assert_eq!(
        (status.state, status.link.as_deref()),
        (PhoneState::HttpsOff, Some(LOGIN_LINK))
    );
    c.change(|s| s["status"] = status_json());
    c.switch_on(&ask());
}

fn without_a_usable_link_the_fixed_page_is_shown(root: &Root) {
    for (n, link) in [
        "https://login.example.com/f/serve",
        "https://login.tailscale.com/",
        "soon",
    ]
    .into_iter()
    .enumerate()
    {
        let c = root.case(&format!("foreign-{n}"), https_off());
        c.change(|s| {
            s["link"] = json!(link);
            s["link_ends"] = json!(true);
        });
        let status = c.refuses(&c.ts, &ask(), PhoneState::HttpsOff);
        assert_eq!(
            status.link.as_deref(),
            Some("https://login.tailscale.com/admin/dns")
        );
    }
    // An address without a certificate does not work, so it is taken back.
    let c = root.case("no-certificate", https_off());
    c.change(|s| s["old_version"] = json!(true));
    c.refuses(&c.ts, &ask(), PhoneState::HttpsOff);
    assert_eq!(c.changes(), [ADD, OFF]);
    assert_eq!(c.state()["serve"], json!({}));
}

fn a_good_exit_code_is_not_enough(root: &Root) {
    let c = root.case("nothing", state(json!({})));
    c.change(|s| s["on_add"] = json!("nothing"));
    let status = c.refuses(&c.ts, &ask(), PhoneState::Failed);
    assert_eq!(status.message.as_deref(), Some("the address is not there"));

    let c = root.case("other-target", state(json!({})));
    c.change(|s| s["other_target"] = json!("http://127.0.0.1:1"));
    c.refuses(&c.ts, &ask(), PhoneState::Failed);
    assert_eq!(
        c.changes(),
        [ADD],
        "what is there now is not ours to remove"
    );

    // The rest of the settings changed between the two looks: undone.
    let c = root.case("meanwhile", state(json!({})));
    let blog = web(8443, "/", "http://127.0.0.1:3000");
    c.change(|s| s["meanwhile"] = blog.clone());
    let status = c.refuses(&c.ts, &ask(), PhoneState::Failed);
    assert!(status.message.unwrap().contains("at the same moment"));
    assert_eq!(c.changes(), [ADD, OFF]);
    assert_eq!(c.state()["serve"], blog);

    // The new address is open to the whole internet: undone.
    let c = root.case("funnel-meanwhile", state(json!({})));
    let funnel = json!({ "AllowFunnel": { "my-mac.example.ts.net:443": true } });
    c.change(|s| s["meanwhile"] = funnel.clone());
    c.refuses(&c.ts, &ask(), PhoneState::Failed);
    assert_eq!(c.changes(), [ADD, OFF]);
    assert_eq!(c.state()["serve"], json!({}));

    // The address could not be saved: undone.
    let c = root.case("not-saved", state(json!({})));
    c.look(PORT);
    c.home.init().unwrap();
    let other = json!({ "version": 1, "public_origin": "https://bots.example.com" }).to_string();
    c.change(|s| s["overwrites"] = json!({ "file": c.home.hosting_config_path(), "text": other }));
    let status = *c.ts.start(&c.home, &ask()).unwrap_err();
    assert_eq!(status.state, PhoneState::Failed);
    assert!(status.message.unwrap().contains("another window"));
    assert_eq!(c.changes(), [ADD, OFF]);
    assert_eq!(c.state()["serve"], json!({}));
    assert_eq!(
        c.config().public_origin.as_deref(),
        Some("https://bots.example.com")
    );
}

/// Saving takes a moment, and the owner uses the port for something else by then.
fn an_undo_leaves_what_the_owner_changed_meanwhile(root: &Root) {
    let c = root.case("undo", state(json!({})));
    c.home.init().unwrap();
    let theirs = web(443, "/", "http://127.0.0.1:3000");
    let other = json!({ "version": 1, "public_origin": "https://bots.example.com" }).to_string();
    c.change(|s| {
        s["overwrites"] = json!({ "file": c.home.hosting_config_path(), "text": other });
        s["then"] = theirs.clone();
    });
    let status = *c.ts.start(&c.home, &ask()).unwrap_err();
    assert_eq!(status.state, PhoneState::Failed, "{status:?}");
    assert_eq!(c.state()["serve"], theirs);
    assert_eq!(c.changes(), [ADD]);
}

/// An answer without a word is not the same as "nothing is set".
fn silence_about_the_settings_is_no_free_port(root: &Root) {
    let theirs = web(443, "/", "http://127.0.0.1:3000");
    let c = root.case("silent-settings", state(theirs.clone()));
    c.change(|s| s["on_serve_status"] = json!("nothing"));
    let status = *c.ts.start(&c.home, &ask()).unwrap_err();
    assert_eq!(c.state()["serve"], theirs);
    assert_eq!(status.state, PhoneState::Failed, "{status:?}");
    assert!(c.changes().is_empty());
}

/// The computer gets another name between the look and the command. The owner has only seen the
/// old one in the line about the public list.
fn a_new_name_at_the_same_moment_is_not_used(root: &Root) {
    let c = root.case("renamed-meanwhile", state(json!({})));
    let mut renamed = status_json();
    renamed["Self"]["DNSName"] = json!("new-mac.example.ts.net.");
    renamed["CertDomains"] = json!(["new-mac.example.ts.net"]);
    c.change(|s| s["renamed"] = renamed.clone());
    c.refuses(&c.ts, &ask(), PhoneState::Failed);
    assert_eq!(c.changes(), [ADD, OFF]);
    assert_eq!(c.state()["serve"], json!({}));
}

/// Somebody edited the file and made a mistake. The message says where.
fn a_broken_file_is_named_and_left_alone(root: &Root) {
    let c = root.case("broken-file", state(json!({})));
    c.home.init().unwrap();
    for (phone, about) in [
        (json!({ "host": NAME }), "https_port"),
        (
            json!({
                "host": "other.example.ts.net", "https_port": 443, "local_port": PORT,
                "made_here": true, "only_me": true, "owner": "",
            }),
            "public_origin",
        ),
    ] {
        let text = json!({ "public_origin": URL, "phone": phone }).to_string();
        std::fs::write(c.home.hosting_config_path(), &text).unwrap();
        let status = *c.ts.start(&c.home, &ask()).unwrap_err();
        assert_eq!(status.state, PhoneState::Failed);
        let message = status.message.unwrap();
        assert!(
            message.starts_with("hosting.json: ") && message.contains(about),
            "{message}"
        );
        let now = std::fs::read_to_string(c.home.hosting_config_path()).unwrap();
        assert_eq!(now, text);
    }
    assert!(c.calls().is_empty());
}

/// If the look after the change fails, nobody knows any more who made the entry.
fn one_look_that_fails_leaves_nothing_behind(root: &Root) {
    let c = root.case("hiccup", state(json!({})));
    c.change(|s| s["hiccup"] = json!(true));
    assert!(c.switch_on(&ask()).made_here);
    assert_eq!(c.switch_off(), None);
    assert_eq!(c.state()["serve"], json!({}));
}

/// Made by hand on a port that `hosting.json` does not take.
fn an_entry_on_an_unusual_port_is_no_dead_end(root: &Root) {
    let c = root.case("unusual-port", state(mine(4443)));
    let phone = c.switch_on(&ask());
    assert_eq!((phone.https_port, phone.made_here), (443, true));
    assert_eq!(c.switch_off(), None);
    assert_eq!(c.state()["serve"], mine(4443));
}

fn a_warning_is_no_refusal(root: &Root) {
    let c = root.case("warning", state(json!({})));
    c.change(|s| s["warns"] = json!("could not write the log: permission denied"));
    c.switch_on(&ask());
}

fn a_program_that_never_ends_is_ended(root: &Root) {
    let limit = Duration::from_millis(1500);
    let short = |c: &Case| tailscale_at(&c.program).for_tests(limit, nobody_answers);
    for (part, how, expected) in [
        ("on_status", "wait", PhoneState::NotRunning),
        ("on_status", "chatter", PhoneState::NotRunning),
        ("on_serve_status", "wait", PhoneState::Timeout),
        ("on_add", "wait", PhoneState::Timeout),
        ("on_add", "child", PhoneState::Timeout),
        ("on_status", "one line", PhoneState::NotRunning),
        ("on_serve_status", "complaints", PhoneState::Timeout),
    ] {
        if cfg!(windows) && how == "child" {
            continue; // only the program itself is ended there
        }
        let c = root.case(&format!("{part}-{how}"), state(json!({})));
        assert_eq!(c.look(PORT).state, PhoneState::Ready);
        c.change(|s| s[part] = json!(how));
        let start = Instant::now();
        c.refuses(&short(&c), &ask(), expected);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
        c.is_quiet();
    }

    // A program that is out of reach hears that nobody listens to it any more.
    if cfg!(unix) {
        let c = root.case("stray", state(json!({})));
        c.change(|s| s["on_status"] = json!("stray"));
        assert_eq!(c.look(PORT).state, PhoneState::Ready);
        let note = c.dir().join("unheard.txt");
        for _ in 0..100 {
            if !note.exists() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        assert!(note.exists(), "still listened to");
    }

    let c = root.case("flood", state(json!({})));
    c.change(|s| s["on_status"] = json!("flood"));
    assert_eq!(c.look(PORT).state, PhoneState::NotRunning);
}

fn an_answer_that_makes_no_sense_has_a_state(root: &Root) {
    let c = root.case("answers", state(json!({})));
    for (key, value, expected) in [
        ("on_status", json!("nothing"), PhoneState::NotRunning),
        (
            "on_status",
            json!("{\"BackendState\":"),
            PhoneState::NotRunning,
        ),
        ("on_status", json!("{}"), PhoneState::NotRunning),
        (
            "on_status",
            json!("{\"BackendState\":\"Running\"}"),
            PhoneState::Failed,
        ),
        (
            "on_status",
            json!("{\"BackendState\":\"Stopped\"}"),
            PhoneState::Off,
        ),
        ("on_serve_status", json!("nothing"), PhoneState::Failed),
        ("on_serve_status", json!("null"), PhoneState::Ready),
        ("on_serve_status", json!("[1]"), PhoneState::Failed),
        (
            "refuses",
            json!("failed to connect to local Tailscale service; is Tailscale running?"),
            PhoneState::NotRunning,
        ),
        (
            "refuses",
            json!("401 Unauthorized: Tailscale already in use by PC\\somebody, pid 12"),
            PhoneState::OtherUser,
        ),
    ] {
        c.change(|s| s[key] = value.clone());
        assert_eq!(c.look(PORT).state, expected, "{key} {value}");
        c.change(|s| {
            s.as_object_mut().unwrap().remove(key);
        });
    }
    assert!(c.changes().is_empty());
}

fn a_user_without_permission_gets_the_command(root: &Root) {
    let c = root.case("operator", state(json!({})));
    c.change(|s| s["operator"] = json!(false));
    let program = OsString::from(&c.program);
    let linux = Tailscale::new(Os::Linux, |name| match name {
        "JEO_BOT_TAILSCALE" => Some(program.clone()),
        _ => std::env::var_os(name),
    })
    .for_tests(Duration::from_secs(20), nobody_answers);
    let status = c.refuses(&linux, &ask(), PhoneState::NoPermission);
    assert_eq!(
        status.command.as_deref(),
        Some("sudo tailscale set --operator=$USER")
    );
}

fn a_later_change_is_noticed_and_repaired(root: &Root) {
    // Another name. The entry of the old one stays: the command cannot remove it.
    let c = root.case("renamed", state(json!({})));
    c.switch_on(&ask());
    let new_name = "new-mac.example.ts.net";
    c.change(|s| {
        s["status"]["Self"]["DNSName"] = json!("new-mac.example.ts.net.");
        s["status"]["CertDomains"] = json!([new_name]);
    });
    let status = c.look(PORT);
    assert_eq!(status.state, PhoneState::AddressChanged);
    assert_eq!(status.old_name.as_deref(), Some(NAME));
    let status = c.refuses(&c.ts, &ask(), PhoneState::AddressChanged);
    assert_eq!(status.objection(NAME, None), Some("name_changed"));
    let phone = c.switch_on(&Ask {
        name: new_name,
        ..ask()
    });
    assert_eq!((phone.host.as_str(), phone.https_port), (new_name, 443));
    assert_eq!(c.switch_off(), None);

    // Another account.
    let c = root.case("account", state(json!({})));
    let first = c.switch_on(&ask());
    c.change(|s| s["status"]["User"]["7"]["LoginName"] = json!("second@example.com"));
    assert_eq!(c.look(PORT).state, PhoneState::AccountChanged);
    let second = c.switch_on(&ask());
    assert_ne!(first.owner, second.owner);
    assert!(second.made_here && second.only_me);
    assert_eq!(c.changes(), [ADD], "the entry was right already");

    // Another port of JeoBts, while something that is no JeoBts answers on the old one.
    let c = root.case("moved", state(json!({})));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let old_port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (n, stream) in server.incoming().enumerate() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 512]);
            let name = if n == 0 { "blog" } else { "jeo-bot" };
            let body = json!({ "status": "ok", "service": name }).to_string();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = stream.write_all((head + &body).as_bytes());
        }
    });
    c.switch_on(&Ask {
        port: old_port,
        ..ask()
    });
    let status = c.look(PORT);
    assert_eq!(
        (status.state, status.old_port),
        (PhoneState::PortMoved, Some(old_port))
    );
    assert_eq!(c.look(PORT).state, PhoneState::OtherWindow);
    c.refuses(&c.ts, &ask(), PhoneState::OtherWindow);
    // That window is closed now.
    let mut config = c.config();
    config.phone.as_mut().unwrap().local_port = 1;
    c.home.save_hosting_config(&config, None).unwrap();
    c.change(|s| s["serve"] = web(443, "/", "http://127.0.0.1:1"));
    assert_eq!(c.look(PORT).state, PhoneState::PortMoved);
    let phone = c.switch_on(&ask());
    assert_eq!((phone.https_port, phone.local_port), (443, PORT));

    // Removed, then switched on for the whole internet.
    c.change(|s| s["serve"] = json!({}));
    assert_eq!(c.look(PORT).state, PhoneState::Gone);
    c.switch_on(&ask());
    c.change(|s| s["serve"]["AllowFunnel"] = json!({ "my-mac.example.ts.net:443": true }));
    assert_eq!(c.look(PORT).state, PhoneState::FunnelOn);
    c.switch_on(&ask());
    assert_eq!(c.state()["serve"], mine(443));
}

fn what_the_owner_decided_is_not_changed(root: &Root) {
    let mut funnel = mine(443);
    funnel["AllowFunnel"] = json!({ "my-mac.example.ts.net:443": true });
    let raw = json!({ "TCP": { "8443": { "TCPForward": "127.0.0.1:4789" } } });
    for (n, (serve, expected)) in [
        (funnel, PhoneState::FunnelOn),
        (raw, PhoneState::UnsafeForward),
    ]
    .into_iter()
    .enumerate()
    {
        let c = root.case(&format!("owner-{n}"), state(serve.clone()));
        let status = c.refuses(&c.ts, &ask(), expected);
        assert!(status.command.is_some());
        assert_eq!(c.state()["serve"], serve);
        assert!(c.changes().is_empty());
    }

    // The address of another tunnel is only replaced when the owner says so.
    let c = root.case("tunnel", state(json!({})));
    let tunnel = "https://bots.example.com";
    let config = HostingConfigFile {
        public_origin: Some(tunnel.into()),
        device_ttl_days: 7,
        ..HostingConfigFile::default()
    };
    c.home.save_hosting_config(&config, None).unwrap();
    let status = c.refuses(&c.ts, &ask(), PhoneState::OtherAddress);
    assert_eq!(status.objection(NAME, None), Some("address_exists"));
    let fixed = Ask {
        fixed: Some(tunnel),
        ..ask()
    };
    c.refuses(&c.ts, &fixed, PhoneState::Fixed);
    assert!(c.changes().is_empty());
    c.switch_on(&Ask {
        replace: Some(tunnel),
        ..ask()
    });
    assert_eq!(c.config().device_ttl_days, 7, "other settings are kept");
}

fn switching_off_removes_only_what_is_still_ours(root: &Root) {
    // The owner put something else next to it.
    let c = root.case("off-blog", state(json!({})));
    c.switch_on(&ask());
    let blog = json!({ "Proxy": "http://127.0.0.1:3000" });
    c.change(|s| {
        s["serve"]["Web"]["my-mac.example.ts.net:443"]["Handlers"]["/blog"] = blog.clone()
    });
    let before = c.state();
    assert_eq!(c.switch_off().unwrap().message, None);
    assert_eq!(c.state(), before);

    // The owner uses the port for something else by now.
    let c = root.case("off-other", state(json!({})));
    c.switch_on(&ask());
    c.change(|s| s["serve"] = web(443, "/", "http://127.0.0.1:3000"));
    assert_eq!(c.switch_off(), None);
    assert_eq!(c.changes(), [ADD]);

    // JeoBts moved to another port, and the owner led the entry there by hand.
    let c = root.case("off-moved", state(json!({})));
    c.switch_on(&Ask {
        port: 4800,
        ..ask()
    });
    c.change(|s| s["serve"] = mine(443));
    assert_eq!(c.look(PORT).state, PhoneState::On);
    let left = c.switch_off().expect("it still leads to JeoBts");
    assert_eq!(
        (left.command, left.message),
        (format!("tailscale {OFF}"), None)
    );
    assert_eq!(c.state()["serve"], mine(443));

    // Tailscale is switched off.
    let c = root.case("off-stopped", state(json!({})));
    c.switch_on(&ask());
    c.change(|s| s["status"]["BackendState"] = json!("Stopped"));
    let left = c.switch_off().unwrap();
    assert_eq!(left.message.as_deref(), Some("Tailscale is not connected"));

    // Tailscale does not answer: the address is forgotten all the same.
    let c = root.case("off-silent", state(json!({})));
    c.switch_on(&ask());
    c.change(|s| s["refuses"] = json!("is Tailscale running?"));
    let left = c.switch_off().unwrap();
    assert_eq!(left.message.as_deref(), Some("is Tailscale running?"));
    assert_eq!(left.command, format!("tailscale {OFF}"));

    // It says yes and does nothing.
    let c = root.case("off-nothing", state(json!({})));
    c.switch_on(&ask());
    c.change(|s| s["on_off"] = json!("nothing"));
    assert!(c.switch_off().unwrap().message.is_some());
}

/// The rules for Windows, because they name no fixed place: `Program Files`, then `PATH`.
fn only_safe_places_are_searched(root: &Root) {
    let dir = root.0.join("search");
    let at = |name: &str| dir.join(name);
    let stopped = {
        let mut s = state(json!({}));
        s["status"]["BackendState"] = json!("Stopped");
        s
    };
    let install = |place: &str, state: &Value| {
        root.install(&at(place), "tailscale.exe", state.clone());
    };
    let was_asked = |place: &str| at(place).join("calls.txt").exists();
    let search = |path: &[PathBuf]| {
        let path = std::env::join_paths(path).unwrap();
        let program_files = at("files").into_os_string();
        let ts = Tailscale::new(Os::Windows, |name| match name {
            "ProgramFiles" | "ProgramW6432" => Some(program_files.clone()),
            "PATH" => Some(path.clone()),
            "JEO_BOT_TAILSCALE" => None,
            _ => std::env::var_os(name),
        });
        let config = HostingConfigFile::default();
        let own = Own {
            port: PORT,
            config: &config,
            fixed: None,
        };
        ts.for_tests(Duration::from_secs(20), nobody_answers)
            .status(&own)
            .state
    };

    // The current folder, by every name it has, and a script.
    install("here", &state(json!({})));
    install("here/bin", &state(json!({})));
    std::fs::create_dir_all(at("script")).unwrap();
    std::fs::write(at("script").join("tailscale.cmd"), "exit").unwrap();
    let before = std::env::current_dir().unwrap();
    std::env::set_current_dir(at("here")).unwrap();
    let relative = ["", ".", "bin"].map(PathBuf::from);
    let mut path = relative.to_vec();
    path.push(at("script"));
    let found = search(&path);
    std::env::set_current_dir(before).unwrap();
    assert_eq!(found, PhoneState::NotInstalled);
    assert!(!was_asked("here") && !was_asked("here/bin"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let open = std::fs::Permissions::from_mode(0o777);
        install("open-dir", &state(json!({})));
        std::fs::set_permissions(at("open-dir"), open.clone()).unwrap();
        std::fs::create_dir_all(at("open-file")).unwrap();
        let program = at("open-file").join("tailscale.exe");
        std::fs::copy(root.0.join("original"), &program).unwrap();
        std::fs::set_permissions(&program, open).unwrap();
        // Links in good places that lead there, one of them by way of another.
        let link = |place: &str, to: PathBuf| {
            std::fs::create_dir_all(at(place)).unwrap();
            std::os::unix::fs::symlink(to, at(place).join("tailscale.exe")).unwrap();
        };
        link("link", at("open-dir").join("tailscale.exe"));
        link("link-to-link", PathBuf::from("../link/tailscale.exe"));
        // Not a program at all.
        std::fs::create_dir_all(at("dir").join("tailscale.exe")).unwrap();
        std::fs::create_dir_all(at("plain")).unwrap();
        std::fs::write(at("plain").join("tailscale.exe"), "x").unwrap();
        let places = [
            "open-dir",
            "open-file",
            "link",
            "link-to-link",
            "dir",
            "plain",
        ];
        assert_eq!(search(&places.map(at)), PhoneState::NotInstalled);
        assert!(!was_asked("open-dir") && !was_asked("open-file"));
        // A link into a folder that is safe too, as Homebrew makes it.
        install("cellar", &stopped);
        link("brew", PathBuf::from("../cellar/tailscale.exe"));
        // The stand-in looks next to the link on macOS and next to itself on Linux.
        std::fs::write(at("brew").join("state.json"), stopped.to_string()).unwrap();
        assert_eq!(search(&[at("brew")]), PhoneState::Off);
    }

    // The first that is running wins, else the first that answers.
    install("files/Tailscale", &stopped);
    install("silent", &json!({ "refuses": "no" }));
    assert_eq!(search(&[at("silent")]), PhoneState::Off);
    install("running", &state(json!({})));
    install("never", &state(json!({})));
    let path = [at("silent"), at("running"), at("never")];
    assert_eq!(search(&path), PhoneState::Ready);
    assert!(was_asked("files/Tailscale") && was_asked("silent") && !was_asked("never"));
}

/// Asks from many places at once start no more programs than one does.
fn many_at_once_ask_one_after_the_other(root: &Root) {
    let c = root.case("many", state(json!({})));
    let start = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..30 {
            scope.spawn(|| {
                let own = Own {
                    port: PORT,
                    config: &HostingConfigFile::default(),
                    fixed: None,
                };
                assert_eq!(c.ts.status(&own).state, PhoneState::Ready);
            });
        }
    });
    if start.elapsed() < Duration::from_secs(2) {
        assert_eq!(c.calls().len(), 2);
    }
}

/// The variable names a file that is not there. Nothing else may be tried then.
fn a_missing_stand_in_is_no_reason_to_look_elsewhere(root: &Root) {
    let own = Own {
        port: PORT,
        config: &HostingConfigFile::default(),
        fixed: None,
    };
    for ts in [
        Tailscale::from_env(),
        tailscale_at(&root.0.join("missing").join(PROGRAM)),
        tailscale_at(Path::new("")),
        tailscale_at(Path::new(PROGRAM)),
    ] {
        assert_eq!(ts.status(&own).state, PhoneState::NotInstalled);
    }
}

fn main() {
    let me = std::env::current_exe().unwrap();
    if me.file_stem().is_some_and(|name| name == "tailscale") {
        stand_in(me.parent().unwrap());
    }
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == server::FLAG) {
        server::serve(Path::new(&args.next().unwrap()));
    }

    let root = Root(std::env::temp_dir().join(format!("jeobts-phone-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    std::fs::copy(&me, root.0.join("original")).unwrap();
    // Before the first thread starts: a secret that no command may see, and a place without a
    // program for everything that does not name its stand-in.
    std::env::set_var("SLACK_BOT_TOKEN", "SECRET");
    std::env::set_var("JEO_BOT_TAILSCALE", root.0.join("no-program").join(PROGRAM));

    type Test = (&'static str, fn(&Root));
    let tests: &[Test] = &[
        (
            "a_missing_stand_in",
            a_missing_stand_in_is_no_reason_to_look_elsewhere,
        ),
        ("on_and_off", on_and_off),
        ("one_answer", one_answer_is_enough_for_two_seconds),
        ("many", many_at_once_ask_one_after_the_other),
        ("busy_port", the_port_of_somebody_else_stays_as_it_is),
        ("made_by_hand", an_entry_made_by_hand_is_used_and_stays),
        ("link", the_link_for_https_is_found_at_once),
        ("no_link", without_a_usable_link_the_fixed_page_is_shown),
        ("exit_code", a_good_exit_code_is_not_enough),
        ("undo", an_undo_leaves_what_the_owner_changed_meanwhile),
        ("silent", silence_about_the_settings_is_no_free_port),
        ("new_name", a_new_name_at_the_same_moment_is_not_used),
        ("hiccup", one_look_that_fails_leaves_nothing_behind),
        ("broken_file", a_broken_file_is_named_and_left_alone),
        ("unusual_port", an_entry_on_an_unusual_port_is_no_dead_end),
        ("warning", a_warning_is_no_refusal),
        ("never_ends", a_program_that_never_ends_is_ended),
        ("nonsense", an_answer_that_makes_no_sense_has_a_state),
        ("permission", a_user_without_permission_gets_the_command),
        ("repairs", a_later_change_is_noticed_and_repaired),
        ("owner", what_the_owner_decided_is_not_changed),
        ("off", switching_off_removes_only_what_is_still_ours),
        ("search", only_safe_places_are_searched),
        ("server_on_off", server::on_a_phone_and_off),
        (
            "server_no_phone",
            server::a_network_without_a_phone_shows_where_to_get_tailscale,
        ),
        ("server_busy", server::one_job_at_a_time),
        (
            "server_typed_in",
            server::an_address_typed_in_during_a_start_wins,
        ),
        (
            "server_hangs",
            server::a_server_that_ends_takes_a_hanging_command_along,
        ),
        (
            "server_failure",
            server::a_failure_stays_until_the_next_press,
        ),
        ("server_link", server::the_link_comes_through_whole),
        ("server_by_hand", server::the_entry_of_the_owner_stays),
        (
            "server_stays",
            server::phones_are_out_also_when_tailscale_does_not_help,
        ),
        (
            "server_other",
            server::another_address_is_replaced_only_if_the_owner_says_so,
        ),
        (
            "server_list",
            server::the_list_shows_what_changed_while_jeobts_was_off,
        ),
        ("server_account", server::the_own_account_is_the_one_of_now),
    ];
    // `cargo test <name>` hands the name to every test program.
    let wanted: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-') && a.parse::<u32>().is_err())
        .collect();
    for (name, test) in tests {
        if wanted.is_empty() || wanted.iter().any(|w| name.contains(w.as_str())) {
            let start = Instant::now();
            test(&root);
            println!("test {name} ... ok ({} ms)", start.elapsed().as_millis());
        }
    }
}
