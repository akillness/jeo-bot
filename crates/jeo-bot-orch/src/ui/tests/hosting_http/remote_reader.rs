//! No answer and no live event names a folder of this computer to a paired device.

use super::*;
use jeo_bot_store::{CompleteTaskInput, NewDelegationInput, NewDelegationItem, NewTaskInput};
use jeo_bot_types::{
    BotSessionRecord, ChannelConfig, DelegationOrigin, DelegationState, GateDecision, RequestShape,
    RouteReason, RouteRule, TaskExecutionOptions, WorkerPool,
};
use std::cell::RefCell;

/// Every live event a page can get.
const EVENTS: [&str; 7] = [
    "snapshot",
    "ping",
    "task_update",
    "needs_confirm",
    "bot_update",
    "orch_update",
    "evolve_update",
];

/// Texts for the store, all with folders in them.
struct Texts {
    folders: String,
    /// Names in those folders that no answer may contain.
    names: Vec<String>,
    /// The first word of each text, to see that it was sent at all.
    words: RefCell<Vec<&'static str>>,
}

impl Texts {
    fn new(s: &Server) -> Self {
        let mut folders = vec![
            s.home.root.display().to_string(),
            "/Users/mina-private".into(),
            "/home/mina-private".into(),
            "/srv/mina-data/skills".into(),
        ];
        let mut names = vec![
            s.base.display().to_string(),
            "mina-private".into(),
            "mina-data".into(),
        ];
        if let Ok(account) = std::env::var("HOME") {
            if Path::new(&account).components().count() > 2 {
                names.push(account.clone());
                // A folder in short form ends with its name, and this one is the account.
                let name = Path::new(&account).file_name().unwrap_or_default();
                names.push(format!(".../{}", name.to_string_lossy()));
                folders.push(account);
            }
        }
        Self {
            folders: folders.join("/a.txt, "),
            names,
            words: RefCell::default(),
        }
    }

    fn long(&self, word: &'static str) -> String {
        self.words.borrow_mut().push(word);
        format!("{word}: {}/a.txt", self.folders)
    }

    /// For names and titles.
    fn short(&self, word: &'static str) -> String {
        self.words.borrow_mut().push(word);
        format!("{word} /srv/mina-data/skills")
    }

    /// The page shows how much a bot remembers and never what, so `kept-` texts must stay away.
    fn assert_all_in(&self, answers: &str) {
        let words = self.words.borrow();
        let wrong = |w: &&&str| answers.contains(**w) == w.starts_with("kept-");
        let wrong: Vec<_> = words.iter().filter(wrong).collect();
        assert!(wrong.is_empty(), "missing, or shown: {wrong:?}");
    }

    fn assert_hidden(&self, from: &str, answer: &str) {
        for name in &self.names {
            let found = answer.find(name.as_str()).map(|at| {
                let near = answer[..at].char_indices().rev().nth(200);
                &answer[near.map_or(0, |(i, _)| i)..at + name.len()]
            });
            assert!(found.is_none(), "{from} names a folder: {}", found.unwrap());
        }
    }
}

fn task(title: String, prompt: String) -> NewTaskInput {
    NewTaskInput {
        bot_slug: "sec".into(),
        title,
        prompt,
        mode: "auto".into(),
        requested_thinking: ThinkingLevel::Auto,
        parent_task_id: None,
        execution_options: TaskExecutionOptions {
            dry_run: true,
            ..TaskExecutionOptions::default()
        },
    }
}

/// What the store holds after `fill`.
struct Ids {
    room: String,
    run: String,
    session: String,
    done: u64,
    failed: u64,
    confirm: u64,
}

