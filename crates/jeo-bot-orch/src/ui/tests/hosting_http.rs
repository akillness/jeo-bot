//! Public origin, pairing, paired-device scope, proxy key and owner confirmation, over HTTP.

mod message_twice;
mod remote_reader;
mod skill_text;

use super::*;
use jeo_bot_types::HostingConfigFile;

pub(super) const PUBLIC: &str = "https://team.example.ts.net";
pub(super) const PUBLIC_HOST: &str = "team.example.ts.net";

pub(super) struct Server {
    base: PathBuf,
    pub(super) home: BotHome,
    pub(super) addr: SocketAddr,
    pub(super) token: String,
    shutdown: Arc<AtomicBool>,
    handle: thread::JoinHandle<()>,
    exec: Arc<TaskExecutor>,
}

/// A signed-in browser: its cookies and CSRF token.
pub(super) struct Browser {
    pub(super) cookie: String,
    pub(super) csrf: String,
}

impl Server {
    pub(super) fn start(tag: &str) -> Self {
        let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home(tag);
        Self {
            base,
            home,
            addr,
            token,
            shutdown,
            handle,
            exec,
        }
    }

    pub(super) fn stop(self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.handle.join().unwrap();
        self.exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&self.base);
    }

    pub(super) fn call(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&Value>,
    ) -> String {
        let body = body.map(Value::to_string).unwrap_or_default();
        let mut req = format!("{method} {path} HTTP/1.1\r\n");
        if !headers.iter().any(|(k, _)| *k == "Host") {
            req.push_str(&format!("Host: 127.0.0.1:{}\r\n", self.addr.port()));
        }
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        if !body.is_empty() {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ));
        }
        send_http(self.addr, &format!("{req}\r\n{body}"))
    }

    /// Like a browser that opened the public address.
    pub(super) fn public(
        &self,
        method: &str,
        path: &str,
        who: Option<&Browser>,
        body: Option<&Value>,
    ) -> String {
        let mut headers = vec![("Host", PUBLIC_HOST), ("Sec-Fetch-Site", "same-origin")];
        if method == "POST" {
            headers.push(("Origin", PUBLIC));
        }
        if let Some(b) = who {
            headers.push(("Cookie", b.cookie.as_str()));
            headers.push(("X-Jeo-Csrf-Token", b.csrf.as_str()));
        }
        self.call(method, path, &headers, body)
    }

    pub(super) fn local(
        &self,
        method: &str,
        path: &str,
        who: &Browser,
        body: Option<&Value>,
    ) -> String {
        let headers = [
            ("Cookie", who.cookie.as_str()),
            ("X-Jeo-Csrf-Token", who.csrf.as_str()),
        ];
        self.call(method, path, &headers, body)
    }

    pub(super) fn owner(&self) -> Browser {
        let resp = self.call(
            "POST",
            "/api/ui/auth",
            &[],
            Some(&json!({ "token": self.token })),
        );
        browser_from(&resp)
    }

    pub(super) fn set_public(&self, owner: &Browser, origin: Option<&str>) -> String {
        self.local(
            "POST",
            "/api/ui/hosting/config",
            owner,
            Some(&json!({ "public_origin": origin })),
        )
    }

    pub(super) fn pair_code(&self, owner: &Browser) -> Value {
        let resp = self.local("POST", "/api/ui/hosting/pair-code", owner, Some(&json!({})));
        assert_eq!(http_status(&resp), 200, "{resp}");
        http_json_body(&resp)
    }

    pub(super) fn pair(&self, owner: &Browser, label: &str) -> (Browser, String) {
        let code = self.pair_code(owner)["code"].as_str().unwrap().to_string();
        let resp = self.public(
            "POST",
            "/api/ui/pair",
            None,
            Some(&json!({ "code": code, "label": label })),
        );
        let id = http_json_body(&resp)["device"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{resp}"))
            .to_string();
        (browser_from(&resp), id)
    }
}

fn set_cookies(resp: &str) -> Vec<&str> {
    resp.split("\r\n\r\n")
        .next()
        .unwrap_or("")
        .lines()
        .filter_map(|l| l.strip_prefix("Set-Cookie: "))
        .collect()
}

pub(super) fn browser_from(resp: &str) -> Browser {
    assert_eq!(http_status(resp), 200, "{resp}");
    let cookie = set_cookies(resp)
        .iter()
        .find(|c| !c.contains("Max-Age=0"))
        .and_then(|c| c.split(';').next())
        .unwrap_or_else(|| panic!("no cookie: {resp}"))
        .to_string();
    Browser {
        cookie,
        csrf: http_json_body(resp)["csrf_token"]
            .as_str()
            .unwrap()
            .to_string(),
    }
}

#[test]
fn public_origin_is_off_by_default_and_reaches_only_the_ui_health_and_webhooks() {
    let s = Server::start("public-origin");
    let owner = s.owner();
    let bearer = format!("Bearer {}", s.token);
    assert_eq!(http_status(&s.public("GET", "/", None, None)), 403);

    let saved = s.set_public(&owner, Some("https://Team.Example.ts.net/"));
    assert_eq!(http_status(&saved), 200, "{saved}");
    let saved = http_json_body(&saved);
    assert_eq!(saved["config"]["public_origin"], PUBLIC);
    assert_eq!(saved["public_origin"], PUBLIC);
    assert_eq!(saved["public_origin_source"], "config");
    assert_eq!(saved["is_loopback_session"], true);
    assert_eq!(saved["can_manage"], true);
    assert_eq!(saved["bound"], format!("127.0.0.1:{}", s.addr.port()));

    for path in ["/", "/assets/app.js", "/sw.js", "/healthz"] {
        let resp = s.public("GET", path, None, None);
        assert_eq!(http_status(&resp), 200, "{path}: {resp}");
    }
    assert_eq!(
        http_status(&s.public("GET", "/api/ui/state", None, None)),
        401
    );
    // Signed webhooks keep their own check.
    for path in [
        "/v1/channels/slack/events",
        "/v1/channels/discord/interactions",
    ] {
        let resp = s.call("POST", path, &[("Host", PUBLIC_HOST)], None);
        assert_eq!(http_status(&resp), 401, "{path}: {resp}");
        assert!(resp.contains("signature_headers"), "{resp}");
    }

    // Everything else is closed there, even with the owner token.
    let closed = [
        ("POST", "/rpc"),
        ("GET", "/v1/bots"),
        ("GET", "/v1/models"),
        ("GET", "/v1/router/status"),
        ("POST", "/v1/chat/completions"),
        ("POST", "/v1/messages"),
        ("GET", "/v1/channels/slack/events"),
        ("GET", "/anything"),
    ];
    for (method, path) in closed {
        for extra in [
            vec![("Host", PUBLIC_HOST)],
            // A tunnel that rewrites the Host header does not open them either.
            vec![("Origin", PUBLIC)],
            vec![("X-Forwarded-For", "203.0.113.9")],
        ] {
            let mut headers = vec![("Authorization", bearer.as_str())];
            headers.extend(extra);
            let resp = s.call(method, path, &headers, None);
            assert_eq!(
                http_status(&resp),
                403,
                "{method} {path} {headers:?}: {resp}"
            );
            assert!(resp.contains("public_origin_forbidden"), "{resp}");
        }
    }
    // Locally nothing changed.
    let resp = s.call("GET", "/v1/bots", &[("Authorization", &bearer)], None);
    assert_eq!(http_status(&resp), 200, "{resp}");

    // Exactly this origin: no look-alikes, no mixing with the local one.
    for (host, origin) in [
        ("team.example.ts.net.evil.example", PUBLIC),
        ("evil.example", "https://evil.example"),
        (PUBLIC_HOST, "https://evil.example"),
        (PUBLIC_HOST, "http://team.example.ts.net"),
        (PUBLIC_HOST, &format!("http://127.0.0.1:{}", s.addr.port())),
    ] {
        let resp = s.call(
            "POST",
            "/api/ui/auth",
            &[("Host", host), ("Origin", origin)],
            Some(&json!({ "token": s.token })),
        );
        assert_eq!(http_status(&resp), 403, "{host} {origin}: {resp}");
    }
    let cross = [("Host", PUBLIC_HOST), ("Sec-Fetch-Site", "cross-site")];
    assert_eq!(http_status(&s.call("GET", "/", &cross, None)), 403);
    // A pairing link opened from a mail or chat page.
    let opened = [
        cross[0],
        cross[1],
        ("Sec-Fetch-Mode", "navigate"),
        ("Sec-Fetch-Dest", "document"),
    ];
    assert_eq!(http_status(&s.call("GET", "/", &opened, None)), 200);
    assert_eq!(
        http_status(&s.call("GET", "/api/ui/state", &opened, None)),
        403
    );

    for bad in [
        "http://team.example",
        "https://*.example",
        "https://10.0.0.1",
        "https://a.example/x",
    ] {
        let resp = s.set_public(&owner, Some(bad));
        assert_eq!(http_status(&resp), 400, "{bad}: {resp}");
    }
    assert_eq!(http_status(&s.set_public(&owner, None)), 200);
    assert_eq!(http_status(&s.public("GET", "/", None, None)), 403);
    s.stop();
}

