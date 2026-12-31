//! The team routes over real HTTP: guards, settings with conflicts, runs and the bot editor.

use super::team_demo::{seed, Demo};
use super::*;
use jeo_bot_store::NewDelegationInput;
use jeo_bot_types::TeamConfigFile;

/// As many newer runs as the page lists.
const TEAM_PAGE_RUNS_IN_TEST: usize = 20;

pub(super) struct Server {
    base: PathBuf,
    pub(super) home: BotHome,
    addr: SocketAddr,
    token: String,
    csrf: String,
    shutdown: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    exec: Arc<TaskExecutor>,
}

impl Server {
    pub(super) fn start(tag: &str) -> Self {
        let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home(tag);
        let csrf = fetch_csrf_bearer(addr, &token);
        Self {
            base,
            home,
            addr,
            token,
            csrf,
            shutdown,
            handle: Some(handle),
            exec,
        }
    }

    /// A server whose executor is stopped, so that seeded runs stay as they were written.
    fn with_demo(tag: &str) -> (Self, Demo) {
        let server = Self::start(tag);
        server.exec.shutdown_and_join();
        let demo = seed(&server.home);
        (server, demo)
    }

    pub(super) fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let resp = post_json_with_csrf(self.addr, path, &self.token, &self.csrf, body);
        assert_security_headers(&resp);
        (http_status(&resp), http_json_body(&resp))
    }

    pub(super) fn get(&self, path: &str) -> (u16, Value) {
        let resp = get_with_bearer(self.addr, path, &self.token);
        assert_security_headers(&resp);
        (http_status(&resp), http_json_body(&resp))
    }

    fn raw(&self, method: &str, path: &str, extra: &str) -> u16 {
        let host = format!("127.0.0.1:{}", self.addr.port());
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{extra}Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        http_status(&send_http(self.addr, &req))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        // No worker may still use the database when its folder is deleted.
        self.exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&self.base);
    }
}

const POST_ROUTES: [&str; 8] = [
    "/api/ui/team/config",
    "/api/ui/team/templates",
    "/api/ui/team/route-preview",
    "/api/ui/team/run",
    "/api/ui/team/runs/run-0123456789abcdef/approve",
    "/api/ui/team/runs/run-0123456789abcdef/cancel",
    "/api/ui/team/runs/run-0123456789abcdef/items/1/resolve",
    "/api/ui/team/runs/run-0123456789abcdef/items/1/worker",
];
const GET_ROUTES: [&str; 3] = [
    "/api/ui/team",
    "/api/ui/team/runs/run-0123456789abcdef",
    "/api/ui/bots/sec",
];

#[test]
fn team_routes_need_sign_in_the_right_method_the_csrf_token_and_our_own_origin() {
    let server = Server::start("team-guards");
    let auth = format!("Authorization: Bearer {}\r\n", server.token);
    let evil = format!(
        "{auth}X-Jeo-Csrf-Token: {}\r\nOrigin: https://evil.example\r\n",
        server.csrf
    );
    for (method, other, routes) in [
        ("POST", "GET", &POST_ROUTES[..]),
        ("GET", "POST", &GET_ROUTES[..]),
    ] {
        for path in routes {
            assert_eq!(server.raw(method, path, ""), 401, "{path} without sign-in");
            assert_eq!(server.raw(other, path, &auth), 405, "{other} {path}");
            assert_eq!(
                server.raw(method, path, &evil),
                403,
                "{path} from elsewhere"
            );
            if method == "POST" {
                assert_eq!(server.raw(method, path, &auth), 403, "{path} without CSRF");
            }
        }
    }
    let (status, _) = server.get("/api/ui/team/nope");
    assert_eq!(status, 404);
}