fn fill(s: &Server, t: &Texts) -> Ids {
    let orch = BotOrchestrator::new(s.home.clone());
    let db = s.home.open_db().unwrap();

    // The bot, its instructions and its folders.
    s.home.write_soul("sec", &t.long("soul-text")).unwrap();
    s.home
        .write_memory_md_lines("sec", &[t.long("kept-memory-line")])
        .unwrap();
    let file = s.home.bot_dir("sec").join("bot.json");
    let mut bot: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    bot["description"] = json!(t.long("bot-description"));
    bot["skills_dirs"] = json!(["/srv/mina-data/skills"]);
    fs::write(&file, bot.to_string()).unwrap();
    db.add_memory(
        "sec",
        "chat",
        &t.long("kept-recall-memory"),
        &[t.short("kept-recall-tag")],
    )
    .unwrap();

    // The team, and one run of it with a failed part.
    let mut team = orch
        .install_team_templates(&["jeo".into(), "tok".into()])
        .unwrap();
    team.enabled = true;
    team.host_instructions = t.long("host-instructions");
    team.synthesis_instructions = t.long("synthesis-instructions");
    team.workers[0].title = t.short("worker-title");
    team.workers[0].use_when = t.long("worker-use-when");
    team.workers[0].avoid_when = t.long("worker-avoid-when");
    let worker = team.workers[0].slug.clone();
    let host = team.host_slug.clone().unwrap();
    team.pools = vec![WorkerPool {
        name: t.short("pool-name"),
        workers: vec![worker.clone()],
        ..WorkerPool::default()
    }];
    let mut rule = RouteRule {
        name: t.short("rule-name"),
        send_to: vec![format!("@{worker}")],
        ..RouteRule::default()
    };
    rule.when.keywords = vec![t.short("rule-keyword")];
    team.rules = vec![rule];
    s.home.save_team_config(&team, None).unwrap();
    let route = |word: &'static str| RouteReason {
        source: "rule".into(),
        confidence: 1.0,
        detail: t.long(word),
        ..RouteReason::default()
    };
    let run = db
        .create_delegation(NewDelegationInput {
            host_slug: host,
            session_id: None,
            origin: DelegationOrigin::Web,
            dry_run: true,
            request: t.long("run-request"),
            config: team,
            gate: Some(GateDecision {
                shape: RequestShape::Team,
                source: "several_jobs".into(),
                parts: None,
                route: Some(route("gate-route")),
            }),
            mock_replies: BTreeMap::new(),
        })
        .unwrap()
        .id;
    let part = NewDelegationItem {
        title: t.short("item-title"),
        prompt: t.long("item-prompt"),
        done_when: vec![t.long("item-check")],
        ..NewDelegationItem::default()
    };
    let part = db.insert_delegation_items(&run, &[part]).unwrap().remove(0);
    db.set_item_route(part.id, &worker, &route("item-route"))
        .unwrap();
    assert!(db
        .update_delegation_state(
            &run,
            DelegationState::Planning,
            DelegationState::Running,
            None,
            None
        )
        .unwrap());
    db.snapshot_item_result(
        part.id,
        "failed",
        Some(&t.long("item-result")),
        Some(&t.long("item-error")),
    )
    .unwrap();
    assert!(db
        .update_delegation_state(
            &run,
            DelegationState::Running,
            DelegationState::Failed,
            Some(&t.long("run-result")),
            Some(&t.long("run-error")),
        )
        .unwrap());

    // A room with an answer and a bot that failed.
    let room = db
        .create_room(&t.short("room-name"), &["sec".into(), worker], 4, 8)
        .unwrap()
        .id;
    let everyone = ["sec".to_string(), "tok".to_string()];
    let (question, asked) = db
        .post_human_message_and_reserve(&room, "human", &t.long("room-question"), &everyone)
        .unwrap();
    assert_eq!(asked.len(), 2);
    let next = || {
        db.claim_next_handoff(&room, question.sequence)
            .unwrap()
            .unwrap()
    };
    db.append_bot_reply_and_complete(&next(), &t.long("room-answer"), false)
        .unwrap();
    db.fail_handoff(&next().id, &t.long("handoff-error"))
        .unwrap();

    // A channel with an event and its history.
    db.add_channel(&ChannelConfig {
        name: "ops".into(),
        kind: jeo_bot_types::ChannelKind::Slack,
        bot_slug: "sec".into(),
        room_id: Some(room.clone()),
        webhook_env: None,
        token_env: None,
        signing_secret_env: Some("OPS_SIGNING".into()),
        public_key_env: None,
        channel_id: None,
        allowed_channels: Vec::new(),
        allowed_users: Vec::new(),
        require_mention: true,
        created_at: String::new(),
        updated_at: String::new(),
    })
    .unwrap();
    db.record_channel_event_if_new("ops", &t.short("channel-event"), 100)
        .unwrap();
    db.set_channel_cursor("ops", &t.short("channel-cursor"))
        .unwrap();
    let failure = json!({ "channel": "ops", "error": t.long("channel-error") });
    db.append_audit_event("channel", "listen-error", Some("sec"), None, failure)
        .unwrap();

    // JEV, and an error of a provider.
    let receipt = json!({ "reason": t.long("jev-reason"), "permitted": false });
    db.append_audit_event("jev_receipt", "review", Some("sec"), None, receipt)
        .unwrap();
    db.record_router_failure(
        "openai",
        "gpt-x",
        &t.short("kept-provider-error"),
        5,
        60,
        true,
    )
    .unwrap();

    // Tasks: answered, failed with the text of a provider, and waiting for a yes.
    let mut done = task(t.short("task-title"), t.long("task-prompt"));
    done.execution_options.dry_run = true;
    let done = db.create_task(done).unwrap().id;
    db.claim_task_running(done, std::process::id()).unwrap();
    let extra = json!({ "note": t.long("event-payload") });
    let line = t.long("event-line");
    db.append_task_event(done, "progress", Some("running"), &line, Some(&extra))
        .unwrap();
    db.complete_task(
        done,
        CompleteTaskInput {
            provider: Some("mock".into()),
            model: None,
            effective_thinking: None,
            thinking_note: Some(t.long("thinking-note")),
            route_summary: Some(t.long("route-summary")),
            fallback_count: 0,
            latency_ms: Some(5),
            result_text: t.long("task-answer"),
        },
    )
    .unwrap();
    let failed = task(t.short("failed-title"), t.long("failed-prompt"));
    let failed = db.create_task(failed).unwrap().id;
    db.claim_task_running(failed, std::process::id()).unwrap();
    db.fail_task(failed, &t.long("task-error"), Some(5))
        .unwrap();
    let confirm = db
        .create_task_needing_confirm(
            task(t.short("confirm-title"), t.long("confirm-prompt")),
            &t.long("confirm-question"),
            &["Confirm and execute".into(), "Cancel".into()],
        )
        .unwrap()
        .id;

    let session = db
        .create_session(&BotSessionRecord {
            id: "sess-remote".into(),
            title: "Notes".into(),
            kind: SessionKind::Direct,
            status: SessionStatus::Active,
            bot_slug: "sec".into(),
            room_id: None,
            channel_name: None,
            external_thread_id: Some(t.short("session-thread")),
            mode: None,
            thinking: None,
            workspace: Some(s.base.join("ws").display().to_string()),
            last_task_id: Some(done),
            created_at: String::new(),
            updated_at: String::new(),
        })
        .unwrap()
        .id;

    // What the bot learned: a type with a description, and a skill.
    let kg = orch.open_kg().unwrap();
    kg.ensure_bootstrap_ontology("sec").unwrap();
    kg.record_ontology_snapshot("sec", &t.short("ontology-label"), None, "owner")
        .unwrap();
    kg.register_skill(
        "sec",
        "tidy-notes",
        &t.short("skill-description"),
        jeo_bot_policy::SkillState::Active,
        jeo_bot_policy::ConfirmIntent::NoConfirm,
        jeo_bot_policy::SkillOrigin::AutoLearned,
        "standard",
        false,
        false,
        &"a".repeat(64),
        None,
    )
    .unwrap();

    Ids {
        room,
        run,
        session,
        done,
        failed,
        confirm,
    }
}

