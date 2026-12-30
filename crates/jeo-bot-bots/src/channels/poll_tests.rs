//! Polling regressions: rooms with failing bots, and Slack threads after the first answer.

use super::tests::{setup_orch, spawn_mock_server};
use super::*;
use crate::CreateBotParams;
use jeo_bot_types::AccessMode;

fn ok(body: Value) -> (u16, Vec<(&'static str, &'static str)>, String) {
    (200, Vec::new(), body.to_string())
}

fn channel(name: &str, kind: ChannelKind, bot: &str, room: Option<String>) -> AddChannelParams {
    let token_env = format!("TEST_POLL_{}", name.replace('-', "_").to_uppercase());
    std::env::set_var(&token_env, "xoxb-poll-test-token");
    AddChannelParams {
        name: name.into(),
        kind,
        bot_slug: bot.into(),
        room_id: room,
        webhook_env: None,
        token_env: Some(token_env),
        signing_secret_env: None,
        public_key_env: None,
        channel_id: Some(match kind {
            ChannelKind::Slack => "C777777".into(),
            ChannelKind::Discord => "1234567890".into(),
        }),
        allowed_channels: vec![],
        allowed_users: vec![],
        require_mention: false,
    }
}

fn listen(
    orch: &BotOrchestrator,
    name: &str,
    polls: usize,
    base: &str,
    ask: AskOptions,
) -> ChannelListenReport {
    let opts = ChannelListenOptions {
        once: false,
        interval_secs: 5,
        max_polls: Some(polls),
        dry_run: false,
        ask_opts: AskOptions {
            dry_run: true,
            ..ask
        },
    };
    let transport = ChannelTransport::for_test(base.into(), base.into());
    orch.channel_listen_with_transport_stop_and_sleep(
        name,
        &opts,
        &transport,
        Arc::new(AtomicBool::new(false)),
        |_, _| {},
        |_, _| true,
    )
    .unwrap()
}

