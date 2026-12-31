//! A browser sends a message once more by itself when the connection is cut after it arrived.

use super::*;

fn post(s: &Server, who: &Browser, path: &str, id: &str, body: &Value) -> String {
    let headers = [
        ("Cookie", who.cookie.as_str()),
        ("X-Jeo-Csrf-Token", who.csrf.as_str()),
        ("X-Jeo-Once", id),
    ];
    s.call("POST", path, &headers, Some(body))
}

#[test]
fn a_message_that_comes_twice_is_taken_once() {
    let s = Server::start("message-twice");
    let owner = s.owner();
    let count = |path: &str, list: &str| {
        let got = http_json_body(&s.local("GET", path, &owner, None));
        got[list]
            .as_array()
            .unwrap_or_else(|| panic!("{got}"))
            .len()
    };
    let task = json!({ "bot": "sec", "prompt": "Find a quiet cafe", "dry_run": true });
    let chat = json!({ "title": "Cafe", "kind": "direct", "bot_slug": "sec" });
    let group = json!({ "name": "Picnic", "members": ["sec"] });
    for (path, body, list) in [
        ("/api/ui/tasks", &task, "tasks"),
        ("/api/ui/sessions", &chat, "sessions"),
        ("/api/ui/rooms", &group, "rooms"),
    ] {
        let before = count(path, list);
        let first = post(&s, &owner, path, "one", body);
        assert!(http_status(&first) < 300, "{path}: {first}");
        let again = post(&s, &owner, path, "one", body);
        assert_eq!(first, again, "{path}: the first answer once more");
        assert_eq!(count(path, list), before + 1, "{path}");
        // Another tap is another message, and so is the same id of somebody else.
        post(&s, &owner, path, "two", body);
        post(&s, &s.owner(), path, "one", body);
        // An old page has no ids.
        s.local("POST", path, &owner, Some(body));
        s.local("POST", path, &owner, Some(body));
        assert_eq!(count(path, list), before + 5, "{path}");
    }

    let room = http_json_body(&s.local("GET", "/api/ui/rooms", &owner, None))["rooms"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = format!("/api/ui/rooms/{room}");
    let said = json!({ "text": "Hello @sec", "dry_run": true });
    for _ in 0..2 {
        let sent = post(&s, &owner, &format!("{path}/post"), "three", &said);
        assert!(http_status(&sent) < 300, "{sent}");
    }
    // A worker posts it. When the bot has answered, a second one would be there too.
    let deadline = Instant::now() + Duration::from_secs(20);
    let senders = loop {
        let detail = http_json_body(&s.local("GET", &path, &owner, None));
        let messages = detail["messages"].as_array().unwrap().iter();
        let senders: Vec<String> = messages.map(|m| m["sender"].to_string()).collect();
        if senders.len() > 1 || Instant::now() > deadline {
            break senders;
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(senders, ["\"human\"", "\"sec\""]);

    // Both at the same time: the second one waits for the answer of the first.
    let before = count("/api/ui/tasks", "tasks");
    let answers: Vec<String> = thread::scope(|scope| {
        let send = || post(&s, &owner, "/api/ui/tasks", "four", &task);
        let sent: Vec<_> = (0..4).map(|_| scope.spawn(send)).collect();
        sent.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(answers.iter().all(|a| a == &answers[0]), "{answers:?}");
    assert_eq!(count("/api/ui/tasks", "tasks"), before + 1);
    s.stop();
}