#[test]
fn a_new_home_shows_a_switched_off_team_and_the_starter_bots() {
    let server = Server::start("team-fresh");
    let (status, page) = server.get("/api/ui/team");
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["config"]["enabled"], false);
    assert_eq!(page["config"]["auto_delegate"], true);
    assert_eq!(page["templates"].as_array().unwrap().len(), 8);
    assert_eq!(page["runs"], json!([]));
    assert_eq!(page["executor_live"], true);
    assert_eq!(page["dry_run"], true);
    assert_eq!(page["jev_elsewhere_off"], true, "off out of the box");

    let (status, got) = server.post("/api/ui/team/templates", &json!({ "ids": ["tok"] }));
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["config"]["workers"][0]["slug"], "tok");
    let (_, state) = server.get("/api/ui/state");
    let tok = state["bots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["slug"] == "tok")
        .expect("the new bot is in the bot list");
    assert_eq!(tok["avatar"], "tok");
    let (_, orch) = server.get("/api/ui/orch");
    assert_eq!(orch["team"]["enabled"], false);

    let ask = |body| server.post("/api/ui/team/templates", &body);
    assert_eq!(ask(json!({ "ids": ["nobody"] })).0, 400);
    assert_eq!(ask(json!({ "ids": ["memo"], "lang": "fr" })).0, 400);
    assert_eq!(ask(json!({ "ids": ["memo"], "lang": "ko" })).0, 200);
    let (_, state) = server.get("/api/ui/state");
    let names: Vec<&Value> = state["bots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| &b["name"])
        .collect();
    assert!(names.contains(&&json!("메모")) && names.contains(&&json!("Tok")));
}

/// The page shows one language of a starter text. The owner's own words must stay whole, also
/// when they mix both.
#[test]
fn only_an_unchanged_starter_text_counts_as_one() {
    let server = Server::start("starter-text");
    let (status, _) = server.post("/api/ui/team/templates", &json!({ "ids": ["tok"] }));
    assert_eq!(status, 200);
    let is_starter = |slug: &str| {
        let (_, state) = server.get("/api/ui/state");
        let bots = state["bots"].as_array().unwrap();
        let listed = bots.iter().find(|b| b["slug"] == slug).unwrap();
        let (_, editor) = server.get(&format!("/api/ui/bots/{slug}"));
        assert_eq!(listed["is_starter_text"], editor["bot"]["is_starter_text"]);
        listed["is_starter_text"].clone()
    };
    assert_eq!(is_starter("tok"), true);
    assert_eq!(is_starter("sec"), false);
    let own = json!({ "description": "Slack 채널 요약 봇" });
    let (status, got) = server.post("/api/ui/bots/tok/config", &own);
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["bot"]["is_starter_text"], false);
    assert_eq!(is_starter("tok"), false);
}

#[test]
fn a_new_page_opens_with_the_bot_that_leads_the_team() {
    let (server, _) = Server::with_demo("team-first-bot");
    let opens_with = |asked: Option<&str>| {
        let state = UiServerState::with_token_scrub(
            server.addr,
            asked.map(str::to_string),
            true,
            None,
            Arc::new(AtomicBool::new(false)),
            None,
        );
        read_ui_state_payload(&server.home, &state, false, None).unwrap()["active_bot"].clone()
    };
    let lead_by = |slug: Option<&str>| {
        let host = slug.map(str::to_string);
        let change = |cfg: &mut TeamConfigFile| {
            cfg.workers.retain(|w| Some(&w.slug) != host.as_ref());
            cfg.rules.clear();
            cfg.enabled = host.is_some();
            cfg.host_slug = host.clone();
            Ok(true)
        };
        server.home.update_team_config(change).unwrap();
    };
    let first = server.home.list_bots().unwrap()[0].slug.clone();
    assert_ne!(first, "tok");
    lead_by(Some("tok"));
    assert_eq!(opens_with(None), "tok");
    assert_eq!(opens_with(Some("nubi")), "nubi", "`--bot` wins");
    lead_by(None);
    assert_eq!(opens_with(None), first.as_str());
}

#[test]
fn a_save_from_an_old_page_is_refused_and_returns_the_newer_settings() {
    let (server, _) = Server::with_demo("team-conflict");
    let (_, page) = server.get("/api/ui/team");
    let mut config = page["config"].clone();
    let seen = config["updated_at"].clone();
    config["max_items"] = json!(6);
    let body = json!({ "config": config, "expected_updated_at": seen });
    let (status, saved) = server.post("/api/ui/team/config", &body);
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["config"]["max_items"], 6);
    assert_eq!(saved["removed"], json!([]));

    config["max_items"] = json!(2);
    let (status, refused) = server.post(
        "/api/ui/team/config",
        &json!({ "config": config, "expected_updated_at": seen }),
    );
    assert_eq!(status, 409, "{refused}");
    assert!(!refused["error"].as_str().unwrap().is_empty());
    assert_eq!(
        refused["config"]["max_items"], 6,
        "the newer settings come along"
    );
    assert_eq!(
        server.home.load_team_config().unwrap().unwrap().max_items,
        6
    );
}

