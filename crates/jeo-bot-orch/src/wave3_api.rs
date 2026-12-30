//! Authenticated Wave 3 REST endpoints for Web UI (`/api/ui/*`) and `/v1/*`:
//! - Sessions: `GET /api/ui/sessions`, `POST /api/ui/sessions/start|send|fork|compact|resume|stop`
//! - Plugins v2: `GET /api/ui/plugins`, `GET /api/ui/plugins/extensions`, `POST /api/ui/plugins/enable|disable|reverify|revoke|remove|killlist/refresh`
//! - Bot Tools: `GET /api/ui/bot-tools`, `POST /api/ui/bot-tools/add|rm|revoke`
//! - Standalone Skills: `GET /api/ui/skills/standalone`, `POST /api/ui/skills/sync|unsync`
//! - Per-Bot Multi-Provider Target: `POST /api/ui/bots/set-provider`

use jeo_bot_bots::{BotOrchestrator, EditBotParams, SessionSendRequest, SessionStartRequest};
use jeo_bot_kg::{
    get_standalone_skill, list_standalone_skills, sync_standalone_skills, unsync_standalone_skills,
    FanoutMode, FanoutSyncOptions,
};
use jeo_bot_mcp::{
    bot_tools_add, bot_tools_list, bot_tools_revoke, bot_tools_rm, BotToolAddRequest, MacOsKeychain,
};
use jeo_bot_plugins::{PluginError, PluginHost};
use jeo_bot_store::BotHome;
use jeo_bot_types::{PluginHookEvent, ProviderSessionState};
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
            | "/plugins/extensions"
            | "/plugins/reverify"
            | "/plugins/enable"
            | "/plugins/disable"
            | "/plugins/revoke"
            | "/plugins/remove"
            | "/plugins/killlist/refresh"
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
            | "/plugins/reverify"
            | "/plugins/enable"
            | "/plugins/disable"
            | "/plugins/revoke"
            | "/plugins/remove"
            | "/plugins/killlist/refresh"
            | "/bot-tools/add"
            | "/bot-tools/rm"
            | "/bot-tools/revoke"
            | "/skills/sync"
            | "/skills/unsync"
            | "/bots/set-provider"
    )
}

type ApiResp = (u16, &'static str, Value);

fn parse_json(body: &[u8]) -> Result<Value, ApiResp> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| (400, "Bad Request", json!({ "error": "invalid_json_body" })))
}

fn map_plugin_err(err: PluginError) -> ApiResp {
    match err {
        PluginError::NotFound(k) => (
            404,
            "Not Found",
            json!({ "error": format!("plugin not found: {k}") }),
        ),
        PluginError::PolicyRejected(m) | PluginError::ManifestInvalid(m) => {
            (400, "Bad Request", json!({ "error": m }))
        }
        PluginError::Revoked(m) => (403, "Forbidden", json!({ "error": m })),
        PluginError::IntegrityMismatch(m) => (409, "Conflict", json!({ "error": m })),
        other => (400, "Bad Request", json!({ "error": other.to_string() })),
    }
}

