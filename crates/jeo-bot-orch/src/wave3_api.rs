//! Authenticated Wave 3 REST endpoints for Web UI (`/api/ui/*`) and `/v1/*`:
//! - Sessions: `GET /api/ui/sessions`, `POST /api/ui/sessions/start|send|fork|compact|resume|stop`
//! - Plugins v2: `GET /api/ui/plugins`, `POST /api/ui/plugins/enable|disable|revoke|remove`
//! - Bot Tools: `GET /api/ui/bot-tools`, `POST /api/ui/bot-tools/add|rm|revoke`
//! - Standalone Skills: `GET /api/ui/skills/standalone`, `POST /api/ui/skills/sync|unsync`
//! - Per-Bot Multi-Provider Target: `POST /api/ui/bots/set-provider`

use jeo_bot_bots::{BotOrchestrator, SessionSendRequest, SessionStartRequest};
use jeo_bot_kg::{
    get_standalone_skill, list_standalone_skills, sync_standalone_skills, unsync_standalone_skills,
    FanoutMode, FanoutSyncOptions,
};
use jeo_bot_mcp::{
    bot_tools_add, bot_tools_list, bot_tools_revoke, bot_tools_rm, BotToolAddRequest, MacOsKeychain,
};
use jeo_bot_plugins::PluginHost;
use jeo_bot_store::BotHome;
use jeo_bot_types::ProviderSessionState;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::str::FromStr;

pub(crate) fn is_wave3_route(path: &str) -> bool {
    let norm = path
        .strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"));
    let Some(rest) = norm else {
        return false;
    };
    matches!(
        rest,
        "/sessions"
            | "/sessions/start"
            | "/sessions/send"
            | "/sessions/show"
            | "/sessions/fork"
            | "/sessions/compact"
            | "/sessions/resume"
            | "/sessions/stop"
            | "/plugins"
            | "/plugins/doctor"
            | "/plugins/enable"
            | "/plugins/disable"
            | "/plugins/revoke"
            | "/plugins/remove"
            | "/bot-tools"
            | "/bot-tools/add"
            | "/bot-tools/rm"
            | "/bot-tools/revoke"
            | "/skills/standalone"
            | "/skills/standalone/get"
            | "/skills/sync"
            | "/skills/unsync"
            | "/bots/set-provider"
    )
}

pub(crate) fn is_wave3_post_route(path: &str) -> bool {
    let norm = path
        .strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"));
    let Some(rest) = norm else {
        return false;
    };
    matches!(
        rest,
        "/sessions/start"
            | "/sessions/send"
            | "/sessions/fork"
            | "/sessions/compact"
            | "/sessions/resume"
            | "/sessions/stop"
            | "/plugins/enable"
            | "/plugins/disable"
            | "/plugins/revoke"
            | "/plugins/remove"
            | "/bot-tools/add"
            | "/bot-tools/rm"
            | "/bot-tools/revoke"
            | "/skills/sync"
            | "/skills/unsync"
            | "/bots/set-provider"
    )
}

fn parse_json(body: &[u8]) -> Result<Value, (u16, &'static str, Value)> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| (400, "Bad Request", json!({ "error": "invalid_json_body" })))
}

