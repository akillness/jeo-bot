//! The stand-in behind a real server: `/api/ui/hosting/phone` and what a phone gets.
//!
//! The server is `jbs ui` in a process of its own, because the place of the program is a setting
//! of the process. That process is this test program once more.

use super::*;
use jeo_bot_orch::{serve_ui_with, ui_token_path, HostOptions, UiServeConfig};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const FLAG: &str = "--server";
const STATUS: &str = "/api/ui/hosting/phone";
const START: &str = "/api/ui/hosting/phone/start";
const STOP: &str = "/api/ui/hosting/phone/stop";
const CONFIG: &str = "/api/ui/hosting/config";

/// Serves until its input ends.
pub fn serve(home: &Path) -> ! {
    let home = BotHome::new(home.to_path_buf());
    home.init().unwrap();
    let host = HostOptions::default();
    let stop = Arc::clone(&host.shutdown);
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        stop.store(true, Ordering::Relaxed);
    });
    let config = UiServeConfig {
        port: 0,
        no_executor: true,
        ..UiServeConfig::default()
    };
    serve_ui_with(home, config, host).unwrap();
    std::process::exit(0)
}

/// The port of the server that left its token in `home`.
fn port_in(home: &Path) -> Option<u16> {
    std::fs::read_dir(home).ok()?.flatten().find_map(|file| {
        let name = file.file_name();
        let port = name.to_str()?.strip_prefix("ui-")?.strip_suffix(".token")?;
        port.parse().ok()
    })
}

struct Server<'c> {
    case: &'c Case,
    child: Child,
    port: u16,
    token: String,
    csrf: String,
}

