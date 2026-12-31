//! Phone access over HTTP: who may manage it, whom it keeps out, what comes with a pairing code,
//! and the token file for `jbs mobile`. No Tailscale is found here; `tests/phone.rs` has the
//! cases with a stand-in for it.

use super::hosting_http::{browser_from, server_closes, Browser, Server, PUBLIC, PUBLIC_HOST};
use super::*;
use crate::tailscale::account_key;
use jeo_bot_types::{HostingConfigFile, PhoneAccess};

const ROUTES: [(&str, &str); 3] = [
    ("GET", phone::STATUS),
    ("POST", phone::START),
    ("POST", phone::STOP),
];
const OWNER: &str = "owner@example.com";

fn block(only_me: bool) -> PhoneAccess {
    PhoneAccess {
        host: PUBLIC_HOST.into(),
        https_port: 443,
        local_port: 4789,
        made_here: true,
        only_me,
        owner: account_key(OWNER).unwrap(),
    }
}

/// Saves `change` like `start` does, and lets the server take it over.
fn save(s: &Server, owner: &Browser, change: impl Fn(&mut HostingConfigFile)) {
    let saved = s.home.update_hosting_config(|config| {
        change(config);
        Ok(true)
    });
    saved.unwrap();
    let path = "/api/ui/hosting/config";
    let resp = s.local("POST", path, owner, Some(&json!({ "device_ttl_days": 30 })));
    assert_eq!(http_status(&resp), 200, "{resp}");
}

fn switch_on(s: &Server, owner: &Browser, only_me: bool) {
    save(s, owner, |config| {
        config.public_origin = Some(PUBLIC.into());
        config.phone = Some(block(only_me));
    });
}

/// What `tailscale serve` adds to a request of `account`.
fn through_tailscale(account: Option<&str>) -> Vec<(&str, &str)> {
    let mut headers = vec![
        ("Host", PUBLIC_HOST),
        ("X-Forwarded-Host", PUBLIC_HOST),
        ("X-Forwarded-For", "192.0.2.8"),
        ("X-Forwarded-Proto", "https"),
    ];
    headers.extend(account.map(|login| ("Tailscale-User-Login", login)));
    headers
}

#[track_caller]
fn assert_kept_out(resp: &str) {
    assert_eq!(http_status(resp), 403, "{resp}");
    assert_eq!(
        http_header(resp, "content-type"),
        Some("text/html; charset=utf-8")
    );
    assert!(resp.contains("width=device-width"), "{resp}");
    assert!(serde_json::from_str::<Value>(http_body(resp)).is_err());
    let words = ["This page is private.", "비공개 페이지입니다."];
    assert!(words.iter().all(|w| resp.contains(w)), "{resp}");
    assert!(!resp.to_lowercase().contains("jeo"), "{resp}");
    assert_security_headers(resp);
}

fn error_of(resp: &str) -> String {
    let body = http_json_body(resp);
    body["error"].as_str().unwrap_or_default().to_string()
}

#[test]
fn only_the_owner_at_this_computer_manages_phone_access() {
    let s = Server::start("phone-owner");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, id) = s.pair(&owner, "phone");
    let login = json!({ "token": s.token });
    // The owner token typed in on the public address is no more than a paired device.
    let visitor = browser_from(&s.public("POST", "/api/ui/auth", None, Some(&login)));
    let bearer = format!("Bearer {}", s.token);
    let csrf = fetch_csrf_bearer(s.addr, &s.token);
    let body = json!({ "name": PUBLIC_HOST });

    for (method, path) in ROUTES {
        assert!(!hosting::remote_may_post(path, Some(&id)));
        for resp in [
            s.public(method, path, Some(&phone), Some(&body)),
            s.public(method, path, Some(&visitor), Some(&body)),
            // The same device through a loopback Host.
            s.local(method, path, &phone, Some(&body)),
            s.call(
                method,
                path,
                &[
                    ("Host", PUBLIC_HOST),
                    ("Authorization", &bearer),
                    ("X-Jeo-Csrf-Token", &csrf),
                ],
                Some(&body),
            ),
            s.call(
                method,
                path,
                &[
                    ("X-Forwarded-For", "192.0.2.8"),
                    ("Cookie", &owner.cookie),
                    ("X-Jeo-Csrf-Token", &owner.csrf),
                ],
                Some(&body),
            ),
        ] {
            assert_eq!(http_status(&resp), 403, "{method} {path}: {resp}");
            assert_eq!(error_of(&resp), "owner_session_required", "{resp}");
        }
        let resp = s.call(method, path, &[], Some(&body));
        assert_eq!(http_status(&resp), 401, "{method} {path}: {resp}");
        // Another page in the browser of the owner.
        for (name, value, error) in [
            ("Origin", "https://evil.example", "invalid_origin"),
            ("Sec-Fetch-Site", "cross-site", "cross_site_forbidden"),
            ("Host", "evil.example", "invalid_host"),
        ] {
            let headers = [
                (name, value),
                ("Cookie", &*owner.cookie),
                ("X-Jeo-Csrf-Token", &*owner.csrf),
            ];
            let resp = s.call(method, path, &headers, Some(&body));
            assert_eq!(http_status(&resp), 403, "{method} {path} {name}: {resp}");
            assert_eq!(error_of(&resp), error, "{resp}");
        }
        if method == "POST" {
            for sign_in in [("Cookie", &*owner.cookie), ("Authorization", &*bearer)] {
                let resp = s.call(method, path, &[sign_in], Some(&body));
                assert_eq!(http_status(&resp), 403, "{path}: {resp}");
                assert_eq!(error_of(&resp), "invalid_or_missing_csrf_token");
            }
        }
        let other = if method == "GET" { "POST" } else { "GET" };
        let resp = s.local(other, path, &owner, None);
        assert_eq!(http_status(&resp), 405, "{other} {path}: {resp}");
        assert_eq!(http_header(&resp, "allow"), Some(method));
    }

    // The mark in the list is for the owner too.
    let state = |resp: String| http_json_body(&resp)["phone_needs_look"].clone();
    let path = "/api/ui/state";
    assert_eq!(state(s.local("GET", path, &owner, None)), json!(false));
    assert_eq!(
        state(s.public("GET", path, Some(&phone), None)),
        Value::Null
    );
    assert_eq!(state(s.local("GET", path, &phone, None)), Value::Null);
    s.stop();
}