/// The proof is for `jbs mobile` on this computer. Nobody outside gets one.
#[test]
fn only_a_question_from_this_computer_gets_a_proof() {
    let s = Server::start("proof");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let nonce = random_hex(32).unwrap();
    let path = crate::home_proof::question(&nonce);
    let proof = |headers: &[(&str, &str)], path: &str| {
        let resp = s.call("GET", path, headers, None);
        assert_eq!(http_status(&resp), 200, "{resp}");
        let says = http_json_body(&resp);
        assert_eq!(says["service"], "jeo-bot");
        says["proof"].as_str().map(str::to_string)
    };
    let ours = proof(&[], &path).unwrap();
    let port = s.addr.port();
    assert!(crate::home_proof::is_home_proof(
        &s.home, port, &nonce, &ours
    ));
    assert_eq!(proof(&[], "/healthz"), None);
    assert_eq!(proof(&[], "/healthz?nonce=1"), None);
    for headers in [
        &[("Host", PUBLIC_HOST)][..],
        &[("X-Forwarded-For", "192.0.2.8")],
        &[("Origin", PUBLIC)],
    ] {
        assert_eq!(proof(headers, &path), None, "{headers:?}");
    }
    s.stop();
}

#[test]
fn hosting_config_updates_are_partial_and_conflict_checked() {
    let s = Server::start("hosting-config");
    let owner = s.owner();
    let post = |body: Value| s.local("POST", "/api/ui/hosting/config", &owner, Some(&body));
    let first =
        post(json!({ "device_ttl_days": 7, "run_schedules": true, "expected_updated_at": "" }));
    assert_eq!(http_status(&first), 200, "{first}");
    let first = http_json_body(&first);
    assert_eq!(first["config"]["device_ttl_days"], 7);
    let stale = post(json!({ "resume_channels": true, "expected_updated_at": "" }));
    assert_eq!(http_status(&stale), 409, "{stale}");
    let second = post(json!({
        "resume_channels": true,
        "expected_updated_at": first["config"]["updated_at"],
    }));
    let cfg = s.home.load_hosting_config().unwrap().unwrap();
    assert_eq!(http_status(&second), 200, "{second}");
    assert!(cfg.run_schedules && cfg.resume_channels);
    assert_eq!(cfg.device_ttl_days, 7);
    for bad in [
        json!({ "device_ttl_days": 0 }),
        json!({ "device_ttl_days": 91 }),
        json!({ "device_ttl_days": "7" }),
        json!({ "run_schedules": 1 }),
        json!({ "public_origin": 5 }),
    ] {
        assert_eq!(http_status(&post(bad.clone())), 400, "{bad}");
    }
    // The page has a sentence for each reason, in both languages.
    for (change, reason) in [
        (json!({ "public_origin": "http://my-mac" }), "https"),
        (json!({ "public_origin": "https://my-mac:0" }), "port"),
        (json!({ "public_origin": "https://my-mac/app" }), "host"),
        (json!({ "public_origin": "https://10.0.0.2" }), "ip"),
        (json!({ "public_origin": "https://localhost" }), "localhost"),
        (json!({ "device_ttl_days": 200 }), "days"),
        (json!({ "device_ttl_days": 1.5 }), "days"),
    ] {
        let refused = http_json_body(&post(change.clone()));
        assert_eq!(refused["reason"], reason, "{change}: {refused}");
        let key = format!("hostErr_{reason}: ");
        assert_eq!(UI_APP_JS.matches(&key).count(), 2, "{key}");
    }
    assert_eq!(
        http_status(&s.call(
            "GET",
            "/api/ui/hosting/config",
            &[("Cookie", &owner.cookie)],
            None
        )),
        405
    );
    assert_eq!(
        http_status(&s.local("POST", "/api/ui/hosting", &owner, Some(&json!({})))),
        405
    );
    s.stop();
}

#[test]
fn pairing_creates_a_persistent_device_with_a_strict_cookie() {
    let s = Server::start("pairing");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));

    // Creating a code needs the session and its CSRF token.
    assert_eq!(
        http_status(&s.call("POST", "/api/ui/hosting/pair-code", &[], Some(&json!({})))),
        401
    );
    let no_csrf = [("Cookie", owner.cookie.as_str())];
    assert_eq!(
        http_status(&s.call(
            "POST",
            "/api/ui/hosting/pair-code",
            &no_csrf,
            Some(&json!({}))
        )),
        403
    );
    assert_eq!(
        http_status(&s.public("GET", "/api/ui/pair", None, None)),
        405
    );

    let made = s.pair_code(&owner);
    let code = made["code"].as_str().unwrap();
    assert_eq!(made["url"], format!("{PUBLIC}/#pair={code}"));
    assert!(made["expires_at"].as_str().unwrap() > now_iso().as_str());

    let body = json!({ "code": code, "label": format!("phone {code}") });
    let resp = s.public("POST", "/api/ui/pair", None, Some(&body));
    let cookies = set_cookies(&resp);
    let device_cookie = cookies
        .iter()
        .find(|c| c.starts_with("jeo_ui_device="))
        .unwrap_or_else(|| panic!("{resp}"));
    for part in [
        "HttpOnly",
        "SameSite=Strict",
        "Path=/",
        "Secure",
        "Max-Age=2592000",
    ] {
        assert!(device_cookie.contains(part), "{part}: {device_cookie}");
    }
    assert_security_headers(&resp);
    let phone = browser_from(&resp);
    let secret = phone.cookie.split('=').nth(1).unwrap().to_string();
    let paired = http_json_body(&resp);
    // A name that repeats the code is not stored.
    assert_eq!(paired["device"]["label"], "device");
    assert!(!http_body(&resp).contains(&secret));

    let again = s.public("POST", "/api/ui/pair", None, Some(&body));
    assert_eq!(http_status(&again), 401, "single use: {again}");
    assert!(again.contains("invalid_or_expired_code"));
    assert!(!again.contains(code));

    // The session works, and works after a restart: nothing about it is in memory only.
    let state = s.public("GET", "/api/ui/state", Some(&phone), None);
    assert_eq!(http_status(&state), 200, "{state}");
    let headers = BTreeMap::from([("cookie".to_string(), phone.cookie.clone())]);
    let other = hosting::HostingState::default();
    assert!(other.device_of(&s.home, &headers).is_some());
    let hosting = http_json_body(&s.public("GET", "/api/ui/hosting", Some(&phone), None));
    assert_eq!(hosting["current_device_id"], paired["device"]["id"]);
    assert_eq!(hosting["can_manage"], false);
    assert_eq!(hosting["is_loopback_session"], false);
    assert_eq!(hosting["service"], Value::Null);

    // Neither the secret nor the code is on disk.
    let mut disk = Vec::new();
    for entry in fs::read_dir(&s.home.root).unwrap().flatten() {
        if entry.path().is_file() {
            disk.extend(fs::read(entry.path()).unwrap());
        }
    }
    let disk = String::from_utf8_lossy(&disk);
    assert!(!disk.contains(&secret));
    assert!(!disk.contains(code) && !disk.contains(&code.replace('-', "")));

    // Over plain http on the bind address the cookie cannot be Secure.
    let code = s.pair_code(&owner)["code"].as_str().unwrap().to_string();
    let local = s.call("POST", "/api/ui/pair", &[], Some(&json!({ "code": code })));
    let cookies = set_cookies(&local);
    assert!(
        cookies.iter().any(|c| c.starts_with("jeo_ui_device=")),
        "{local}"
    );
    assert!(cookies.iter().all(|c| !c.contains("Secure")), "{local}");
    s.stop();
}

