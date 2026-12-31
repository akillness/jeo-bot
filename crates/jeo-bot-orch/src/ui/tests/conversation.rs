//! One conversation page by page, the newest message of a group and what is left of a deleted
//! conversation, over HTTP.

use super::*;
use jeo_bot_policy::sha256_hex;
use jeo_bot_store::{
    CompleteTaskInput, DelegatedTaskLink, NewDelegationInput, NewDelegationItem, NewTaskInput,
};
use jeo_bot_types::{DelegationState, TaskExecutionOptions, TeamConfigFile, TeamWorker};

/// A server whose executor is stopped, so that the store stays as a test wrote it.
struct Server {
    base: PathBuf,
    home: BotHome,
    db: StateDb,
    addr: SocketAddr,
    token: String,
    shutdown: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Server {
    /// With the bots `sec` and `nubi`.
    fn start(tag: &str) -> Self {
        let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home(tag);
        exec.shutdown_and_join();
        let mut nubi = home.load_bot("sec").unwrap();
        nubi.slug = "nubi".into();
        nubi.name = "Nubi".into();
        home.create_bot(&nubi, "Be kind.").unwrap();
        Self {
            base,
            db: home.open_db().unwrap(),
            home,
            addr,
            token,
            shutdown,
            handle: Some(handle),
        }
    }

    fn get(&self, path: &str) -> (u16, Value) {
        let resp = get_with_bearer(self.addr, path, &self.token);
        assert_security_headers(&resp);
        (http_status(&resp), http_json_body(&resp))
    }

    fn ok(&self, path: &str) -> Value {
        let (status, body) = self.get(path);
        assert_eq!(status, 200, "{path}: {body}");
        body
    }

    fn session(&self, bot: &str) -> String {
        let new = CreateSessionParams {
            title: "Trip".into(),
            kind: SessionKind::Direct,
            bot_slug: bot.into(),
            room_id: None,
            channel_name: None,
            external_thread_id: None,
            mode: None,
            thinking: None,
            workspace: None,
        };
        let orch = BotOrchestrator::new(self.home.clone());
        orch.session_create(new).unwrap().id
    }

    fn task(&self, bot: &str, session: Option<&str>, prompt: &str) -> u64 {
        let task = self
            .db
            .create_task_in_session(new_task(bot, prompt), session);
        next_millisecond();
        task.unwrap().id
    }

    /// A run of `sec` with one part for `nubi` that has done its work.
    fn run(&self, session: Option<&str>, request: &str, answer: &str, part: &str) -> String {
        let worker = TeamWorker {
            slug: "nubi".into(),
            ..TeamWorker::default()
        };
        let run = self.db.create_delegation(NewDelegationInput {
            host_slug: "sec".into(),
            session_id: session.map(str::to_string),
            origin: DelegationOrigin::Web,
            dry_run: false,
            request: request.into(),
            config: TeamConfigFile {
                enabled: true,
                host_slug: Some("sec".into()),
                workers: vec![worker],
                ..TeamConfigFile::default()
            },
            gate: None,
            mock_replies: BTreeMap::new(),
        });
        let id = run.unwrap().id;
        let items = [NewDelegationItem {
            title: "Look it up".into(),
            prompt: "look it up".into(),
            ..NewDelegationItem::default()
        }];
        let items = self.db.insert_delegation_items(&id, &items).unwrap();
        let route = jeo_bot_types::RouteReason::default();
        self.db.set_item_route(items[0].id, "nubi", &route).unwrap();
        let go = |from, to, answer| {
            let moved = self.db.update_delegation_state(&id, from, to, answer, None);
            assert!(moved.unwrap());
        };
        go(DelegationState::Planning, DelegationState::Running, None);
        let link = DelegatedTaskLink::Item {
            item_id: items[0].id,
            lane: "auto",
        };
        let mut task = new_task("nubi", "look it up");
        task.execution_options.role = Some(AgentRole::Chat);
        let task = self
            .db
            .create_delegated_task(&id, link, task, None, None)
            .unwrap();
        self.finish(task.id, part);
        self.db
            .snapshot_item_result(items[0].id, "done", Some(part), None)
            .unwrap();
        go(
            DelegationState::Running,
            DelegationState::Synthesizing,
            None,
        );
        go(
            DelegationState::Synthesizing,
            DelegationState::Done,
            Some(answer),
        );
        next_millisecond();
        id
    }

    fn finish(&self, task: u64, text: &str) {
        self.db
            .claim_task_running(task, std::process::id())
            .unwrap()
            .unwrap();
        let done = CompleteTaskInput {
            provider: None,
            model: None,
            effective_thinking: None,
            thinking_note: None,
            route_summary: None,
            fallback_count: 0,
            latency_ms: None,
            result_text: text.into(),
        };
        self.db.complete_task(task, done).unwrap();
    }

    /// The conversation in pages of `limit`: task and run ids, newest first.
    fn pages(&self, key: &str, limit: usize) -> Vec<Vec<String>> {
        let mut pages = Vec::new();
        let mut path = format!("/api/ui/tasks?conversation={key}&limit={limit}");
        loop {
            let page = self.ok(&path);
            assert!(page["counts"].is_object(), "{page}");
            let mut row: Vec<(&str, String)> = Vec::new();
            for kind in ["tasks", "runs"] {
                for entry in page[kind].as_array().unwrap() {
                    let id = entry["id"].to_string().replace('"', "");
                    row.push((entry["created_at"].as_str().unwrap(), id));
                }
            }
            row.sort_by(|a, b| b.0.cmp(a.0));
            pages.push(row.into_iter().map(|(_, id)| id).collect());
            assert_eq!(page["more"], page.get("next").is_some(), "{page}");
            let Some(next) = page.get("next") else {
                return pages;
            };
            let next = next.as_str().unwrap();
            path = format!("/api/ui/tasks?conversation={key}&limit={limit}&before={next}");
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn new_task(bot: &str, prompt: &str) -> NewTaskInput {
    NewTaskInput {
        bot_slug: bot.into(),
        title: prompt.into(),
        prompt: prompt.into(),
        mode: "auto".into(),
        requested_thinking: ThinkingLevel::Auto,
        parent_task_id: None,
        execution_options: TaskExecutionOptions::default(),
    }
}

/// So that what is made next is newer, not equally old.
fn next_millisecond() {
    thread::sleep(Duration::from_millis(2));
}

#[test]
fn a_conversation_has_its_own_tasks_and_runs_and_nothing_else() {
    let s = Server::start("conversation");
    let session = s.session("sec");
    let first = s.task("sec", None, "hi").to_string();
    let elsewhere = s.task("nubi", None, "hi nubi").to_string();
    let run = s.run(None, "compare two laptops", "A is lighter.", "A: 1 kg");
    let in_session = s.task("sec", Some(&session), "a trip").to_string();
    let session_run = s.run(Some(&session), "plan a trip", "By train.", "by train");
    let last = s.task("sec", None, "thanks").to_string();

    let all = [&last, &run, &first];
    for limit in 1..=4 {
        let pages = s.pages("bot:sec", limit);
        assert_eq!(pages.concat().iter().collect::<Vec<_>>(), all, "{limit}");
        assert_eq!(pages.len(), all.len().div_ceil(limit), "{pages:?}");
    }
    assert_eq!(s.pages(&session, 1), [[session_run], [in_session.clone()]]);
    // The part that nubi did for the team is not in its own chat.
    assert_eq!(s.pages("bot:nubi", 50), [[elsewhere]]);
    // A bot that nobody ever wrote to, and one that is not there.
    assert_eq!(s.pages("bot:nobody", 50), [Vec::<String>::new()]);
    assert_eq!(s.pages("sess-0123456789ab", 50), [Vec::<String>::new()]);

    // The same form as in the lists of today.
    let page = s.ok("/api/ui/tasks?conversation=bot%3Asec");
    let list = s.ok("/api/ui/tasks?bot=sec");
    let listed = list["tasks"].as_array().unwrap();
    for task in page["tasks"].as_array().unwrap() {
        assert!(listed.contains(task), "{task}");
    }
    let team = s.ok("/api/ui/team");
    assert!(
        team["runs"].as_array().unwrap().contains(&page["runs"][0]),
        "{page}"
    );

    // Without the new parameter nothing changed.
    let keys: Vec<_> = list.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["counts", "tasks"]);
    let ids = |list: &Value| -> Vec<u64> {
        let tasks = list["tasks"].as_array().unwrap();
        tasks.iter().map(|t| t["id"].as_u64().unwrap()).collect()
    };
    let all_of_sec = [&last, &in_session, &first].map(|id| id.parse::<u64>().unwrap());
    assert_eq!(ids(&list), all_of_sec);
    let ignored = s.ok("/api/ui/tasks?bot=sec&before=nonsense");
    assert_eq!(ids(&ignored), all_of_sec);
}

#[test]
fn a_wrong_request_for_a_conversation_is_refused_with_its_reason() {
    let s = Server::start("conversation-wrong");
    let of_sec = "bot:sec";
    let secret = format!("sess-{}", s.token);
    for (query, error) in [
        ("conversation=", "invalid_conversation"),
        ("conversation=sec", "invalid_conversation"),
        ("conversation=bot:", "invalid_conversation"),
        ("conversation=bot:No%20Slug", "invalid_conversation"),
        ("conversation=sess-", "invalid_conversation"),
        ("conversation=sess-a%2Fb", "invalid_conversation"),
        ("conversation=room:r1", "invalid_conversation"),
        (&format!("conversation={secret}"), "invalid_conversation"),
        (
            &format!("conversation={of_sec}&bot=sec"),
            "conversation_filter_alone",
        ),
        (
            &format!("conversation={of_sec}&state=done"),
            "conversation_filter_alone",
        ),
        (&format!("conversation={of_sec}&before="), "invalid_before"),
        (
            &format!("conversation={of_sec}&before=12"),
            "invalid_before",
        ),
        (
            &format!("conversation={of_sec}&before=2026-01-02T03:04:05.678Z~x1"),
            "invalid_before",
        ),
        (
            &format!("conversation={of_sec}&limit=many"),
            "invalid_limit",
        ),
        (&format!("conversation={of_sec}&limit=-1"), "invalid_limit"),
        (&format!("conversation={of_sec}&limit=1.5"), "invalid_limit"),
    ] {
        let (status, body) = s.get(&format!("/api/ui/tasks?{query}"));
        assert_eq!(
            (status, &body),
            (400, &json!({ "error": error })),
            "{query}"
        );
    }
    let (status, _) = s.get("/api/ui/tasks?session=sess-1");
    assert_eq!(status, 400, "this name is refused in every address");
}

#[test]
fn a_paired_phone_reads_a_conversation_and_sees_no_folder() {
    let s = Server::start("conversation-phone");
    let folder = s.base.display().to_string();
    let task = s.task("sec", None, "where is it?");
    s.finish(task, &format!("In {folder}/ws/a.txt"));
    s.run(
        None,
        "find it",
        &format!("Found {folder}/ws/b.txt"),
        "found",
    );
    let secret = "5e".repeat(32);
    let hash = sha256_hex(secret.as_bytes());
    s.db.add_paired_device("My phone", &hash, 30).unwrap();
    let get = |path: &str, cookie: &str| {
        let host = format!("127.0.0.1:{}", s.addr.port());
        let req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{cookie}\r\n");
        send_http(s.addr, &req)
    };
    let path = "/api/ui/tasks?conversation=bot:sec";
    assert_eq!(http_status(&get(path, "")), 401);
    let resp = get(path, &format!("Cookie: jeo_ui_device={secret}\r\n"));
    assert_eq!(http_status(&resp), 200, "{resp}");
    let page = http_json_body(&resp);
    assert_eq!(page["tasks"][0]["id"], task);
    let answer = page["runs"][0]["result"].as_str().unwrap();
    assert!(answer.contains("b.txt"), "{answer}");
    assert!(!resp.contains(&folder), "{resp}");
}

#[test]
fn the_answer_of_a_run_is_whole_in_its_conversation_and_its_parts_are_cut() {
    let s = Server::start("conversation-long");
    let long = |word: &str| format!("{word} ").repeat(1_000) + "the end";
    let (request, answer, part) = (long("ask"), long("answer"), long("part"));
    let run = s.run(None, &request, &answer, "short");
    let got = s.ok("/api/ui/tasks?conversation=bot:sec");
    assert_eq!(got["runs"][0]["request"], request.as_str());
    assert_eq!(got["runs"][0]["result"], answer.as_str());
    assert_eq!(got["runs"][0]["cut"], false, "nothing is missing");
    assert!(got["runs"][0].get("config").is_none());
    let listed = &s.ok("/api/ui/team")["runs"][0];
    assert_eq!(listed["id"], run.as_str());
    assert_eq!(listed["cut"], true, "the list of runs stays short");

    s.run(None, &request, &answer, &part);
    let got = &s.ok("/api/ui/tasks?conversation=bot:sec&limit=1")["runs"][0];
    assert_eq!(got["result"], answer.as_str());
    assert_eq!(got["cut"], true);
    let shown = got["items"][0]["result"].as_str().unwrap();
    assert_eq!(shown, &part[..2_000]);
}

#[test]
fn a_group_says_its_newest_message_in_one_clean_line() {
    let s = Server::start("conversation-group");
    let room = |name: &str| {
        let members = ["sec".to_string(), "nubi".to_string()];
        s.db.create_room(name, &members, 4, 12).unwrap().id
    };
    let (quiet, busy) = (room("Quiet"), room("Busy"));
    let say = |text: &str| {
        s.db.post_human_message_and_reserve(&busy, "human", text, &[])
            .unwrap();
    };
    say("an older one");
    say("  Two\n\n lines,\tone   row ");
    let path = |room: &str| format!("/api/ui/rooms/{room}");
    let last_in_list = |room: &str| {
        let rooms = s.ok("/api/ui/rooms");
        let rooms = rooms["rooms"].as_array().unwrap();
        let found = rooms.iter().find(|r| r["id"] == room).unwrap();
        found["last_message"].clone()
    };
    assert_eq!(last_in_list(&quiet), Value::Null);
    let empty = s.ok(&path(&quiet));
    assert_eq!(empty["room"].get("last_message"), Some(&Value::Null));

    let opened = s.ok(&path(&busy));
    let last = last_in_list(&busy);
    assert_eq!(last["text"], "Two lines, one row");
    assert_eq!(last["sender"], "human");
    assert_eq!(last["created_at"], opened["messages"][1]["created_at"]);
    assert_eq!(opened["room"]["last_message"], last);
    // What all open pages get says the same.
    let live = s.ok("/api/ui/orch");
    let live = live["rooms"].as_array().unwrap();
    let found = live.iter().find(|r| r["id"] == busy.as_str()).unwrap();
    assert_eq!(found["last_message"], last);

    // Cut, but never through a secret or a folder.
    say(&"가".repeat(500));
    let text = last_in_list(&busy)["text"].as_str().unwrap().to_string();
    assert_eq!(text.chars().count(), 120);
    assert!(text.ends_with("가…"), "{text}");
    say(&"b".repeat(120));
    assert_eq!(last_in_list(&busy)["text"], "b".repeat(120));
    let key = format!("sk-ant-api03-{}", "Ab1".repeat(20));
    let folder = s.home.root.display().to_string();
    for hidden in [key.as_str(), &s.token, &folder] {
        // The start of it stands before the cut and its end behind.
        say(&format!("{} {hidden} and more", "x".repeat(100)));
        let shown = s.ok("/api/ui/orch").to_string();
        let start: String = hidden.chars().take(12).collect();
        assert!(!shown.contains(&start), "{shown}");
    }
    // A folder is known by its name with all its spaces.
    let mut nubi = s.home.load_bot("nubi").unwrap();
    nubi.coding_workspace = Some("/srv/mina  kim/app".into());
    s.home.save_bot(&nubi).unwrap();
    say("read /srv/mina  kim/app/a.txt\nplease");
    assert_eq!(last_in_list(&busy)["text"], "read .../app/a.txt please");
}

#[test]
fn the_line_of_a_group_ends_between_two_signs() {
    // A Korean syllable from a file name on a Mac: 히 without its last part is another one.
    let hih = "\u{1112}\u{1175}\u{11C2}";
    for sign in [
        hih,
        "👩\u{200D}👩\u{200D}👧",
        "🇰🇷",
        "👍🏽",
        "❤\u{FE0F}",
        "e\u{0301}",
    ] {
        let parts = sign.chars().count();
        for inside in 1..parts {
            let before = "x".repeat(ROOM_LINE_CHARS - 1 - inside);
            let line = room_line(&format!("{before}{sign} and more"));
            assert_eq!(line, before + "…", "{sign:?} cut after {inside}");
        }
        let before = "x".repeat(ROOM_LINE_CHARS - 1 - parts);
        let whole = room_line(&format!("{before}{sign} and more"));
        assert_eq!(whole, format!("{before}{sign}…"));
    }
    // Nothing but flags, or a sign without an end, is cut anywhere.
    for endless in ["🇰".repeat(300), format!("a{}", "\u{0301}".repeat(300))] {
        assert_eq!(room_line(&endless).chars().count(), ROOM_LINE_CHARS);
    }
}

#[test]
fn a_deleted_conversation_does_not_fall_into_the_first_one() {
    let s = Server::start("conversation-deleted");
    let session = s.session("sec");
    let first = s.task("sec", None, "hi");
    let kept = s.task("sec", Some(&session), "a trip");
    let csrf = fetch_csrf_bearer(s.addr, &s.token);
    let delete = format!("/api/ui/sessions/{session}/delete");
    let resp = post_json_with_csrf(s.addr, &delete, &s.token, &csrf, &json!({}));
    assert_eq!(http_status(&resp), 200, "{resp}");
    let sessions = s.ok("/api/ui/sessions?include_archived=1");
    assert_eq!(sessions["sessions"], json!([]));

    assert_eq!(s.pages("bot:sec", 50), [[first.to_string()]]);
    let task = s.ok(&format!("/api/ui/tasks/{kept}"));
    assert_eq!(task["task"]["prompt"], "a trip");
    assert_eq!(task["task"]["session_id"], session.as_str());
    let activity = s.ok("/api/ui/tasks");
    assert_eq!(activity["tasks"][0]["id"], kept);
}
