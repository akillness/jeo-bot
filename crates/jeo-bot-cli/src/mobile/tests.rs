//! The questions of `jbs mobile` and what it answers, against a stand-in for JeoBts. Whole runs
//! against a real JeoBts are in `tests/mobile.rs`.

use super::*;
use std::cell::RefCell;
use std::io::Read;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const NAME: &str = "my-mac.example.ts.net";
const URL: &str = "https://my-mac.example.ts.net";
const OTHER: &str = "https://bots.example.com";
const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// What the stand-in knows.
struct Desk {
    token: &'static str,
    phone: Value,
    /// How things stand after a start.
    after: Value,
    /// Errors that the next starts get, with what changed meanwhile.
    refusals: Vec<(Value, Value)>,
    /// `POST <path> <body>`
    posts: Vec<String>,
    /// The tokens that came.
    tokens: Vec<String>,
    expires_in_secs: u64,
    /// The status of a file of the page.
    page: u16,
    /// JeoBts 0.0.4 did not.
    proves: bool,
    hosting: Value,
}

struct Stand {
    desk: Arc<Mutex<Desk>>,
    port: u16,
    home: BotHome,
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home.root);
    }
}

fn phone(state: &str) -> Value {
    json!({
        "state": state, "name": NAME, "url": URL, "port": 443, "note": null, "busy_port": null,
        "adopt": false, "old_name": null, "old_port": null, "other": null, "platform": "macos",
        "version": "1.102.2", "command": null, "in_terminal": false, "link": null,
        "message": null, "made_here": true, "only_me": true, "only_me_possible": true,
        "phones": 1, "phones_online": 1, "devices": 0, "newest_device": null,
        "running_as_service": true, "install_qr": null, "csrf_token": "csrf-1",
    })
}

fn with(state: &str, changes: Value) -> Value {
    let mut phone = phone(state);
    for (key, value) in changes.as_object().unwrap() {
        phone[key] = value.clone();
    }
    phone
}

impl Stand {
    fn new(phone: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let id = jeo_bot_store::random_hex(6).unwrap();
        let home = BotHome::new(std::env::temp_dir().join(format!("jbs-mobile-{id}")));
        home.init().unwrap();
        save_token(&home.token_path(), TOKEN);
        let desk = Arc::new(Mutex::new(Desk {
            token: TOKEN,
            phone,
            after: self::phone("on"),
            refusals: Vec::new(),
            posts: Vec::new(),
            tokens: Vec::new(),
            expires_in_secs: 300,
            page: 200,
            proves: true,
            hosting: json!({
                "config": { "phone": { "made_here": true } },
                "public_origin": URL,
                "devices": [{ "id": "dev-1", "label": "Old iPhone" }],
            }),
        }));
        let (answers, home_of) = (Arc::clone(&desk), home.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = answer(stream, &answers, &home_of);
            }
        });
        Self { desk, port, home }
    }

    fn change(&self, change: impl FnOnce(&mut Desk)) {
        change(&mut self.desk.lock().unwrap());
    }

    fn starts(&self) -> Vec<Value> {
        let desk = self.desk.lock().unwrap();
        let bodies = desk.posts.iter();
        bodies
            .filter_map(|post| post.strip_prefix(&format!("{START} ")))
            .map(|body| serde_json::from_str(body).unwrap())
            .collect()
    }
}

fn save_token(path: &std::path::Path, token: &str) {
    jeo_bot_store::write_private_file(path, token.as_bytes()).unwrap();
}