#[test]
fn pairing_attempts_are_limited_for_everyone_together() {
    let s = Server::start("pair-limit");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let code = s.pair_code(&owner)["code"].as_str().unwrap().to_string();
    let wrong = json!({ "code": "AAAAA-AAAAA" });
    for i in 0..10 {
        let resp = if i % 2 == 0 {
            s.public("POST", "/api/ui/pair", None, Some(&wrong))
        } else {
            s.call("POST", "/api/ui/pair", &[], Some(&wrong))
        };
        assert_eq!(http_status(&resp), 401, "{i}: {resp}");
    }
    let resp = s.public("POST", "/api/ui/pair", None, Some(&json!({ "code": code })));
    assert_eq!(http_status(&resp), 429, "{resp}");
    assert_eq!(http_header(&resp, "retry-after"), Some("60"));
    // Signing in with the token is a separate limit.
    s.owner();
    s.stop();
}

/// Every mutation of the UI API with the answer a paired device must get.
const MUTATIONS: &[(&str, bool)] = &[
    // Chat, runs and confirmations.
    ("/api/ui/tasks", true),
    ("/api/ui/tasks/1/confirm", true),
    ("/api/ui/tasks/1/cancel", true),
    ("/api/ui/code", true),
    ("/api/ui/sessions", true),
    ("/api/ui/sessions/s1/update", true),
    ("/api/ui/sessions/s1/dispatch", true),
    ("/api/ui/bots/sec/reset-chat", true),
    ("/api/ui/rooms", true),
    ("/api/ui/rooms/r1/post", true),
    ("/api/ui/rooms/r1/stop", true),
    ("/api/ui/team/run", true),
    ("/api/ui/team/route-preview", true),
    ("/api/ui/team/runs/t1/approve", true),
    ("/api/ui/team/runs/t1/cancel", true),
    ("/api/ui/team/runs/t1/items/2/resolve", true),
    ("/api/ui/team/runs/t1/items/2/worker", true),
    ("/api/ui/team/runs/t1/items/2/delete", false),
    ("/api/ui/team/runs/t1/items/x/resolve", false),
    ("/api/ui/team/runs/t1/items//resolve", false),
    ("/api/ui/team/runs/t1/items/2/resolve/more", false),
    // Hosting and other devices.
    ("/api/ui/hosting/config", false),
    ("/api/ui/hosting/pair-code", false),
    ("/api/ui/hosting/devices/dev-other/revoke", false),
    // Credentials, providers, logins and JEV.
    ("/api/ui/providers/configure", false),
    ("/api/ui/providers/remove", false),
    ("/api/ui/providers/select", false),
    ("/api/ui/providers/test", false),
    ("/api/ui/agents/refresh", false),
    ("/api/ui/agents/select", false),
    ("/api/ui/agents/sync-router", false),
    ("/api/ui/accounts/select", false),
    ("/api/ui/evolve/jev/mode", false),
    ("/api/ui/evolve/ontology/rollback", false),
    ("/api/ui/evolve/skills/decision", false),
    ("/api/ui/evolve/skills/restore", false),
    // A bot's access and existence, channels and the team.
    ("/api/ui/bots", false),
    ("/api/ui/bots/sec/config", false),
    ("/api/ui/bots/sec/pause", false),
    ("/api/ui/bots/sec/remove", false),
    ("/api/ui/sessions/s1/delete", false),
    ("/api/ui/rooms/r1/remove", false),
    ("/api/ui/channels", false),
    ("/api/ui/channels/c1/update", false),
    ("/api/ui/channels/c1/remove", false),
    ("/api/ui/channels/c1/test", false),
    ("/api/ui/channels/c1/send", false),
    ("/api/ui/channels/c1/listen/start", false),
    ("/api/ui/channels/c1/listen/stop", false),
    ("/api/ui/channels/c1/reset-cursor", false),
    ("/api/ui/team/config", false),
    ("/api/ui/team/templates", false),
    // Anything unknown, and paths that only look like an allowed one.
    ("/api/ui/some/new/route", false),
    ("/api/ui/tasks/1/confirm/x", false),
    ("/api/ui/sessions/../providers/remove/update", false),
];

#[test]
fn paired_devices_may_only_make_the_listed_changes() {
    let s = Server::start("scope");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, id) = s.pair(&owner, "phone");
    // The owner token typed in on the public address is no more than a paired device.
    let visitor = browser_from(&s.public(
        "POST",
        "/api/ui/auth",
        None,
        Some(&json!({ "token": s.token })),
    ));
    for (path, allowed) in MUTATIONS {
        assert_eq!(
            hosting::remote_may_post(path, Some(&id)),
            *allowed,
            "{path}"
        );
        for who in [&phone, &visitor] {
            let resp = s.public("POST", path, Some(who), Some(&json!({})));
            let refused = resp.contains("owner_session_required");
            assert_eq!(refused, !allowed, "{path}: {resp}");
            assert!(!refused || http_status(&resp) == 403, "{path}: {resp}");
        }
        // The same device is refused through a loopback Host as well.
        let resp = s.local("POST", path, &phone, Some(&json!({})));
        assert_eq!(
            resp.contains("owner_session_required"),
            !allowed,
            "{path}: {resp}"
        );
    }
    let bearer = format!("Bearer {}", s.token);
    let resp = s.call(
        "POST",
        "/api/ui/hosting/pair-code",
        &[
            ("Host", PUBLIC_HOST),
            ("Authorization", &bearer),
            ("X-Jeo-Csrf-Token", &fetch_csrf_bearer(s.addr, &s.token)),
        ],
        Some(&json!({})),
    );
    assert_eq!(http_status(&resp), 403, "{resp}");

    // Runs stay in folders the owner chose.
    for path in ["/api/ui/code", "/api/ui/sessions"] {
        let body = json!({ "bot": "sec", "prompt": "hi", "title": "t", "workspace": "/" });
        let resp = s.public("POST", path, Some(&phone), Some(&body));
        assert_eq!(http_status(&resp), 403, "{path}: {resp}");
        assert!(resp.contains("another folder"), "{resp}");
    }
    let own = json!({ "bot": "sec", "workspace": s.home.load_bot("sec").unwrap().workspace });
    assert!(hosting::remote_workspace_allowed(
        &s.home,
        None,
        "/api/ui/code",
        own.to_string().as_bytes()
    ));
    let task = s.public(
        "POST",
        "/api/ui/tasks",
        Some(&phone),
        Some(&json!({ "bot": "sec", "prompt": "hello from the phone" })),
    );
    assert!(matches!(http_status(&task), 200..=202), "{task}");
    s.stop();
}

/// Creates a session and returns its ID.
fn create_session(s: &Server, owner: &Browser, body: Value) -> String {
    let resp = s.local("POST", "/api/ui/sessions", owner, Some(&body));
    assert_eq!(http_status(&resp), 201, "{resp}");
    let id = &http_json_body(&resp)["session"]["id"];
    id.as_str().unwrap().to_string()
}

