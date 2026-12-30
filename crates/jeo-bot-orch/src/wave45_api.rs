//! Authenticated Wave 4.5A REST endpoints for Web UI (`/api/ui/*`) and `/v1/*`:
//! - D1: `GET /api/ui/approvals`, `POST /api/ui/approvals/decide`, `POST /api/ui/safety/screen`
//! - D2: `GET /api/ui/security/posture`
//! - D3: `POST /api/ui/credentials/capture`, `GET /api/ui/vault/status`, `POST /api/ui/vault/revoke` (`Cache-Control: no-store`, zero secret echo!)
//! - D4: `GET /api/ui/activity`, `GET /api/ui/upcoming`, `GET/POST /api/ui/spaces`, `POST /api/ui/spaces/:slug/update`, `GET/POST /api/ui/goals`, `POST /api/ui/goals/:slug/sync`
//! - D5: `GET /api/ui/browser/status`, `GET/POST /api/ui/browser/profiles`, `POST /api/ui/browser/snapshot`

use jeo_bot_bots::{
    BotOrchestrator, BrowserSnapshotRequest, SpaceCreateRequest, SpaceUpdateRequest,
    VaultCaptureRequest,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    AccessMode, ApprovalDecisionStatus, ApprovalScope, SafetySource, SandboxEgressPolicy,
    SandboxMode,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;

fn strip_prefix_norm(path: &str) -> Option<&str> {
    path.strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"))
}

fn match_space_update_slug(rest: &str) -> Option<&str> {
    rest.strip_prefix("/spaces/")
        .and_then(|s| s.strip_suffix("/update"))
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('/'))
}

fn match_goal_sync_slug(rest: &str) -> Option<&str> {
    rest.strip_prefix("/goals/")
        .and_then(|s| s.strip_suffix("/sync"))
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('/'))
}

pub(crate) fn is_wave45_no_store_route(path: &str) -> bool {
    let Some(rest) = strip_prefix_norm(path) else {
        return false;
    };
    matches!(
        rest,
        "/credentials/capture" | "/vault/status" | "/vault/revoke"
    )
}

pub(crate) fn is_wave45_route(path: &str) -> bool {
    let Some(rest) = strip_prefix_norm(path) else {
        return false;
    };
    match_space_update_slug(rest).is_some()
        || match_goal_sync_slug(rest).is_some()
        || matches!(
            rest,
            "/approvals"
                | "/approvals/decide"
                | "/approvals/revoke"
                | "/safety/screen"
                | "/safety/clear-taint"
                | "/security/posture"
                | "/credentials/capture"
                | "/vault/status"
                | "/vault/revoke"
                | "/activity"
                | "/activity/reset-latch"
                | "/upcoming"
                | "/spaces"
                | "/goals"
                | "/browser/status"
                | "/browser/profiles"
                | "/browser/snapshot"
        )
}