pub(crate) fn handle_wave3_request(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
    default_dry_run: bool,
) -> (u16, &'static str, Value) {
    let rest = path
        .strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"))
        .unwrap_or(path);
    let orch = BotOrchestrator::new(home.clone());
    let phost = PluginHost::new(home.clone());

    match (method, rest) {
        // ---- Sessions ----
        ("GET", "/sessions") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let state = match query
                .get("state")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(s) => match ProviderSessionState::from_str(s) {
                    Ok(st) => Some(st),
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => None,
            };
            match orch.session_list(bot, state, 100) {
                Ok(sessions) => (200, "OK", json!({ "sessions": sessions })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/sessions/show") => {
            let Some(sid) = query
                .get("id")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_session_id" }));
            };
            match orch.session_show(sid) {
                Ok(detail) => (200, "OK", serde_json::to_value(detail).unwrap_or(json!({}))),
                Err(e) => (404, "Not Found", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/sessions/start") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let bot_slug = v["bot"].as_str().unwrap_or("secretary").to_string();
            let req = SessionStartRequest {
                bot_slug,
                provider: v
                    .get("provider")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                model: v
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                account_id: v
                    .get("account_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                worktree_path: v
                    .get("worktree_path")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                native_session_id: v
                    .get("native_session_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                initial_prompt: v
                    .get("prompt")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                pinned_rule: v
                    .get("pinned_rule")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                dry_run: v
                    .get("dry_run")
                    .and_then(Value::as_bool)
                    .unwrap_or(default_dry_run),
            };
            match orch.session_start(&req) {
                Ok(d) => (201, "Created", serde_json::to_value(d).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/sessions/send") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let sid = v["session_id"].as_str().unwrap_or("").to_string();
            let prompt = v["prompt"].as_str().unwrap_or("").to_string();
            match orch.session_send(&SessionSendRequest {
                session_id: sid,
                prompt,
                pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false),
                dispatch_id: v
                    .get("dispatch_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                dry_run: v
                    .get("dry_run")
                    .and_then(Value::as_bool)
                    .unwrap_or(default_dry_run),
            }) {
                Ok(r) => (200, "OK", serde_json::to_value(r).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/sessions/fork") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let sid = v["session_id"].as_str().unwrap_or("");
            let dry_run = v
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(default_dry_run);
            match orch.session_fork(sid, v.get("prompt").and_then(Value::as_str), dry_run) {
                Ok(d) => (201, "Created", serde_json::to_value(d).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/sessions/compact") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let sid = v["session_id"].as_str().unwrap_or("");
            let keep = v.get("keep").and_then(Value::as_u64).unwrap_or(4) as usize;
            match orch.session_compact(sid, keep) {
                Ok(r) => (200, "OK", serde_json::to_value(r).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/sessions/resume") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let sid = v["session_id"].as_str().unwrap_or("");
            match orch.session_resume(sid) {
                Ok(r) => (200, "OK", json!({ "session": r })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/sessions/stop") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let sid = v["session_id"].as_str().unwrap_or("");
            match orch.session_stop(sid) {
                Ok(r) => (200, "OK", json!({ "session": r })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Plugins v2 ----
        ("GET", "/plugins") => match phost.list() {
            Ok(plugins) => (200, "OK", json!({ "plugins": plugins })),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("GET", "/plugins/doctor") => match phost.doctor() {
            Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("POST", "/plugins/enable") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = v["plugin_key"].as_str().unwrap_or("");
            match phost.enable(key) {
                Ok(p) => (200, "OK", json!({ "plugin": p })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/plugins/disable") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = v["plugin_key"].as_str().unwrap_or("");
            match phost.disable(key) {
                Ok(p) => (200, "OK", json!({ "plugin": p })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/plugins/revoke") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = v["plugin_key"].as_str().unwrap_or("");
            let reason = v
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("revoked from Web UI");
            match phost.revoke(key, reason) {
                Ok(p) => (200, "OK", json!({ "plugin": p })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/plugins/remove") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = v["plugin_key"].as_str().unwrap_or("");
            match phost.remove(key) {
                Ok(removed) => (200, "OK", json!({ "ok": true, "removed": removed })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Bot MCP Tools ----
        ("GET", "/bot-tools") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match bot_tools_list(home, bot) {
                Ok(tools) => (200, "OK", json!({ "tools": tools })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bot-tools/add") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let req = BotToolAddRequest {
                bot_slug: v["bot"].as_str().unwrap_or("secretary").to_string(),
                server_name: v["server_name"].as_str().unwrap_or("").to_string(),
                url: v
                    .get("url")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                command: v
                    .get("command")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                args: v
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
                tools_allow: None,
                header_secret_refs: BTreeMap::new(),
                env_refs: BTreeMap::new(),
            };
            match bot_tools_add(home, &req) {
                Ok(tool) => (201, "Created", json!({ "tool": tool })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bot-tools/rm") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let bot = v["bot"].as_str().unwrap_or("secretary");
            let srv = v["server_name"].as_str().unwrap_or("");
            match bot_tools_rm(home, MacOsKeychain, bot, srv) {
                Ok(removed) => (200, "OK", json!({ "ok": true, "removed": removed })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bot-tools/revoke") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let bot = v["bot"].as_str().unwrap_or("secretary");
            let srv = v["server_name"].as_str().unwrap_or("");
            match bot_tools_revoke(home, MacOsKeychain, bot, srv) {
                Ok(gen) => (
                    200,
                    "OK",
                    json!({ "ok": true, "revocation_generation": gen }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Standalone Skills ----
        ("GET", "/skills/standalone") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match list_standalone_skills(home, None, bot) {
                Ok(skills) => (200, "OK", json!({ "skills": skills })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/skills/standalone/get") => {
            let Some(name) = query
                .get("name")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_skill_name" }));
            };
            let reference = query
                .get("reference")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match get_standalone_skill(home, None, name, reference) {
                Ok(detail) => (200, "OK", serde_json::to_value(detail).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/skills/sync") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let targets: Vec<String> = v
                .get("targets")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_else(|| vec!["agents".to_string()]);
            let mode = v
                .get("mode")
                .and_then(Value::as_str)
                .and_then(|s| FanoutMode::from_str(s).ok())
                .unwrap_or(FanoutMode::Symlink);
            let dry_run = v.get("dry_run").and_then(Value::as_bool).unwrap_or(true);
            let force = v.get("force").and_then(Value::as_bool).unwrap_or(false);
            match sync_standalone_skills(
                home,
                &FanoutSyncOptions {
                    targets,
                    mode,
                    dry_run,
                    force,
                    target_root: None,
                    project_dir: None,
                },
            ) {
                Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/skills/unsync") => match unsync_standalone_skills(home, None) {
            Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },

        // ---- Per-bot Multi-Provider Target ----
        ("POST", "/bots/set-provider") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let slug = v["bot"].as_str().unwrap_or("");
            let provider = v["provider"].as_str().unwrap_or("");
            let model = v
                .get("model")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let account = v
                .get("account_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            match orch.bot_set_provider(slug, provider, model, account) {
                Ok(bot) => (200, "OK", json!({ "bot": bot })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        _ => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
    }
}