#[test]
fn unusable_settings_are_refused_with_a_reason() {
    let (server, _) = Server::with_demo("team-invalid");
    let config = server.get("/api/ui/team").1["config"].clone();
    let with = |key: &str, value: Value| {
        let mut config = config.clone();
        config[key] = value;
        json!({ "config": config })
    };
    for (body, needle) in [
        (json!({}), "config"),
        (json!({ "config": 3 }), "config"),
        (with("max_items", json!(9)), "max_items"),
        (with("workers", json!("all")), "expected a sequence"),
        (with("host_slug", json!("ghost")), "ghost"),
    ] {
        let (status, got) = server.post("/api/ui/team/config", &body);
        assert_eq!(status, 400, "{body} -> {got}");
        let error = got["error"].as_str().unwrap();
        assert!(error.contains(needle), "{error}");
    }
}

#[test]
fn try_it_uses_the_settings_that_are_not_saved_yet() {
    let (server, _) = Server::with_demo("team-preview");
    let mut config = server.get("/api/ui/team").1["config"].clone();
    config["rules"] = json!([{
        "name": "Everything to Memo",
        "when": {},
        "send_to": ["@memo"],
    }]);
    let body = json!({ "text": "써줘", "config": config });
    let (status, got) = server.post("/api/ui/team/route-preview", &body);
    assert_eq!(status, 200, "{got}");
    assert!(
        got.get("route").is_some() && got.get("gate").is_some(),
        "{got}"
    );
    let saved = server.home.load_team_config().unwrap().unwrap();
    assert_eq!(saved.rules.len(), 2, "trying must not save");
    let (status, _) = server.post("/api/ui/team/route-preview", &json!({ "text": "  " }));
    assert_eq!(status, 400);
}

#[test]
fn a_run_in_any_state_can_be_read() {
    let (server, demo) = Server::with_demo("team-states");
    for (id, state) in [
        (&demo.mail, "done"),
        (&demo.partial, "done"),
        (&demo.failed, "failed"),
        (&demo.cancelled, "cancelled"),
        (&demo.running, "running"),
        (&demo.approval, "awaiting_approval"),
        (&demo.confirm, "running"),
        (&demo.owner, "running"),
        (&demo.synthesis, "synthesizing"),
    ] {
        let (status, got) = server.get(&format!("/api/ui/team/runs/{id}"));
        assert_eq!(
            (status, &got["run"]["state"]),
            (200, &json!(state)),
            "{got}"
        );
    }
    let (_, partial) = server.get(&format!("/api/ui/team/runs/{}", demo.partial));
    let states: Vec<_> = partial["run"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["state"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(states, ["done", "failed", "skipped"]);
    let (_, waiting) = server.get(&format!("/api/ui/team/runs/{}", demo.confirm));
    assert_eq!(waiting["run"]["items"][1]["task_id"], demo.confirm_task);
}

#[test]
fn a_run_can_be_started_read_approved_and_cancelled() {
    let (server, demo) = Server::with_demo("team-runs");
    let (status, page) = server.get("/api/ui/team");
    assert_eq!(status, 200);
    assert_eq!(page["runs"].as_array().unwrap().len(), 9);
    assert!(page["runs"][0].get("config").is_none(), "lists stay small");

    let (status, got) = server.get(&format!("/api/ui/team/runs/{}", demo.running));
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["run"]["items"].as_array().unwrap().len(), 3);
    assert_eq!(got["run"]["config"]["host_slug"], "jeo");
    let (status, _) = server.get("/api/ui/team/runs/run-0123456789abcdef");
    assert_eq!(status, 404);

    let runs = |id: &str, action: &str| format!("/api/ui/team/runs/{id}/{action}");
    let (status, got) = server.post(&runs(&demo.approval, "approve"), &json!({}));
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["run"]["state"], "running");
    let (status, _) = server.post(&runs(&demo.approval, "approve"), &json!({}));
    assert_eq!(status, 409, "approving twice");

    let (status, got) = server.post(
        &runs(&demo.approval, "cancel"),
        &json!({ "reason": "not needed any more" }),
    );
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["run"]["state"], "cancelled");
    assert_eq!(got["run"]["error"], "not needed any more");
    let (status, _) = server.post(&runs(&demo.mail, "cancel"), &json!({}));
    assert_eq!(status, 409, "a finished run cannot be cancelled");

    let (status, got) = server.post(
        "/api/ui/team/run",
        &json!({ "request": "Plan the week and write it down" }),
    );
    assert_eq!(status, 202, "{got}");
    assert_eq!(got["run"]["origin"], "web");
    assert_eq!(
        got["run"]["dry_run"], true,
        "the server runs in dry-run mode"
    );
    let (status, _) = server.post("/api/ui/team/run", &json!({ "request": "" }));
    assert_eq!(status, 400);
    let (status, got) = server.post("/api/ui/team/run", &json!({ "request": "One more" }));
    assert_eq!(status, 409, "five runs may be open: {got}");
}