/// Every address a paired device can read.
fn readable(ids: &Ids) -> Vec<String> {
    let fixed = [
        "state",
        "agents",
        "providers",
        "accounts",
        "orch",
        "hosting",
        "evolve/overview",
        "evolve/overview?bot=sec",
        "evolve/jev?bot=sec",
        "evolve/ontology?bot=sec",
        "evolve/skills?bot=sec",
        "evolve/cua?bot=sec",
        "team",
        "sessions?include_archived=1",
        "channels",
        "rooms",
        "tasks",
        "bots/sec",
        "bots/tok",
    ];
    let mut paths: Vec<String> = fixed.iter().map(|p| format!("/api/ui/{p}")).collect();
    paths.push(format!("/api/ui/rooms/{}", ids.room));
    paths.push(format!("/api/ui/team/runs/{}", ids.run));
    for id in [ids.done, ids.failed, ids.confirm] {
        paths.push(format!("/api/ui/tasks/{id}"));
    }
    paths
}

fn open_events(s: &Server, who: &Browser) -> TcpStream {
    let mut stream = connect_loopback_with_retry(s.addr);
    write!(
        stream,
        "GET /api/ui/events HTTP/1.1\r\nHost: {PUBLIC_HOST}\r\nCookie: {}\r\n\r\n",
        who.cookie
    )
    .unwrap();
    stream
}

