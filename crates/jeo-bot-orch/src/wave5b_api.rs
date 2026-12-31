//! Authenticated Wave 5B REST API routes (`/api/ui/*`):
//! - 13 GET routes:
//!   `/host/topology`, `/memory/stale`, `/mcp/catalog`, `/google/setup/status`,
//!   `/composio/status`, `/bots/connectors`, `/bots/skills`, `/milestones`,
//!   `/bots/chats`, `/automations/trigger-options`, `/repos`, `/worktrees/ps`, `/worktrees/diff`
//! - 27 POST-only routes (100% Auth/CSRF/Origin/Host protected, GET -> 405):
//!   `/host/delegate`, `/memory/bind-file`, `/connectors/offer`, `/connectors/canva/setup`,
//!   `/google/setup/services`, `/google/setup/complete`, `/google/setup/reset`,
//!   `/composio/setup`, `/composio/connect`, `/composio/events`,
//!   `/bots/connectors/grant`, `/bots/connectors/revoke`,
//!   `/bots/skills/preview`, `/bots/skills/install`, `/bots/skills/toggle`, `/bots/skills/rm`,
//!   `/milestones/create`, `/milestones/update`, `/milestones/link`, `/milestones/unlink`, `/milestones/close`,
//!   `/bots/chats/new-home`, `/bots/chats/create`, `/bots/chats/state`,
//!   `/repos/add`, `/repos/rm`, `/worktrees/assign-bot`

use crate::uds_host::default_host_uds_path;
use crate::worktree::{worktree_assign_bot, worktree_diff, worktree_ps};
use jeo_bot_bots::{BotOrchestrator, BotSkillSource, HostDelegateRequest};
use jeo_bot_store::BotHome;
use jeo_bot_types::{BotChatKind, ComposioConnectionState, MilestoneLinkType, MilestoneStatus};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;

pub const MAX_WAVE5B_SKILL_BODY_BYTES: usize = 1024 * 1024;

fn strip_prefix(path: &str) -> Option<&str> {
    path.strip_prefix("/api/ui")
}

pub(crate) fn is_wave5b_route(path: &str) -> bool {
    let Some(rest) = strip_prefix(path) else {
        return false;
    };
    matches!(
        rest,
        "/host/topology"
            | "/host/delegate"
            | "/memory/stale"
            | "/memory/bind-file"
            | "/mcp/catalog"
            | "/connectors/offer"
            | "/connectors/canva/setup"
            | "/google/setup/status"
            | "/google/setup/services"
            | "/google/setup/complete"
            | "/google/setup/reset"
            | "/composio/status"
            | "/composio/setup"
            | "/composio/connect"
            | "/composio/events"
            | "/bots/connectors"
            | "/bots/connectors/grant"
            | "/bots/connectors/revoke"
            | "/bots/skills"
            | "/bots/skills/preview"
            | "/bots/skills/install"
            | "/bots/skills/toggle"
            | "/bots/skills/rm"
            | "/milestones"
            | "/milestones/create"
            | "/milestones/update"
            | "/milestones/link"
            | "/milestones/unlink"
            | "/milestones/close"
            | "/bots/chats"
            | "/bots/chats/new-home"
            | "/bots/chats/create"
            | "/bots/chats/state"
            | "/automations/trigger-options"
            | "/repos"
            | "/repos/add"
            | "/repos/rm"
            | "/worktrees/ps"
            | "/worktrees/assign-bot"
            | "/worktrees/diff"
    )
}

pub(crate) fn is_wave5b_post_route(path: &str) -> bool {
    is_wave5b_post_only_route(path)
}

pub(crate) fn is_wave5b_post_only_route(path: &str) -> bool {
    let Some(rest) = strip_prefix(path) else {
        return false;
    };
    matches!(
        rest,
        "/host/delegate"
            | "/memory/bind-file"
            | "/connectors/offer"
            | "/connectors/canva/setup"
            | "/google/setup/services"
            | "/google/setup/complete"
            | "/google/setup/reset"
            | "/composio/setup"
            | "/composio/connect"
            | "/composio/events"
            | "/bots/connectors/grant"
            | "/bots/connectors/revoke"
            | "/bots/skills/preview"
            | "/bots/skills/install"
            | "/bots/skills/toggle"
            | "/bots/skills/rm"
            | "/milestones/create"
            | "/milestones/update"
            | "/milestones/link"
            | "/milestones/unlink"
            | "/milestones/close"
            | "/bots/chats/new-home"
            | "/bots/chats/create"
            | "/bots/chats/state"
            | "/repos/add"
            | "/repos/rm"
            | "/worktrees/assign-bot"
    )
}