fn answer(mut stream: std::net::TcpStream, desk: &Mutex<Desk>, home: &BotHome) -> io::Result<()> {
    let mut raw = Vec::new();
    let mut part = [0; 4096];
    let (head, body) = loop {
        let n = stream.read(&mut part)?;
        raw.extend_from_slice(&part[..n]);
        let request = String::from_utf8_lossy(&raw).into_owned();
        let Some((head, body)) = request.split_once("\r\n\r\n") else {
            if n == 0 {
                return Ok(());
            }
            continue;
        };
        let length = head
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length: "));
        if body.len() >= length.map_or(0, |l| l.parse().unwrap()) {
            break (head.to_string(), body.to_string());
        }
    };
    let mut words = head.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let mut desk = desk.lock().unwrap();
    let token = head
        .lines()
        .find_map(|l| l.strip_prefix("Authorization: Bearer "));
    desk.tokens.extend(token.map(str::to_string));
    if method == "POST" {
        assert!(head.contains("X-Jeo-Csrf-Token: csrf-1"), "{head}");
        desk.posts.push(format!("{path} {body}"));
    }
    let (status, answer) = match path {
        "/healthz" => {
            let port = stream.local_addr()?.port();
            let nonce = query.strip_prefix("nonce=").unwrap();
            let proof = jeo_bot_orch::home_proof::home_proof(home, port, nonce);
            let proof = proof.filter(|_| desk.proves);
            let says = json!({ "status": "ok", "service": "jeo-bot", "proof": proof });
            (200, says)
        }
        "/sw.js" => (desk.page, Value::Null),
        _ if token != Some(desk.token) => (401, json!({ "error": "unauthorized" })),
        // A JeoBts of an earlier version.
        STATUS if desk.phone.is_null() => (404, json!({ "error": "not_found" })),
        STATUS => (200, desk.phone.clone()),
        START | STOP if !desk.refusals.is_empty() => {
            let (error, now) = desk.refusals.remove(0);
            desk.phone = now;
            (409, error)
        }
        START => {
            desk.phone = desk.after.clone();
            (202, with("working", json!({})))
        }
        STOP => (200, desk.after.clone()),
        PAIR_CODE => {
            let url = format!("{URL}/#pair=ABCDE-FGHJK");
            let code = json!({ "code": "ABCDE-FGHJK", "qr": qr::rows(&url), "url": url,
                "expires_in_secs": desk.expires_in_secs, "is_public": true });
            (200, code)
        }
        HOSTING => (200, desk.hosting.clone()),
        _ => (404, json!({ "error": "not_found" })),
    };
    let body = answer.to_string();
    write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// One run of the command. `typed` is what comes in: from a person, or through a pipe.
#[derive(Debug)]
struct Run {
    says: String,
    /// What is left to do, if something is.
    left: Option<String>,
    started_on: Vec<u16>,
}

fn call_with(stand: &Stand, args: &str, typed: &str, set: impl Fn(&mut Screen<'_>)) -> Run {
    call_next_to(Service::Missing, stand, args, typed, set)
}

fn call_next_to(
    service: Service,
    stand: &Stand,
    args: &str,
    typed: &str,
    set: impl Fn(&mut Screen<'_>),
) -> Run {
    let mut args: Vec<String> = args.split_whitespace().map(str::to_string).collect();
    if !args.iter().any(|a| a == "--port") {
        args.extend(["--port".to_string(), stand.port.to_string()]);
    }
    let lang = match has_flag(&args, "--korean") {
        true => Lang::Ko,
        false => Lang::En,
    };
    let wish = Wish::read(&args, lang).unwrap();
    let started_on = RefCell::new(Vec::new());
    let start_service = |port| {
        started_on.borrow_mut().push(port);
        Err("the service was started".to_string())
    };
    let job = Job {
        home: &stand.home,
        wish: &wish,
        service,
        start_service: &start_service,
    };
    let mut out = Vec::new();
    let mut screen = Screen {
        input: &mut typed.as_bytes(),
        out: &mut out,
        is_terminal: true,
        has_colours: true,
        size: None,
    };
    set(&mut screen);
    let left = match job.run(&mut screen) {
        Ok(()) => None,
        Err(Halt::Say(text) | Halt::Unasked(text)) => Some(text),
        Err(Halt::Io(e)) => panic!("{e}"),
    };
    Run {
        says: String::from_utf8(out).unwrap(),
        left,
        started_on: started_on.into_inner(),
    }
}

fn call(stand: &Stand, args: &str, typed: &str) -> Run {
    call_with(stand, args, typed, |_| {})
}

#[test]
fn the_name_goes_public_only_after_a_yes() {
    let s = Stand::new(phone("ready"));
    for no in ["n\n", "\n", "", "what?\n"] {
        let run = call(&s, "--no-wait", no);
        assert!(run.says.contains(NAME), "{}", run.says);
        assert!(run.says.contains("Continue? [y/N] "), "{}", run.says);
        assert_eq!(run.left.as_deref(), Some("Nothing was changed."), "{no:?}");
        assert_eq!(s.starts(), [json!(null); 0], "{no:?}");
    }
    let run = call(&s, "--no-wait", "y\n");
    assert_eq!(run.left, None);
    assert_eq!(s.starts(), [json!({ "name": NAME, "replace": null })]);
    assert!(run.says.contains("ABCDE-FGHJK   (valid for 5 minutes"));
    assert!(!run.says.contains(TOKEN) && !run.says.contains("csrf-1"));
}

#[test]
fn text_from_a_pipe_is_no_answer() {
    for phone in [phone("ready"), with("ready", json!({ "other": OTHER }))] {
        let s = Stand::new(phone);
        let run = call_with(&s, "--no-wait", "y\ny\n", |screen| {
            screen.is_terminal = false;
        });
        assert!(run.left.is_some());
        assert!(!run.says.contains("[y/N]"), "{}", run.says);
        assert_eq!(s.starts(), [json!(null); 0]);
    }
    let s = Stand::new(phone("ready"));
    let run = call_with(&s, "--yes --no-wait", "", |screen| {
        screen.is_terminal = false;
    });
    assert_eq!((run.left, s.starts().len()), (None, 1));
    assert!(run.says.contains(NAME), "what was agreed to is shown");

    // A script gets JSON and no question, also in a terminal.
    let s = Stand::new(phone("ready"));
    let run = call(&s, "--json", "y\n");
    let shown: Value = serde_json::from_str(&run.says).unwrap();
    assert_eq!(shown["state"], "ready");
    assert!(run.left.unwrap().contains("--yes"));
    assert_eq!(s.starts(), [json!(null); 0]);
}

#[test]
fn an_address_of_another_tunnel_is_kept_or_replaced() {
    for state in ["other_address", "https_off", "failed"] {
        let s = Stand::new(with(state, json!({ "other": OTHER })));
        // `--yes` is about the public list. This question comes all the same.
        let kept = call(&s, "--yes --no-wait", "n\n");
        assert_eq!(kept.left, None, "{state}");
        assert!(kept.says.contains(&format!("Address:  {OTHER}")));
        assert!(!kept.says.contains("Tailscale must be on"));
        assert_eq!(s.starts(), [json!(null); 0], "{state}");

        let changed = call(&s, "--no-wait", "y\ny\n");
        assert_eq!(changed.left, None, "{state}");
        assert!(changed.says.contains(&format!("It is {OTHER}.")));
        assert_eq!(s.starts(), [json!({ "name": NAME, "replace": OTHER })]);
        s.change(|desk| desk.phone = with(state, json!({ "other": OTHER })));
        let no = call(&s, "--no-wait", "y\nn\n");
        assert_eq!(no.left.as_deref(), Some("Nothing was changed."));
        assert_eq!(s.starts().len(), 1);
    }
}

#[test]
fn another_account_is_a_question_and_a_repair_is_none() {
    let s = Stand::new(phone("account_changed"));
    let no = call(&s, "--yes --no-wait", "n\n");
    assert!(no
        .says
        .contains("Phones with the earlier account are refused."));
    assert_eq!(no.left.as_deref(), Some("Nothing was changed."));
    assert_eq!(s.starts().len(), 0);
    assert_eq!(call(&s, "--no-wait", "y\n").left, None);
    assert_eq!(s.starts().len(), 1);

    // The name of these is in the public list already.
    let old_port = json!({ "old_port": 4790 });
    for (state, more) in [
        ("gone", json!({})),
        ("port_moved", old_port),
        ("funnel_on", json!({})),
    ] {
        let s = Stand::new(with(state, more));
        let run = call_with(&s, "--no-wait", "", |screen| screen.is_terminal = false);
        assert_eq!(run.left, None, "{state}");
        assert!(!run.says.contains("public list"), "{state}: {}", run.says);
        assert_eq!(s.starts().len(), 1, "{state}");
    }
    let adopt = Stand::new(with("ready", json!({ "adopt": true })));
    let run = call_with(&adopt, "--no-wait", "", |screen| screen.is_terminal = false);
    assert_eq!((run.left, adopt.starts().len()), (None, 1));
    assert!(run.says.contains("connected devices stay connected"));
    assert!(!run.says.contains("Making the address"), "{}", run.says);
}

#[test]
fn what_changed_meanwhile_is_shown_before_it_is_used() {
    let s = Stand::new(phone("ready"));
    let new_name = "new-mac.example.ts.net";
    let refused = json!({ "error": "name_changed" });
    let now = with("ready", json!({ "name": new_name }));
    s.change(|desk| desk.refusals = vec![(refused, now)]);
    let run = call(&s, "--no-wait", "y\ny\n");
    assert_eq!(run.left, None);
    let names: Vec<Value> = s.starts().iter().map(|b| b["name"].clone()).collect();
    assert_eq!(names, [NAME, new_name]);
    assert!(run.says.find(NAME) < run.says.find(new_name));
}

#[test]
fn a_step_of_the_owner_is_shown_and_nothing_is_started() {
    let entry = "tailscale funnel --https=443 off";
    for (state, more, shown) in [
        (
            "not_installed",
            json!({ "name": null, "link": DOWNLOAD_PAGE }),
            DOWNLOAD_PAGE,
        ),
        (
            "not_running",
            json!({ "name": null, "command": "sudo systemctl start tailscaled" }),
            "systemctl",
        ),
        ("off", json!({}), "Tailscale menu"),
        ("signed_out", json!({ "name": null }), "Sign in"),
        ("no_port", json!({}), "10443"),
        ("fixed", json!({ "other": OTHER }), OTHER),
        (
            "other_window",
            json!({ "old_port": 4790 }),
            "jbs mobile --port 4790",
        ),
        ("funnel_on", json!({ "command": entry }), entry),
        (
            "funnel_on",
            json!({ "in_terminal": true }),
            "close that window",
        ),
        ("unsafe_forward", json!({}), "looks like this computer"),
    ] {
        let s = Stand::new(with(state, more));
        let run = call(&s, "--yes --no-wait", "y\ny\n");
        let left = run.left.unwrap();
        let shown = shown.replace("looks", "look");
        assert!(left.contains(&shown), "{state}: {left}");
        let has_end = left.ends_with("\n\nThen run this command again.");
        assert_eq!(has_end, !matches!(state, "fixed" | "other_window"));
        assert_eq!(s.starts().len(), 0, "{state}");
    }
    // One that comes out of the start itself.
    let link = "https://login.tailscale.com/f/serve?node=n1";
    for (state, more, shown) in [
        ("https_off", json!({ "link": link }), link),
        (
            "failed",
            json!({ "message": "no \u{1b}[31mluck" }),
            "Tailscale said: \"no luck\"",
        ),
        ("timeout", json!({}), "in time"),
        (
            "no_permission",
            json!({ "command": "sudo tailscale set --operator=$USER" }),
            "--operator",
        ),
        // It ended without a reason.
        ("ready", json!({}), "That did not work"),
    ] {
        let s = Stand::new(phone("ready"));
        s.change(|desk| desk.after = with(state, more));
        let run = call(&s, "--yes --json", "");
        let left = run.left.unwrap();
        assert!(left.contains(shown), "{state}: {left}");
        let json: Value = serde_json::from_str(&run.says).unwrap();
        assert_eq!((&json["state"], json.get("code")), (&json!(state), None));
        assert_eq!(s.starts().len(), 1, "{state}");
    }
}

#[test]
fn the_window_decides_how_the_code_is_shown() {
    let s = Stand::new(phone("on"));
    let link = format!("{URL}/#pair=ABCDE-FGHJK");
    let rows = qr::rows(&link).unwrap();
    let width = rows.len() + QR_EDGE;
    let shown = |columns: usize, lines: usize, has_colours: bool| {
        let run = call_with(&s, "--no-wait", "", |screen| {
            screen.size = Some((columns, lines));
            screen.has_colours = has_colours;
        });
        assert_eq!(run.left, None);
        run.says
    };
    for colours in [true, false] {
        // The usual window has 24 lines. The code is the last thing in it, and stays in sight
        // with the line below it.
        let wide = shown(width, 24, colours);
        assert!(wide.ends_with(&qr::terminal(&rows, colours)), "{wide}");
        assert!(!wide.contains(&link));
        assert_eq!(wide.contains('\u{1b}'), colours);
    }
    let lines = width.div_ceil(2);
    for (columns, lines) in [(width - 1, 24), (80, lines)] {
        let small = shown(columns, lines, true);
        assert!(small.contains(&link) && small.contains("ABCDE-FGHJK   ("));
        assert!(!small.contains('\u{2588}') && !small.contains('\u{1b}'));
        assert!(small.contains("A larger window"), "{small}");
    }
}

#[test]
fn lines_break_at_spaces_and_commands_stay_whole() {
    let text =
        "Tailscale is switched off on it. Open it:\n\n  sudo tailscale set --operator=$USER\n";
    assert_eq!(words::fold(text, 80), text);
    assert_eq!(
        words::fold(text, 20),
        "Tailscale is\nswitched off on it.\nOpen it:\n\n  sudo tailscale set --operator=$USER\n"
    );
    // Hangul takes two columns.
    assert_eq!(
        words::fold("주소를 만드는 중... 몇 초", 14),
        "주소를 만드는\n중... 몇 초"
    );
    assert_eq!(
        words::fold(&format!("Address:  {URL}/"), 20),
        format!("Address:\n{URL}/")
    );
    // Commands with what they do next to them.
    let start = words::fold(words::how_to_start(Lang::En), 40);
    let below = "\n  jbs ui\n      in a terminal window that stays\n      open";
    assert!(start.ends_with(below), "{start}");

    // A whole run in a narrow window, questions too. Outside of a window a sentence stays on one
    // line, so that a script finds it.
    let sentence = "Nobody can open JeoBts with it.";
    for (korean, install) in [("", Value::Null), (" --korean", json!(["1"]))] {
        let s = Stand::new(phone("ready"));
        let on = json!({ "install_qr": install, "phones_online": 0 });
        s.change(|desk| desk.after = with("on", on));
        let run = call_with(&s, &format!("--no-wait{korean}"), "y\n", |screen| {
            screen.size = Some((40, 10));
        });
        assert_eq!(run.left, None);
        // The terminal shows the Enter of the owner behind a question.
        let says = run.says.replace("] ", "]\n");
        for line in says.lines().filter(|line| line.contains(' ')) {
            let columns = ratatui::text::Span::raw(line).width();
            assert!(columns <= 40, "{columns}: {line}");
        }
    }
    let s = Stand::new(phone("ready"));
    let run = call(&s, "--no-wait", "y\n");
    assert!(run.says.lines().any(|line| line.ends_with(sentence)));
}

#[test]
fn colours_are_left_out_where_nobody_wants_them() {
    let is = |text: &str| Some(OsString::from(text));
    assert!(takes_colours(None, is("xterm-256color")) && takes_colours(is(""), None));
    assert!(!takes_colours(is("1"), is("xterm")) && !takes_colours(None, is("dumb")));
}

#[test]
fn half_a_letter_is_no_answer_and_no_failure() {
    let mut out = Vec::new();
    let mut screen = Screen {
        input: &mut &b"\xeb\x84\n y \n"[..],
        out: &mut out,
        is_terminal: true,
        has_colours: false,
        size: None,
    };
    assert!(!screen.agrees("Continue?", false).unwrap());
    assert!(screen.agrees("Continue?", false).unwrap());
}

#[test]
fn it_waits_until_a_device_comes_or_the_code_ends() {
    let device = |id: &str| json!({ "newest_device": { "id": id, "label": "iPhone" } });
    let s = Stand::new(phone("on"));
    // The device that was there before is not the one that comes.
    s.change(|desk| {
        desk.phone = with("on", device("dev-1"));
        desk.expires_in_secs = 1;
    });
    let over = call(&s, "", "");
    assert!(over.says.contains("Waiting for your phone"));
    assert!(!over.says.contains("Connected"), "{}", over.says);
    assert!(over.left.unwrap().contains("The code is over"));

    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            s.change(|desk| desk.phone = with("on", device("dev-2")));
        });
        let came = call(&s, "", "");
        assert_eq!(came.left, None);
        assert!(came.says.ends_with("Connected: iPhone\n"), "{}", came.says);
    });
    // Another JeoBts on this port does not know the code.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            s.change(|desk| desk.token = "another-token-0123");
        });
        s.change(|desk| {
            desk.phone = phone("on");
            desk.expires_in_secs = 300;
        });
        assert!(call(&s, "", "").left.unwrap().contains("JeoBts has ended"));
    });
}