/// One change for each live event.
fn change_everything(s: &Server, t: &Texts) {
    let db = s.home.open_db().unwrap();
    let mut bot = s.home.load_bot("tok").unwrap();
    bot.description = t.long("live-bot");
    s.home.save_bot(&bot).unwrap();
    db.create_task_needing_confirm(
        task(t.short("live-title"), t.long("live-task")),
        &t.long("live-question"),
        &["Confirm and execute".into(), "Cancel".into()],
    )
    .unwrap();
    let room = db
        .create_room(&t.short("live-room"), &["sec".into()], 4, 8)
        .unwrap();
    db.post_human_message_and_reserve(&room.id, "human", "Hello", &[])
        .unwrap();
    let receipt = json!({ "reason": t.long("live-reason"), "permitted": false });
    db.append_audit_event("jev_receipt", "review", Some("sec"), None, receipt)
        .unwrap();
}

/// The live events until each kind came and all `live-` texts are there.
fn read_events(mut stream: TcpStream, t: &Texts) -> String {
    let mut wanted: Vec<String> = EVENTS.iter().map(|e| format!("event: {e}\n")).collect();
    let words = t.words.borrow();
    let live = words.iter().filter(|w| w.starts_with("live-"));
    wanted.extend(live.map(|w| w.to_string()));
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut read = String::new();
    loop {
        wanted.retain(|w| !read.contains(w));
        if wanted.is_empty() {
            return read;
        }
        assert!(Instant::now() < deadline, "did not come: {wanted:?}");
        let more = read_sse_until(&mut stream, "event: ", Duration::from_secs(5));
        read.push_str(&more);
    }
}

