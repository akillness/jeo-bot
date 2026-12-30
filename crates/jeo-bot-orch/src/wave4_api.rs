//! Authenticated Wave 4 REST endpoints for Web UI (`/api/ui/*`) and `/v1/*`:
//! - Connectors: `GET /api/ui/connectors`, `POST /api/ui/connectors/add|remove|test|sync-skills`
//! - Webhooks: `GET /api/ui/webhooks`, `GET /api/ui/webhooks/calls`, `POST /api/ui/webhooks/create|pause|resume|rotate|delete|check` (never echoing secrets/URLs)
//! - Look-Around & Suggestions: `GET /api/ui/suggestions`, `GET /api/ui/look-around`, `POST /api/ui/look-around/set|run`, `POST /api/ui/suggestions/accept|dismiss`
//! - Memory Tidy-Up & Home Chats: `GET /api/ui/memory/history`, `GET /api/ui/memory/journal`, `POST /api/ui/memory/tidy-up|undo|forget`, `GET /api/ui/chats`, `POST /api/ui/chats/new`
//! - Inline Visuals: `GET /api/ui/visuals`, `POST /api/ui/visuals/render|save`

use jeo_bot_bots::{BotOrchestrator, ConnectorAddRequest, WebhookCreateRequest};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    BotSuggestionStatus, ConnectorKind, LookAroundCadence, LookAroundConfig, WebhookAdapter,
    WebhookHookState,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::str::FromStr;

pub(crate) fn is_webhook_reveal_route(path: &str) -> bool {
    let norm = path
        .strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"));
    let Some(rest) = norm else {
        return false;
    };
    if rest == "/webhooks/reveal" {
        return true;
    }
    if let Some(mid) = rest
        .strip_prefix("/webhooks/")
        .and_then(|s| s.strip_suffix("/reveal"))
    {
        return !mid.is_empty() && !mid.contains('/');
    }
    false
}

fn extract_webhook_reveal_id<'a>(rest: &'a str, v: &'a Value) -> Option<&'a str> {
    if rest == "/webhooks/reveal" {
        return s_opt(v, "hook_id");
    }
    rest.strip_prefix("/webhooks/")
        .and_then(|s| s.strip_suffix("/reveal"))
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('/'))
}

pub(crate) fn is_wave4_route(path: &str) -> bool {
    if is_webhook_reveal_route(path) {
        return true;
    }
    let norm = path
        .strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"));
    let Some(rest) = norm else {
        return false;
    };
    matches!(
        rest,
        "/connectors"
            | "/connectors/add"
            | "/connectors/remove"
            | "/connectors/test"
            | "/connectors/sync-skills"
            | "/connectors/drain-outbox"
            | "/connectors/ingest"
            | "/webhooks"
            | "/webhooks/calls"
            | "/webhooks/create"
            | "/webhooks/pause"
            | "/webhooks/resume"
            | "/webhooks/rotate"
            | "/webhooks/delete"
            | "/webhooks/check"
            | "/webhooks/drain"
            | "/suggestions"
            | "/suggestions/accept"
            | "/suggestions/dismiss"
            | "/look-around"
            | "/look-around/set"
            | "/look-around/run"
            | "/memory/history"
            | "/memory/journal"
            | "/memory/tidy-up"
            | "/memory/tidy-up-config"
            | "/memory/undo"
            | "/memory/forget"
            | "/chats"
            | "/chats/new"
            | "/visuals"
            | "/visuals/render"
            | "/visuals/save"
    )
}