#[test]
fn what_breaks_while_it_waits_is_said() {
    let breaks = |s: &Stand, phone: Value| {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                s.change(|desk| desk.phone = phone);
            });
            call(s, "", "n\n")
        })
    };
    let s = Stand::new(phone("on"));
    s.change(|desk| desk.expires_in_secs = 10);
    let left = breaks(&s, phone("gone")).left.unwrap();
    assert!(left.starts_with("The address was removed"), "{left}");
    assert!(left.ends_with("Run this command again to repair it."));
    // Another tunnel does not need Tailscale.
    let s = Stand::new(with("other_address", json!({ "other": OTHER })));
    s.change(|desk| desk.expires_in_secs = 1);
    let run = breaks(&s, with("off", json!({ "other": OTHER })));
    assert!(run.left.unwrap().contains("The code is over"));
    // JeoBts has ended, and another program has its port. It does not get the token.
    let s = Stand::new(phone("on"));
    let left = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            s.change(|desk| desk.proves = false);
            // What was on its way arrives before that.
            std::thread::sleep(Duration::from_millis(50));
            s.change(|desk| desk.tokens.clear());
        });
        call(&s, "", "n\n").left.unwrap()
    });
    assert!(left.starts_with("JeoBts has ended"), "{left}");
    s.change(|desk| assert_eq!(desk.tokens, [""; 0]));
}