#[test]
fn a_run_is_refused_while_the_team_is_off() {
    let server = Server::start("team-off");
    let (status, got) = server.post("/api/ui/team/run", &json!({ "request": "Do it" }));
    assert_eq!(status, 400, "{got}");
    assert!(got["error"].as_str().unwrap().contains("team mode is off"));
}

#[test]
fn the_owner_can_answer_a_question_and_say_who_should_have_done_it() {
    let (server, demo) = Server::with_demo("team-owner");
    let item =
        |run: &str, n: &str, action: &str| format!("/api/ui/team/runs/{run}/items/{n}/{action}");
    let (status, got) = server.post(
        &item(&demo.owner, "1", "resolve"),
        &json!({ "action": "done" }),
    );
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["run"]["items"][0]["state"], "done");
    for (n, body, want) in [
        ("1", json!({ "action": "done" }), 409),
        ("2", json!({ "action": "done" }), 400),
        ("2", json!({ "action": "explode" }), 400),
        ("2", json!({}), 400),
        ("0", json!({ "action": "stop" }), 400),
        ("9", json!({ "action": "stop" }), 400),
        ("2", json!({ "action": "stop" }), 200),
    ] {
        let (status, got) = server.post(&item(&demo.owner, n, "resolve"), &body);
        assert_eq!(status, want, "{n} {body} -> {got}");
    }
    let (status, got) = server.post(&item(&demo.mail, "1", "worker"), &json!({ "slug": "kkom" }));
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["run"]["items"][0]["owner_worker"], "kkom");
    let (status, _) = server.post(
        &item(&demo.mail, "1", "worker"),
        &json!({ "slug": "ghost" }),
    );
    assert!(matches!(status, 400 | 404), "{status}");
}

#[test]
fn every_open_tab_hears_about_a_change_made_elsewhere() {
    let (server, demo) = Server::with_demo("team-live");
    let team = server.get("/api/ui/orch").1["team"].clone();
    assert_eq!(team["enabled"], true, "{team}");
    assert_eq!(team["host_slug"], "jeo");
    assert_eq!(team["active_runs"], 5);
    assert_eq!(
        team["waiting_runs"], 3,
        "approval, file access and a question"
    );
    assert_eq!(team["runs"].as_array().unwrap().len(), 5);
    let led = server
        .home
        .open_db()
        .unwrap()
        .list_delegations(100)
        .unwrap();
    assert_eq!(
        team["led_runs"],
        json!({ "jeo": led.len() }),
        "not only the newest"
    );
    let mut sse = connect_loopback_with_retry(server.addr);
    let host = format!("127.0.0.1:{}", server.addr.port());
    let req = format!(
        "GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\n\r\n",
        server.token
    );
    sse.write_all(req.as_bytes()).unwrap();
    let first = read_sse_until(&mut sse, "event: snapshot", Duration::from_secs(30));
    assert!(first.contains("\"waiting_runs\":3"), "{first}");
    // Another process: only the database changes.
    let other = BotOrchestrator::new(server.home.clone());
    other
        .cancel_team_run(&demo.running, Some("from the terminal"))
        .unwrap();
    let seen = read_sse_until(&mut sse, "event: orch_update", Duration::from_secs(30));
    let update = seen.split("event: orch_update").nth(1).expect(&seen);
    assert!(update.contains("\"active_runs\":4"), "{update}");
}