pub(crate) fn is_wave4_post_route(path: &str) -> bool {
    if is_webhook_reveal_route(path) {
        return true;
    }
    let norm = path
        .strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"));
    let Some(rest) = norm else {
        return false;
    };
    matches!(
        rest,
        "/connectors/add"
            | "/connectors/remove"
            | "/connectors/test"
            | "/connectors/sync-skills"
            | "/connectors/drain-outbox"
            | "/connectors/ingest"
            | "/webhooks/create"
            | "/webhooks/pause"
            | "/webhooks/resume"
            | "/webhooks/rotate"
            | "/webhooks/delete"
            | "/webhooks/check"
            | "/webhooks/drain"
            | "/suggestions/accept"
            | "/suggestions/dismiss"
            | "/look-around/set"
            | "/look-around/run"
            | "/memory/tidy-up"
            | "/memory/tidy-up-config"
            | "/memory/undo"
            | "/memory/forget"
            | "/chats/new"
            | "/visuals/render"
            | "/visuals/save"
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

fn s_opt<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn handle_wave4_request(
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

    match (method, rest) {
        // ---- Connectors ----
        ("GET", "/connectors") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let kind = query
                .get("kind")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .and_then(|s| ConnectorKind::from_str(s).ok());
            match (orch.connector_list(bot, kind), orch.connector_status(bot)) {
                (Ok(bindings), Ok(status)) => {
                    (200, "OK", json!({ "bindings": bindings, "status": status }))
                }
                (Err(e), _) | (_, Err(e)) => {
                    (400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("POST", "/connectors/add") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(kind_s) = s_opt(&v, "kind") else {
                return (400, "Bad Request", json!({ "error": "missing_kind" }));
            };
            let kind = match ConnectorKind::from_str(kind_s) {
                Ok(k) => k,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            let Some(ws_id) = s_opt(&v, "workspace_id").or_else(|| s_opt(&v, "workspace")) else {
                return (
                    400,
                    "Bad Request",
                    json!({ "error": "missing_workspace_id" }),
                );
            };
            let members: Vec<String> = v
                .get("members")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let allowed_role_ids: Vec<String> = v
                .get("allowed_role_ids")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            match orch.connector_add(&ConnectorAddRequest {
                bot_slug: bot.to_string(),
                kind,
                workspace_id: ws_id.to_string(),
                display_name: s_opt(&v, "display_name").map(str::to_string),
                token_env: s_opt(&v, "token_env").map(str::to_string),
                auth_mode: s_opt(&v, "auth_mode").map(str::to_string),
                members,
                allowed_role_ids,
                google_enabled: v
                    .get("google_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                mentions_known: v
                    .get("mentions_known")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                config_json: v
                    .get("config_json")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            }) {
                Ok((binding, skill)) => (
                    200,
                    "OK",
                    json!({ "ok": true, "binding": binding, "bound_skill": skill }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/connectors/remove") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(kind_s) = s_opt(&v, "kind") else {
                return (400, "Bad Request", json!({ "error": "missing_kind" }));
            };
            let kind = match ConnectorKind::from_str(kind_s) {
                Ok(k) => k,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            let Some(ws_id) = s_opt(&v, "workspace_id").or_else(|| s_opt(&v, "workspace")) else {
                return (
                    400,
                    "Bad Request",
                    json!({ "error": "missing_workspace_id" }),
                );
            };
            match orch.connector_remove(bot, kind, ws_id) {
                Ok((removed, unbound)) => (
                    200,
                    "OK",
                    json!({ "ok": true, "removed": removed, "skill_unbound": unbound }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/connectors/test") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(kind_s) = s_opt(&v, "kind") else {
                return (400, "Bad Request", json!({ "error": "missing_kind" }));
            };
            let kind = match ConnectorKind::from_str(kind_s) {
                Ok(k) => k,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            let Some(ws_id) = s_opt(&v, "workspace_id").or_else(|| s_opt(&v, "workspace")) else {
                return (
                    400,
                    "Bad Request",
                    json!({ "error": "missing_workspace_id" }),
                );
            };
            let dry = v
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(default_dry_run);
            match orch.connector_test(bot, kind, ws_id, dry) {
                Ok(res) => (200, "OK", res),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/connectors/sync-skills") => match orch.connector_sync_skills() {
            Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("POST", "/connectors/drain-outbox") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let limit = v.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let dry = v
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(default_dry_run);
            match orch.drain_connector_outbox(limit, dry) {
                Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/connectors/ingest") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let req: jeo_bot_bots::InboundConnectorEvent = match serde_json::from_value(v) {
                Ok(r) => r,
                Err(e) => {
                    return (
                        400,
                        "Bad Request",
                        json!({ "error": format!("invalid inbound connector event: {e}") }),
                    );
                }
            };
            match orch.connector_handle_inbound(&req) {
                Ok(out) => {
                    // M-N11: Finalize turn journal immediately when no spawned run owns it,
                    // preventing immortal `running=1` journals on `/api/ui/connectors/ingest`.
                    if let Some(ref tid) = out.turn_id {
                        let _ = orch.finish_connector_turn_journal(tid);
                    }
                    let mut obj = serde_json::to_value(&out).unwrap_or(json!({}));
                    let status = if out.allowed {
                        "ingested"
                    } else if out.ignored_reason.as_deref()
                        == Some("who_can_ask_declined_readonly_context")
                    {
                        "declined"
                    } else if out.ignored_reason.as_deref() == Some("blocked_by_hatch_safety") {
                        "blocked_by_hatch_safety"
                    } else if out
                        .ignored_reason
                        .as_deref()
                        .is_some_and(|r| r.starts_with("approval_required:"))
                    {
                        "approval_required"
                    } else {
                        "ignored"
                    };
                    if let Some(m) = obj.as_object_mut() {
                        m.insert("status".to_string(), json!(status));
                    }
                    (200, "OK", obj)
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Webhooks ----
        ("GET", "/webhooks") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.webhook_list(bot) {
                Ok(hooks) => (200, "OK", json!({ "hooks": hooks })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/webhooks/calls") => {
            let hook = query
                .get("hook")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.webhook_calls(hook, 100) {
                Ok(calls) => (200, "OK", json!({ "calls": calls })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/webhooks/create") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(name) = s_opt(&v, "name") else {
                return (400, "Bad Request", json!({ "error": "missing_name" }));
            };
            let adapter = s_opt(&v, "adapter").unwrap_or("standard");
            let adapter = match WebhookAdapter::from_str(adapter) {
                Ok(a) => a,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            match orch.webhook_create(&WebhookCreateRequest {
                bot_slug: bot.to_string(),
                name: name.to_string(),
                adapter,
                rule_spec: s_opt(&v, "rule").map(str::to_string),
                hourly_cap: v
                    .get("hourly_cap")
                    .and_then(Value::as_u64)
                    .map(|n| n as u32),
                secret_override: s_opt(&v, "secret").map(str::to_string),
            }) {
                // Never return secret or URL in create response.
                Ok(hook) => (200, "OK", json!({ "ok": true, "hook": hook })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/webhooks/pause" | "/webhooks/resume" | "/webhooks/delete") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(hook_id) = s_opt(&v, "hook_id") else {
                return (400, "Bad Request", json!({ "error": "missing_hook_id" }));
            };
            let next = match rest {
                "/webhooks/pause" => WebhookHookState::Paused,
                "/webhooks/resume" => WebhookHookState::Live,
                _ => WebhookHookState::Deleted,
            };
            match orch.webhook_set_state(hook_id, next) {
                Ok(hook) => (200, "OK", json!({ "ok": true, "hook": hook })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/webhooks/rotate") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(hook_id) = s_opt(&v, "hook_id") else {
                return (400, "Bad Request", json!({ "error": "missing_hook_id" }));
            };
            let grace = v.get("grace_secs").and_then(Value::as_i64).unwrap_or(3600);
            let stop_now = v.get("stop_now").and_then(Value::as_bool).unwrap_or(false);
            let new_secret = s_opt(&v, "secret");
            match orch.webhook_rotate(hook_id, grace, stop_now, new_secret) {
                Ok(hook) => (200, "OK", json!({ "ok": true, "hook": hook })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", r)
            if r == "/webhooks/reveal"
                || (r.starts_with("/webhooks/") && r.ends_with("/reveal")) =>
        {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(err_r) => return err_r,
            };
            let Some(hook_id) = extract_webhook_reveal_id(r, &v) else {
                return (400, "Bad Request", json!({ "error": "missing_hook_id" }));
            };
            match orch.webhook_reveal_once(hook_id) {
                Ok(rev) => (200, "OK", serde_json::to_value(rev).unwrap_or(json!({}))),
                Err(jeo_bot_bots::BotsError::Conflict(msg)) => {
                    (409, "Conflict", json!({ "error": msg }))
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/webhooks/drain") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let dry = v
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(default_dry_run);
            match orch.webhook_sync_and_drain_calls(None, dry) {
                Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/webhooks/check") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let rule = s_opt(&v, "rule").unwrap_or("");
            let payload = v.get("payload").cloned().unwrap_or_else(|| json!({}));
            let headers: BTreeMap<String, String> = v
                .get("headers")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default();
            match orch.webhook_check(rule, &headers, &payload) {
                Ok(res) => (200, "OK", res),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Look-Around & Suggestions ----
        ("GET", "/look-around") => {
            let Some(bot) = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            match orch.look_around_show(bot) {
                Ok(cfg) => (200, "OK", json!({ "config": cfg })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/look-around/set") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let every = match LookAroundCadence::from_str(s_opt(&v, "every").unwrap_or("every-4h"))
            {
                Ok(e) => e,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            let commands: Vec<String> = v
                .get("commands")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let cfg = LookAroundConfig {
                on: v.get("on").and_then(Value::as_bool).unwrap_or(true),
                every,
                weekdays_only: v
                    .get("weekdays_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                focus: s_opt(&v, "focus").unwrap_or("").to_string(),
                commands,
            };
            match orch.look_around_set(bot, &cfg) {
                Ok(saved) => (200, "OK", json!({ "ok": true, "config": saved })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/look-around/run") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let extra: Vec<String> = v
                .get("commands")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let dry = v
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(default_dry_run);
            match orch.look_around_run(bot, &extra, dry) {
                Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/suggestions") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let show_all = query.get("all").is_some_and(|v| v == "1" || v == "true");
            match orch.suggestions_list(bot, None, show_all) {
                Ok((shown, total)) => (200, "OK", json!({ "suggestions": shown, "total": total })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/suggestions/accept" | "/suggestions/dismiss") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let status = if rest.ends_with("/accept") {
                BotSuggestionStatus::Accepted
            } else {
                BotSuggestionStatus::Dismissed
            };
            match orch.suggestion_set_status(id, status) {
                Ok(updated) => (200, "OK", json!({ "ok": true, "updated": updated })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Memory Tidy-Up, History, Journal & Home Chats ----
        ("GET", "/memory/history") => {
            let Some(bot) = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            match orch.memory_history(bot, 100) {
                Ok(hist) => (200, "OK", json!({ "history": hist })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/memory/tidy-up-config") => {
            let Some(bot) = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            match orch.memory_tidy_up_config_show(bot) {
                Ok(cadence) => (200, "OK", json!({ "bot_slug": bot, "cadence": cadence })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/memory/tidy-up-config") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(cadence) = s_opt(&v, "cadence") else {
                return (400, "Bad Request", json!({ "error": "missing_cadence" }));
            };
            match orch.memory_tidy_up_config_set(bot, cadence) {
                Ok(saved) => (
                    200,
                    "OK",
                    json!({ "ok": true, "bot_slug": bot, "cadence": saved }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/memory/journal") => {
            let Some(bot) = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let ym = query
                .get("month")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.read_monthly_journal(bot, ym) {
                Ok(text) => (200, "OK", json!({ "bot_slug": bot, "journal": text })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/memory/tidy-up") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let dry = v.get("dry_run").and_then(Value::as_bool).unwrap_or(true);
            match orch.memory_tidy_up(bot, dry, None) {
                Ok(rep) => (200, "OK", serde_json::to_value(rep).unwrap_or(json!({}))),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/memory/undo") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(id) = s_opt(&v, "id") else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            match orch.memory_undo(bot, id) {
                Ok(restored) => (200, "OK", json!({ "ok": true, "restored": restored })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/memory/forget") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(fact) = s_opt(&v, "fact") else {
                return (400, "Bad Request", json!({ "error": "missing_fact" }));
            };
            let allow_all = v.get("all").and_then(Value::as_bool).unwrap_or(false);
            match orch.memory_forget_by_fact(bot, fact, allow_all) {
                Ok(removed) => (200, "OK", json!({ "ok": true, "removed": removed })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/chats") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let person = query
                .get("person")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let all = query.get("all").is_some_and(|v| v == "1" || v == "true");
            // Authenticated Web UI session belongs to `owner`.
            match orch.home_chat_list_for_caller(bot, "owner", person, all) {
                Ok(chats) => (200, "OK", json!({ "chats": chats })),
                Err(e) => (403, "Forbidden", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/chats/new") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            // M22: Never trust caller-supplied self-declared `actor`; authenticated UI caller is `owner`.
            if let Some(claimed_actor) = s_opt(&v, "actor") {
                if !claimed_actor.eq_ignore_ascii_case("owner") {
                    return (
                        403,
                        "Forbidden",
                        json!({ "error": "actor_impersonation_refused" }),
                    );
                }
            }
            let person = s_opt(&v, "person").unwrap_or("owner");
            let title = s_opt(&v, "title");
            match orch.home_chat_new(bot, person, "owner", title) {
                Ok(chat) => (200, "OK", json!({ "ok": true, "chat": chat })),
                Err(e) => (403, "Forbidden", json!({ "error": e.to_string() })),
            }
        }

        // ---- Inline HTML Visuals ----
        ("GET", "/visuals") => {
            let Some(bot) = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            match orch.list_inline_visuals(bot) {
                Ok(files) => (200, "OK", json!({ "files": files })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/visuals/save") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(file) = s_opt(&v, "file") else {
                return (400, "Bad Request", json!({ "error": "missing_file" }));
            };
            let html = v.get("html").and_then(Value::as_str).unwrap_or("");
            match orch.save_inline_visual(bot, file, html) {
                Ok(rendered) => (
                    200,
                    "OK",
                    serde_json::to_value(rendered).unwrap_or(json!({})),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/visuals/render") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            if let Some(text) = s_opt(&v, "text") {
                match orch.render_inline_visuals_for_reply(bot, text) {
                    Ok(visuals) => (200, "OK", json!({ "visuals": visuals })),
                    Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                }
            } else if let Some(file) = s_opt(&v, "file") {
                match orch.render_inline_visual_file(bot, file, s_opt(&v, "title")) {
                    Ok(vis) => (200, "OK", json!({ "visuals": [vis] })),
                    Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                }
            } else {
                (
                    400,
                    "Bad Request",
                    json!({ "error": "missing_file_or_text" }),
                )
            }
        }

        _ => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lp1_memory_tidy_up_config_is_registered_for_get_and_post() {
        assert!(is_wave4_route("/api/ui/memory/tidy-up-config"));
        assert!(is_wave4_route("/v1/memory/tidy-up-config"));
        assert!(is_wave4_post_route("/api/ui/memory/tidy-up-config"));
        assert!(is_wave4_post_route("/v1/memory/tidy-up-config"));
    }
}