impl Drop for Server<'_> {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl<'c> Server<'c> {
    fn start(case: &'c Case) -> Self {
        // Without an address of this computer nobody tries which ports are free there.
        case.change(|s| s["status"]["Self"]["TailscaleIPs"] = json!(null));
        let mut command = Command::new(std::env::current_exe().unwrap());
        let user_home = case.dir();
        command
            .arg(FLAG)
            .arg(&case.home.root)
            .env("JEO_BOT_TAILSCALE", &case.program)
            .env("HOME", user_home)
            .env("USERPROFILE", user_home)
            .stdin(Stdio::piped())
            .stderr(Stdio::null());
        let child = command.spawn().unwrap();
        let mut server = Self {
            case,
            child,
            port: wait_for(|| port_in(&case.home.root)),
            token: String::new(),
            csrf: String::new(),
        };
        // As `jbs mobile` does it.
        server.token = std::fs::read_to_string(ui_token_path(&case.home, server.port)).unwrap();
        // Not from the phone access: some cases are about who looks there first.
        let (_, state) = server.here("GET", "/api/ui/state", "");
        server.csrf = state["csrf_token"].as_str().unwrap().to_string();
        server
    }

    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, Value) {
        let mut request = format!("{method} {path} HTTP/1.1\r\n");
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        if !body.is_empty() {
            request.push_str("Content-Type: application/json\r\n");
        }
        request.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap_or(json!(body)))
    }

    /// Like a program on this computer that has the token.
    fn here(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let headers = [
            ("Host", &*format!("127.0.0.1:{}", self.port)),
            ("Authorization", &*format!("Bearer {}", self.token)),
            ("X-Jeo-Csrf-Token", &*self.csrf),
        ];
        self.send(method, path, &headers, body)
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.here("POST", path, &body.to_string())
    }

    #[track_caller]
    fn is_refused(&self, path: &str, body: Value, error: &str) -> Value {
        let (status, answer) = self.post(path, body);
        assert_eq!((status, &answer["error"]), (409, &json!(error)), "{answer}");
        answer
    }

    fn status(&self) -> Value {
        let (status, answer) = self.here("GET", STATUS, "");
        assert_eq!(status, 200, "{answer}");
        answer
    }

    /// Presses the button and waits for the end.
    #[track_caller]
    fn press(&self, body: Value) -> Value {
        let (status, answer) = self.post(START, body);
        assert_eq!((status, &answer["state"]), (202, &json!("working")));
        wait_for(|| Some(self.status()).filter(|s| s["state"] != "working"))
    }

    fn switch_off(&self) -> Value {
        let (status, answer) = self.post(STOP, json!({}));
        assert_eq!(status, 200, "{answer}");
        answer
    }

    /// A visitor that Tailscale passes on.
    fn visit(&self, method: &str, path: &str, account: &str, body: &str) -> (u16, Value) {
        let headers = [
            ("Host", NAME),
            ("X-Forwarded-Host", NAME),
            ("Origin", URL),
            ("Tailscale-User-Login", account),
        ];
        self.send(method, path, &headers, body)
    }

    fn pair(&self, label: &str) -> Value {
        let (_, code) = self.post("/api/ui/hosting/pair-code", json!({}));
        let body = json!({ "code": code["code"], "label": label }).to_string();
        let (status, answer) = self.visit("POST", "/api/ui/pair", "owner@example.com", &body);
        assert_eq!(status, 200, "{answer}");
        answer
    }

    /// Like Ctrl+C.
    fn stop(&mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
        assert!(!ui_token_path(&self.case.home, self.port).exists());
    }

    fn target(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

#[track_caller]
fn wait_for<T>(mut found: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < end, "it never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn press() -> Value {
    json!({ "name": NAME })
}

/// Saves that phone access is on, as an earlier run of JeoBts did.
fn was_on(case: &Case, change: impl Fn(&mut PhoneAccess)) {
    let mut phone = PhoneAccess {
        host: NAME.into(),
        https_port: 443,
        local_port: PORT,
        made_here: true,
        only_me: true,
        owner: "0".repeat(32),
    };
    change(&mut phone);
    let saved = case.home.update_hosting_config(|config| {
        config.public_origin = Some(phone.origin());
        config.phone = Some(phone.clone());
        Ok(true)
    });
    saved.unwrap();
}

fn needs_look(s: &Server<'_>) -> Value {
    s.here("GET", "/api/ui/state", "").1["phone_needs_look"].clone()
}

pub fn on_a_phone_and_off(root: &Root) {
    let c = root.case("server", state(json!({})));
    let mut s = Server::start(&c);
    let ready = s.status();
    assert_eq!(ready["state"], "ready");
    assert_eq!((&ready["name"], &ready["url"]), (&json!(NAME), &json!(URL)));
    assert_eq!(s.visit("GET", "/", "owner@example.com", "").0, 403);

    // The owner saw another name than the one that would go into the public list.
    let seen = json!({ "name": "old-name.example.ts.net" });
    let answer = s.is_refused(START, seen, "name_changed");
    assert_eq!(answer["name"], NAME);
    assert_eq!(c.changes(), [""; 0]);

    let on = s.press(press());
    let add = format!("serve --bg --https=443 {}", s.target());
    assert_eq!(c.changes(), [&*add]);
    for (key, value) in [
        ("state", json!("on")),
        ("url", json!(URL)),
        ("port", json!(443)),
        ("made_here", json!(true)),
        ("only_me", json!(true)),
        ("only_me_possible", json!(true)),
        ("devices", json!(0)),
        ("newest_device", json!(null)),
        // There are phones in the network, so the pairing code can be opened.
        ("phones", json!(2)),
        ("install_qr", json!(null)),
    ] {
        assert_eq!(on[key], value, "{key}: {on}");
    }
    assert_eq!(c.config().phone.unwrap().local_port, s.port);

    let paired = s.pair("Android");
    assert_eq!(paired["device"]["label"], "Android");
    let status = s.status();
    let newest = json!({ "id": paired["device"]["id"], "label": "Android" });
    assert_eq!(
        (&status["devices"], &status["newest_device"]),
        (&json!(1), &newest)
    );
    let (status, page) = s.visit("GET", "/", "mina@example.com", "");
    assert_eq!(status, 403);
    assert!(page.as_str().unwrap().starts_with("This page is private."));

    // Pressing twice changes nothing.
    assert_eq!(s.press(press())["state"], "on");
    assert_eq!(c.changes(), [&*add]);

    let off = s.switch_off();
    assert_eq!(
        (&off["state"], &off["left"]),
        (&json!("ready"), &json!(false))
    );
    assert_eq!(off["devices"], 1, "devices stay in the list");
    assert_eq!(c.changes(), [&*add, OFF]);
    assert_eq!(c.state()["serve"].to_string(), "{}", "as it was before");
    let (status, answer) = s.visit("GET", "/", "owner@example.com", "");
    assert_eq!(status, 403);
    assert_eq!(answer["error"], "public_address_not_saved");
    s.stop();
}

pub fn a_network_without_a_phone_shows_where_to_get_tailscale(root: &Root) {
    let c = root.case("server-no-phone", state(json!({})));
    c.change(|s| s["status"]["Peer"] = json!(null));
    let s = Server::start(&c);
    assert_eq!(s.status()["install_qr"], json!(null), "not before it is on");
    let on = s.press(press());
    let rows = jeo_bot_orch::qr::rows("https://tailscale.com/download");
    assert_eq!(
        (&on["phones"], &on["install_qr"]),
        (&json!(0), &json!(rows))
    );
    // This computer may be paired from a laptop.
    s.pair("Mac");
    assert_eq!(s.status()["install_qr"], json!(null));
}

pub fn one_job_at_a_time(root: &Root) {
    let c = root.case("server-busy", state(json!({})));
    c.change(|s| s["on_add"] = json!("slow"));
    let mut s = Server::start(&c);
    let (status, answer) = s.post(START, press());
    assert_eq!(status, 202, "{answer}");
    // Nobody waits for the end of it, and nobody gets in between.
    let status = s.status();
    assert_eq!(
        (&status["state"], &status["name"]),
        (&json!("working"), &json!(NAME))
    );
    s.is_refused(START, press(), "phone_busy");
    s.is_refused(STOP, json!({}), "phone_busy");
    s.is_refused(CONFIG, json!({ "phone_only_me": false }), "phone_busy");
    assert_eq!(c.config().phone, None);
    // The server ends in the middle of it. What it began is finished and saved.
    s.stop();
    assert_eq!(c.config().phone.unwrap().local_port, s.port);
    assert_eq!(c.state()["serve"], web(443, "/", &s.target()));
}

pub fn an_address_typed_in_during_a_start_wins(root: &Root) {
    let c = root.case("server-by-hand", state(json!({})));
    c.change(|s| s["on_add"] = json!("slow"));
    let s = Server::start(&c);
    assert_eq!(s.post(START, press()).0, 202);
    let address = "https://bots.example.com";
    assert_eq!(s.post(CONFIG, json!({ "public_origin": address })).0, 200);
    // At once, and not when the command is done.
    let asked = Instant::now();
    assert_eq!(s.status()["state"], "working");
    assert!(asked.elapsed() < Duration::from_secs(1));
    let end = wait_for(|| Some(s.status()).filter(|s| s["state"] != "working"));
    assert_eq!(end["state"], "failed");
    let config = c.config();
    assert_eq!(config.public_origin.as_deref(), Some(address));
    assert_eq!(config.phone, None);
    assert_eq!(c.state()["serve"].to_string(), "{}", "taken back");
}

pub fn a_server_that_ends_takes_a_hanging_command_along(root: &Root) {
    let c = root.case("server-hangs", state(json!({})));
    c.change(|s| s["on_add"] = json!("wait"));
    let mut s = Server::start(&c);
    assert_eq!(s.post(START, press()).0, 202);
    wait_for(|| c.dir().join("beat.txt").exists().then_some(()));
    let asked = Instant::now();
    s.stop();
    assert!(asked.elapsed() < Duration::from_secs(9), "before the grace");
    c.is_quiet();
    assert_eq!(c.config().phone, None);
}

pub fn a_failure_stays_until_the_next_press(root: &Root) {
    let c = root.case("server-failure", state(json!({})));
    c.change(|s| s["on_add"] = json!("nothing"));
    let s = Server::start(&c);
    let failed = s.press(press());
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["message"], "the address is not there");
    // Longer than an answer of Tailscale is reused.
    std::thread::sleep(Duration::from_millis(2100));
    let calls = c.calls().len();
    assert_eq!(s.status(), {
        let mut same = failed.clone();
        same["csrf_token"] = json!(s.csrf);
        same
    });
    assert_eq!(c.calls().len(), calls);
    assert_eq!(s.visit("GET", "/", "owner@example.com", "").0, 403);

    c.change(|s| s["on_add"] = json!(null));
    assert_eq!(s.press(press())["state"], "on");
    // What the owner does by hand ends it too.
    s.switch_off();
    c.change(|s| s["on_add"] = json!("nothing"));
    assert_eq!(s.press(press())["state"], "failed");
    let address = json!({ "public_origin": "https://bots.example.com" });
    assert_eq!(s.post(CONFIG, address).0, 200);
    let status = s.status();
    assert_eq!(status["state"], "other_address");
    assert_eq!(status["other"], "https://bots.example.com");
}