#[test]
fn an_open_run_does_not_disappear_behind_newer_ones() {
    let (server, demo) = Server::with_demo("team-old-open");
    let db = server.home.open_db().unwrap();
    let waiting = db.require_delegation(&demo.approval).unwrap();
    // Five runs may be open at once, so make room for new ones.
    for id in [&demo.running, &demo.synthesis] {
        db.cancel_delegation(id, None).unwrap();
    }
    for n in 0..TEAM_PAGE_RUNS_IN_TEST {
        let run = db
            .create_delegation(NewDelegationInput {
                host_slug: "jeo".into(),
                session_id: None,
                origin: DelegationOrigin::Cli,
                dry_run: true,
                request: format!("newer {n}"),
                config: waiting.config.clone(),
                gate: None,
                mock_replies: BTreeMap::new(),
            })
            .unwrap();
        db.cancel_delegation(&run.id, None).unwrap();
    }
    for (what, team) in [
        ("page", server.get("/api/ui/team").1),
        ("live", server.get("/api/ui/orch").1["team"].clone()),
    ] {
        let runs = team["runs"].as_array().unwrap();
        for id in [&demo.approval, &demo.confirm, &demo.owner] {
            let hits = runs.iter().filter(|r| r["id"] == **id).count();
            assert_eq!(hits, 1, "{what}: a run that waits for the owner");
        }
        let finished = runs.iter().filter(|r| r["id"] == demo.mail).count();
        assert_eq!(finished, 0, "{what}: old finished runs stay out");
    }
}

/// The page depends on this: it must look at the parts to see that a run has moved on.
#[test]
fn an_answered_part_moves_on_while_its_run_keeps_its_stamp() {
    let (server, demo) = Server::with_demo("team-part-stamp");
    let path = format!("/api/ui/team/runs/{}", demo.confirm);
    let before = server.get(&path).1["run"].clone();
    assert_eq!(before["items"][1]["state"], "needs_confirm");
    BotOrchestrator::new(server.home.clone())
        .confirm_task_headless(demo.confirm_task, 1)
        .unwrap();
    let after = server.get(&path).1["run"].clone();
    assert_ne!(after["items"][1]["state"], "needs_confirm");
    assert_eq!(after["updated_at"], before["updated_at"]);
    let stamp = |run: &Value| run["items"][1]["updated_at"].as_str().unwrap().to_string();
    assert!(stamp(&after) > stamp(&before));
}

#[test]
fn a_question_for_one_bot_is_still_an_ordinary_task() {
    let server = Server::start("team-task");
    let (status, got) = server.post(
        "/api/ui/tasks",
        &json!({ "bot": "sec", "prompt": "hello", "mode": "auto", "auto_parent": true }),
    );
    assert_eq!(status, 201, "{got}");
    assert_eq!(got["task"]["bot_slug"], "sec");
    assert!(got.get("run").is_none());
}

#[test]
fn a_chat_message_the_team_takes_is_answered_with_the_run() {
    let (server, demo) = Server::with_demo("team-202");
    let run = BotOrchestrator::new(server.home.clone())
        .show_team_run(&demo.running)
        .unwrap();
    let (status, reason, body) = team::chat_outcome_json(&server.home, &ChatOutcome::Run(run));
    assert_eq!((status, reason), (202, "Accepted"));
    assert_eq!(body["run"]["id"], json!(demo.running));
    assert!(!body.contains_key("task"));
}