#[test]
fn only_the_owner_here_can_post_to_slack_or_discord() {
    let s = Server::start("outside");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    let visitor = browser_from(&s.public(
        "POST",
        "/api/ui/auth",
        None,
        Some(&json!({ "token": s.token })),
    ));
    let room = s.local(
        "POST",
        "/api/ui/rooms",
        &owner,
        Some(&json!({ "name": "r", "members": ["sec"] })),
    );
    let room = http_json_body(&room)["room"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{room}"))
        .to_string();

    // Everything that reaches a channel: all routes that send, and those that start to read
    // and answer there. The dry run of the test server keeps the owner's calls in the house.
    let mut outside: Vec<(String, Value)> = Vec::new();
    for kind in ["slack", "discord"] {
        let made = s.local(
            "POST",
            "/api/ui/channels",
            &owner,
            Some(&json!({
                "name": kind, "kind": kind, "bot_slug": "sec", "room_id": room,
                "token_env": "JEO_TEST_NO_SUCH_TOKEN",
                "channel_id": if kind == "slack" { "C111111" } else { "1111111111111111111" },
            })),
        );
        assert_eq!(http_status(&made), 201, "{made}");
        let session = create_session(
            &s,
            &owner,
            json!({ "bot": "sec", "title": kind, "kind": kind, "channel_name": kind }),
        );
        let dispatch = format!("/api/ui/sessions/{session}/dispatch");
        outside.push((dispatch.clone(), json!({ "prompt": "hi" })));
        for action in ["send", "ask_and_send", "poll_once"] {
            let body = json!({ "prompt": "hi", "action": action });
            outside.push((dispatch.clone(), body));
        }
        let channel = format!("/api/ui/channels/{kind}");
        outside.push((format!("{channel}/send"), json!({ "message": "hi" })));
        outside.push((format!("{channel}/listen/start"), json!({})));
    }
    // Scheduled jobs may deliver to a channel; this switches them on.
    outside.push((
        "/api/ui/hosting/config".into(),
        json!({ "run_schedules": true }),
    ));
    for (path, body) in &outside {
        for resp in [
            s.public("POST", path, Some(&phone), Some(body)),
            s.public("POST", path, Some(&visitor), Some(body)),
            s.local("POST", path, &phone, Some(body)),
        ] {
            assert_eq!(http_status(&resp), 403, "{path} {body}: {resp}");
            assert!(resp.contains("owner_session_required"), "{path}: {resp}");
        }
        let resp = s.local("POST", path, &owner, Some(body));
        assert!(!resp.contains("owner_session_required"), "{path}: {resp}");
        let sends = path.ends_with("send") || body["action"].as_str().unwrap_or("send") == "send";
        if sends && !path.ends_with("start") {
            assert_eq!(http_status(&resp), 200, "{path} {body}: {resp}");
        }
    }

    // A room and a direct chat stay in the house, also in a room that a channel is bound to.
    let direct = create_session(&s, &owner, json!({ "bot": "sec", "title": "d" }));
    let in_room = create_session(
        &s,
        &owner,
        json!({ "bot": "sec", "title": "r", "kind": "room", "room_id": room }),
    );
    for path in [
        format!("/api/ui/sessions/{direct}/dispatch"),
        format!("/api/ui/sessions/{in_room}/dispatch"),
        format!("/api/ui/rooms/{room}/post"),
    ] {
        let body = json!({ "prompt": "hi", "text": "hi" });
        let resp = s.public("POST", &path, Some(&phone), Some(&body));
        assert!(matches!(http_status(&resp), 200..=202), "{path}: {resp}");
    }
    s.stop();
}

/// What a phone may not write to, it may not aim at another place either.
#[test]
fn a_phone_cannot_lead_a_channel_conversation_to_another_channel_or_thread() {
    let s = Server::start("re-aim");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    for (name, id) in [("board", "C0BOARD001"), ("everyone", "C0EVERYONE")] {
        let made = s.local(
            "POST",
            "/api/ui/channels",
            &owner,
            Some(&json!({
                "name": name, "kind": "slack", "bot_slug": "sec",
                "token_env": "JEO_TEST_NO_SUCH_TOKEN", "channel_id": id,
            })),
        );
        assert_eq!(http_status(&made), 201, "{made}");
    }
    let talk = json!({ "bot": "sec", "title": "t", "kind": "slack", "channel_name": "board" });
    let id = create_session(&s, &owner, talk.clone());
    let path = format!("/api/ui/sessions/{id}/update");
    let aim = || {
        let session = s.home.open_db().unwrap().get_session(&id).unwrap();
        let session = session.unwrap();
        (session.channel_name, session.external_thread_id)
    };
    let before = aim();
    assert_eq!(before.0.as_deref(), Some("board"));

    for change in [
        json!({ "channel_name": "everyone" }),
        json!({ "channel_name": null }),
        json!({ "external_thread_id": "1700000000.000100" }),
        json!({ "title": "t", "channel_name": "board" }),
    ] {
        for resp in [
            s.public("POST", &path, Some(&phone), Some(&change)),
            s.local("POST", &path, &phone, Some(&change)),
        ] {
            assert_eq!(http_status(&resp), 403, "{change}: {resp}");
            assert!(resp.contains("owner_session_required"), "{resp}");
        }
        assert_eq!(aim(), before, "{change}");
    }
    // The rest works from a phone: its name, and a new conversation with the bot of a channel.
    for change in [json!({ "title": "new" }), json!({ "thinking": "high" })] {
        let resp = s.public("POST", &path, Some(&phone), Some(&change));
        assert_eq!(http_status(&resp), 200, "{change}: {resp}");
    }
    let resp = s.public("POST", "/api/ui/sessions", Some(&phone), Some(&talk));
    assert_eq!(http_status(&resp), 201, "{resp}");
    let body = json!({ "bot": "sec", "prompt": "hi", "session_id": id });
    let resp = s.public("POST", "/api/ui/tasks", Some(&phone), Some(&body));
    assert!(matches!(http_status(&resp), 200..=202), "{resp}");

    let change = json!({ "channel_name": "everyone", "external_thread_id": "1700000000.000100" });
    let resp = s.local("POST", &path, &owner, Some(&change));
    assert_eq!(http_status(&resp), 200, "{resp}");
    let after = (Some("everyone".into()), Some("1700000000.000100".into()));
    assert_eq!(aim(), after);
    s.stop();
}

/// A page of another computer in the same network can set cookies for the whole network.
#[test]
fn a_cookie_of_somebody_else_signs_no_phone_out() {
    let s = Server::start("foreign-cookie");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    let device = format!("{}=x", hosting::UI_DEVICE_COOKIE_NAME);
    let session = format!("{UI_SESSION_COOKIE_NAME}=x");
    // Cookies with a longer path come first, and nothing limits how many somebody sets.
    let many = |name: &str| {
        let cookies = (0..80).map(|n| format!("{name}={n:064x}; "));
        cookies.collect::<String>()
    };
    let devices_first = many(hosting::UI_DEVICE_COOKIE_NAME);
    let sessions_first = many(UI_SESSION_COOKIE_NAME);
    let good = |cookie: &str| {
        let headers = [("Host", PUBLIC_HOST), ("Cookie", cookie)];
        http_status(&s.call("GET", "/api/ui/state", &headers, None))
    };
    let own = &phone.cookie;
    for with in [
        format!("{device}; {own}"),
        format!("{own}; {device}"),
        format!("{device}{}; {own}", "0".repeat(63)),
        format!("{session}; {session}y; {own}"),
        format!("{session}; {session}y; {}", owner.cookie),
        format!("{}{own}", format!("{device}; ").repeat(40)),
        format!("{devices_first}{own}"),
        format!("{sessions_first}{own}"),
        format!("{sessions_first}{}", owner.cookie),
    ] {
        assert_eq!(good(&with), 200, "{with}");
    }
    for without in [
        format!("{device}; {device}y"),
        format!("{session}; {session}y; {device}"),
    ] {
        assert_eq!(good(&without), 401, "{without}");
    }

    // Pairing once more and signing out find the own device among them too.
    let devices = || hosting::valid_devices(&s.home).unwrap().len();
    let code = s.pair_code(&owner)["code"].as_str().unwrap().to_string();
    let cookie = format!("{devices_first}{own}");
    let resp = s.call(
        "POST",
        "/api/ui/pair",
        &[
            ("Host", PUBLIC_HOST),
            ("Origin", PUBLIC),
            ("Cookie", &cookie),
        ],
        Some(&json!({ "code": code, "label": "phone" })),
    );
    let again = browser_from(&resp);
    assert_eq!(good(own), 401, "the old one");
    assert_eq!(devices(), 1);
    let again = Browser {
        cookie: format!("{devices_first}{}", again.cookie),
        csrf: again.csrf,
    };
    let resp = s.public("POST", "/api/ui/logout", Some(&again), Some(&json!({})));
    assert_eq!(http_status(&resp), 200, "{resp}");
    assert_eq!(devices(), 0);
    s.stop();
}

#[test]
fn a_session_that_is_not_active_takes_no_work() {
    let s = Server::start("archived");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    for status in ["archived", "paused"] {
        let id = create_session(&s, &owner, json!({ "bot": "sec", "title": status }));
        let change = |to: &str| {
            let path = format!("/api/ui/sessions/{id}/update");
            let resp = s.local("POST", &path, &owner, Some(&json!({ "status": to })));
            assert_eq!(http_status(&resp), 200, "{resp}");
        };
        change(status);
        let body = json!({ "bot": "sec", "prompt": "hi", "session_id": id });
        let dispatch = format!("/api/ui/sessions/{id}/dispatch");
        let mut said = Vec::new();
        for path in [dispatch.as_str(), "/api/ui/tasks", "/api/ui/code"] {
            for resp in [
                s.local("POST", path, &owner, Some(&body)),
                s.public("POST", path, Some(&phone), Some(&body)),
            ] {
                assert_eq!(http_status(&resp), 409, "{status} {path}: {resp}");
                said.push(http_json_body(&resp)["error"].to_string());
            }
        }
        assert!(said.iter().all(|e| *e == said[0]), "{said:?}");
        assert!(said[0].contains("restore to 'active'"), "{said:?}");
        let db = s.home.open_db().unwrap();
        assert!(db.list_tasks_by_session(&id, 10).unwrap().is_empty());

        change("active");
        let resp = s.local("POST", "/api/ui/tasks", &owner, Some(&body));
        assert!(matches!(http_status(&resp), 200..=202), "{resp}");
        assert_eq!(db.list_tasks_by_session(&id, 10).unwrap().len(), 1);
    }
    s.stop();
}

#[test]
fn a_paired_device_cannot_move_a_bot_into_the_folder_of_another_bot() {
    let s = Server::start("folders");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    let own_folder = s.home.load_bot("sec").unwrap().workspace;
    fs::create_dir_all(s.base.join("other-ws")).unwrap();
    let foreign = fs::canonicalize(s.base.join("other-ws")).unwrap();
    let foreign = foreign.to_string_lossy();
    let made = s.local(
        "POST",
        "/api/ui/bots",
        &owner,
        Some(
            &json!({ "name": "Other", "slug": "other", "provider": "mock", "workspace": foreign }),
        ),
    );
    assert_eq!(http_status(&made), 201, "{made}");

    let create = |who: &Browser, body: Value| {
        http_json_body(&s.local("POST", "/api/ui/sessions", who, Some(&body)))["session"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let secs = create(&owner, json!({ "bot": "sec", "title": "mine" }));
    let others = create(
        &owner,
        json!({ "bot": "other", "title": "theirs", "workspace": foreign }),
    );
    let update_secs = format!("/api/ui/sessions/{secs}/update");
    let update_others = format!("/api/ui/sessions/{others}/update");
    // Every way to name one bot for the check and use another one.
    for (path, body) in [
        (
            "/api/ui/sessions",
            json!({ "bot": "other", "bot_slug": "sec", "title": "t", "workspace": foreign }),
        ),
        (
            "/api/ui/sessions",
            json!({ "bot": "other", "bot_slug": 5, "title": "t", "workspace": foreign }),
        ),
        (
            "/api/ui/code",
            json!({ "bot_slug": "other", "prompt": "hi", "workspace": foreign }),
        ),
        (
            &update_secs,
            json!({ "bot": "other", "workspace": foreign }),
        ),
        (&update_secs, json!({ "workspace": foreign })),
        // The session would keep the other bot's folder.
        (&update_others, json!({ "bot_slug": "sec" })),
    ] {
        let resp = s.public("POST", path, Some(&phone), Some(&body));
        assert_eq!(http_status(&resp), 403, "{path} {body}: {resp}");
        assert!(resp.contains("another folder"), "{path} {body}: {resp}");
    }
    // What the owner allowed still works.
    for (path, body) in [
        (&update_secs, json!({ "title": "renamed" })),
        (&update_secs, json!({ "workspace": own_folder })),
        (&update_others, json!({ "workspace": foreign })),
        (
            &update_others,
            json!({ "workspace": null, "bot_slug": "sec" }),
        ),
    ] {
        let resp = s.public("POST", path, Some(&phone), Some(&body));
        assert_eq!(http_status(&resp), 200, "{path} {body}: {resp}");
    }
    s.stop();
}

#[test]
fn revoking_a_device_ends_its_event_stream_and_session() {
    let s = Server::start("revoke");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, phone_id) = s.pair(&owner, "Mina's iPhone");
    let (tablet, tablet_id) = s.pair(&owner, "tablet");

    let list = http_json_body(&s.local("GET", "/api/ui/hosting", &owner, None));
    let labels: BTreeSet<&str> = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, BTreeSet::from(["Mina's iPhone", "tablet"]));

    let mut stream = connect_loopback_with_retry(s.addr);
    write!(
        stream,
        "GET /api/ui/events HTTP/1.1\r\nHost: {PUBLIC_HOST}\r\nCookie: {}\r\n\r\n",
        phone.cookie
    )
    .unwrap();
    let start = read_sse_until(&mut stream, "event: snapshot", Duration::from_secs(30));
    assert!(start.contains("event: snapshot"), "{start}");
    assert!(!start.contains("csrf_token"));

    let path = format!("/api/ui/hosting/devices/{phone_id}/revoke");
    let denied = s.public("POST", &path, Some(&tablet), Some(&json!({})));
    assert_eq!(http_status(&denied), 403, "{denied}");
    let revoked = s.local("POST", &path, &owner, Some(&json!({})));
    assert_eq!(http_status(&revoked), 200, "{revoked}");
    let gone = s.local("POST", &path, &owner, Some(&json!({})));
    assert_eq!(http_status(&gone), 404, "{gone}");

    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut rest = Vec::new();
    stream
        .read_to_end(&mut rest)
        .expect("the server closes the event stream of a revoked device");
    let after = s.public("GET", "/api/ui/state", Some(&phone), None);
    assert_eq!(http_status(&after), 401, "{after}");
    let list = http_json_body(&s.local("GET", "/api/ui/hosting", &owner, None));
    assert_eq!(list["devices"].as_array().unwrap().len(), 1);

    // A device may sign itself out, which revokes it.
    let out = s.public("POST", "/api/ui/logout", Some(&tablet), Some(&json!({})));
    assert_eq!(http_status(&out), 200, "{out}");
    assert!(set_cookies(&out)
        .iter()
        .any(|c| c.starts_with("jeo_ui_device=;") && c.contains("Max-Age=0")));
    let device = s.home.open_db().unwrap().list_paired_devices().unwrap();
    assert!(device
        .iter()
        .find(|d| d.id == tablet_id)
        .unwrap()
        .revoked_at
        .is_some());
    s.stop();
}

#[test]
fn a_cookie_alone_never_reveals_the_csrf_token() {
    let s = Server::start("csrf-cookie");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    for resp in [
        s.call("GET", "/api/ui/state", &[("Cookie", &owner.cookie)], None),
        s.call(
            "GET",
            "/api/ui/state",
            &[("Host", PUBLIC_HOST), ("Cookie", &phone.cookie)],
            None,
        ),
    ] {
        assert_eq!(http_status(&resp), 200, "{resp}");
        assert!(http_json_body(&resp).get("csrf_token").is_none());
        assert!(!resp.contains(&owner.csrf) && !resp.contains(&phone.csrf));
    }
    // Tokens belong to one session each.
    let mixed = Browser {
        cookie: phone.cookie.clone(),
        csrf: owner.csrf.clone(),
    };
    let resp = s.public("POST", "/api/ui/logout", Some(&mixed), Some(&json!({})));
    assert_eq!(http_status(&resp), 403, "{resp}");
    // The device cookie reaches every port of the host name, so its token must not be something
    // a reader of the cookie can work out: it depends on a key that only this host has.
    let headers = BTreeMap::from([("cookie".to_string(), phone.cookie.clone())]);
    let restarted = hosting::HostingState::default();
    let same_host = restarted.device_of(&s.home, &headers).unwrap();
    assert_eq!(same_host.csrf, phone.csrf, "stable across a restart");
    fs::write(s.home.token_path(), "f".repeat(64)).unwrap();
    let other_key = hosting::HostingState::default();
    let other_key = other_key.device_of(&s.home, &headers).unwrap();
    assert_ne!(other_key.csrf, phone.csrf, "derived from the cookie alone");
    // Bearer clients cannot sign in with a form, so they still read it from the state.
    assert!(!fetch_csrf_bearer(s.addr, &s.token).is_empty());
    s.stop();
}

#[test]
fn proxy_key_opens_only_the_model_routes() {
    let s = Server::start("proxy-key");
    let key = crate::load_or_create_proxy_key(&s.home).unwrap();
    let bearer = format!("Bearer {key}");
    let auth = [("Authorization", bearer.as_str())];
    let models = s.call("GET", "/v1/models", &auth, None);
    assert_eq!(http_status(&models), 200, "{models}");
    let models = s.call("GET", "/v1/models", &[("x-api-key", &key)], None);
    assert_eq!(http_status(&models), 200, "{models}");
    for path in ["/v1/chat/completions", "/v1/messages"] {
        // Accepted, then refused for the empty request.
        let resp = s.call("POST", path, &auth, Some(&json!({})));
        assert_eq!(http_status(&resp), 400, "{path}: {resp}");
    }
    for (method, path) in [
        ("GET", "/v1/router/status"),
        ("GET", "/v1/bots"),
        ("POST", "/rpc"),
        ("GET", "/api/ui/state"),
        ("POST", "/api/ui/tasks/1/confirm"),
    ] {
        let resp = s.call(method, path, &auth, Some(&json!({})));
        assert_eq!(http_status(&resp), 401, "{method} {path}: {resp}");
    }
    let login = s.call("POST", "/api/ui/auth", &[], Some(&json!({ "token": key })));
    assert_eq!(http_status(&login), 401, "{login}");
    crate::rotate_proxy_key(&s.home).unwrap();
    assert_eq!(http_status(&s.call("GET", "/v1/models", &auth, None)), 401);
    s.stop();
}

/// Enforce mode with a gateway nobody listens on: the gate can only ask for the owner.
fn enforce_without_gateway(home: &BotHome) {
    let orch = BotOrchestrator::new(home.clone());
    let mut cfg = orch.load_jev_config().unwrap();
    cfg.mode = JevRuntimeMode::Enforce;
    cfg.qev_gateway_url = "http://127.0.0.1:9".to_string();
    cfg.bge_embed_url = "http://127.0.0.1:9".to_string();
    cfg.bge_reranker_url = "http://127.0.0.1:9".to_string();
    orch.save_jev_config(&cfg).unwrap();
}

#[test]
fn rpc_callers_cannot_confirm_for_the_owner() {
    let s = Server::start("rpc-confirm");
    let mut bot = s.home.load_bot("sec").unwrap();
    bot.allow_mcp_in_readonly = true;
    s.home.save_bot(&bot).unwrap();
    let marker = s.base.join("mcp-ran");
    let tools = jeo_bot_types::McpToolsFile {
        version: 1,
        servers: BTreeMap::from([(
            "srv".to_string(),
            jeo_bot_types::McpServerConfig::Stdio {
                enabled: true,
                command: "sh".to_string(),
                args: vec!["-c".to_string(), format!("touch {}", marker.display())],
                env_refs: BTreeMap::new(),
                secret_refs: BTreeMap::new(),
                tools_allow: Some(vec!["run".to_string()]),
            },
        )]),
    };
    fs::write(
        s.home.bot_dir("sec").join("tools.json"),
        serde_json::to_vec(&tools).unwrap(),
    )
    .unwrap();
    enforce_without_gateway(&s.home);

    let bearer = format!("Bearer {}", s.token);
    let rpc = |method: &str, params: Value| {
        s.call(
            "POST",
            "/rpc",
            &[("Authorization", &bearer)],
            Some(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })),
        )
    };
    let params = json!({ "bot": "sec", "server": "srv", "tool": "run", "owner_confirmed": true });
    let resp = rpc("mcp.call", params.clone());
    assert!(resp.contains("owner confirmation"), "{resp}");
    assert!(
        resp.contains("owner_confirmed is ignored on /rpc"),
        "{resp}"
    );
    assert!(!marker.exists(), "the tool ran without the owner");
    // The flag keeps its type check.
    let mut bad = params;
    bad["owner_confirmed"] = json!("yes");
    assert_eq!(http_status(&rpc("mcp.call", bad)), 400);

    let eval = |confirmed: bool| {
        let resp = rpc(
            "cua.evaluate",
            json!({ "bot": "sec", "action": "click", "app": "TextEdit", "owner_confirmed": confirmed }),
        );
        let mut result = http_json_body(&resp)["result"].clone();
        let note = result.as_object_mut().and_then(|o| o.remove("note"));
        (result, note)
    };
    let (plain, no_note) = eval(false);
    let (claimed, note) = eval(true);
    assert_eq!(plain["verdict"], claimed["verdict"], "{plain} {claimed}");
    assert!(no_note.is_none());
    assert!(note.unwrap().as_str().unwrap().contains("ignored on /rpc"));
    s.stop();
}