#[test]
fn a_tailscale_that_is_just_starting_is_waited_for() {
    let s = Stand::new(phone("working"));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            s.change(|desk| desk.phone = phone("on"));
        });
        let says = call(&s, "status", "").says;
        let first = "Tailscale is still busy. Waiting for it ...\nPhone access: on\n";
        assert!(says.starts_with(first), "{says}");
    });
}

#[test]
fn status_names_the_next_step() {
    let hosting = json!({ "config": {}, "public_origin": null, "devices": [] });
    let nameless = with("timeout", json!({ "name": null }));
    for (phone, is_on, step) in [
        (nameless, true, "To look again: jbs mobile status"),
        (phone("off"), false, "After that, switch it on: jbs mobile"),
        (
            phone("no_permission"),
            false,
            "After that, switch it on: jbs mobile",
        ),
        (phone("failed"), false, "To try again: jbs mobile"),
        (phone("gone"), true, "To repair it: jbs mobile"),
        (phone("failed"), true, "To repair it: jbs mobile"),
    ] {
        let s = Stand::new(phone);
        if !is_on {
            s.change(|desk| desk.hosting = hosting.clone());
        }
        let run = call(&s, "status", "");
        // With the way to this JeoBts that the owner had to give.
        let step = format!("\n\n{step} --port {}", s.port);
        assert!(run.left.as_ref().unwrap().ends_with(&step), "{run:?}");
    }
    let s = Stand::new(phone("on"));
    let file = s.home.root.join("my token");
    save_token(&file, TOKEN);
    let shown = file.display().to_string();
    let args = ["--token-file".to_string(), shown.clone()];
    let given = Wish::read(&args, Lang::Ko).unwrap().given;
    assert_eq!(given, format!(" --token-file {} --korean", quoted(&shown)));
}