#[test]
fn the_bot_editor_reads_and_writes_the_whole_profile() {
    let server = Server::start("bot-editor");
    let (status, got) = server.get("/api/ui/bots/sec");
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["bot"]["slug"], "sec");
    assert_eq!(got["soul_editable"], true);
    assert!(got["tools_known"].as_array().is_some_and(|t| !t.is_empty()));
    assert_eq!(got["skills_known"], json!([]));
    assert_eq!(
        got["tools_allow"],
        Value::Null,
        "null means: follow the defaults"
    );
    let save = |body: Value| server.post("/api/ui/bots/sec/config", &body);
    let (status, got) = save(json!({
        "name": "Mina",
        "description": "Looks after the calendar",
        "avatar": "memo",
        "soul": "# Mina\n\nShort answers.\n",
        "access_mode": "worktree-write",
        "tools_allow": ["read_file"],
        "skills_allow": [],
        "allow_mcp_in_readonly": true,
    }));
    assert_eq!(status, 200, "{got}");
    let bot = server.home.load_bot("sec").unwrap();
    assert_eq!(
        (bot.name.as_str(), bot.avatar.as_deref()),
        ("Mina", Some("memo"))
    );
    assert_eq!(bot.access_mode, AccessMode::WorktreeWrite);
    assert_eq!(bot.tools_allow, Some(vec!["read_file".to_string()]));
    assert_eq!(bot.skills_allow, Some(vec![]));
    assert!(bot.allow_mcp_in_readonly);
    assert_eq!(
        server.home.read_soul("sec").unwrap(),
        "# Mina\n\nShort answers.\n"
    );

    let (status, _) = save(json!({ "avatar": null, "tools_allow": null, "skills_allow": null }));
    assert_eq!(status, 200);
    let bot = server.home.load_bot("sec").unwrap();
    assert_eq!(
        (bot.avatar, bot.tools_allow, bot.skills_allow),
        (None, None, None)
    );
    assert_eq!(bot.name, "Mina", "fields that were not sent stay");

    for (body, want) in [
        (json!({ "access_mode": "full" }), 403),
        (json!({ "skills_dirs": ["/tmp"] }), 403),
        (json!({ "access_mode": "root" }), 400),
        (json!({ "avatar": "dragon" }), 400),
        (json!({ "name": null }), 400),
        (json!({ "soul": 3 }), 400),
        (json!({ "soul": format!("x {}", server.token) }), 400),
        (json!({ "allow_mcp_in_readonly": "yes" }), 400),
    ] {
        let (status, got) = save(body.clone());
        assert_eq!(status, want, "{body} -> {got}");
    }
    assert_eq!(
        server.home.load_bot("sec").unwrap().access_mode,
        AccessMode::WorktreeWrite
    );
    assert_eq!(server.get("/api/ui/bots/ghost").0, 404);
    assert_eq!(server.get("/api/ui/bots/..%2Fsec").0, 400);
}

#[test]
fn a_personality_with_a_secret_in_it_is_not_editable_in_the_browser() {
    let server = Server::start("soul-secret");
    let soul = "Use ghp_TESTSECRET1234567890123456 for GitHub.\n";
    fs::write(server.home.bot_dir("sec").join("SOUL.md"), soul).unwrap();
    let (_, got) = server.get("/api/ui/bots/sec");
    assert_eq!(got["soul_editable"], false);
    assert!(!got.to_string().contains("ghp_TESTSECRET"), "{got}");
}

#[test]
fn the_owner_sets_both_folders_of_a_bot_in_the_editor() {
    let server = Server::start("folders");
    let folder = |name: &str| {
        let dir = server.base.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    };
    let (notes, app) = (folder("notes"), folder("projects/app"));
    let save = |body: Value| server.post("/api/ui/bots/sec/config", &body);
    let bot = || server.home.load_bot("sec").unwrap();
    let show = |path: &Path| path.to_string_lossy().into_owned();

    let (status, got) = save(json!({ "workspace": show(&notes), "coding_workspace": show(&app) }));
    assert_eq!(status, 200, "{got}");
    assert_eq!(bot().workspace, show(&notes));
    assert_eq!(bot().coding_workspace, Some(show(&app)));
    assert_eq!(
        bot().access_mode,
        AccessMode::Readonly,
        "a folder gives no right"
    );
    // The editor needs the whole path, or it could not be corrected.
    let (_, got) = server.get("/api/ui/bots/sec");
    assert_eq!(got["folders"]["workspace"], json!(show(&notes)));
    assert_eq!(got["folders"]["coding_workspace"], json!(show(&app)));
    assert_eq!(got["folders"]["gap"], Value::Null);
    assert_eq!(got["folders"]["locked"], false);
    // Lists go to every open page, so they keep the short form.
    assert_eq!(got["bot"]["coding_workspace"], ".../app");

    let (status, _) = save(json!({ "name": "Mina" }));
    assert_eq!(status, 200);
    assert_eq!(
        bot().coding_workspace,
        Some(show(&app)),
        "not sent, so kept"
    );
    for empty in [json!(""), Value::Null] {
        save(json!({ "coding_workspace": show(&app) }));
        let (status, _) = save(json!({ "coding_workspace": empty }));
        assert_eq!(status, 200);
        assert_eq!(bot().coding_workspace, None);
    }

    // The CSRF token is needed here like everywhere.
    let body = json!({ "coding_workspace": show(&app) }).to_string();
    let resp = send_http(
        server.addr,
        &format!(
            "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            server.addr.port(),
            server.token,
            body.len()
        ),
    );
    assert_eq!(http_status(&resp), 403, "{resp}");
    assert_eq!(bot().coding_workspace, None);
}