#[test]
fn without_tailscale_every_field_is_there_and_nothing_is_saved() {
    let s = Server::start("phone-none");
    let owner = s.owner();
    let read = |resp: String| {
        assert_eq!(http_status(&resp), 200, "{resp}");
        http_json_body(&resp)
    };
    let status = || read(s.local("GET", phone::STATUS, &owner, None));
    let expected = json!({
        "state": "not_installed", "name": null, "url": null, "port": null,
        "note": null, "busy_port": null, "adopt": false,
        "old_name": null, "old_port": null, "other": null,
        "platform": crate::tailscale::Os::current(), "version": null,
        "command": null, "in_terminal": false,
        "link": "https://tailscale.com/download", "message": null,
        "made_here": false, "only_me": false, "only_me_possible": false,
        "phones": 0, "phones_online": 0,
        "devices": 0, "newest_device": null,
        "running_as_service": false,
        "install_qr": null,
    });
    assert_eq!(status(), expected);
    // A program with the bearer token has no page that keeps the value for changes.
    let mut for_program = read(get_with_bearer(s.addr, phone::STATUS, &s.token));
    let csrf = for_program["csrf_token"].take();
    assert_eq!(csrf, fetch_csrf_bearer(s.addr, &s.token));

    let start = |body: Value| s.local("POST", phone::START, &owner, Some(&body));
    for bad in [
        json!({}),
        json!({ "name": "" }),
        json!({ "name": 5 }),
        json!({ "name": PUBLIC_HOST, "replace": 5 }),
        json!([PUBLIC_HOST]),
    ] {
        let resp = start(bad.clone());
        assert_eq!(http_status(&resp), 400, "{bad}: {resp}");
        assert_eq!(error_of(&resp), "invalid_json_body");
    }
    // The state says what is missing, also after a press on the button.
    let resp = start(json!({ "name": PUBLIC_HOST }));
    assert_eq!(http_status(&resp), 202, "{resp}");
    assert_eq!(http_json_body(&resp)["state"], "working");
    let deadline = Instant::now() + Duration::from_secs(30);
    while status()["state"] == "working" {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(status(), expected);

    let stopped = read(s.local("POST", phone::STOP, &owner, Some(&json!({}))));
    assert_eq!(stopped["left"], false);
    assert_eq!(stopped["state"], "not_installed");
    assert_eq!(s.home.load_hosting_config().unwrap(), None);

    // The entry of JeoBts is there as before. Nobody could look, so nobody says that it is gone.
    switch_on(&s, &owner, true);
    let stopped = read(s.local("POST", phone::STOP, &owner, Some(&json!({}))));
    assert_eq!(stopped["left"], true, "{stopped}");
    let command = "tailscale serve --https=443 --set-path=/ off";
    assert_eq!(stopped["command"], command);
    assert_eq!(stopped["message"], "the Tailscale program was not found");
    let config = s.home.load_hosting_config().unwrap().unwrap();
    assert_eq!((config.public_origin, config.phone), (None, None));
    s.stop();
}

#[test]
fn phone_access_keeps_everybody_else_out() {
    let s = Server::start("phone-visitors");
    let owner = s.owner();
    switch_on(&s, &owner, true);
    let (phone, _) = {
        let code = s.pair_code(&owner)["code"].as_str().unwrap().to_string();
        let mut headers = through_tailscale(Some(OWNER));
        headers.push(("Origin", PUBLIC));
        let resp = s.call(
            "POST",
            "/api/ui/pair",
            &headers,
            Some(&json!({ "code": code, "label": "phone" })),
        );
        (browser_from(&resp), ())
    };

    let own = [
        "owner@example.com",
        "Owner@Example.COM",
        " OWNER@example.com",
    ];
    for login in own {
        for path in ["/", "/assets/app.js", "/sw.js", "/healthz"] {
            let resp = s.call("GET", path, &through_tailscale(Some(login)), None);
            assert_eq!(http_status(&resp), 200, "{login} {path}: {resp}");
        }
        let mut headers = through_tailscale(Some(login));
        headers.push(("Cookie", &phone.cookie));
        let resp = s.call("GET", "/api/ui/state", &headers, None);
        assert_eq!(http_status(&resp), 200, "{login}: {resp}");
    }

    let from_funnel = |account| {
        let mut headers = through_tailscale(account);
        headers.push(("Tailscale-Funnel-Request", "?1"));
        headers
    };
    let strangers = [
        through_tailscale(None),
        through_tailscale(Some("")),
        through_tailscale(Some("mina@example.com")),
        through_tailscale(Some("=?utf-8?q?owner@example.com?=")),
        from_funnel(None),
        from_funnel(Some(OWNER)),
        // Another proxy in between that only says that it is one.
        vec![("X-Forwarded-For", "192.0.2.8")],
        vec![("Host", PUBLIC_HOST)],
        vec![("Origin", PUBLIC)],
    ];
    for stranger in &strangers {
        for (method, path) in [
            ("GET", "/"),
            ("GET", "/assets/app.js"),
            ("GET", "/healthz"),
            ("GET", "/api/ui/state"),
            ("POST", "/api/ui/auth"),
            ("POST", "/api/ui/pair"),
            // The error of these would tell which program it is.
            ("GET", "/v1/models"),
            ("GET", "/v1/channels/slack/events"),
            ("POST", "/rpc"),
            ("GET", "/no-such-page"),
        ] {
            // Not even with the sign-in of a paired phone or the token of the owner.
            let mut headers = stranger.clone();
            headers.push(("Cookie", &phone.cookie));
            let body = json!({ "token": s.token });
            let body = (method == "POST").then_some(&body);
            assert_kept_out(&s.call(method, path, &headers, body));
        }
        // Slack and Discord call from the internet, and no browser does. They keep their own check.
        if stranger[0].0 == "Origin" {
            continue;
        }
        for path in [
            "/v1/channels/slack/events",
            "/v1/channels/discord/interactions",
        ] {
            let resp = s.call("POST", path, stranger, None);
            assert_eq!(http_status(&resp), 401, "{stranger:?} {path}: {resp}");
            assert!(resp.contains("signature_headers"), "{resp}");
        }
    }
    let own = through_tailscale(Some(OWNER));
    let resp = s.call("GET", "/v1/models", &own, None);
    assert!(resp.contains("public_origin_forbidden"), "{resp}");
    // Tailscale sends one account. With two of them nobody knows which one is true.
    for other in ["mina@example.com", OWNER] {
        for at in [0, own.len()] {
            let mut headers = own.clone();
            headers.insert(at, ("tailscale-user-LOGIN", other));
            let resp = s.call("GET", "/", &headers, None);
            assert!(matches!(http_status(&resp), 400 | 403), "{resp}");
        }
    }
    // Nor does a request that JeoBts cannot read tell a stranger which program this is.
    let closed = s.call("GET", "/", &strangers[2], None);
    let twice = [("Authorization", "Bearer a"), ("Authorization", "Bearer b")];
    let chunked = [("Transfer-Encoding", "chunked")];
    let chunks = json!({ "a": "x".repeat(40_000) });
    for (method, odd, body, status) in [
        ("GET", &twice[..], None, 400),
        ("POST", &chunked[..], Some(&chunks), 501),
    ] {
        let mut headers = strangers[2].clone();
        headers.extend(odd);
        let resp = s.call(method, "/api/ui/state", &headers, body);
        assert_kept_out(&resp);
        assert_eq!(resp, closed);
        let mut headers = own.clone();
        headers.extend(odd);
        let resp = s.call(method, "/api/ui/state", &headers, body);
        assert_eq!(http_status(&resp), status, "{resp}");
    }
    // A large message gets the same answer, not a connection that breaks: Tailscale would tell the
    // phone then that nothing runs here.
    let mut stream = TcpStream::connect(s.addr).unwrap();
    let size = 40_000;
    let head = format!(
        "POST /api/ui/tasks HTTP/1.1\r\nHost: {PUBLIC_HOST}\r\nContent-Length: {size}\r\n\r\n"
    );
    stream
        .write_all((head + &"x".repeat(size)).as_bytes())
        .unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert_kept_out(&resp);
    // On this computer nothing changes.
    assert_eq!(http_status(&s.call("GET", "/", &[], None)), 200);

    // For everybody in the network the page is open then, but not for the internet.
    switch_on(&s, &owner, false);
    for (stranger, status) in [
        (&strangers[0], 200),
        (&strangers[2], 200),
        (&strangers[4], 403),
        (&strangers[5], 403),
    ] {
        let resp = s.call("GET", "/", stranger, None);
        assert_eq!(http_status(&resp), status, "{stranger:?}: {resp}");
    }
    // An address of another tunnel has no such rule.
    save(&s, &owner, |config| config.phone = None);
    for stranger in &strangers {
        let resp = s.call("GET", "/", stranger, None);
        assert_eq!(http_status(&resp), 200, "{stranger:?}: {resp}");
    }
    s.stop();
}

#[test]
fn a_stranger_cannot_use_up_the_attempts_of_the_owner() {
    let s = Server::start("phone-attempts");
    let owner = s.owner();
    switch_on(&s, &owner, true);
    let code = s.pair_code(&owner)["code"].as_str().unwrap().to_string();
    let wrong = json!({ "code": "AAAAA-AAAAA" });
    let stranger = through_tailscale(Some("mina@example.com"));
    for _ in 0..30 {
        assert_kept_out(&s.call("POST", "/api/ui/pair", &stranger, Some(&wrong)));
    }
    let own = through_tailscale(Some(OWNER));
    let resp = s.call("POST", "/api/ui/pair", &own, Some(&json!({ "code": code })));
    assert_eq!(http_status(&resp), 200, "{resp}");
    s.stop();
}

/// The two webhooks are open to the internet, also when phone access keeps strangers out.
#[test]
fn a_stranger_does_not_lock_the_owner_out() {
    let s = Server::start("phone-webhooks");
    let owner = s.owner();
    switch_on(&s, &owner, true);
    let mut stranger = through_tailscale(None);
    stranger.push(("Tailscale-Funnel-Request", "?1"));
    let path = "/v1/channels/slack/events";
    let mut last = 0;
    // One more than the limit of a minute.
    for _ in 0..301 {
        last = http_status(&s.call("POST", path, &stranger, None));
    }
    assert_eq!(last, 429);
    let resp = s.call("GET", "/api/ui/state", &[], None);
    assert_eq!(http_status(&resp), 401, "the sign-in page: {resp}");

    let webhooks = never_ending(&s, path, crate::MAX_WEBHOOK_READS);
    // Without "only my account" everybody in the network may try to sign in.
    switch_on(&s, &owner, false);
    let pairs = never_ending(&s, "/api/ui/pair", crate::MAX_PUBLIC_SIGN_INS);
    let stranger = through_tailscale(Some("mina@example.com"));
    let guess = json!({ "token": "x" });
    let resp = s.call("POST", "/api/ui/auth", &stranger, Some(&guess));
    assert_eq!(http_json_body(&resp)["error"], "too_many_connections");
    assert_eq!(http_status(&s.call("GET", "/", &stranger, None)), 200);
    s.owner();
    drop((webhooks, pairs));
    s.stop();
}

/// Requests from outside whose body never comes. The server waits for `limit` of them and has to
/// refuse the others at once.
fn never_ending(s: &Server, path: &str, limit: usize) -> Vec<TcpStream> {
    let open: Vec<TcpStream> = (0..limit + 4)
        .map(|_| {
            let mut stream = connect_loopback_with_retry(s.addr);
            write!(
                stream,
                "POST {path} HTTP/1.1\r\nHost: {PUBLIC_HOST}\r\nTailscale-User-Login: mina@example.com\r\nContent-Type: application/json\r\nX-Slack-Signature: v0=0\r\nX-Slack-Request-Timestamp: 1\r\nContent-Length: 9\r\n\r\n{{"
            )
            .unwrap();
            stream
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut refused = BTreeSet::new();
    while refused.len() < open.len() - limit {
        assert!(Instant::now() < deadline, "{} refused", refused.len());
        for (n, mut stream) in open.iter().enumerate() {
            stream.set_nonblocking(true).unwrap();
            let mut start = [0; 12];
            if !refused.contains(&n) && stream.read(&mut start).is_ok() {
                assert_eq!(&start, b"HTTP/1.1 503");
                refused.insert(n);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    open
}

/// `jbs mobile off` without this server, or a second one with the same home.
#[test]
fn what_another_jeobts_saves_counts_here_too() {
    let s = Server::start("phone-window");
    let owner = s.owner();
    switch_on(&s, &owner, false);
    let (phone, _) = s.pair(&owner, "phone");
    let visit = |account: &str| {
        let mut headers = through_tailscale(Some(account));
        headers.push(("Cookie", &phone.cookie));
        s.call("GET", "/api/ui/state", &headers, None)
    };
    assert_eq!(http_status(&visit("mina@example.com")), 200);
    let elsewhere = |change: &dyn Fn(&mut HostingConfigFile)| {
        let saved = s.home.update_hosting_config(|config| {
            change(config);
            Ok(true)
        });
        saved.unwrap();
    };
    elsewhere(&|config| config.phone = Some(block(true)));
    assert_kept_out(&visit("mina@example.com"));
    assert_eq!(http_status(&visit(OWNER)), 200);

    let mut stream = connect_loopback_with_retry(s.addr);
    write!(
        stream,
        "GET /api/ui/events HTTP/1.1\r\nHost: {PUBLIC_HOST}\r\nTailscale-User-Login: {OWNER}\r\nCookie: {}\r\n\r\n",
        phone.cookie
    )
    .unwrap();
    read_sse_until(&mut stream, "event: snapshot", Duration::from_secs(60));
    crate::tailscale::close(&s.home).unwrap();
    assert!(server_closes(&mut stream), "phone access is off");
    assert_eq!(error_of(&visit(OWNER)), "public_address_not_saved");

    // With a file that nobody can read, nobody gets in.
    switch_on(&s, &owner, true);
    assert_eq!(http_status(&visit(OWNER)), 200);
    fs::write(s.home.hosting_config_path(), "{").unwrap();
    assert_eq!(error_of(&visit(OWNER)), "public_address_not_saved");
    s.stop();
}

#[test]
fn the_account_of_the_owner_is_in_no_answer() {
    let s = Server::start("phone-account");
    let owner = s.owner();
    switch_on(&s, &owner, false);
    let (phone, _) = s.pair(&owner, "phone");
    let hash = block(false).owner;
    let mut answers = vec![
        s.local("POST", phone::STOP, &owner, Some(&json!({}))),
        s.set_public(&owner, Some(PUBLIC)),
    ];
    switch_on(&s, &owner, false);
    for path in [phone::STATUS, "/api/ui/hosting", "/api/ui/state"] {
        answers.push(s.local("GET", path, &owner, None));
        answers.push(s.public("GET", path, Some(&phone), None));
        answers.push(get_with_bearer(s.addr, path, &s.token));
    }
    for change in [
        json!({ "device_ttl_days": 9 }),
        json!({ "phone_only_me": false }),
    ] {
        answers.push(s.local("POST", "/api/ui/hosting/config", &owner, Some(&change)));
    }
    let resp = answers.last().unwrap();
    assert_eq!(http_status(resp), 200, "{resp}");
    let shown = &http_json_body(resp)["config"]["phone"];
    assert_eq!(shown["host"], PUBLIC_HOST);
    assert_eq!(shown["only_me"], false);
    for resp in &answers {
        assert!(
            !resp.contains(&hash) && !resp.contains("\"owner\""),
            "{resp}"
        );
    }
    let saved = s.home.load_hosting_config().unwrap().unwrap();
    assert_eq!(saved.phone.unwrap().owner, hash);
    s.stop();
}

#[test]
fn the_switch_for_the_own_account_never_locks_everybody_out() {
    let s = Server::start("phone-only-me");
    let owner = s.owner();
    let post = |change: Value| {
        let path = "/api/ui/hosting/config";
        s.local("POST", path, &owner, Some(&change))
    };
    let only_me = || {
        let config = s.home.load_hosting_config().unwrap().unwrap();
        config.phone.map(|p| p.only_me)
    };
    let resp = post(json!({ "phone_only_me": "yes" }));
    assert_eq!(http_status(&resp), 400);
    assert_eq!(error_of(&resp), "invalid_phone_only_me");
    for on in [true, false] {
        let resp = post(json!({ "phone_only_me": on }));
        assert_eq!(http_status(&resp), 409, "{resp}");
        assert_eq!(error_of(&resp), "phone_access_off");
    }
    switch_on(&s, &owner, false);
    // Nobody can say which account that is.
    let resp = post(json!({ "phone_only_me": true }));
    assert_eq!(http_status(&resp), 409, "{resp}");
    assert_eq!(error_of(&resp), "only_me_not_possible");
    assert_eq!(only_me(), Some(false));
    // Off is always possible, and then on again needs the account.
    switch_on(&s, &owner, true);
    assert_eq!(http_status(&post(json!({ "phone_only_me": true }))), 200);
    assert_eq!(http_status(&post(json!({ "phone_only_me": false }))), 200);
    assert_eq!(only_me(), Some(false));
    let stranger = through_tailscale(None);
    assert_eq!(http_status(&s.call("GET", "/", &stranger, None)), 200);

    // The same address typed in again changes nothing; another one ends it.
    assert_eq!(http_status(&s.set_public(&owner, Some(PUBLIC))), 200);
    assert_eq!(only_me(), Some(false));
    let other = "https://bots.example.com";
    let resp = s.set_public(&owner, Some(other));
    assert_eq!(only_me(), None);
    // It is saved, but without Tailscale the entry for the old address stays.
    assert_eq!(http_status(&resp), 409, "{resp}");
    assert_eq!(error_of(&resp), "phone_entry_left");
    let config = s.home.load_hosting_config().unwrap().unwrap();
    assert_eq!(config.public_origin.as_deref(), Some(other));
    s.stop();
}

#[test]
fn a_second_device_with_the_same_name_gets_a_number() {
    let s = Server::start("phone-names");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let pair = |label: &str, before: Option<&Browser>| {
        let code = s.pair_code(&owner)["code"].as_str().unwrap().to_string();
        let body = json!({ "code": code, "label": label });
        let resp = s.public("POST", "/api/ui/pair", before, Some(&body));
        let device = http_json_body(&resp)["device"].clone();
        let text = |key: &str| device[key].as_str().unwrap().to_string();
        (browser_from(&resp), text("label"), text("id"))
    };
    let (first, label, first_id) = pair("Android", None);
    assert_eq!(label, "Android");
    let (second, label, _) = pair(" Android ", None);
    assert_eq!(label, "Android 2");
    assert_eq!(pair("Android", None).1, "Android 3");
    // The same phone again keeps its name, with or without a number.
    let (first, label, _) = pair("Android", Some(&first));
    assert_eq!(label, "Android");
    assert_eq!(pair("Android", Some(&second)).1, "Android 2");
    // Typed in, and a name that has the greatest length already.
    let long = "x".repeat(80);
    assert_eq!(pair(&long, None).1, "x".repeat(64));
    assert_eq!(pair(&long, None).1, format!("{} 2", "x".repeat(62)));
    assert_eq!(pair("", None).1, "device");
    assert_eq!(pair("", None).1, "device 2");
    // A name is free again when its device was removed.
    let devices = |resp: String| http_json_body(&resp)["devices"].clone();
    let list = devices(s.local("GET", "/api/ui/hosting", &owner, None));
    let ids: Vec<&Value> = list.as_array().unwrap().iter().map(|d| &d["id"]).collect();
    assert!(!ids.contains(&&json!(first_id)), "{list}");
    let out = s.public("POST", "/api/ui/logout", Some(&first), Some(&json!({})));
    assert_eq!(http_status(&out), 200, "{out}");
    assert_eq!(pair("Android", None).1, "Android");

    let status = http_json_body(&s.local("GET", phone::STATUS, &owner, None));
    assert_eq!(status["newest_device"]["label"], "Android");
    assert_eq!(status["devices"], 7);
    s.stop();
}

#[test]
fn a_code_carries_the_open_chat_and_a_picture() {
    let s = Server::start("phone-open");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let made = |path: &str, body: Value, key: &str| {
        let resp = s.local("POST", path, &owner, Some(&body));
        assert_eq!(http_status(&resp), 201, "{resp}");
        let id = &http_json_body(&resp)[key]["id"];
        id.as_str().unwrap().to_string()
    };
    let session = json!({ "bot_slug": "sec", "title": "Trip" });
    let session = made("/api/ui/sessions", session, "session");
    let room = json!({ "name": "Team", "members": ["sec"] });
    let room = format!("room:{}", made("/api/ui/rooms", room, "room"));

    let code_for = |body: Value| {
        let path = "/api/ui/hosting/pair-code";
        let resp = s.local("POST", path, &owner, Some(&body));
        assert_eq!(http_status(&resp), 200, "{body}: {resp}");
        let made = http_json_body(&resp);
        let url = made["url"].as_str().unwrap();
        assert_eq!(made["qr"], json!(crate::qr::rows(url).unwrap()));
        assert!(!url.contains("sec") && !url.contains("room"), "{url}");
        made["code"].as_str().unwrap().to_string()
    };
    let opened = |body: Value| {
        let code = json!({ "code": code_for(body) });
        let resp = s.public("POST", "/api/ui/pair", None, Some(&code));
        assert_eq!(http_status(&resp), 200, "{resp}");
        http_json_body(&resp)["open"].clone()
    };
    for key in ["bot:sec", &*session, &*room] {
        let open = json!({ "key": key });
        assert_eq!(opened(json!({ "open": open })), open);
    }
    // What is not there is left out, and the code works all the same.
    let gone = json!({ "open": { "key": "bot:nobody" } });
    for body in [gone, json!({ "open": "bot:sec" }), json!({})] {
        assert_eq!(opened(body), Value::Null);
    }
    for key in [
        "",
        "sec",
        "bot:",
        "bot:../sec",
        "sess-",
        "sess-0123456789ab",
        "room:",
        "room:none",
        "channel:help",
        &s.token,
    ] {
        assert!(!hosting::is_known_chat(&s.home, key, &s.token), "{key}");
    }

    // A link that is too long for the picture is still a link.
    let long = format!(
        "https://{}.example.com",
        ["a".repeat(60), "b".repeat(60)].join(".")
    );
    assert_eq!(http_status(&s.set_public(&owner, Some(&long))), 200);
    let made = s.pair_code(&owner);
    assert_eq!(made["qr"], Value::Null);
    assert!(made["url"].as_str().unwrap().starts_with(&long));
    s.stop();
}

#[test]
fn open_streams_end_when_their_reader_is_shut_out() {
    let s = Server::start("phone-streams");
    let owner = s.owner();
    switch_on(&s, &owner, false);
    let (phone, _) = s.pair(&owner, "phone");
    let open_stream = |account: &str| {
        let mut stream = connect_loopback_with_retry(s.addr);
        write!(
            stream,
            "GET /api/ui/events HTTP/1.1\r\nHost: {PUBLIC_HOST}\r\nTailscale-User-Login: {account}\r\nCookie: {}\r\n\r\n",
            phone.cookie
        )
        .unwrap();
        let start = read_sse_until(&mut stream, "event: snapshot", Duration::from_secs(60));
        assert!(start.contains("event: snapshot"), "{start}");
        stream
    };
    let mut own = open_stream("Owner@example.com");
    let mut other = open_stream("mina@example.com");
    switch_on(&s, &owner, true);
    assert!(server_closes(&mut other), "another account");
    let next = read_sse_until(&mut own, ": ping", Duration::from_secs(60));
    assert!(next.contains(": ping"), "the stream of the owner stays");

    let off = s.local("POST", phone::STOP, &owner, Some(&json!({})));
    assert_eq!(http_status(&off), 200, "{off}");
    assert!(server_closes(&mut own), "phone access is off");
    let config = s.home.load_hosting_config().unwrap().unwrap();
    assert_eq!((config.public_origin, config.phone), (None, None));
    let mut headers = through_tailscale(Some(OWNER));
    headers.push(("Cookie", &phone.cookie));
    let resp = s.call("GET", "/api/ui/state", &headers, None);
    assert_eq!(error_of(&resp), "public_address_not_saved", "{resp}");
    // The device stays in the list and is known again at the same address.
    switch_on(&s, &owner, true);
    let resp = s.call("GET", "/api/ui/state", &headers, None);
    assert_eq!(http_status(&resp), 200, "{resp}");
    s.stop();
}

#[test]
fn an_address_from_the_command_line_has_its_own_rules() {
    let base = std::env::temp_dir().join(format!("jeo-bot-phone-flag-{}", random_hex(6).unwrap()));
    let home = BotHome::new(base.join("home"));
    let saved = || {
        home.update_hosting_config(|config| {
            config.public_origin = Some(PUBLIC.into());
            config.phone = Some(block(true));
            Ok(true)
        })
    };
    saved().unwrap();
    let stranger = hosting::Visitor::of(&BTreeMap::new());
    for (flag, address, is_shut_out) in [
        (None, PUBLIC, true),
        (Some(PUBLIC), PUBLIC, true),
        (
            Some("https://bots.example.com"),
            "https://bots.example.com",
            false,
        ),
    ] {
        let public = hosting::PublicOrigin::resolve(&home, flag).unwrap();
        assert_eq!(public.current().as_deref(), Some(address));
        assert_eq!(public.shuts_out(&stranger), is_shut_out, "{flag:?}");
    }

    // It stays open until JeoBts is started without it, so "off" does not pretend anything. But
    // what is saved goes: else the phones would be back right after that start.
    let off = |flag: &str| {
        let public = hosting::PublicOrigin::resolve(&home, Some(flag)).unwrap();
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 4789));
        let stop = Arc::new(AtomicBool::new(false));
        let ui_state = UiServerState::with_token_scrub(addr, None, true, None, stop, None);
        let ui_state = Arc::new(ui_state.with_public_origin(public));
        phone::answer(&home, &ui_state, phone::STOP, b"{}", None)
    };
    let Err(phone::Refusal::Because(409, error)) = off(PUBLIC) else {
        panic!("{PUBLIC} is still open");
    };
    assert_eq!(error["error"], "address_fixed");
    let next = hosting::PublicOrigin::resolve(&home, None).unwrap();
    assert_eq!(next.current(), None);
    assert_eq!(home.load_hosting_config().unwrap().unwrap().phone, None);
    saved().unwrap();
    assert!(off("https://bots.example.com").is_ok());
    assert_eq!(home.load_hosting_config().unwrap().unwrap().phone, None);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn tailscale_must_lead_to_this_server() {
    let base = std::env::temp_dir().join(format!("jeo-bot-phone-bind-{}", random_hex(6).unwrap()));
    let home = BotHome::new(base.join("home"));
    for (ip, is_ok) in [
        ("127.0.0.1", true),
        ("0.0.0.0", true),
        ("::1", false),
        ("127.0.0.2", false),
        ("192.0.2.7", false),
    ] {
        let addr = SocketAddr::new(ip.parse().unwrap(), 4789);
        let stop = Arc::new(AtomicBool::new(false));
        let ui_state = UiServerState::with_token_scrub(addr, None, true, None, stop, None);
        let ui_state = Arc::new(ui_state);
        let body = json!({ "name": PUBLIC_HOST }).to_string();
        let answer = phone::answer(&home, &ui_state, phone::START, body.as_bytes(), None);
        match answer {
            Ok((status, _)) => assert!(is_ok && status == 202, "{ip}"),
            Err(phone::Refusal::Because(status, error)) => {
                assert!(!is_ok, "{ip}: {error}");
                assert_eq!(status, 409);
                assert_eq!(error["error"], "not_on_local_address");
            }
            Err(phone::Refusal::Store(e)) => panic!("{ip}: {e}"),
        }
        ui_state.phone.finish();
    }
    let _ = fs::remove_dir_all(base);
}

/// The answers go through the scrubber for secrets, which must leave these alone.
#[test]
fn links_commands_and_pictures_come_through_whole() {
    let payload = json!({
        "link": [
            "https://login.tailscale.com/f/serve?node=nExample1",
            "https://login.tailscale.com/f/serve?node=nAb3dEf9hJk2CNTRL",
            "https://login.tailscale.com/f/funnel?node=n0123456789CNTRL&auth=1",
            "https://login.tailscale.com/admin/dns",
            "https://tailscale.com/download",
            "http://127.0.0.1:4789",
        ],
        "command": [
            "sudo tailscale set --operator=$USER",
            "sudo tailscale up",
            "sudo systemctl start tailscaled",
            "tailscale serve --https=443 --set-path=/ off",
            "tailscale serve --service=svc:bots --tls-terminated-tcp=8443 off",
            "tailscale funnel --https=443 off",
        ],
        "install_qr": crate::qr::rows("https://tailscale.com/download"),
        "csrf_token": "0123456789abcdef".repeat(4),
    });
    let token = "test-ui-token-0123456789abcdef0123456789abcdef";
    assert_eq!(phone::scrubbed(&payload, token), payload);
    let secret = json!({ "message": format!("Bearer {token}") });
    assert!(!phone::scrubbed(&secret, token).to_string().contains(token));
}

#[test]
fn only_a_token_of_its_own_is_left_for_the_command_line() {
    let base = std::env::temp_dir().join(format!("jeo-bot-ui-token-{}", random_hex(6).unwrap()));
    let home = BotHome::new(base.join("home"));
    home.init().unwrap();
    let token_files = || {
        let files = fs::read_dir(&home.root).unwrap().flatten();
        let mut names: Vec<String> = files
            .map(|f| f.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("ui-") && name.ends_with(".token"))
            .collect();
        names.sort();
        names
    };
    let serve = |token: Option<&str>| {
        let host = crate::HostOptions::default();
        let shutdown = Arc::clone(&host.shutdown);
        let cfg = UiServeConfig {
            port: 0,
            no_executor: true,
            token: token.map(str::to_string),
            ..Default::default()
        };
        let home = home.clone();
        let server = thread::spawn(move || serve_ui_with(home, cfg, host).unwrap());
        (shutdown, server)
    };

    // What closed windows left behind goes with the next start, but not the file of a server that
    // still runs.
    let listen = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port_of = |listener: &TcpListener| listener.local_addr().unwrap().port();
    let (one, other) = (listen(), listen());
    let (running, gone) = (port_of(&one), port_of(&other));
    drop(other);
    let left = |port: u16| crate::ui_token_path(&home, port);
    for port in [running, gone] {
        fs::write(left(port), "x".repeat(64)).unwrap();
    }
    let (shutdown, server) = serve(None);
    let deadline = Instant::now() + Duration::from_secs(30);
    while token_files().len() != 2 || left(gone).exists() {
        assert!(Instant::now() < deadline, "{:?}", token_files());
        thread::sleep(Duration::from_millis(10));
    }
    fs::remove_file(left(running)).unwrap();
    let names = token_files();
    let port = names[0].strip_prefix("ui-").unwrap().strip_suffix(".token");
    let port: u16 = port.unwrap().parse().unwrap();
    assert_eq!(names.len(), 1, "{names:?}");
    let path = crate::ui_token_path(&home, port);
    let token = fs::read_to_string(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    fetch_csrf_bearer(addr, &token);
    shutdown.store(true, Ordering::Relaxed);
    server.join().unwrap();
    assert_eq!(token_files(), [""; 0], "gone with the server");

    // The owner knows this one already.
    let given = "a-token-of-the-owner-0123456789";
    let (shutdown, server) = serve(Some(given));
    thread::sleep(Duration::from_millis(500));
    assert_eq!(token_files(), [""; 0]);
    shutdown.store(true, Ordering::Relaxed);
    server.join().unwrap();

    // A server that needs long to end leaves the file of the next one on its port alone.
    let old = phone::TokenFile::write(&home, 4789, "old").unwrap();
    let new = phone::TokenFile::write(&home, 4789, "new").unwrap();
    drop(old);
    assert_eq!(
        fs::read_to_string(crate::ui_token_path(&home, 4789)).unwrap(),
        "new"
    );
    drop(new);
    assert_eq!(token_files(), [""; 0]);
    let _ = fs::remove_dir_all(base);
}