#[cfg(unix)]
#[test]
fn a_shell_takes_a_repeated_option_back_as_it_was() {
    for value in ["/a/b_1.token", "my token", "it's $HOME", "a;b\\c", "*"] {
        let line = format!("printf %s {}", quoted(value));
        let run = std::process::Command::new("sh")
            .args(["-c", &line])
            .output();
        assert_eq!(String::from_utf8(run.unwrap().stdout).unwrap(), value);
    }
    assert_eq!(quoted("/a/b_1.token"), "/a/b_1.token");
}

#[test]
fn off_waits_for_its_turn_and_says_what_stays() {
    let s = Stand::new(phone("on"));
    let busy = (json!({ "error": "phone_busy" }), phone("working"));
    let stays = json!({ "left": true, "command": "tailscale x off", "message": "no answer" });
    s.change(|desk| {
        desk.refusals = vec![busy.clone(), busy];
        desk.after = with("ready", stays);
    });
    let run = call(&s, "off", "");
    let says = "Switching phone access off ...\nPhone access is off. Phones are shut out now.\n";
    assert_eq!(run.says, says);
    let left = run.left.unwrap();
    assert!(left.contains("(no answer)") && left.contains("\n  tailscale x off"));
    s.change(|desk| assert_eq!(desk.posts.len(), 3));

    // Nobody may believe that it is off when it is not.
    let error = json!({ "error": "hosting_store_error", "message": "json error: x" });
    s.change(|desk| desk.refusals = vec![(error, phone("on"))]);
    let run = call(&s, "off", "");
    assert!(!run.says.contains("is off"), "{}", run.says);
    let left = run.left.unwrap();
    let file = s.home.hosting_config_path();
    let what = format!("Nothing was changed. JeoBts cannot read or save its settings in {} (json error: x).\nRepair that file", file.display());
    assert!(left.starts_with(&what), "{left}");
}