pub fn the_link_comes_through_whole(root: &Root) {
    let c = root.case("server-link", https_off());
    let s = Server::start(&c);
    let off = s.press(press());
    assert_eq!(
        (&off["state"], &off["link"]),
        (&json!("https_off"), &json!(LOGIN_LINK))
    );
    // Somebody agrees there. The page sees it and presses again.
    c.change(|s| s["status"]["CertDomains"] = json!([NAME]));
    wait_for(|| (s.status()["state"] == "ready").then_some(()));
    assert_eq!(s.press(press())["state"], "on");
}

pub fn the_entry_of_the_owner_stays(root: &Root) {
    let c = root.case("server-hand", state(json!({})));
    let s = Server::start(&c);
    let by_hand = web(443, "/", &s.target());
    c.change(|state| state["serve"] = by_hand.clone());
    // As the guide of today says: saved by hand, and a device of the family is paired.
    assert_eq!(s.post(CONFIG, json!({ "public_origin": URL })).0, 200);
    s.pair("iPhone");
    let ready = wait_for(|| Some(s.status()).filter(|s| s["adopt"] == true));
    assert_eq!(ready["state"], "ready");
    let on = s.press(press());
    let expected = [
        ("state", json!("on")),
        ("made_here", json!(false)),
        ("only_me", json!(false)),
    ];
    for (key, value) in expected {
        assert_eq!(on[key], value, "{key}: {on}");
    }
    let off = s.switch_off();
    assert_eq!(
        (&off["left"], &off["message"]),
        (&json!(true), &json!(null))
    );
    assert_eq!(off["command"], format!("tailscale {OFF}"));
    assert_eq!(c.changes(), [""; 0], "no command that changes something");
    assert_eq!(c.state()["serve"], by_hand);
}