fn require_plugin_key(v: &Value) -> Result<&str, ApiResp> {
    v.get("plugin_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (400, "Bad Request", json!({ "error": "missing_plugin_key" })))
}

fn dispatch_skill_route_hook(phost: &PluginHost, payload: Value) -> Result<(), ApiResp> {
    let hk = phost
        .dispatch_hook(PluginHookEvent::OnSkillRoute, payload)
        .map_err(map_plugin_err)?;
    if !hk.allowed {
        let reason = hk
            .outcomes
            .iter()
            .find_map(|o| o.reason.clone())
            .unwrap_or_else(|| "denied by plugin on_skill_route hook".to_string());
        return Err((
            403,
            "Forbidden",
            json!({ "error": format!("skill route blocked: {reason}") }),
        ));
    }
    Ok(())
}

pub(crate) fn handle_wave3_request(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
    default_dry_run: bool,
) -> ApiResp {
    let rest = path
        .strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"))
        .unwrap_or(path);
    let orch = BotOrchestrator::new(home.clone());
    let phost = PluginHost::new(home.clone());

    if rest.starts_with("/sessions") {
        handle_sessions_route(&orch, method, rest, query, body, default_dry_run)
    } else if rest.starts_with("/plugins") {
        handle_plugins_route(&phost, method, rest, body)
    } else if rest.starts_with("/bot-tools") {
        handle_bot_tools_route(home, method, rest, query, body)
    } else if rest.starts_with("/skills/") {
        handle_skills_route(home, &phost, method, rest, query, body)
    } else if (method, rest) == ("POST", "/bots/set-provider") {
        handle_bot_set_provider_route(&orch, body)
    } else {
        (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        )
    }
}

fn handle_sessions_route(
    orch: &BotOrchestrator,
    method: &str,
    rest: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
    default_dry_run: bool,
) -> ApiResp {
    match (method, rest) {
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
            // H13: Server --dry-run cannot be bypassed; live server honors client dry_run (default false).
            let effective_dry =
                default_dry_run || v.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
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
                confirm_owner: false,
                dry_run: effective_dry,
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
            let effective_dry =
                default_dry_run || v.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            match orch.session_send(&SessionSendRequest {
                session_id: sid,
                prompt,
                pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false),
                dispatch_id: v
                    .get("dispatch_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                confirm_owner: false,
                dry_run: effective_dry,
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
            let effective_dry =
                default_dry_run || v.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            match orch.session_fork(sid, v.get("prompt").and_then(Value::as_str), effective_dry) {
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
        _ => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
    }
}

fn handle_plugins_route(phost: &PluginHost, method: &str, rest: &str, body: &[u8]) -> ApiResp {
    match (method, rest) {
        ("GET", "/plugins") => match phost.list() {
            Ok(plugins) => (200, "OK", json!({ "plugins": plugins })),
            Err(e) => map_plugin_err(e),
        },
        ("GET", "/plugins/doctor") => match phost.doctor() {
            Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
            Err(e) => map_plugin_err(e),
        },
        ("GET", "/plugins/extensions") => match phost.collect_active_extensions() {
            Ok(ext) => (200, "OK", serde_json::to_value(ext).unwrap_or(json!({}))),
            Err(e) => map_plugin_err(e),
        },
        ("POST", "/plugins/killlist/refresh") => match phost.refresh_killlist() {
            Ok(cache) => (
                200,
                "OK",
                json!({
                    "ok": true,
                    "fresh": cache.is_fresh(),
                    "fetched_at": cache.fetched_at,
                    "revoked_count": cache.revoked.len()
                }),
            ),
            Err(e) => map_plugin_err(e),
        },
        ("POST", "/plugins/reverify") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = match require_plugin_key(&v) {
                Ok(k) => k,
                Err(r) => return r,
            };
            match phost.reverify(key) {
                Ok(p) => (200, "OK", json!({ "plugin": p })),
                Err(e) => map_plugin_err(e),
            }
        }
        ("POST", "/plugins/enable") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = match require_plugin_key(&v) {
                Ok(k) => k,
                Err(r) => return r,
            };
            match phost.enable(key) {
                Ok(p) => (200, "OK", json!({ "plugin": p })),
                Err(e) => map_plugin_err(e),
            }
        }
        ("POST", "/plugins/disable") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = match require_plugin_key(&v) {
                Ok(k) => k,
                Err(r) => return r,
            };
            match phost.disable(key) {
                Ok(p) => (200, "OK", json!({ "plugin": p })),
                Err(e) => map_plugin_err(e),
            }
        }
        ("POST", "/plugins/revoke") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = match require_plugin_key(&v) {
                Ok(k) => k,
                Err(r) => return r,
            };
            let reason = v
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("revoked from Web UI");
            match phost.revoke(key, reason) {
                Ok(p) => (200, "OK", json!({ "plugin": p })),
                Err(e) => map_plugin_err(e),
            }
        }
        ("POST", "/plugins/remove") => {
            let v = match parse_json(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let key = match require_plugin_key(&v) {
                Ok(k) => k,
                Err(r) => return r,
            };
            match phost.remove(key) {
                Ok(removed) => (200, "OK", json!({ "ok": true, "removed": removed })),
                Err(e) => map_plugin_err(e),
            }
        }
        _ => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
    }
}

fn handle_bot_tools_route(
    home: &BotHome,
    method: &str,
    rest: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
) -> ApiResp {
    match (method, rest) {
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
        _ => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
    }
}

fn handle_skills_route(
    home: &BotHome,
    phost: &PluginHost,
    method: &str,
    rest: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
) -> ApiResp {
    match (method, rest) {
        ("GET", "/skills/standalone") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            if let Err(r) =
                dispatch_skill_route_hook(phost, json!({ "action": "list", "bot": bot }))
            {
                return r;
            }
            let plugin_skills = phost
                .collect_active_extensions()
                .map(|c| c.skills)
                .unwrap_or_default();
            match list_standalone_skills(home, None, bot) {
                Ok(skills) => (
                    200,
                    "OK",
                    json!({ "skills": skills, "plugin_skills": plugin_skills }),
                ),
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
            if let Err(r) = dispatch_skill_route_hook(
                phost,
                json!({ "action": "get", "name": name, "reference": reference }),
            ) {
                return r;
            }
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
        _ => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
    }
}

fn handle_bot_set_provider_route(orch: &BotOrchestrator, body: &[u8]) -> ApiResp {
    let v = match parse_json(body) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let slug = v["bot"].as_str().unwrap_or("").trim();
    let mode_opt = v
        .get("mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let prov_present = v.get("provider").is_some_and(|x| !x.is_null());
    let provider_raw = v.get("provider").and_then(Value::as_str).map(str::trim);
    let model = v
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let account = v
        .get("account_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let clear_to_auto = mode_opt.is_some_and(|m| m.eq_ignore_ascii_case("auto"))
        || (mode_opt.is_none()
            && prov_present
            && provider_raw.is_some_and(|p| p.is_empty() || p.eq_ignore_ascii_case("auto")));

    if mode_opt.is_some_and(|m| m.to_ascii_lowercase().starts_with("router:"))
        || provider_raw.is_some_and(|p| p.to_ascii_lowercase().starts_with("router:"))
    {
        return (
            400,
            "Bad Request",
            json!({
                "error": "per-bot router:<profile> is not supported on bot config; use 'router' and choose a router profile per task/run or in router.json"
            }),
        );
    }

    let targets_unpinned = clear_to_auto
        || mode_opt.is_some_and(|m| m.eq_ignore_ascii_case("router"))
        || (mode_opt.is_none()
            && provider_raw.is_none_or(|p| {
                p.is_empty() || p.eq_ignore_ascii_case("auto") || p.eq_ignore_ascii_case("router")
            }));
    if model.is_some() && targets_unpinned {
        return (
            400,
            "Bad Request",
            json!({ "error": "model requires an explicit named provider" }),
        );
    }

    if clear_to_auto {
        return match orch.edit_bot(
            slug,
            EditBotParams {
                clear_provider: true,
                clear_agent: true,
                clear_model: true,
                clear_managed_account: true,
                ..Default::default()
            },
        ) {
            Ok(bot) => {
                if let Ok(db) = orch.home.open_db() {
                    let _ = db.append_audit_event(
                        "provider",
                        "bot_set_provider",
                        Some(slug),
                        None,
                        json!({ "provider": "auto" }),
                    );
                }
                (200, "OK", json!({ "bot": bot }))
            }
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        };
    }

    if let Some(m) = mode_opt {
        if m.eq_ignore_ascii_case("router") {
            return match orch.bot_set_provider(slug, "router", None, account) {
                Ok(bot) => (200, "OK", json!({ "bot": bot })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            };
        }
        return (
            400,
            "Bad Request",
            json!({ "error": format!("unsupported mode '{m}'") }),
        );
    }

    let provider = provider_raw.unwrap_or("");
    match orch.bot_set_provider(slug, provider, model, account) {
        Ok(bot) => (200, "OK", json!({ "bot": bot })),
        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
    }
}