/// What a paired device may send, with folders in the text where a text is taken.
fn writable(ids: &Ids, t: &Texts) -> Vec<(String, Value)> {
    let (room, run, session) = (&ids.room, &ids.run, &ids.session);
    let id = ids.confirm;
    [
        (
            "tasks".to_string(),
            json!({ "bot": "sec", "prompt": t.long("sent-task") }),
        ),
        (
            "code".into(),
            json!({ "bot": "sec", "prompt": "Tidy up", "agent": t.short("kept-agent") }),
        ),
        (
            "sessions".into(),
            json!({ "kind": "direct", "bot_slug": "sec", "title": t.short("sent-session") }),
        ),
        (
            format!("sessions/{session}/update"),
            json!({ "title": t.short("sent-title") }),
        ),
        (
            format!("sessions/{session}/dispatch"),
            json!({ "text": t.long("sent-message") }),
        ),
        (
            "rooms".into(),
            json!({ "name": t.short("sent-room"), "members": ["sec"] }),
        ),
        (
            format!("rooms/{room}/post"),
            json!({ "text": t.long("sent-post") }),
        ),
        (format!("rooms/{room}/stop"), json!({})),
        (
            "team/route-preview".into(),
            json!({ "text": t.long("kept-preview") }),
        ),
        ("team/run".into(), json!({ "request": t.long("sent-run") })),
        (format!("team/runs/{run}/approve"), json!({})),
        (format!("team/runs/{run}/cancel"), json!({})),
        (
            format!("team/runs/{run}/items/1/resolve"),
            json!({ "action": "retry" }),
        ),
        (
            format!("team/runs/{run}/items/1/worker"),
            json!({ "slug": "tok" }),
        ),
        (format!("tasks/{id}/confirm"), json!({ "choice_index": 0 })),
        (format!("tasks/{id}/cancel"), json!({})),
        ("bots/sec/reset-chat".into(), json!({})),
    ]
    .into_iter()
    .map(|(path, body)| (format!("/api/ui/{path}"), body))
    .collect()
}

/// The answers at all addresses, after a look for folders in them.
fn read_all(s: &Server, who: &Browser, ids: &Ids, t: &Texts) -> Vec<String> {
    let read = |path: String| {
        let resp = s.public("GET", &path, Some(who), None);
        t.assert_hidden(&path, &resp);
        resp
    };
    readable(ids).into_iter().map(read).collect()
}

#[test]
fn a_paired_device_reads_no_folder_of_this_computer() {
    let s = Server::start("remote-reader");
    // The tasks stay as this test writes them.
    s.exec.shutdown_and_join();
    let owner = s.owner();
    s.set_public(&owner, Some(PUBLIC));
    let (phone, _) = s.pair(&owner, "phone");
    let t = Texts::new(&s);
    let ids = fill(&s, &t);

    let events = open_events(&s, &phone);
    let mut seen = String::new();
    for (path, body) in writable(&ids, &t) {
        let resp = s.public("POST", &path, Some(&phone), Some(&body));
        assert!(![403, 404].contains(&http_status(&resp)), "{path}: {resp}");
        t.assert_hidden(&path, &resp);
        seen.push_str(&resp);
    }
    for resp in read_all(&s, &phone, &ids, &t) {
        assert_eq!(http_status(&resp), 200, "{resp}");
        seen.push_str(&resp);
    }
    t.assert_all_in(&seen);

    change_everything(&s, &t);
    t.assert_hidden("the event stream", &read_events(events, &t));

    // Rooms are scrubbed for the owner as well, like the answers of tasks.
    let room = format!("/api/ui/rooms/{}", ids.room);
    let own = s.local("GET", &room, &owner, None);
    t.assert_hidden("the room of the owner", &own);
    assert!(own.contains("room-answer") && own.contains("handoff-error"));
    // Texts that the owner edits stay as they are.
    let own = s.local("GET", "/api/ui/sessions", &owner, None);
    assert!(own.contains("sent-title /srv/mina-data/skills"), "{own}");

    // Errors about files that cannot be read name the file at most.
    let broken = [
        s.home.credentials_path(),
        s.home.accounts_config_path(),
        s.home.router_config_path(),
        s.home.jev_config_path(),
        s.home.root.join("team.json"),
    ];
    for file in &broken {
        fs::remove_file(file).ok();
        fs::create_dir(file).unwrap();
    }
    let answers = read_all(&s, &phone, &ids, &t);
    assert!(answers.iter().any(|resp| http_status(resp) != 200));
    s.stop();
}