#[test]
fn a_jeobts_of_an_earlier_version_is_to_be_started_again() {
    let s = Stand::new(Value::Null);
    for proves in [true, false] {
        s.change(|desk| desk.proves = proves);
        for args in ["", "status"] {
            let left = call(&s, args, "y\n").left.unwrap();
            assert!(left.contains("older than this command"), "{args}: {left}");
        }
        // `off` does its part all the same, and names the one that it could not ask.
        let off = call(&s, "off", "");
        assert_eq!(off.left, None);
        assert!(off.says.contains("older than this command"), "{off:?}");
        s.change(|desk| assert_eq!(desk.tokens.is_empty(), !proves));
        s.change(|desk| desk.tokens.clear());
    }
}

#[test]
fn the_port_of_somebody_else_is_named_next_to_the_address() {
    let address = "https://my-mac.example.ts.net:8443";
    let s = Stand::new(phone("ready"));
    let busy = json!({ "note": "port_busy", "busy_port": 443, "port": 8443, "url": address });
    s.change(|desk| desk.after = with("on", busy));
    let says = call(&s, "--no-wait", "y\n").says;
    let note = "Port 443 belongs to something else on this computer. JeoBts leaves it alone and uses 8443.\nAddress:  https://my-mac.example.ts.net:8443\n";
    assert_eq!(says.matches(note).count(), 1, "{says}");
    assert_eq!(says.matches("belongs to something else").count(), 1);
}

#[test]
fn a_network_without_a_phone_gets_tailscale_first() {
    let install = qr::rows(DOWNLOAD_PAGE).unwrap();
    let s = Stand::new(with(
        "on",
        json!({ "phones": 0, "phones_online": 0, "install_qr": install }),
    ));
    let run_in = |is_terminal| {
        let set = |screen: &mut Screen<'_>| {
            screen.is_terminal = is_terminal;
            screen.size = is_terminal.then_some((80, 60));
        };
        call_with(&s, if is_terminal { "" } else { "--no-wait" }, "\n", set).says
    };
    s.change(|desk| desk.expires_in_secs = 0);
    let asked = run_in(true);
    let first = asked.find(&qr::terminal(&install, true)).unwrap();
    assert!(first < asked.find("Press Enter").unwrap());
    // The camera sees only one of the two: the first is out of the window by then.
    let between = asked.find("Press Enter").unwrap()..asked.find("ABCDE-FGHJK").unwrap();
    assert!(asked[between].lines().count() > 60);
    // Nobody presses Enter there, and two codes at once would only confuse.
    let shown = run_in(false);
    assert!(shown.contains(DOWNLOAD_PAGE) && !shown.contains("Press Enter"));
    assert!(!shown.contains(&qr::terminal(&install, true)));
}