pub(crate) fn is_wave5b_no_store_route(path: &str) -> bool {
    matches!(
        strip_prefix(path),
        Some(
            "/google/setup/status"
                | "/google/setup/complete"
                | "/google/setup/reset"
                | "/connectors/canva/setup"
                | "/composio/status"
                | "/composio/setup"
                | "/mcp/catalog"
        )
    )
}

pub(crate) fn max_body_bytes_for_wave5b(path: &str) -> Option<usize> {
    let rest = strip_prefix(path)?;
    if matches!(rest, "/bots/skills/preview" | "/bots/skills/install") {
        return Some(MAX_WAVE5B_SKILL_BODY_BYTES);
    }
    None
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

fn str_vec(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn read_allowed_key_env(env_name: &str) -> Result<String, ApiResp> {
    jeo_bot_policy::validate_connector_key_env(env_name).map_err(|_| {
        (
            400,
            "Bad Request",
            json!({ "error": "forbidden_or_invalid_key_env" }),
        )
    })?;
    match std::env::var(env_name) {
        Ok(val) if !val.trim().is_empty() => Ok(val),
        _ => Err((400, "Bad Request", json!({ "error": "key_env_unset" }))),
    }
}

fn map_conflict_or_bad_req(e: impl ToString) -> ApiResp {
    let msg = e.to_string();
    if msg.contains("already exists")
        || msg.contains("already registered")
        || msg.contains("already registered to bot")
    {
        (409, "Conflict", json!({ "error": msg }))
    } else {
        (400, "Bad Request", json!({ "error": msg }))
    }
}

fn parse_skill_source(v: &Value) -> Result<BotSkillSource, ApiResp> {
    if let Some(folder) = s_opt(v, "folder") {
        Ok(BotSkillSource::Folder(PathBuf::from(folder)))
    } else if let Some(url) = s_opt(v, "url") {
        Ok(BotSkillSource::Url(url.to_string()))
    } else if let Some(doc) = s_opt(v, "doc") {
        Ok(BotSkillSource::DocFile(PathBuf::from(doc)))
    } else if let Some(doc_text) = v.get("doc_text").and_then(Value::as_str) {
        Ok(BotSkillSource::DocText(doc_text.to_string()))
    } else {
        Err((
            400,
            "Bad Request",
            json!({ "error": "missing_skill_source (expected folder, url, doc, or doc_text)" }),
        ))
    }
}

pub(crate) fn handle_wave5b_request(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
) -> ApiResp {
    let Some(rest) = strip_prefix(path) else {
        return (404, "Not Found", json!({ "error": "not_found" }));
    };
    let orch = BotOrchestrator::new(home.clone());

    match (method, rest) {
        // ---- B1: Host Topology, Delegate, Memory Stale, MCP Catalog ----
        ("GET", "/host/topology") => {
            let uds_path = default_host_uds_path(home);
            match orch.host_topology(&uds_path) {
                Ok(snap) => (200, "OK", json!(snap)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/host/delegate") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(to_bot) = s_opt(&v, "to_bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_to_bot" }));
            };
            let Some(title) = s_opt(&v, "title") else {
                return (400, "Bad Request", json!({ "error": "missing_title" }));
            };
            let req = HostDelegateRequest {
                to_bot: to_bot.to_string(),
                title: title.to_string(),
                description: s_opt(&v, "description").map(str::to_string),
                milestone_id: s_opt(&v, "milestone_id")
                    .or_else(|| s_opt(&v, "milestone"))
                    .map(str::to_string),
                worktree_selector: s_opt(&v, "worktree")
                    .or_else(|| s_opt(&v, "worktree_id"))
                    .map(str::to_string),
                dry_run: v.get("dry_run").and_then(Value::as_bool).unwrap_or(false),
            };
            match orch.host_delegate(&req) {
                Ok(res) => (200, "OK", json!(res)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/memory/stale") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            match orch.memory_stale(bot) {
                Ok(rep) => (200, "OK", json!(rep)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/memory/bind-file") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let Some(key) = s_opt(&v, "memory_key").or_else(|| s_opt(&v, "key")) else {
                return (400, "Bad Request", json!({ "error": "missing_memory_key" }));
            };
            let Some(file) = s_opt(&v, "file").or_else(|| s_opt(&v, "file_path")) else {
                return (400, "Bad Request", json!({ "error": "missing_file" }));
            };
            match orch.memory_bind_file(bot, key, &PathBuf::from(file)) {
                Ok(rec) => (200, "OK", json!({ "binding": rec })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/mcp/catalog") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            match orch.mcp_catalog(bot) {
                Ok(rep) => (200, "OK", json!(rep)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- B2: Connect Offer, Google Suite, Canva, Composio, Bot Grants ----
        ("POST", "/connectors/offer") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(svc) = s_opt(&v, "service").or_else(|| s_opt(&v, "kind")) else {
                return (400, "Bad Request", json!({ "error": "missing_service" }));
            };
            match orch.connector_offer(
                svc,
                s_opt(&v, "workspace"),
                s_opt(&v, "app").or_else(|| s_opt(&v, "app_slug")),
                s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")),
            ) {
                Ok(card) => (200, "OK", json!(card)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/connectors/canva/setup") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let key = if let Some(env_name) = s_opt(&v, "key_env") {
                match read_allowed_key_env(env_name) {
                    Ok(val) => val,
                    Err(r) => return r,
                }
            } else if let Some(raw) = v
                .get("key")
                .or_else(|| v.get("secret"))
                .and_then(Value::as_str)
            {
                raw.to_string()
            } else {
                return (
                    400,
                    "Bad Request",
                    json!({ "error": "missing_key_or_key_env" }),
                );
            };
            let scopes = str_vec(&v, "scopes");
            match orch.canva_setup(&key, s_opt(&v, "mode"), &scopes) {
                Ok(cfg) => (200, "OK", json!(cfg)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/google/setup/status") => match orch.google_setup_status() {
            Ok(st) => (200, "OK", json!(st)),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("POST", "/google/setup/services") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let services = str_vec(&v, "services");
            match orch.google_setup_set_services(&services) {
                Ok(st) => (200, "OK", json!(st)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/google/setup/complete") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let accept_terms = v
                .get("accept_terms")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let raw_key = if let Some(env_name) = s_opt(&v, "key_env") {
                match read_allowed_key_env(env_name) {
                    Ok(val) => Some(val),
                    Err(r) => return r,
                }
            } else {
                v.get("client_json")
                    .or_else(|| v.get("key"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            };
            match orch.google_setup_complete(
                accept_terms,
                raw_key.as_deref(),
                s_opt(&v, "account_label"),
            ) {
                Ok(st) => (200, "OK", json!(st)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/google/setup/reset") => match orch.google_setup_reset() {
            Ok(st) => (200, "OK", json!(st)),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("GET", "/composio/status") => match orch.composio_status() {
            Ok(st) => (200, "OK", st),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("POST", "/composio/setup") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let raw_key = if let Some(env_name) = s_opt(&v, "key_env") {
                match read_allowed_key_env(env_name) {
                    Ok(val) => Some(val),
                    Err(r) => return r,
                }
            } else {
                v.get("api_key")
                    .or_else(|| v.get("key"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            };
            match orch.composio_setup(
                raw_key.as_deref(),
                s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "webhook_bot")),
            ) {
                Ok(st) => (200, "OK", st),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/composio/connect") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(app) = s_opt(&v, "app_slug").or_else(|| s_opt(&v, "app")) else {
                return (400, "Bad Request", json!({ "error": "missing_app_slug" }));
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            let Some(uid) = s_opt(&v, "user_id") else {
                return (400, "Bad Request", json!({ "error": "missing_user_id" }));
            };
            let triggers =
                if let Some(t) = s_opt(&v, "trigger_slug").or_else(|| s_opt(&v, "trigger")) {
                    vec![t.to_string()]
                } else {
                    str_vec(&v, "trigger_slugs")
                };
            let state_ov = match s_opt(&v, "state") {
                Some(s) => match ComposioConnectionState::from_str(s) {
                    Ok(st) => Some(st),
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => None,
            };
            match orch.composio_connect(
                app,
                bot,
                uid,
                &triggers,
                s_opt(&v, "auth_config_id"),
                s_opt(&v, "connected_account_id"),
                state_ov,
            ) {
                Ok(rec) => (200, "OK", json!({ "connection": rec })),
                Err(e) => map_conflict_or_bad_req(e),
            }
        }
        ("POST", "/composio/events") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            match orch.composio_route_event(&v) {
                Ok(res) => (200, "OK", json!(res)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/bots/connectors") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            match orch.bot_connectors_list(bot) {
                Ok(list) => (200, "OK", json!({ "grants": list })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/connectors/grant") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let Some(conn_id) = s_opt(&v, "connector").or_else(|| s_opt(&v, "connector_id")) else {
                return (400, "Bad Request", json!({ "error": "missing_connector" }));
            };
            let scope_str = v.get("scope").map(|sv| {
                if let Some(s) = sv.as_str() {
                    s.to_string()
                } else {
                    sv.to_string()
                }
            });
            match orch.bot_connectors_grant(
                bot,
                conn_id,
                scope_str.as_deref(),
                s_opt(&v, "acting_identity").or_else(|| s_opt(&v, "identity")),
            ) {
                Ok(g) => (200, "OK", json!({ "grant": g })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/connectors/revoke") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let Some(conn_id) = s_opt(&v, "connector").or_else(|| s_opt(&v, "connector_id")) else {
                return (400, "Bad Request", json!({ "error": "missing_connector" }));
            };
            match orch.bot_connectors_revoke(bot, conn_id) {
                Ok(revoked) => (200, "OK", json!({ "revoked": revoked })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- B3: Per-Bot Skill Installer ----
        ("GET", "/bots/skills") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            match orch.bot_skills_list(bot) {
                Ok(skills) => (200, "OK", json!({ "skills": skills })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/skills/preview") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let src = match parse_skill_source(&v) {
                Ok(s) => s,
                Err(r) => return r,
            };
            // Never allow loopback SSRF bypass via HTTP UI API
            match orch.bot_skills_preview(bot, &src, false) {
                Ok(prev) => (200, "OK", json!(prev)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/skills/install") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let src = match parse_skill_source(&v) {
                Ok(s) => s,
                Err(r) => return r,
            };
            let approve_steps = v
                .get("approve_steps")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match orch.bot_skills_install(bot, &src, false, approve_steps) {
                Ok(res) => (200, "OK", json!(res)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/skills/toggle") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let Some(skill) = s_opt(&v, "skill").or_else(|| s_opt(&v, "skill_name")) else {
                return (400, "Bad Request", json!({ "error": "missing_skill" }));
            };
            let enabled = v.get("enabled").and_then(Value::as_bool);
            let pinned = v.get("pinned").and_then(Value::as_bool);
            match orch.bot_skills_toggle(bot, skill, enabled, pinned) {
                Ok(Some(rec)) => (200, "OK", json!({ "skill": rec })),
                Ok(None) => (404, "Not Found", json!({ "error": "skill_not_found" })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/skills/rm") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let Some(skill) = s_opt(&v, "skill").or_else(|| s_opt(&v, "skill_name")) else {
                return (400, "Bad Request", json!({ "error": "missing_skill" }));
            };
            match orch.bot_skills_rm(bot, skill) {
                Ok(removed) => (200, "OK", json!({ "removed": removed })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- B4: Milestones & Bot Chats ----
        ("GET", "/milestones") => {
            let status = query
                .get("status")
                .and_then(|s| MilestoneStatus::from_str(s).ok());
            let owner = query
                .get("owner")
                .or_else(|| query.get("bot"))
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            match orch.milestone_list(status, owner) {
                Ok(list) => (200, "OK", json!({ "milestones": list })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/milestones/create") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(title) = s_opt(&v, "title") else {
                return (400, "Bad Request", json!({ "error": "missing_title" }));
            };
            let status = match s_opt(&v, "status")
                .map(MilestoneStatus::from_str)
                .transpose()
            {
                Ok(s) => s.unwrap_or(MilestoneStatus::Planned),
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            match orch.milestone_create(
                title,
                s_opt(&v, "slug"),
                s_opt(&v, "description"),
                status,
                s_opt(&v, "due_at"),
                s_opt(&v, "owner_bot_slug").or_else(|| s_opt(&v, "owner")),
            ) {
                Ok(det) => (200, "OK", json!(det)),
                Err(e) => map_conflict_or_bad_req(e),
            }
        }
        ("POST", "/milestones/update") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id").or_else(|| s_opt(&v, "slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let status = match s_opt(&v, "status")
                .map(MilestoneStatus::from_str)
                .transpose()
            {
                Ok(s) => s,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            match orch.milestone_update(
                id,
                s_opt(&v, "title"),
                s_opt(&v, "description"),
                status,
                v.get("due_at").map(|x| x.as_str()),
                v.get("owner_bot_slug").map(|x| x.as_str()),
            ) {
                Ok(Some(det)) => (200, "OK", json!(det)),
                Ok(None) => (404, "Not Found", json!({ "error": "milestone_not_found" })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/milestones/link") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "milestone_id").or_else(|| s_opt(&v, "id")) else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let Some(lt_s) = s_opt(&v, "link_type").or_else(|| s_opt(&v, "type")) else {
                return (400, "Bad Request", json!({ "error": "missing_link_type" }));
            };
            let lt = match MilestoneLinkType::from_str(lt_s) {
                Ok(t) => t,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            let Some(lr) = s_opt(&v, "link_ref").or_else(|| s_opt(&v, "target")) else {
                return (400, "Bad Request", json!({ "error": "missing_link_ref" }));
            };
            let weight = v.get("weight").and_then(Value::as_u64).unwrap_or(1) as u32;
            match orch.milestone_link(id, lt, lr, weight) {
                Ok(det) => (200, "OK", json!(det)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/milestones/unlink") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "milestone_id").or_else(|| s_opt(&v, "id")) else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let Some(lt_s) = s_opt(&v, "link_type").or_else(|| s_opt(&v, "type")) else {
                return (400, "Bad Request", json!({ "error": "missing_link_type" }));
            };
            let lt = match MilestoneLinkType::from_str(lt_s) {
                Ok(t) => t,
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            let Some(lr) = s_opt(&v, "link_ref").or_else(|| s_opt(&v, "target")) else {
                return (400, "Bad Request", json!({ "error": "missing_link_ref" }));
            };
            match orch.milestone_unlink(id, lt, lr) {
                Ok(det) => (200, "OK", json!(det)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/milestones/close") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id").or_else(|| s_opt(&v, "milestone_id")) else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            match orch.milestone_close(id) {
                Ok(Some(det)) => (200, "OK", json!(det)),
                Ok(None) => (404, "Not Found", json!({ "error": "milestone_not_found" })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/bots/chats") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            let include_closed = query
                .get("include_closed")
                .is_some_and(|s| s == "1" || s == "true");
            match orch.bot_chats_list(bot, include_closed) {
                Ok(chats) => (200, "OK", json!({ "chats": chats })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/chats/new-home") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            match orch.bot_chats_new_home(bot, s_opt(&v, "title")) {
                Ok(res) => (200, "OK", json!(res)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/chats/create") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let kind = match s_opt(&v, "kind").map(BotChatKind::from_str).transpose() {
                Ok(k) => k.unwrap_or(BotChatKind::Thread),
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            };
            match orch.bot_chats_create(bot, kind, s_opt(&v, "title"), s_opt(&v, "session_id")) {
                Ok(chat) => (200, "OK", json!({ "chat": chat })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/bots/chats/state") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let bot = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug"));
            let active = match s_opt(&v, "state") {
                Some("open") | Some("active") => true,
                Some("close") | Some("closed") => false,
                _ => v.get("is_active").and_then(Value::as_bool).unwrap_or(true),
            };
            match orch.bot_chats_set_state(bot, id, active) {
                Ok(Some(chat)) => (200, "OK", json!({ "chat": chat })),
                Ok(None) => (404, "Not Found", json!({ "error": "chat_not_found" })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- B5: Dynamic trigger-options & Multi-Repo Workspace Takeover ----
        ("GET", "/automations/trigger-options") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            match orch.automation_trigger_options_for_bot(bot) {
                Ok(rep) => (200, "OK", json!(rep)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/repos") => match orch.repo_list() {
            Ok(repos) => (200, "OK", json!({ "repos": repos })),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("POST", "/repos/add") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(path) = s_opt(&v, "path") else {
                return (400, "Bad Request", json!({ "error": "missing_path" }));
            };
            match orch.repo_add(&PathBuf::from(path), s_opt(&v, "name")) {
                Ok(repo) => (200, "OK", json!({ "repo": repo })),
                Err(e) => map_conflict_or_bad_req(e),
            }
        }
        ("POST", "/repos/rm") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(sel) = s_opt(&v, "id")
                .or_else(|| s_opt(&v, "path"))
                .or_else(|| s_opt(&v, "name"))
            else {
                return (400, "Bad Request", json!({ "error": "missing_id_or_path" }));
            };
            match orch.repo_rm(sel) {
                Ok(removed) => (200, "OK", json!({ "removed": removed })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/worktrees/ps") => {
            let since = query
                .get("since")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            let repo = query
                .get("repo")
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from);
            match worktree_ps(home, since, repo.as_deref()) {
                Ok(entries) => (200, "OK", json!({ "worktrees": entries })),
                Err(e) => (400, "Bad Request", json!({ "error": e })),
            }
        }
        ("POST", "/worktrees/assign-bot") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(wt) = s_opt(&v, "worktree").or_else(|| s_opt(&v, "worktree_id")) else {
                return (400, "Bad Request", json!({ "error": "missing_worktree" }));
            };
            let Some(bot) = s_opt(&v, "bot").or_else(|| s_opt(&v, "bot_slug")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            match worktree_assign_bot(home, wt, bot) {
                Ok(updated) => (200, "OK", json!({ "worktree": updated })),
                Err(e) => (400, "Bad Request", json!({ "error": e })),
            }
        }
        ("GET", "/worktrees/diff") => {
            let wt = query.get("worktree").map(String::as_str).unwrap_or("");
            let p = query
                .get("path")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
            match worktree_diff(home, wt, p) {
                Ok(res) => (200, "OK", json!(res)),
                Err(e) => (400, "Bad Request", json!({ "error": e })),
            }
        }
        _ if is_wave5b_route(path) => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
        _ => (404, "Not Found", json!({ "error": "not_found" })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_27_post_only_routes_return_405_on_get() {
        let base = std::env::temp_dir().join(format!(
            "jeo-w5b-api-405-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let home = BotHome::new(base.clone());
        home.init().unwrap();
        let post_only = [
            "/api/ui/host/delegate",
            "/api/ui/memory/bind-file",
            "/api/ui/connectors/offer",
            "/api/ui/connectors/canva/setup",
            "/api/ui/google/setup/services",
            "/api/ui/google/setup/complete",
            "/api/ui/google/setup/reset",
            "/api/ui/composio/setup",
            "/api/ui/composio/connect",
            "/api/ui/composio/events",
            "/api/ui/bots/connectors/grant",
            "/api/ui/bots/connectors/revoke",
            "/api/ui/bots/skills/preview",
            "/api/ui/bots/skills/install",
            "/api/ui/bots/skills/toggle",
            "/api/ui/bots/skills/rm",
            "/api/ui/milestones/create",
            "/api/ui/milestones/update",
            "/api/ui/milestones/link",
            "/api/ui/milestones/unlink",
            "/api/ui/milestones/close",
            "/api/ui/bots/chats/new-home",
            "/api/ui/bots/chats/create",
            "/api/ui/bots/chats/state",
            "/api/ui/repos/add",
            "/api/ui/repos/rm",
            "/api/ui/worktrees/assign-bot",
        ];
        assert_eq!(post_only.len(), 27);
        let empty_q = BTreeMap::new();
        for p in post_only {
            assert!(is_wave5b_post_only_route(p), "{p}");
            let (status, _, _) = handle_wave5b_request(&home, "GET", p, &empty_q, b"");
            assert_eq!(status, 405, "expected 405 on GET {p}, got {status}");
        }
        assert!(is_wave5b_no_store_route("/api/ui/google/setup/status"));
        assert!(is_wave5b_no_store_route("/api/ui/composio/status"));
        assert!(read_allowed_key_env("JEO_BOT_DB_KEY").is_err());
        assert!(read_allowed_key_env("JEO_BOT_UI_TOKEN").is_err());
        assert!(read_allowed_key_env("JEO_BOT_DB_PASSPHRASE").is_err());
        assert!(read_allowed_key_env("bad-var!").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