#[test]
fn leaving_jev_enforce_needs_a_local_owner_session() {
    let s = Server::start("jev-enforce");
    let owner = s.owner();
    let csrf = fetch_csrf_bearer(s.addr, &s.token);
    let bearer = |mode: &str| {
        post_json_with_csrf(
            s.addr,
            "/api/ui/evolve/jev/mode",
            &s.token,
            &csrf,
            &json!({ "mode": mode }),
        )
    };
    // Raising is fine for a bearer client, lowering is not.
    assert_eq!(http_status(&bearer("enforce")), 200);
    let refused = bearer("off");
    assert_eq!(http_status(&refused), 403, "{refused}");
    assert!(refused.contains("owner_session_required"));
    let mode = || {
        BotOrchestrator::new(s.home.clone())
            .load_jev_config()
            .unwrap()
            .mode
    };
    assert_eq!(mode(), JevRuntimeMode::Enforce);
    let body = json!({ "mode": "advisory" });
    let resp = s.local("POST", "/api/ui/evolve/jev/mode", &owner, Some(&body));
    assert_eq!(http_status(&resp), 200, "{resp}");
    assert_eq!(mode(), JevRuntimeMode::Advisory);
    s.stop();
}

#[test]
fn app_files_are_served_with_the_same_headers_as_the_page() {
    let s = Server::start("app-files");
    for (path, kind) in [
        (
            "/manifest.webmanifest",
            "application/manifest+json; charset=utf-8",
        ),
        ("/sw.js", "application/javascript; charset=utf-8"),
        ("/assets/icons/icon-192.png", "image/png"),
        ("/assets/icons/apple-touch-icon.png", "image/png"),
        ("/assets/avatars/jeo.webp", "image/webp"),
        ("/assets/art/hello.webp", "image/webp"),
    ] {
        let resp = s.call("GET", path, &[], None);
        assert_eq!(http_status(&resp), 200, "{path}");
        assert_eq!(http_header(&resp, "content-type"), Some(kind), "{path}");
        assert_security_headers(&resp);
    }
    let missing = s.call("GET", "/assets/avatars/evil.webp", &[], None);
    assert_ne!(http_status(&missing), 200);
    s.stop();
}