#[test]
fn a_jeobts_that_does_not_run_is_started_only_after_a_yes() {
    let s = Stand::new(phone("ready"));
    // The system gives out higher ones, so no other test gets it meanwhile.
    let ports = 20_000..30_000;
    let start = usize::from(s.port) % ports.len();
    let port = ports
        .cycle()
        .skip(start)
        .find(|port| who_answers(*port, None) == Who::Nobody)
        .unwrap();
    let args = format!("--yes --port {port}");
    let says = "JeoBts is not running. Start it in the background now? [Y/n] ";
    for yes in ["\n", "y\n", "네\n"] {
        let run = call(&s, &args, yes);
        assert_eq!((run.says.as_str(), &run.started_on), (says, &vec![port]));
        assert_eq!(run.left.as_deref(), Some("the service was started"));
    }
    let no = call(&s, &args, "n\n");
    let commands = ["jbs service install", "jbs ui"];
    let left = no.left.unwrap();
    assert!(commands.iter().all(|c| left.contains(c)), "{left}");
    // `--yes` does not install anything, and neither does text from a pipe.
    let pipe = call_with(&s, &args, "y\n", |screen| screen.is_terminal = false);
    let json = call(&s, &format!("{args} --json"), "y\n");
    let status = call(&s, &format!("status --port {port}"), "y\n");
    for run in [pipe, json, status] {
        let left = run.left.unwrap();
        assert!(commands.iter().all(|c| left.contains(c)), "{left}");
        assert_eq!((run.says.as_str(), run.started_on.len()), ("", 0));
    }
    assert_eq!(no.started_on.len(), 0);

    // The service of another folder is not replaced by a press on Enter.
    let set = |_: &mut Screen<'_>| {};
    for args in [args.clone(), format!("status --port {port}")] {
        let run = call_next_to(Service::OfAnotherHome, &s, &args, "\n", set);
        let left = run.left.unwrap();
        assert!(left.contains("belongs to another folder"), "{left}");
        assert!(!left.contains("service install"), "{left}");
        assert_eq!((run.says.as_str(), run.started_on.len()), ("", 0));
    }
}

#[test]
fn who_is_on_a_port() {
    let answers = |reply: &'static str| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0; 4096]);
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        port
    };
    let s = Stand::new(phone("on"));
    let home = Some(&s.home);
    // The name is enough where no token goes, and nowhere else.
    let named = answers("HTTP/1.1 200 OK\r\n\r\n{\"service\":\"jeo-bot\"}");
    assert_eq!(who_answers(named, None), Who::JeoBts);
    assert_eq!(who_answers(named, home), Who::Older);
    let wrong = "HTTP/1.1 200 OK\r\n\r\n{\"service\":\"jeo-bot\",\"proof\":\"00\"}";
    assert_eq!(who_answers(answers(wrong), home), Who::Another);
    assert_eq!(who_answers(s.port, home), Who::JeoBts);
    let elsewhere = Stand::new(phone("on"));
    save_token(&elsewhere.home.token_path(), &"f".repeat(64));
    assert_eq!(who_answers(elsewhere.port, home), Who::Another);
    for other in [
        "HTTP/1.1 200 OK\r\n\r\njeo-bot",
        "HTTP/1.1 404 Not Found\r\n\r\n{\"service\":\"jeo-bot\"}",
        "SSH-2.0-OpenSSH\r\n",
    ] {
        for home in [None, home] {
            assert_eq!(who_answers(answers(other), home), Who::Another, "{other}");
        }
    }
    let port = answers("");
    assert_eq!(who_answers(port, home), Who::Silent);
    let left = call(&s, &format!("--port {port}"), "y\n").left.unwrap();
    assert!(left.contains("does not answer"), "{left}");
    // It may be the own one that is only busy, so nobody is promised too much.
    let off = call(&s, &format!("off --port {port}"), "");
    assert!(off.says.contains("could not be asked"), "{off:?}");
    // Also on a port that is known only from the token file of a plain `jbs ui`.
    let job = Job {
        home: &s.home,
        wish: &Wish::read(&["off".to_string()], Lang::En).unwrap(),
        service: Service::Missing,
        start_service: &|_| Ok(()),
    };
    let absent = job.find_on(vec![answers(wrong), port, named]).unwrap_err();
    assert_eq!((absent.who, absent.unsure), (Who::Nobody, Some(port)));
    let absent = job.find_on(vec![answers(wrong)]).unwrap_err();
    assert_eq!(absent.unsure, None, "it is somebody else for sure");
    assert_eq!(job.find_on(vec![port, s.port]).ok(), Some(s.port));

    // `jbs serve` has no page. One that has too much to do has one all the same.
    for (page, says) in [(401, "runs without its page"), (503, "does not answer")] {
        s.change(|desk| desk.page = page);
        let left = call(&s, "status", "").left.unwrap();
        assert!(left.contains(says), "{page}: {left}");
    }
    s.change(|desk| assert_eq!(desk.tokens, [""; 0]));
}

#[test]
fn the_token_of_the_service_comes_first_and_then_that_of_a_plain_jbs_ui() {
    let s = Stand::new(phone("on"));
    let plain = "the-token-of-jbs-ui";
    save_token(&ui_token_path(&s.home, s.port), plain);
    s.change(|desk| desk.token = plain);
    assert_eq!(call(&s, "--no-wait", "").left, None);
    s.change(|desk| {
        assert_eq!(desk.tokens[..3], [TOKEN, plain, plain]);
        desk.token = "one-that-the-owner-chose";
        desk.tokens.clear();
    });
    for args in ["", "status"] {
        let left = call(&s, args, "").left.unwrap();
        assert!(left.contains("Add the same --token-file or --token-env here."));
        assert!(left.contains("If you gave it none, end it and start it again."));
    }
    // One broken file is no matter if the other one fits.
    let ui = ui_token_path(&s.home, s.port);
    save_token(&ui, "");
    s.change(|desk| desk.token = TOKEN);
    assert_eq!(call(&s, "--no-wait", "").left, None);
    s.change(|desk| desk.token = "one-that-the-owner-chose");
    let left = call(&s, "status", "").left.unwrap();
    assert!(left.contains(".token is empty\n"), "{left}");
    save_token(&ui, plain);
    // The one that the owner gives is the only one that is sent.
    let file = s.home.root.join("mine.txt");
    save_token(&file, "wrong-token-0123456");
    s.change(|desk| desk.tokens.clear());
    let args = format!("--token-file {}", file.display());
    let left = call(&s, &args, "").left.unwrap();
    assert!(left.contains("does not accept this token"), "{left}");
    save_token(&file, "one-that-the-owner-chose\n");
    assert_eq!(call(&s, &format!("{args} --no-wait"), "").left, None);
    s.change(|desk| assert!(!desk.tokens.iter().any(|t| t == TOKEN || t == plain)));
}