pub fn phones_are_out_also_when_tailscale_does_not_help(root: &Root) {
    let c = root.case("server-stays", state(json!({})));
    let s = Server::start(&c);
    assert_eq!(s.press(press())["state"], "on");
    c.change(|s| s["on_off"] = json!("nothing"));
    let off = s.switch_off();
    assert_eq!(off["left"], true);
    assert!(
        off["message"].is_string(),
        "JeoBts made it, so why is it there? {off}"
    );
    assert_eq!(s.visit("GET", "/", "owner@example.com", "").0, 403);
    let config = c.config();
    assert_eq!((config.public_origin, config.phone), (None, None));
}

pub fn another_address_takes_the_entry_of_jeobts_away(root: &Root) {
    let c = root.case("server-moves", state(json!({})));
    let s = Server::start(&c);
    let save = |origin: Value| s.post(CONFIG, json!({ "public_origin": origin }));
    let other = json!("https://bots.example.com");
    assert_eq!(s.press(press())["state"], "on");
    // The same address is no other one, and one that is refused changes nothing.
    assert_eq!(save(json!(URL)).0, 200);
    assert_eq!(save(json!("http://bots.example.com")).0, 400);
    let old = json!({ "public_origin": other, "expected_updated_at": "yesterday" });
    s.is_refused(CONFIG, old, "conflict");
    assert!(c.config().phone.is_some());
    assert_eq!(c.changes().len(), 1);

    for origin in [other.clone(), json!(null)] {
        assert_eq!(
            s.press(json!({ "name": NAME, "replace": other }))["state"],
            "on"
        );
        let (status, answer) = save(origin.clone());
        assert_eq!((status, &answer["public_origin"]), (200, &origin));
        assert_eq!(c.changes().last().unwrap(), OFF);
        assert_eq!(c.state()["serve"].to_string(), "{}", "as it was before");
        assert_eq!(c.config().phone, None);
    }

    // Tailscale does nothing: the address is saved, and the owner hears what is left.
    assert_eq!(s.press(press())["state"], "on");
    c.change(|s| s["on_off"] = json!("nothing"));
    let left = s.is_refused(
        CONFIG,
        json!({ "public_origin": other }),
        "phone_entry_left",
    );
    let command = format!("tailscale {OFF}");
    assert_eq!(left["command"], command);
    let message = left["message"].as_str().unwrap();
    assert!(message.starts_with("The address is saved") && message.ends_with(&command));
    assert_eq!(c.config().public_origin.as_deref(), other.as_str());
    assert_eq!(s.visit("GET", "/", "owner@example.com", "").0, 403);

    // What somebody else made is not touched, and neither is what somebody has changed.
    let c = root.case("server-moves-hand", state(json!({})));
    let s = Server::start(&c);
    let by_hand = web(443, "/", &s.target());
    c.change(|state| state["serve"] = by_hand.clone());
    assert_eq!(s.press(press())["made_here"], false);
    let save = json!({ "public_origin": other });
    assert_eq!(s.post(CONFIG, save.clone()).0, 200);
    assert_eq!(c.changes(), [""; 0]);
    assert_eq!(c.state()["serve"], by_hand);

    let c = root.case("server-moves-changed", state(json!({})));
    let s = Server::start(&c);
    assert_eq!(s.press(press())["state"], "on");
    let blog = json!({ "Proxy": "http://127.0.0.1:3000" });
    c.change(|s| {
        s["serve"]["Web"]["my-mac.example.ts.net:443"]["Handlers"]["/blog"] = blog.clone()
    });
    let left = s.is_refused(CONFIG, save, "phone_entry_left");
    assert!(left["message"]
        .as_str()
        .unwrap()
        .contains("changed it since"));
    assert_eq!(c.changes().len(), 1, "only the one that made it");
}