#[test]
fn a_room_bot_that_cannot_answer_does_not_block_the_channel() {
    let (base, orch) = setup_orch();
    // `--model` together with the router provider can never work.
    orch.create_bot(CreateBotParams {
        name: "Broken".into(),
        slug: Some("broken".into()),
        description: None,
        access_mode: AccessMode::Readonly,
        workspace: base.join("ws"),
        model: None,
        provider: Some("router".into()),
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
    let members = ["broken".to_string(), "ops".to_string()];
    let room = orch.room_create("r", &members, 2, 4).unwrap().id;
    orch.channel_add(channel(
        "disc-room",
        ChannelKind::Discord,
        "broken",
        Some(room.clone()),
    ))
    .unwrap();
    let db = orch.home.open_db().unwrap();
    db.set_channel_cursor("disc-room", "10").unwrap();

    let first = json!({"id": "20", "author": {"id": "42"}, "content": "first"});
    let second = json!({"id": "21", "author": {"id": "42"}, "content": "@ops second"});
    let (url, seen, server) = spawn_mock_server(vec![
        ok(json!([first])),
        ok(json!([first])),
        ok(json!([first, second])),
        ok(json!({"id": "30"})),
    ]);
    let ask = AskOptions {
        model: Some("opus".into()),
        mock_replies: BTreeMap::from([("ops".to_string(), "ops answer".to_string())]),
        ..Default::default()
    };
    let report = listen(&orch, "disc-room", 3, &url, ask);
    assert_eq!(report.cursor.as_deref(), Some("21"));
    assert_eq!((report.poll_errors, report.replies_sent), (2, 1));
    server.join().unwrap();
    let dead = db.list_dead_letter_events(Some("disc-room"), 10).unwrap();
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].message_id, "20");
    // Three deliveries of the first message are one message in the room.
    let (_, messages, _) = orch.room_history(&room, 10).unwrap();
    let senders: Vec<_> = messages.iter().map(|m| m.sender.as_str()).collect();
    assert_eq!(senders, ["discord:42", "discord:42", "ops"]);
    // The second message is answered by the bot that works, and names the one that did not.
    let sent = seen.lock().unwrap().last().unwrap().body.clone();
    assert!(sent.contains("ops answer"), "{sent}");
    assert!(sent.contains("could not answer"), "{sent}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_first_poll_only_marks_where_to_start_and_says_so() {
    let (base, orch) = setup_orch();
    orch.channel_add(channel("slack-first", ChannelKind::Slack, "ops", None))
        .unwrap();
    let message = |ts: &str| json!({"ts": ts, "user": "U1", "text": "hello"});
    let (url, _, server) = spawn_mock_server(vec![
        ok(json!({"ok": true, "messages": [message("100.000100")]})),
        ok(json!({"ok": true, "messages": [message("101.000100")]})),
        ok(json!({"ok": true, "ts": "1.2"})),
    ]);
    let first = listen(&orch, "slack-first", 1, &url, AskOptions::default());
    assert!(first.first_poll);
    assert_eq!((first.messages_processed, first.replies_sent), (0, 0));
    let next = listen(&orch, "slack-first", 1, &url, AskOptions::default());
    assert!(!next.first_poll);
    assert_eq!((next.messages_processed, next.replies_sent), (1, 1));
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn slack_poll_answers_replies_in_a_thread_it_already_answered() {
    let (base, orch) = setup_orch();
    orch.channel_add(channel("slack-thread", ChannelKind::Slack, "ops", None))
        .unwrap();
    let db = orch.home.open_db().unwrap();
    db.set_channel_cursor("slack-thread", "99.000100").unwrap();

    let parent = json!({"ts": "100.000100", "user": "U1", "text": "question"});
    let own = json!({"ts": "101.000100", "bot_id": "B1", "thread_ts": "100.000100", "text": "a"});
    let reply =
        |ts: &str| json!({"ts": ts, "user": "U1", "thread_ts": "100.000100", "text": "and?"});
    let empty = || ok(json!({"ok": true, "messages": []}));
    let posted = || ok(json!({"ok": true, "ts": "1.2"}));
    let (url, seen, server) = spawn_mock_server(vec![
        // 1: a new message is answered in its thread.
        ok(json!({"ok": true, "messages": [parent]})),
        posted(),
        // 2: nothing new in the channel, but an answer in the thread; sending fails once.
        empty(),
        ok(json!({"ok": true, "messages": [parent, own, reply("102.000100")]})),
        ok(json!({"ok": false, "error": "channel_temporarily_unavailable"})),
        // 3: the same answer is found again.
        empty(),
        ok(json!({"ok": true, "messages": [parent, own, reply("102.000100")]})),
        posted(),
        // 4: a new channel message that is older than the thread answer is not skipped.
        ok(json!({"ok": true, "messages": [{"ts": "101.500000", "user": "U2", "text": "other"}]})),
        ok(json!({"ok": true, "messages": [parent]})),
        posted(),
    ]);
    let report = listen(&orch, "slack-thread", 2, &url, AskOptions::default());
    assert_eq!((report.poll_errors, report.replies_sent), (1, 1));
    // The thread is remembered across a restart of the listener.
    let report = listen(&orch, "slack-thread", 2, &url, AskOptions::default());
    assert_eq!((report.poll_errors, report.replies_sent), (0, 2));
    assert_eq!(report.cursor.as_deref(), Some("101.500000"));
    server.join().unwrap();

    let seen = seen.lock().unwrap();
    let reads: Vec<_> = seen
        .iter()
        .filter(|r| r.target.contains("conversations.replies"))
        .map(|r| r.target.as_str())
        .collect();
    assert_eq!(reads.len(), 3);
    assert!(reads.iter().all(|t| t.contains("ts=100.000100")));
    assert!(reads[0].contains("oldest=100.000100"), "{}", reads[0]);
    assert!(reads[1].contains("oldest=100.000100"), "{}", reads[1]);
    assert!(reads[2].contains("oldest=102.000100"), "{}", reads[2]);
    let answers: Vec<_> = seen
        .iter()
        .filter(|r| r.target.contains("chat.postMessage"))
        .map(|r| r.body.contains(r#""thread_ts":"100.000100""#))
        .collect();
    assert_eq!(answers, [true, true, true, false]);
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn stopping_a_listener_ends_the_agent_and_keeps_the_message_for_the_next_start() {
    use crate::tasks::run_tests::{is_alive, Fixture, HANG};
    use crate::CancelToken;
    use jeo_bot_types::{AgentRole, CliAgentKind};

    for in_room in [false, true] {
        let f = Fixture::new(
            CliAgentKind::Jeo,
            AgentRole::Chat,
            AccessMode::Readonly,
            &format!("[ \"$(wc -l < \"$DIR/calls\")\" -gt 1 ] && {{ printf 'from jeo'; exit 0; }}\n{HANG}"),
        );
        let room = in_room.then(|| f.orch.room_create("r", &["ops".into()], 4, 8).unwrap().id);
        let name = if in_room { "stop-room" } else { "stop-bot" };
        f.orch
            .channel_add(channel(name, ChannelKind::Discord, "ops", room))
            .unwrap();
        let db = f.orch.home.open_db().unwrap();
        db.set_channel_cursor(name, "10").unwrap();
        let message = json!({"id": "20", "author": {"id": "42"}, "content": "hello"});
        let (url, seen, server) = spawn_mock_server(vec![
            ok(json!([message])),
            ok(json!([message])),
            ok(json!({"id": "30"})),
        ]);
        let transport = ChannelTransport::for_test(url.clone(), url);
        let listen = |stop: &Arc<AtomicBool>, turn: CancelToken| {
            let opts = ChannelListenOptions {
                once: false,
                interval_secs: 5,
                max_polls: Some(1),
                dry_run: false,
                ask_opts: AskOptions {
                    cancel: turn,
                    ..Default::default()
                },
            };
            f.orch.channel_listen_with_transport_and_stop(
                name,
                &opts,
                &transport,
                Arc::clone(stop),
                |_, _| {},
            )
        };
        let (stop, turn) = (Arc::new(AtomicBool::new(false)), CancelToken::new());
        let report = std::thread::scope(|s| {
            let listener = s.spawn(|| listen(&stop, turn.clone()));
            f.wait("the agent to start", |f| f.dir.join("pid").exists());
            stop.store(true, Ordering::Relaxed);
            turn.cancel();
            listener.join().unwrap().unwrap()
        });
        assert!(!is_alive(&f.read("pid")), "the agent outlived the listener");
        assert_eq!(report.messages_processed, 0);
        assert_eq!(db.get_channel_cursor(name).unwrap().as_deref(), Some("10"));

        let report = listen(&Arc::new(AtomicBool::new(false)), CancelToken::new()).unwrap();
        assert_eq!(
            (report.messages_processed, report.replies_sent),
            (1, 1),
            "{report:?}"
        );
        server.join().unwrap();
        let sent = seen.lock().unwrap().last().unwrap().body.clone();
        assert!(sent.contains("from jeo"), "{sent}");
    }
}