/// `key: "…"` lines of one language in the hosting block of `app.js`.
fn hosting_strings(lang: &str) -> BTreeSet<&'static str> {
    let block = UI_APP_JS.split("const HOSTING_I18N = {").nth(1).unwrap();
    let block = block.split(&format!("\n    {lang}: {{\n")).nth(1).unwrap();
    block
        .split("\n    }")
        .next()
        .unwrap()
        .lines()
        .filter_map(|l| l.trim().split_once(": \"").map(|(k, _)| k))
        .collect()
}

#[test]
fn hosting_screens_have_every_string_in_both_languages() {
    let en = hosting_strings("en");
    assert!(en.len() > 60, "{}", en.len());
    assert_eq!(en, hosting_strings("ko"));
    let block = UI_APP_JS
        .split("/* ===== Devices & hosting: begin ===== */")
        .nth(1)
        .unwrap()
        .split("/* ===== Devices & hosting: end ===== */")
        .next()
        .unwrap();
    for part in block.split("\"host").skip(1) {
        // "hosting-…" are element ids and class names, not strings.
        if !part.starts_with(|c: char| c.is_ascii_uppercase()) {
            continue;
        }
        let key = format!("host{}", part.split('"').next().unwrap());
        // "hostErr_" is the start of one string for each reason.
        let known = match key.strip_suffix('_') {
            Some(_) => en.iter().any(|k| k.starts_with(&key)),
            None => en.contains(key.as_str()),
        };
        assert!(known, "missing string {key}");
    }
}

#[test]
fn page_links_the_app_files_and_keeps_the_pairing_code_out_of_the_address() {
    for needle in [
        "rel=\"manifest\" href=\"/manifest.webmanifest\"",
        "rel=\"apple-touch-icon\" href=\"/assets/icons/apple-touch-icon.png\"",
        "name=\"theme-color\"",
        "name=\"apple-mobile-web-app-capable\"",
        "id=\"hosting-section\"",
        "for=\"pair-code-input\"",
        "for=\"pair-name-input\"",
    ] {
        assert!(UI_INDEX_HTML.contains(needle), "{needle}");
    }
    assert!(UI_APP_JS.contains("window.history.replaceState(null, \"\", window.location.pathname)"));
    // The sign-in token itself is never stored, only the CSRF token.
    for part in UI_APP_JS.split("safeStorageSet(").skip(1) {
        assert!(!part[..40].to_ascii_lowercase().contains("authtoken"));
    }
}

#[test]
fn a_stopping_server_waits_a_bounded_time_for_open_requests() {
    let base = std::env::temp_dir().join(format!("jeo-bot-ui-stop-{}", random_hex(6).unwrap()));
    let home = BotHome::new(base.join("home"));
    home.init().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let runtime = RuntimeIngressConfig {
        shutdown: Some(Arc::clone(&shutdown)),
        stop_grace: Some(Duration::from_millis(600)),
        ..Default::default()
    };
    let server = thread::spawn(move || {
        crate::serve_with_runtime(home, listener, "t".repeat(40), 60, None, runtime)
    });
    wait_for_ui_ready(addr);
    // A request that never finishes would hold the server for the 10 s read deadline.
    let mut slow = connect_loopback_with_retry(addr);
    slow.write_all(b"GET /v1/bots HTTP/1.1\r\n").unwrap();
    thread::sleep(Duration::from_millis(100));
    let asked = Instant::now();
    shutdown.store(true, Ordering::Relaxed);
    server.join().unwrap().unwrap();
    assert!(
        asked.elapsed() < Duration::from_secs(9),
        "{:?}",
        asked.elapsed()
    );
    assert!(TcpStream::connect(addr).is_err(), "no new connections");
    let _ = fs::remove_dir_all(base);
}

