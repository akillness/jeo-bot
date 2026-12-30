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
    let problem = json!({"code": "agent_not_allowed", "bot": "helper", "agents": ["codex"]});
    assert_eq!(body["problem"], problem);
    let (_, body) = server.get("/api/ui/channels");
    assert_eq!(body["channels"][0]["problem"], problem);

    // An agent that can answer without tools is fine, and the warning goes away.
    use_agent("agent:claude");
    let (_, body) = server.get("/api/ui/channels");
    assert_eq!(body["channels"][0]["problem"], Value::Null);
}

#[test]
fn the_page_has_a_text_for_every_channel_problem() {
    for code in ["agent_not_allowed", "routes_not_allowed", "no_provider"] {
        let key = format!("\n      channelProblem_{code}: ");
        assert_eq!(UI_APP_JS.matches(&key).count(), 2, "{code} in EN and KO");
    }
}