pub fn another_address_is_replaced_only_if_the_owner_says_so(root: &Root) {
    let c = root.case("server-other", state(json!({})));
    let other = "https://bots.example.com";
    let saved = c.home.update_hosting_config(|config| {
        config.public_origin = Some(other.into());
        Ok(true)
    });
    saved.unwrap();
    let s = Server::start(&c);
    let status = s.status();
    assert_eq!(
        (&status["state"], &status["other"]),
        (&json!("other_address"), &json!(other))
    );
    let answer = s.is_refused(START, press(), "address_exists");
    assert_eq!(answer["other"], other);
    let wrong = json!({ "name": NAME, "replace": "https://old.example.com" });
    s.is_refused(START, wrong, "address_exists");
    assert_eq!(c.changes(), [""; 0]);
    assert_eq!(
        s.press(json!({ "name": NAME, "replace": other }))["state"],
        "on"
    );
    assert_eq!(c.config().public_origin.as_deref(), Some(URL));
}

pub fn the_list_shows_what_changed_while_jeobts_was_off(root: &Root) {
    // Without phone access nobody asks Tailscale anything.
    let c = root.case("server-quiet", state(json!({})));
    let mut s = Server::start(&c);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(needs_look(&s), false);
    s.stop();
    assert!(!c.dir().join("calls.txt").exists());

    let c = root.case("server-gone", state(json!({})));
    was_on(&c, |phone| phone.only_me = false);
    let s = Server::start(&c);
    wait_for(|| (needs_look(&s) == true).then_some(()));
    assert_eq!(s.status()["state"], "gone");
    assert_eq!(s.press(press())["state"], "on");
    assert_eq!(needs_look(&s), false);
}

pub fn the_own_account_is_the_one_of_now(root: &Root) {
    let c = root.case("server-account", state(json!({})));
    let s = Server::start(&c);
    c.change(|state| state["serve"] = web(443, "/", &s.target()));
    s.press(press());
    // Another account since then, while everybody in the network may come in.
    let off = json!({ "phone_only_me": false });
    assert_eq!(s.post(CONFIG, off).0, 200);
    c.change(|state| state["status"]["User"]["7"]["LoginName"] = json!("New@example.com"));
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(s.visit("GET", "/", "mina@example.com", "").0, 200);

    let (status, answer) = s.post(CONFIG, json!({ "phone_only_me": true }));
    assert_eq!(
        (status, &answer["config"]["phone"]["only_me"]),
        (200, &json!(true))
    );
    assert_eq!(s.status()["state"], "on");
    for (account, status) in [
        ("new@example.com", 200),
        ("owner@example.com", 403),
        ("mina@example.com", 403),
    ] {
        assert_eq!(s.visit("GET", "/", account, "").0, status, "{account}");
    }
    // A computer that belongs to nobody has no account to compare with.
    let off = json!({ "phone_only_me": false });
    assert_eq!(s.post(CONFIG, off).0, 200);
    c.change(|state| state["status"]["Self"]["Tags"] = json!(["tag:bots"]));
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(s.status()["only_me_possible"], false);
    s.is_refused(
        CONFIG,
        json!({ "phone_only_me": true }),
        "only_me_not_possible",
    );
}