#[test]
fn the_places_to_look_at() {
    let s = Stand::new(phone("on"));
    // The places, and where JeoBts belongs.
    let ports = |service: Service, args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let job = Job {
            home: &s.home,
            wish: &Wish::read(&args, Lang::En).unwrap(),
            service,
            start_service: &|_| Ok(()),
        };
        (job.ports(), job.own_port())
    };
    let none = Service::Missing;
    let (ui, serve) = (DEFAULT_UI_PORT, DEFAULT_PORT);
    assert_eq!(ports(none, &[]), (vec![ui, serve], ui));
    let save = |port| save_token(&ui_token_path(&s.home, port), "x");
    [4002, 4001].map(save);
    // Such a file outlives a window that was closed. It must not choose the port of a service.
    assert_eq!(ports(none, &[]), (vec![4001, 4002, ui, serve], ui));
    save(ui);
    assert_eq!(ports(none, &[]), (vec![4001, 4002, ui, serve], ui));
    let service = Service::Ours(Some(5000));
    let places = vec![5000, 4001, 4002, ui, serve];
    assert_eq!(ports(service, &[]), (places, 5000));
    let another = Service::OfAnotherHome;
    assert_eq!(ports(another, &[]), ports(none, &[]));
    let saved = s.home.update_hosting_config(|config| {
        config.public_origin = Some(URL.into());
        config.phone = Some(jeo_bot_types::PhoneAccess {
            host: NAME.into(),
            https_port: 443,
            local_port: 5003,
            made_here: true,
            only_me: false,
            owner: String::new(),
        });
        Ok(true)
    });
    saved.unwrap();
    let places = vec![5003, 5000, 4001, 4002, ui, serve];
    assert_eq!(ports(service, &[]), (places, 5003));
    let given = ["off", "--port", "5004"];
    assert_eq!(ports(service, &given), (vec![5004], 5004));
}

#[test]
fn every_state_has_words_in_both_languages() {
    let is_korean = |text: &str| text.chars().any(|c| ('가'..='힣').contains(&c));
    for state in [
        "not_installed",
        "too_old",
        "not_running",
        "off",
        "signed_out",
        "needs_approval",
        "other_user",
        "ready",
        "https_off",
        "no_permission",
        "no_port",
        "other_address",
        "fixed",
        "working",
        "address_changed",
        "account_changed",
        "port_moved",
        "other_window",
        "gone",
        "funnel_on",
        "unsafe_forward",
        "failed",
        "timeout",
    ] {
        for more in [
            json!({}),
            json!({ "command": "sudo x", "in_terminal": true, "message": "m" }),
        ] {
            let more = with(state, more);
            let (en, ko) = (
                words::problem(Lang::En, &more),
                words::problem(Lang::Ko, &more),
            );
            assert!(!is_korean(&en) && en.contains('\n'), "{state}: {en}");
            for line in ko.lines().take(2) {
                assert!(is_korean(line), "{state}: {ko}");
            }
        }
        let status = phone(state);
        let (en, ko) = (
            words::again(Lang::En, &status),
            words::again(Lang::Ko, &status),
        );
        assert_eq!(
            (en.is_empty(), is_korean(ko)),
            (ko.is_empty(), !ko.is_empty())
        );
    }
    // A whole run, and nothing of it is in English.
    let s = Stand::new(phone("ready"));
    s.change(|desk| desk.expires_in_secs = 0);
    let run = call(&s, "--korean", "네\n");
    for text in [&run.says, &run.left.unwrap()] {
        for line in text.lines() {
            let is_picture = line.is_empty() || line.contains("\u{1b}[");
            assert!(is_picture || is_korean(line), "{line}");
        }
    }
    for lang in [Lang::En, Lang::Ko] {
        for line in words::help(lang).lines() {
            assert!(ratatui::text::Span::raw(line).width() <= 80, "{line}");
        }
    }
    let count = |lang| {
        words::help(lang)
            .lines()
            .filter(|l| l.contains("--"))
            .count()
    };
    assert_eq!(count(Lang::En), count(Lang::Ko));
}