pub(crate) fn is_wave45_post_route(path: &str) -> bool {
    let Some(rest) = strip_prefix_norm(path) else {
        return false;
    };
    match_space_update_slug(rest).is_some()
        || match_goal_sync_slug(rest).is_some()
        || matches!(
            rest,
            "/approvals/decide"
                | "/approvals/revoke"
                | "/safety/screen"
                | "/safety/clear-taint"
                | "/credentials/capture"
                | "/vault/revoke"
                | "/activity/reset-latch"
                | "/spaces"
                | "/goals"
                | "/browser/profiles"
                | "/browser/snapshot"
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

pub(crate) fn handle_wave45_request(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
) -> ApiResp {
    let rest = strip_prefix_norm(path).unwrap_or(path);
    let orch = BotOrchestrator::new(home.clone());

    if let Some(slug) = match_space_update_slug(rest) {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = match parse_json(body) {
            Ok(x) => x,
            Err(r) => return r,
        };
        let access_mode = match s_opt(&v, "access_mode") {
            Some(s) => match AccessMode::from_str(s) {
                Ok(m) => Some(m),
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            },
            None => None,
        };
        let sandbox_mode = match s_opt(&v, "sandbox_mode") {
            Some(s) => match SandboxMode::from_str(s) {
                Ok(m) => Some(m),
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            },
            None => None,
        };
        return match orch.space_update(
            slug,
            SpaceUpdateRequest {
                display_name: s_opt(&v, "display_name").map(str::to_string),
                workspace_path: s_opt(&v, "workspace_path").map(PathBuf::from),
                default_bot: s_opt(&v, "default_bot").map(str::to_string),
                access_mode,
                kg_namespace: s_opt(&v, "kg_namespace").map(str::to_string),
                browser_profile_id: s_opt(&v, "browser_profile_id").map(str::to_string),
                sandbox_mode,
                archived: v.get("archived").and_then(Value::as_bool),
            },
        ) {
            Ok(space) => (200, "OK", json!({ "ok": true, "space": space })),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        };
    }

    if let Some(slug) = match_goal_sync_slug(rest) {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = parse_json(body).unwrap_or_else(|_| json!({}));
        let space = s_opt(&v, "space_slug").or_else(|| s_opt(&v, "space"));
        let ws_ov = s_opt(&v, "workspace_path").map(PathBuf::from);
        return match orch.goal_sync_in_space(slug, space, ws_ov.as_deref()) {
            Ok((goal, direction)) => (
                200,
                "OK",
                json!({ "ok": true, "direction": direction, "goal": goal }),
            ),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        };
    }

    match (method, rest) {
        // ---- D1: Approvals & Safety ----
        ("GET", "/approvals") => {
            let status = match query
                .get("status")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(s) => match ApprovalDecisionStatus::from_str(s) {
                    Ok(st) => Some(st),
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => None,
            };
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.approvals_list_unified(status, space) {
                Ok(items) => (
                    200,
                    "OK",
                    json!({ "approvals": items, "count": items.len() }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/approvals/decide") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let approve = match v
                .get("decision")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
            {
                Some(ref s) if s == "approve" || s == "approved" => true,
                Some(ref s) if s == "deny" || s == "denied" => false,
                None => match v.get("approve").and_then(Value::as_bool) {
                    Some(b) => b,
                    None => {
                        return (
                            400,
                            "Bad Request",
                            json!({ "error": "missing_decision_or_approve" }),
                        )
                    }
                },
                Some(other) => {
                    return (
                        400,
                        "Bad Request",
                        json!({ "error": format!("invalid decision '{other}'") }),
                    )
                }
            };
            let scope = match s_opt(&v, "scope") {
                Some(s) => match ApprovalScope::from_str(s) {
                    Ok(sc) => sc,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => ApprovalScope::Once,
            };
            let note = s_opt(&v, "note");
            match orch.approval_decide_unified(id, approve, scope, "owner_ui", note) {
                Ok(rec) => (200, "OK", json!({ "ok": true, "approval": rec })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/approvals/revoke") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            match orch.approval_revoke(id, "owner_ui", s_opt(&v, "note")) {
                Ok(rec) => (200, "OK", json!({ "ok": true, "approval": rec })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/safety/screen") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let text = v.get("text").and_then(Value::as_str).unwrap_or("");
            let source = match s_opt(&v, "source") {
                Some(s) => match SafetySource::from_str(s) {
                    Ok(src) => src,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => SafetySource::Unknown,
            };
            match orch.safety_screen(
                text,
                source,
                s_opt(&v, "session_id"),
                s_opt(&v, "space_slug").or_else(|| s_opt(&v, "space")),
                s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")),
                s_opt(&v, "canary"),
            ) {
                Ok(res) => (200, "OK", json!({ "ok": true, "result": res })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        // M-1: Owner-only taint reset (auth + CSRF/Origin protected, logged in activity_log).
        ("POST", "/safety/clear-taint") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            match orch.safety_clear_taint(
                s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")),
                s_opt(&v, "session_id").or_else(|| s_opt(&v, "session")),
                "owner_ui",
                s_opt(&v, "note"),
            ) {
                Ok(res) => (200, "OK", res),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- D2: Security Posture ----
        ("GET", "/security/posture") => {
            let mode = query
                .get("mode")
                .filter(|s| !s.is_empty())
                .and_then(|s| SandboxMode::from_str(s).ok());
            let egress = query
                .get("egress")
                .filter(|s| !s.is_empty())
                .and_then(|s| SandboxEgressPolicy::from_str(s).ok());
            let posture = orch.security_posture(mode, egress);
            (200, "OK", json!(posture))
        }

        // ---- D3: Host-Only Credential Capture & Vault ----
        ("POST", "/credentials/capture") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(kind) = s_opt(&v, "kind") else {
                return (400, "Bad Request", json!({ "error": "missing_kind" }));
            };
            let Some(scope) = s_opt(&v, "scope") else {
                return (400, "Bad Request", json!({ "error": "missing_scope" }));
            };
            let Some(secret) = v
                .get("secret")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_secret" }));
            };
            let receipt = orch.vault_capture(VaultCaptureRequest {
                space_slug: s_opt(&v, "space_slug")
                    .or_else(|| s_opt(&v, "space"))
                    .unwrap_or("default")
                    .to_string(),
                kind: kind.to_string(),
                scope: scope.to_string(),
                label: s_opt(&v, "label").unwrap_or("").to_string(),
                origin_pin: s_opt(&v, "origin_pin").map(str::to_string),
                secret: secret.to_string(),
                relay_handle: v
                    .get("relay_handle")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
            match receipt {
                Ok(r) => (
                    200,
                    "OK",
                    json!({
                        "ok": true,
                        "handle": r.handle,
                        "secret_echoed": false,
                        "entry": r.entry,
                    }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/vault/status") => {
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.vault_status(space) {
                Ok(st) => (200, "OK", json!(st)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/vault/revoke") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id").or_else(|| s_opt(&v, "handle")) else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            match orch.vault_revoke(id) {
                Ok(Some(entry)) => (200, "OK", json!({ "ok": true, "entry": entry })),
                Ok(None) => (
                    404,
                    "Not Found",
                    json!({ "error": "vault_entry_not_found" }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- D4: Activity Log, Upcoming, Spaces & Goals ----
        ("GET", "/activity") => {
            let cat = query
                .get("category")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100);
            match (
                orch.activity_list(cat, space, bot, limit),
                orch.activity_verify_chain(),
            ) {
                (Ok(entries), Ok(chain)) => {
                    (200, "OK", json!({ "entries": entries, "chain": chain }))
                }
                (Err(e), _) | (_, Err(e)) => {
                    (400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        // M-3: Audited owner-only tamper latch reset (auth + CSRF/Origin/Host protected).
        ("POST", "/activity/reset-latch") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(ack) = s_opt(&v, "ack").or_else(|| s_opt(&v, "reason")) else {
                return (400, "Bad Request", json!({ "error": "missing_ack_reason" }));
            };
            match orch.activity_reset_latch("owner_ui", ack) {
                Ok(entry) => {
                    let chain = orch.activity_verify_chain().ok();
                    (
                        200,
                        "OK",
                        json!({ "ok": true, "entry": entry, "chain": chain }),
                    )
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/upcoming") => match orch.upcoming_queue() {
            Ok(items) => (
                200,
                "OK",
                json!({ "upcoming": items, "count": items.len() }),
            ),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("GET", "/spaces") => {
            let include_archived = query
                .get("all")
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            match orch.space_list(include_archived) {
                Ok(spaces) => (200, "OK", json!({ "spaces": spaces })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/spaces") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(slug) = s_opt(&v, "slug") else {
                return (400, "Bad Request", json!({ "error": "missing_slug" }));
            };
            let access_mode = match s_opt(&v, "access_mode") {
                Some(s) => match AccessMode::from_str(s) {
                    Ok(m) => m,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => AccessMode::Readonly,
            };
            let sandbox_mode = match s_opt(&v, "sandbox_mode") {
                Some(s) => match SandboxMode::from_str(s) {
                    Ok(m) => m,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => SandboxMode::Auto,
            };
            match orch.space_create(SpaceCreateRequest {
                slug: slug.to_string(),
                display_name: s_opt(&v, "display_name").map(str::to_string),
                workspace_path: s_opt(&v, "workspace_path")
                    .map(PathBuf::from)
                    .unwrap_or_default(),
                default_bot: s_opt(&v, "default_bot").map(str::to_string),
                access_mode,
                kg_namespace: s_opt(&v, "kg_namespace").map(str::to_string),
                sandbox_mode,
            }) {
                Ok(space) => (200, "OK", json!({ "ok": true, "space": space })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/goals") => {
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.goal_list(space) {
                Ok(goals) => (200, "OK", json!({ "goals": goals })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/goals") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(slug) = s_opt(&v, "slug") else {
                return (400, "Bad Request", json!({ "error": "missing_slug" }));
            };
            let Some(title) = s_opt(&v, "title") else {
                return (400, "Bad Request", json!({ "error": "missing_title" }));
            };
            let criteria: Vec<String> = v
                .get("criteria")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let ws_ov = s_opt(&v, "workspace_path").map(PathBuf::from);
            let overwrite = v.get("overwrite").and_then(Value::as_bool).unwrap_or(false);
            match orch.goal_create_opts(
                slug,
                s_opt(&v, "space_slug")
                    .or_else(|| s_opt(&v, "space"))
                    .unwrap_or("default"),
                title,
                s_opt(&v, "objective").unwrap_or(""),
                criteria,
                ws_ov.as_deref(),
                overwrite,
            ) {
                Ok(goal) => (200, "OK", json!({ "ok": true, "goal": goal })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- D5: Browser Tool & Profiles ----
        ("GET", "/browser/status") => {
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.browser_status(space) {
                Ok(st) => (200, "OK", json!(st)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/browser/profiles") => match orch.browser_profile_list() {
            Ok(profiles) => (200, "OK", json!({ "profiles": profiles })),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("POST", "/browser/profiles") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(space) = s_opt(&v, "space_slug").or_else(|| s_opt(&v, "space")) else {
                return (400, "Bad Request", json!({ "error": "missing_space_slug" }));
            };
            let res = if s_opt(&v, "action").is_some_and(|a| a.eq_ignore_ascii_case("reset")) {
                orch.browser_profile_reset(space)
            } else {
                orch.browser_profile_create(space)
            };
            match res {
                Ok(profile) => (200, "OK", json!({ "ok": true, "profile": profile })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/browser/snapshot") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            // M19: Loopback test override is strictly forbidden on the production HTTP API.
            if v.get("allow_loopback_for_test")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return (
                    400,
                    "Bad Request",
                    json!({ "error": "allow_loopback_for_test_forbidden_on_http_api" }),
                );
            }
            let Some(url) = s_opt(&v, "url") else {
                return (400, "Bad Request", json!({ "error": "missing_url" }));
            };
            match orch.browser_snapshot(BrowserSnapshotRequest {
                space_slug: s_opt(&v, "space_slug")
                    .or_else(|| s_opt(&v, "space"))
                    .unwrap_or("default")
                    .to_string(),
                url: url.to_string(),
                engine: s_opt(&v, "engine").unwrap_or("auto").to_string(),
                allow_loopback_for_test: false,
                session_id: s_opt(&v, "session_id").map(str::to_string),
                bot_slug: s_opt(&v, "bot_slug")
                    .or_else(|| s_opt(&v, "bot"))
                    .map(str::to_string),
            }) {
                Ok(snap) => (200, "OK", json!({ "ok": true, "snapshot": snap })),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::serve_ui_with_listener;
    use jeo_bot_store::random_hex;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;

    fn raw_http(addr: std::net::SocketAddr, req: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        buf
    }

    #[test]
    fn wave45_api_enforces_auth_csrf_origin_no_store_and_zero_secret_echo() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w45-api-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let token = "tok_wave45_test_0123456789abcdef0123456789";
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let home_c = home.clone();
        let stop_c = Arc::clone(&stop);
        let tok_c = token.to_string();
        let handle = std::thread::spawn(move || {
            let _ = serve_ui_with_listener(
                home_c, listener, addr, tok_c, None, true, None, 500, None, stop_c,
            );
        });
        std::thread::sleep(std::time::Duration::from_millis(80));

        // 1. Unauthenticated returns 401
        let r401 = raw_http(
            addr,
            &format!("GET /api/ui/security/posture HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n", addr.port()),
        );
        assert!(r401.starts_with("HTTP/1.1 401"), "got: {r401}");

        // 2. Cookie session exchange
        let auth_body = format!("{{\"token\":\"{token}\"}}");
        let r_auth = raw_http(
            addr,
            &format!(
                "POST /api/ui/auth HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{auth_body}",
                addr.port(),
                auth_body.len()
            ),
        );
        assert!(r_auth.starts_with("HTTP/1.1 200"), "got: {r_auth}");
        let cookie_line = r_auth
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
            .unwrap();
        let cookie = cookie_line
            .split(':')
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim()
            .to_string();
        let auth_json: Value =
            serde_json::from_str(r_auth.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let csrf = auth_json["csrf_token"].as_str().unwrap().to_string();

        // 3. All 13 write routes enforce 403 without CSRF and 403 from foreign Origin
        let post_routes = [
            "/api/ui/approvals/decide",
            "/api/ui/approvals/revoke",
            "/api/ui/safety/screen",
            "/api/ui/safety/clear-taint",
            "/api/ui/credentials/capture",
            "/api/ui/vault/revoke",
            "/api/ui/activity/reset-latch",
            "/api/ui/spaces",
            "/api/ui/spaces/main/update",
            "/api/ui/goals",
            "/api/ui/goals/g1/sync",
            "/api/ui/browser/profiles",
            "/api/ui/browser/snapshot",
        ];
        for route in post_routes {
            let no_csrf = raw_http(
                addr,
                &format!(
                    "POST {route} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                    addr.port()
                ),
            );
            assert!(
                no_csrf.starts_with("HTTP/1.1 403"),
                "route {route} without CSRF returned: {no_csrf}"
            );
            let bad_origin = raw_http(
                addr,
                &format!(
                    "POST {route} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: https://evil.example\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                    addr.port()
                ),
            );
            assert!(
                bad_origin.starts_with("HTTP/1.1 403"),
                "route {route} with foreign origin returned: {bad_origin}"
            );
        }

        // 4. Credential capture returns Cache-Control: no-store, opaque handle, and ZERO secret echo
        let secret = "api_secret_do_not_echo_9911";
        let cap_body = json!({
            "space_slug": "main",
            "kind": "api_key",
            "scope": "openai",
            "secret": secret,
        })
        .to_string();
        let r_cap = raw_http(
            addr,
            &format!(
                "POST /api/ui/credentials/capture HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cap_body}",
                addr.port(),
                cap_body.len()
            ),
        );
        assert!(r_cap.starts_with("HTTP/1.1 200"), "got: {r_cap}");
        assert!(
            r_cap
                .to_ascii_lowercase()
                .contains("cache-control: no-store"),
            "missing Cache-Control: no-store in {r_cap}"
        );
        assert!(!r_cap.contains(secret), "secret echoed in HTTP response!");
        assert!(r_cap.contains("jeo_vault_"));

        // 5. M19: /api/ui/browser/snapshot rejects allow_loopback_for_test: true
        let snap_body = json!({
            "space_slug": "main",
            "url": "http://127.0.0.1:8080/",
            "allow_loopback_for_test": true,
        })
        .to_string();
        let r_snap = raw_http(
            addr,
            &format!(
                "POST /api/ui/browser/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{snap_body}",
                addr.port(),
                snap_body.len()
            ),
        );
        assert!(
            r_snap.starts_with("HTTP/1.1 400")
                && r_snap.contains("allow_loopback_for_test_forbidden_on_http_api"),
            "expected M19 rejection, got: {r_snap}"
        );

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = TcpStream::connect(addr);
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