#[test]
fn a_folder_that_is_refused_is_named_with_its_field_and_a_reason() {
    let server = Server::start("folders-bad");
    let base = fs::canonicalize(&server.base).unwrap();
    let before = server.home.load_bot("sec").unwrap();
    let file = base.join("note.txt");
    fs::write(&file, "x").unwrap();
    let path = |p: PathBuf| p.to_string_lossy().into_owned();
    let mut cases = vec![
        ("projects/app".to_string(), "relative"),
        ("../app".to_string(), "relative"),
        (path(base.join("nowhere")), "missing"),
        (path(file), "not_a_folder"),
        ("/".to_string(), "protected"),
        ("/etc".to_string(), "protected"),
        ("~".to_string(), "protected"),
        // The settings of JeoBts, and the folder around them.
        (path(server.home.root.clone()), "protected"),
        (path(server.home.bot_dir("sec")), "protected"),
        (path(base.clone()), "protected"),
        (format!("/tmp/{}", server.token), "token"),
    ];
    #[cfg(unix)]
    {
        let link = base.join("looks-harmless");
        std::os::unix::fs::symlink(server.home.bot_dir("sec"), &link).unwrap();
        cases.push((path(link), "protected"));
    }
    for field in ["workspace", "coding_workspace"] {
        for (folder, reason) in &cases {
            let (status, got) = server.post(
                "/api/ui/bots/sec/config",
                &json!({ field: folder, "name": "X" }),
            );
            assert_eq!(status, 400, "{field} {folder}: {got}");
            assert_eq!(got["field"], field, "{folder}: {got}");
            assert_eq!(got["reason"], *reason, "{field} {folder}: {got}");
            assert!(got["error"].as_str().is_some_and(|e| !e.is_empty()));
        }
        let (status, got) = server.post("/api/ui/bots/sec/config", &json!({ field: 3 }));
        assert_eq!((status, &got["reason"]), (400, &json!("type")));
    }
    let (status, got) = server.post("/api/ui/bots/sec/config", &json!({ "workspace": "" }));
    assert_eq!((status, &got["reason"]), (400, &json!("empty")));
    assert_eq!(
        server.home.load_bot("sec").unwrap(),
        before,
        "nothing was saved"
    );

    // The stored folder was deleted: the editor says so at the field, and a new one repairs it.
    fs::remove_dir_all(&before.workspace).unwrap();
    let (status, got) = server.post("/api/ui/bots/sec/config", &json!({ "name": "Mina" }));
    assert_eq!((status, &got["reason"]), (400, &json!("missing")), "{got}");
    assert_eq!(got["field"], "workspace");
    let fresh = base.join("fresh");
    fs::create_dir_all(&fresh).unwrap();
    let body = json!({ "name": "Mina", "workspace": path(fresh) });
    assert_eq!(server.post("/api/ui/bots/sec/config", &body).0, 200);
}

#[test]
fn the_folders_of_a_full_access_bot_stay_a_matter_of_the_command_line() {
    let server = Server::start("folders-full");
    let app = server.base.join("app");
    fs::create_dir_all(&app).unwrap();
    let mut bot = server.home.load_bot("sec").unwrap();
    bot.access_mode = AccessMode::Full;
    let bot = server.home.save_bot(&bot).unwrap();
    for field in ["workspace", "coding_workspace"] {
        // Lower access in the same request does not open the door either.
        let body = json!({ field: app.to_string_lossy(), "access_mode": "worktree-write" });
        let (status, got) = server.post("/api/ui/bots/sec/config", &body);
        assert_eq!(status, 403, "{got}");
        assert_eq!(got["reason"], "full_access");
    }
    assert_eq!(server.home.load_bot("sec").unwrap(), bot);
    let (_, got) = server.get("/api/ui/bots/sec");
    assert_eq!(got["folders"]["locked"], true);
}

