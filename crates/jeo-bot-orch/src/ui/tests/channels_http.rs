//! Channels over real HTTP: the owner hears early that a bot cannot answer there.

use super::team_http::Server;
use super::*;

#[test]
fn a_channel_whose_bot_may_not_answer_strangers_is_saved_with_a_warning() {
    let server = Server::start("channel-problem");
    let (status, body) = server.post("/api/ui/bots", &json!({"slug": "helper", "name": "Helper"}));
    assert_eq!(status, 201, "{body}");
    let use_agent = |mode: &str| {
        let (status, body) = server.post("/api/ui/bots/helper/config", &json!({ "mode": mode }));
        assert_eq!(status, 200, "{body}");
    };
    use_agent("agent:codex");

    let (status, body) = server.post(
        "/api/ui/channels",
        &json!({
            "name": "news", "kind": "slack", "bot_slug": "helper",
            "channel_id": "C0123456789", "token_env": "JEO_TEST_TOKEN_THAT_IS_NOT_SET"
        }),
    );
    assert_eq!(status, 201, "a warning never stops saving: {body}");
    let problems = json!([
        {"code": "agent_not_allowed", "bot": "helper", "agents": ["codex"], "ready": []}
    ]);
    assert_eq!(body["problems"], problems);
    let (_, body) = server.get("/api/ui/channels");
    assert_eq!(body["channels"][0]["problems"], problems);

    // An agent that can answer without tools is fine, and the warning goes away.
    use_agent("agent:claude");
    let (_, body) = server.get("/api/ui/channels");
    assert_eq!(body["channels"][0]["problems"], json!([]));

    // For signed webhooks an automatic bot is not enough, whoever is signed in.
    use_agent("auto");
    let secret = json!({ "signing_secret_env": "JEO_TEST_SECRET_THAT_IS_NOT_SET" });
    let (status, body) = server.post("/api/ui/channels/news/update", &secret);
    assert_eq!(status, 200, "{body}");
    // An API key in the environment of the person who runs the tests would do.
    if !jeo_bot_bots::has_any_provider_env() {
        assert_eq!(body["problems"][0]["code"], "webhook_needs_ai", "{body}");
    }
}

#[test]
fn a_room_message_says_which_bots_it_calls() {
    let server = Server::start("room-called");
    let (status, body) = server.post(
        "/api/ui/rooms",
        &json!({ "name": "war room", "members": ["sec"] }),
    );
    assert_eq!(status, 201, "{body}");
    let id = body["room"]["id"].as_str().unwrap().to_string();
    let session = json!({ "kind": "room", "title": "war room", "room_id": id });
    let (status, body) = server.post("/api/ui/sessions", &session);
    assert_eq!(status, 201, "{body}");
    let session = body["session"]["id"].as_str().unwrap().to_string();
    let name = server.get("/api/ui/state").1["bots"][0]["name"].clone();
    let shown = format!("@{} hello", name.as_str().unwrap());
    // The short name and the one that the page shows both call a bot.
    for (text, called) in [
        ("@Sec hello", json!(["sec"])),
        (&*shown, json!(["sec"])),
        ("sec hello", json!([])),
    ] {
        let body = json!({ "text": text, "dry_run": true });
        let (status, got) = server.post(&format!("/api/ui/rooms/{id}/post"), &body);
        assert_eq!((status, &got["called"]), (202, &called), "{text}");
        let body = json!({ "prompt": text, "dry_run": true });
        let (status, got) = server.post(&format!("/api/ui/sessions/{session}/dispatch"), &body);
        assert_eq!((status, &got["called"]), (202, &called), "{text}");
    }
}

#[test]
fn the_page_has_a_text_for_every_channel_problem() {
    for code in [
        "agent_not_allowed",
        "routes_not_allowed",
        "no_routes",
        "webhook_needs_ai",
        "no_provider",
    ] {
        let key = format!("\n      channelProblem_{code}: ");
        assert_eq!(UI_APP_JS.matches(&key).count(), 2, "{code} in EN and KO");
    }
}