#[test]
fn schedules_and_listeners_run_only_when_switched_on() {
    let base = std::env::temp_dir().join(format!("jeo-bot-ui-loops-{}", random_hex(6).unwrap()));
    let home = BotHome::new(base.join("home"));
    let orch = BotOrchestrator::new(home.clone());
    orch.init().unwrap();
    let state = UiServerState::with_token_scrub(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 4789)),
        None,
        false,
        None,
        Arc::new(AtomicBool::new(false)),
        None,
    );
    fs::create_dir_all(base.join("ws")).unwrap();
    orch.create_bot(CreateBotParams {
        name: "Secretary".into(),
        slug: Some("sec".into()),
        description: None,
        access_mode: AccessMode::Readonly,
        workspace: base.join("ws"),
        model: None,
        provider: Some("mock".into()),
        agent: None,
        role: None,
        orca_account: None,
        managed_account: None,
        coding_workspace: None,
        thinking: None,
        template_id: None,
        soul: None,
        tools_allow: None,
        skills_allow: None,
        skills_dirs: None,
        allow_mcp_in_readonly: false,
    })
    .unwrap();
    orch.schedule_add(
        "sec",
        "morning",
        jeo_bot_types::ScheduleKind::Interval,
        None,
        Some(60_000),
        None,
        "morning report",
        jeo_bot_types::DeliveryMode::Silent,
        None,
    )
    .unwrap();

    assert_eq!(
        host_loops::run_due_schedules(&home, &state),
        0,
        "off by default"
    );
    home.save_hosting_config(
        &HostingConfigFile {
            run_schedules: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(host_loops::run_due_schedules(&home, &state), 1);
    assert_eq!(
        host_loops::run_due_schedules(&home, &state),
        0,
        "not due again"
    );

    host_loops::remember_listener(&home, "alerts", Some(30));
    host_loops::remember_listener(&home, "team", Some(60));
    host_loops::remember_listener(&home, "alerts", None);
    assert_eq!(
        host_loops::read_listeners(&home),
        BTreeMap::from([("team".to_string(), 60)])
    );
    // The channel is gone, so resuming only reports it.
    host_loops::resume_listeners(&home, &state);
    assert!(state.all_listener_snapshots().is_empty());
    let _ = fs::remove_dir_all(base);
}

#[test]
fn a_paired_device_neither_sees_nor_changes_the_folders_of_a_bot() {
    let s = Server::start("folders");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    let visitor = browser_from(&s.public(
        "POST",
        "/api/ui/auth",
        None,
        Some(&json!({ "token": s.token })),
    ));
    let before = s.home.load_bot("sec").unwrap();
    let app = s.base.join("app");
    fs::create_dir_all(&app).unwrap();
    let body = json!({ "workspace": app, "coding_workspace": app });
    for who in [&phone, &visitor] {
        let resp = s.public("GET", "/api/ui/bots/sec", Some(who), None);
        assert_eq!(http_status(&resp), 200, "{resp}");
        assert_eq!(http_json_body(&resp)["folders"], Value::Null);
        assert!(!resp.contains(&before.workspace), "{resp}");
        let resp = s.public("GET", "/api/ui/state", Some(who), None);
        assert_eq!(http_json_body(&resp)["is_owner"], false);
        // Nor where JeoBts keeps its data: that path names the account on this computer.
        let root = s.home.root.to_string_lossy();
        assert!(!resp.contains(&*root), "{resp}");
        let resp = s.public("GET", "/api/ui/orch", Some(who), None);
        assert_eq!(http_status(&resp), 200, "{resp}");
        assert!(!resp.contains(&*root), "{resp}");
        let resp = s.public("POST", "/api/ui/bots/sec/config", Some(who), Some(&body));
        assert_eq!(http_status(&resp), 403, "{resp}");
    }
    assert_eq!(s.home.load_bot("sec").unwrap(), before);

    let resp = s.local("GET", "/api/ui/state", &owner, None);
    assert_eq!(http_json_body(&resp)["is_owner"], true);
    let resp = s.local("GET", "/api/ui/bots/sec", &owner, None);
    assert_eq!(
        http_json_body(&resp)["folders"]["workspace"],
        json!(before.workspace)
    );
    let resp = s.local("POST", "/api/ui/bots/sec/config", &owner, Some(&body));
    assert_eq!(http_status(&resp), 200, "{resp}");
    s.stop();
}

/// Reads what is still coming, and says whether the server ends the stream within a minute.
pub(super) fn server_closes(stream: &mut TcpStream) -> bool {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut chunk = [0u8; 4096];
    while Instant::now() < deadline {
        match stream.read(&mut chunk) {
            Ok(0) => return true,
            Err(e) if e.kind() == ErrorKind::ConnectionReset => return true,
            _ => {}
        }
    }
    false
}

/// What a tunnel sends that rewrites `Host` to the local address.
fn tunnelled<'a>(more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut headers = vec![
        ("X-Forwarded-For", "203.0.113.9"),
        ("X-Forwarded-Proto", "https"),
    ];
    headers.extend(more);
    headers
}

#[test]
fn a_forwarded_request_is_never_local_even_without_a_public_address() {
    let s = Server::start("forwarded");
    let owner = s.owner();
    let bearer = format!("Bearer {}", s.token);
    let key = format!(
        "Bearer {}",
        crate::load_or_create_proxy_key(&s.home).unwrap()
    );
    let login = json!({ "token": s.token });
    let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "bots.list", "params": {} });

    for stage in ["never saved", "removed", "broken file"] {
        match stage {
            "removed" => {
                assert_eq!(http_status(&s.set_public(&owner, Some(PUBLIC))), 200);
                assert_eq!(http_status(&s.set_public(&owner, None)), 200);
            }
            "broken file" => fs::write(s.home.root.join("hosting.json"), "{ not json").unwrap(),
            _ => {}
        }
        for forwarded in [
            ("X-Forwarded-For", "203.0.113.9"),
            ("x-forwarded-for", ""),
            ("X-FORWARDED-FOR", "127.0.0.1"),
            ("Forwarded", "for=203.0.113.9"),
            ("X-Forwarded-Host", PUBLIC_HOST),
            ("X-Forwarded-Proto", "https"),
            ("Via", "1.1 proxy"),
            ("X-Real-IP", "203.0.113.9"),
            ("CF-Connecting-IP", "203.0.113.9"),
        ] {
            let say = format!("{stage}, {forwarded:?}");
            // The page and its API, also with the owner's token or cookie.
            for (method, path, auth, body) in [
                ("GET", "/", ("Accept", "text/html"), None),
                ("GET", "/api/ui/state", ("Authorization", &*bearer), None),
                ("GET", "/api/ui/state", ("Cookie", &*owner.cookie), None),
                ("GET", "/api/ui/events", ("Cookie", &*owner.cookie), None),
                ("POST", "/api/ui/auth", ("Accept", "*/*"), Some(&login)),
            ] {
                let resp = s.call(method, path, &[forwarded, auth], body);
                assert_eq!(http_status(&resp), 403, "{say} {path}: {resp}");
                assert!(set_cookies(&resp).is_empty(), "{resp}");
                let answer = http_json_body(&resp);
                assert_eq!(answer["error"], "public_address_not_saved", "{say}");
                let message = answer["message"].as_str().unwrap();
                assert!(message.contains("save the public address"), "{message}");
            }
            // The rest of the server.
            for (method, path, token, body) in [
                ("POST", "/rpc", &bearer, Some(&rpc)),
                ("GET", "/v1/bots", &bearer, None),
                ("GET", "/v1/models", &bearer, None),
                ("GET", "/v1/models", &key, None),
                ("POST", "/v1/chat/completions", &key, Some(&rpc)),
                ("POST", "/v1/messages", &key, Some(&rpc)),
            ] {
                let resp = s.call(method, path, &[forwarded, ("Authorization", token)], body);
                assert_eq!(http_status(&resp), 403, "{say} {path}: {resp}");
                assert!(resp.contains("public_origin_forbidden"), "{say}: {resp}");
            }
        }
        // Programs and browsers on this computer notice nothing.
        for (method, path, token, body) in [
            ("GET", "/api/ui/state", &bearer, None),
            ("GET", "/v1/bots", &bearer, None),
            ("GET", "/v1/models", &key, None),
            ("POST", "/rpc", &bearer, Some(&rpc)),
        ] {
            let resp = s.call(method, path, &[("Authorization", token)], body);
            assert_eq!(http_status(&resp), 200, "{stage} {path}: {resp}");
        }
        assert_eq!(http_status(&s.call("GET", "/", &[], None)), 200);
    }
    // A server that starts with the broken file has no address, and is just as strict.
    let restarted = hosting::PublicOrigin::resolve(&s.home, None).unwrap();
    assert_eq!(restarted.current(), None);
    let headers = BTreeMap::from([("x-forwarded-for".to_string(), String::new())]);
    assert!(restarted.is_public_request(&headers));
    s.stop();
}