#[test]
fn the_team_page_knows_which_bots_have_no_folder_for_code() {
    let server = Server::start("folders-team");
    let (_, page) = server.get("/api/ui/team");
    assert_eq!(
        page["no_coding_folder"],
        json!({}),
        "a project folder is set"
    );
    let look = |want_gap: Value, want_problems: Value| {
        let (_, page) = server.get("/api/ui/team");
        assert_eq!(page["no_coding_folder"]["sec"], want_gap);
        let (_, got) = server.get("/api/ui/bots/sec");
        assert_eq!(got["folders"]["gap"], want_gap);
        assert_eq!(got["folders"]["problems"], want_problems);
    };
    let mut bot = server.home.load_bot("sec").unwrap();
    let project = bot.workspace.clone();
    // A protected folder is fine for chatting, like the one of the starter bots.
    #[cfg(unix)]
    {
        bot.workspace = "/etc".to_string();
        server.home.save_bot(&bot).unwrap();
        let fine = json!({ "workspace": null, "coding_workspace": null });
        look(json!("none"), fine);
        bot.workspace = project;
    }
    // A folder inside the settings of JeoBts stands for every protected one.
    bot.coding_workspace = Some(server.home.root.to_string_lossy().into_owned());
    server.home.save_bot(&bot).unwrap();
    let protected = json!({ "workspace": null, "coding_workspace": "protected" });
    look(json!("gone"), protected);

    // The owner renames the project: the editor says what is wrong with the stored folder.
    let app = server.base.join("app");
    fs::create_dir_all(&app).unwrap();
    bot.coding_workspace = Some(app.to_string_lossy().into_owned());
    let bot = server.home.save_bot(&bot).unwrap();
    look(
        Value::Null,
        json!({ "workspace": null, "coding_workspace": null }),
    );
    fs::rename(&app, server.base.join("app-2")).unwrap();
    let missing = json!({ "workspace": null, "coding_workspace": "missing" });
    look(json!("gone"), missing);
    fs::remove_dir_all(&bot.workspace).unwrap();
    let both = json!({ "workspace": "missing", "coding_workspace": "missing" });
    look(json!("gone"), both);
}

#[test]
fn a_bot_without_a_typed_slug_gets_the_next_free_one() {
    let server = Server::start("bot-slugs");
    let create = |body: Value| server.post("/api/ui/bots", &body);
    for (name, slug) in [
        ("내 비서", "bot"),
        ("번역 봇", "bot-2"),
        ("여행 도우미", "bot-3"),
    ] {
        let (status, got) = create(json!({ "name": name }));
        assert_eq!(status, 201, "{got}");
        assert_eq!(got["bot"]["slug"], slug);
        assert_eq!(got["bot"]["name"], name);
    }
    // The first character text is in the language of the page.
    let soul = |slug: &str| server.home.read_soul(slug).unwrap();
    assert!(soul("bot").starts_with("# 내 비서\nYou are"));
    let (status, got) = create(json!({ "name": "모나", "slug": "mona", "lang": "ko" }));
    assert_eq!(status, 201, "{got}");
    assert!(soul("mona").starts_with("# 모나\n당신은"));
    // A slug that was typed is the owner's choice, so it is not changed.
    let (status, got) = create(json!({ "name": "번역 봇", "slug": "bot" }));
    assert_eq!(status, 409, "{got}");
    assert_eq!(
        (&got["field"], &got["reason"]),
        (&json!("slug"), &json!("taken"))
    );
    let (status, got) = create(json!({ "name": "Tom", "slug": "Tom!" }));
    assert_eq!(status, 400, "{got}");
    assert_eq!(
        (&got["field"], &got["reason"]),
        (&json!("slug"), &json!("invalid"))
    );
    for reason in ["taken", "invalid"] {
        let key = format!("botSlugErr_{reason}: ");
        assert_eq!(UI_APP_JS.matches(&key).count(), 2, "{key}");
    }
    assert_eq!(server.home.load_bot("bot").unwrap().name, "내 비서");
}

#[test]
fn bots_that_are_created_at_the_same_time_do_not_overwrite_each_other() {
    let server = Server::start("bot-race");
    // No letter or digit that a slug can hold, so all of them start from the same one.
    let names = ["하나", "둘", "셋", "넷", "다섯", "여섯", "일곱", "여덟"];
    let start = std::sync::Barrier::new(names.len());
    let slugs: BTreeSet<String> = thread::scope(|scope| {
        let running: Vec<_> = names
            .iter()
            .map(|name| {
                let (server, start) = (&server, &start);
                scope.spawn(move || {
                    start.wait();
                    let (status, got) = server.post("/api/ui/bots", &json!({ "name": name }));
                    assert_eq!(status, 201, "{got}");
                    let slug = got["bot"]["slug"].as_str().unwrap().to_string();
                    assert_eq!(&server.home.load_bot(&slug).unwrap().name, name);
                    slug
                })
            })
            .collect();
        running.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(slugs.len(), names.len(), "{slugs:?}");
}