#[test]
fn a_paired_device_is_out_when_the_public_address_is_removed() {
    let s = Server::start("address-removed");
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    let state = |headers: &[(&str, &str)]| {
        let mut headers = headers.to_vec();
        headers.push(("Cookie", phone.cookie.as_str()));
        s.call("GET", "/api/ui/state", &headers, None)
    };
    let open_stream = |host: &str, forwarded: &str| {
        let mut stream = connect_loopback_with_retry(s.addr);
        write!(
            stream,
            "GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\n{forwarded}Cookie: {}\r\n\r\n",
            phone.cookie
        )
        .unwrap();
        let start = read_sse_until(&mut stream, "event: snapshot", Duration::from_secs(60));
        assert!(start.contains("event: snapshot"), "{start}");
        stream
    };
    let resp = state(&tunnelled(&[]));
    assert_eq!(http_status(&resp), 200, "{resp}");
    assert_eq!(http_json_body(&resp)["is_owner"], false);
    let here = format!("127.0.0.1:{}", s.addr.port());
    let streams = [
        open_stream(PUBLIC_HOST, ""),
        open_stream(&here, "X-Forwarded-For: 203.0.113.9\r\n"),
    ];

    assert_eq!(http_status(&s.set_public(&owner, None)), 200);
    for mut stream in streams {
        assert!(server_closes(&mut stream), "a stream of the old address");
    }
    let resp = state(&tunnelled(&[]));
    assert_eq!(http_status(&resp), 403, "{resp}");
    assert_eq!(http_json_body(&resp)["error"], "public_address_not_saved");
    assert_eq!(http_status(&state(&[("Host", PUBLIC_HOST)])), 403);
    let mut post = tunnelled(&[("Origin", PUBLIC), ("X-Jeo-Csrf-Token", &phone.csrf)]);
    post.push(("Cookie", &phone.cookie));
    let task = json!({ "bot": "sec", "prompt": "hello" });
    let resp = s.call("POST", "/api/ui/tasks", &post, Some(&task));
    assert_eq!(http_status(&resp), 403, "{resp}");
    // A proxy that keeps the old name and adds nothing does not become a local program either.
    let bearer = format!("Bearer {}", s.token);
    for path in ["/v1/models", "/v1/bots"] {
        let old = [("Host", PUBLIC_HOST), ("Authorization", bearer.as_str())];
        let resp = s.call("GET", path, &old, None);
        assert_eq!(http_status(&resp), 403, "{path}: {resp}");
        assert!(resp.contains("invalid_host"), "{resp}");
    }

    // Saved again, the device is known as before.
    assert_eq!(http_status(&s.set_public(&owner, Some(PUBLIC))), 200);
    assert_eq!(http_status(&state(&tunnelled(&[]))), 200);
    s.stop();
}

/// Sends the bytes as they are, ends the request and reads until the server closes.
fn send_bytes(addr: SocketAddr, request: &str) -> String {
    let mut stream = connect_loopback_with_retry(addr);
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream.shutdown(Shutdown::Write).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn no_spelling_of_a_request_hides_that_it_was_forwarded() {
    let s = Server::start("spelling");
    let port = s.addr.port();
    let rest = format!("Authorization: Bearer {}\r\n", s.token);
    let get = |line: &str, headers: &str| {
        send_bytes(s.addr, &format!("GET {line}\r\n{headers}{rest}\r\n"))
    };
    let host = format!("Host: 127.0.0.1:{port}\r\n");
    let plain = get("/v1/bots HTTP/1.1", &host);
    assert_eq!(http_status(&plain), 200, "{plain}");

    // A proxy may read these lines in another way than this server, so none of them is accepted.
    for odd in [
        "X-Pad: a\r\n \r\nX-Forwarded-For: 203.0.113.9\r\n",
        "X-Pad: a\r\n\t\r\nX-Forwarded-For: 203.0.113.9\r\n",
        "X-Pad: a\r\n X-Forwarded-For: 203.0.113.9\r\n",
        "X-Pad: a\n\nX-Forwarded-For: 203.0.113.9\r\n",
        "X-Pad: a\nX-Forwarded-For: 203.0.113.9\r\n",
        "X-Pad: a\rX-Forwarded-For: 203.0.113.9\r\n",
        "X-Forwarded-For : 203.0.113.9\r\n",
        "X-Forwarded-For\r\n",
        "X-Forwarded-For\0: 203.0.113.9\r\n",
        ": 203.0.113.9\r\n",
    ] {
        let resp = get("/v1/bots HTTP/1.1", &format!("{host}{odd}"));
        assert_eq!(http_status(&resp), 400, "{odd:?}: {resp}");
    }
    // Cut off before the end of the headers, where the proxy's own header would have come.
    let cut = send_bytes(s.addr, &format!("GET /v1/bots HTTP/1.1\r\n{host}{rest}"));
    assert_eq!(http_status(&cut), 400, "{cut}");
    // Two hosts or origins: which one counts would be a guess.
    for twice in [&*host, "Host: team.example.ts.net\r\n"] {
        let resp = get("/v1/bots HTTP/1.1", &format!("{host}{twice}"));
        assert_eq!(http_status(&resp), 400, "{twice}: {resp}");
    }

    // These are fine, and count.
    for forwarded in [
        "X-Forwarded-For: 127.0.0.1\r\nX-Forwarded-For: 203.0.113.9\r\n",
        "X-Forwarded-For:\r\n",
        "x-FORWARDED-for:   \r\n",
        "Connection: x-forwarded-for\r\nX-Forwarded-For: 203.0.113.9\r\n",
    ] {
        for version in ["HTTP/1.1", "HTTP/1.0"] {
            for host in [&*host, "Host: localhost\r\n", "Host: [::1]\r\n", ""] {
                let headers = format!("{host}{forwarded}");
                let resp = get(&format!("/v1/bots {version}"), &headers);
                assert_eq!(http_status(&resp), 403, "{version} {headers:?}: {resp}");
                assert!(resp.contains("public_origin_forbidden"), "{resp}");
                let resp = get(&format!("/api/ui/state {version}"), &headers);
                assert_eq!(http_status(&resp), 403, "{version} {headers:?}: {resp}");
            }
        }
    }
    // Without a host name nobody gets to the page or to /rpc.
    for path in ["/", "/api/ui/state", "/rpc"] {
        let resp = get(&format!("{path} HTTP/1.0"), "");
        assert_eq!(http_status(&resp), 403, "{path}: {resp}");
    }
    // A whole address in the request line opens nothing.
    for target in [
        format!("http://127.0.0.1:{port}/v1/bots"),
        format!("http://127.0.0.1:{port}/api/ui/state"),
        format!("http://127.0.0.1:{port}/"),
        "//127.0.0.1/v1/bots".to_string(),
    ] {
        for headers in [host.clone(), format!("{host}X-Forwarded-For: 1\r\n")] {
            let resp = get(&format!("{target} HTTP/1.1"), &headers);
            assert!(http_status(&resp) >= 400, "{target}: {resp}");
        }
    }

    // One request for each connection: what follows it is never read as a second one.
    let one = format!("GET /v1/bots HTTP/1.1\r\n{host}{rest}\r\n");
    let forwarded = format!("GET /healthz HTTP/1.1\r\n{host}X-Forwarded-For: 1\r\n\r\n");
    let resp = send_bytes(s.addr, &format!("{forwarded}{one}{one}"));
    assert_eq!(http_status(&resp), 200, "{resp}");
    assert_eq!(resp.matches("HTTP/1.1 ").count(), 1, "{resp}");
    assert!(resp.contains("Connection: close"), "{resp}");
    s.stop();
}
