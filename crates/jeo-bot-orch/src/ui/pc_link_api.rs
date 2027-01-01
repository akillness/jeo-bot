//! Phase S4-C owner management REST twins for both `/v1/pc-link/*` (Bearer, no Origin,
//! Host checked) and `/api/ui/pc-link/*` (Cookie/Bearer, CSRF on POST, Origin/Host/Sec-Fetch-Site,
//! Owner-only POST):
//! - `POST /pc-link/pair-code`
//! - `GET  /pc-link/devices`
//! - `POST /pc-link/devices/:id/permissions`
//! - `POST /pc-link/devices/:id/jobs`
//! - `POST /pc-link/devices/:id/revoke`

use super::*;
use crate::pc_link::{generate_crockford_pair_code, make_jeobts_pair_uri};
use jeo_bot_policy::{PcPermissions, PAIR_CODE_TTL_SECS};

fn strip_prefix_pair(path: &str) -> Option<&str> {
    path.strip_prefix("/api/ui")
        .or_else(|| path.strip_prefix("/v1"))
}

enum PcLinkAdminRoute<'a> {
    PairCode,
    Devices,
    DevicePermissions(&'a str),
    DeviceJobs(&'a str),
    DeviceRevoke(&'a str),
}

fn match_route(path: &str) -> Option<PcLinkAdminRoute<'_>> {
    let rel = strip_prefix_pair(path)?;
    if rel == "/pc-link/pair-code" {
        return Some(PcLinkAdminRoute::PairCode);
    }
    if rel == "/pc-link/devices" {
        return Some(PcLinkAdminRoute::Devices);
    }
    let rest = rel.strip_prefix("/pc-link/devices/")?;
    let (id, action) = rest.split_once('/')?;
    if id.is_empty() || id.contains('/') {
        return None;
    }
    match action {
        "permissions" => Some(PcLinkAdminRoute::DevicePermissions(id)),
        "jobs" => Some(PcLinkAdminRoute::DeviceJobs(id)),
        "revoke" => Some(PcLinkAdminRoute::DeviceRevoke(id)),
        _ => None,
    }
}

pub(crate) fn is_v1_route(path: &str) -> bool {
    path.starts_with("/v1/") && match_route(path).is_some()
}

pub(super) fn is_get_only_route(path: &str) -> bool {
    matches!(match_route(path), Some(PcLinkAdminRoute::Devices))
}

pub(super) fn is_post_only_route(path: &str) -> bool {
    matches!(
        match_route(path),
        Some(
            PcLinkAdminRoute::PairCode
                | PcLinkAdminRoute::DevicePermissions(_)
                | PcLinkAdminRoute::DeviceJobs(_)
                | PcLinkAdminRoute::DeviceRevoke(_)
        )
    )
}

pub(super) fn is_csrf_post_route(path: &str) -> bool {
    is_post_only_route(path)
}

fn parse_obj(body: &[u8]) -> Option<Value> {
    if body.is_empty() {
        return Some(json!({}));
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
}

type PcLinkResp = (
    u16,
    &'static str,
    Option<(&'static str, &'static str)>,
    Value,
);

fn map_store_err(e: StoreError) -> (u16, &'static str, String) {
    let msg = e.to_string();
    if msg.contains("not_found") {
        (404, "Not Found", msg)
    } else if msg.contains("revoked") {
        (403, "Forbidden", msg)
    } else if msg.contains("queue_full") {
        (429, "Too Many Requests", msg)
    } else if msg.contains("invalid_") {
        (400, "Bad Request", msg)
    } else {
        (500, "Internal Server Error", msg)
    }
}

fn execute_admin(
    home: &BotHome,
    bound_addr: Option<std::net::SocketAddr>,
    method: &str,
    path: &str,
    body: &[u8],
) -> PcLinkResp {
    let Some(route) = match_route(path) else {
        return (404, "Not Found", None, json!({ "error": "not_found" }));
    };
    match route {
        PcLinkAdminRoute::Devices => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return (
                        500,
                        "Internal Server Error",
                        None,
                        json!({ "error": e.to_string() }),
                    );
                }
            };
            let devices: Vec<Value> = db
                .list_pc_devices()
                .unwrap_or_default()
                .into_iter()
                .map(|d| {
                    let perms: Value =
                        serde_json::from_str(&d.permissions_json).unwrap_or_else(|_| json!({}));
                    json!({
                        "device_id": d.device_id,
                        "label": d.label,
                        "os_kind": d.os_kind,
                        "permissions": perms,
                        "shared_folder_hash": d.shared_folder_hash,
                        "state": d.state,
                        "last_seen_at": d.last_seen_at,
                        "created_at": d.created_at
                    })
                })
                .collect();
            let jobs: Vec<Value> = db
                .list_pc_jobs(None, 50)
                .unwrap_or_default()
                .into_iter()
                .map(|j| {
                    let req: Value =
                        serde_json::from_str(&j.request_json).unwrap_or_else(|_| json!({}));
                    let res: Value = j
                        .result_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or(Value::Null);
                    json!({
                        "job_id": j.job_id,
                        "device_id": j.device_id,
                        "subagent_run_id": j.subagent_run_id,
                        "action_kind": j.action_kind,
                        "request": req,
                        "approval_receipt_sha256": j.approval_receipt_sha256,
                        "state": j.state,
                        "result": res,
                        "created_at": j.created_at,
                        "updated_at": j.updated_at
                    })
                })
                .collect();
            let parted_count = db.list_pc_parted_count().unwrap_or(0);
            (
                200,
                "OK",
                None,
                json!({
                    "devices": devices,
                    "jobs": jobs,
                    "parted_count": parted_count
                }),
            )
        }
        PcLinkAdminRoute::PairCode => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let Some(v) = parse_obj(body) else {
                return (400, "Bad Request", None, json!({ "error": "invalid_json" }));
            };
            let label = v
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("companion-pc");
            let ttl_secs = v
                .get("ttl_secs")
                .and_then(Value::as_u64)
                .unwrap_or(PAIR_CODE_TTL_SECS);
            let allow_loopback = v
                .get("allow_loopback")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| bound_addr.is_some_and(|a| a.ip().is_loopback()));
            let default_server = bound_addr
                .filter(|a| a.ip().is_loopback())
                .map(|a| format!("http://127.0.0.1:{}", a.port()));
            let server_url = v
                .get("server_url")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or(default_server);
            let code = match generate_crockford_pair_code() {
                Ok(c) => c,
                Err(e) => {
                    return (
                        500,
                        "Internal Server Error",
                        None,
                        json!({ "error": e.to_string() }),
                    );
                }
            };
            let jeobts_uri = match server_url.as_deref() {
                Some(url) => match make_jeobts_pair_uri(url, &code, allow_loopback) {
                    Ok(u) => Some(u),
                    Err(e) => {
                        return (
                            400,
                            "Bad Request",
                            None,
                            json!({ "error": "invalid_server_url", "detail": e }),
                        );
                    }
                },
                None => None,
            };
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return (
                        500,
                        "Internal Server Error",
                        None,
                        json!({ "error": e.to_string() }),
                    );
                }
            };
            match db.mint_pc_pair_code(label, &code, ttl_secs) {
                Ok(rec) => (
                    200,
                    "OK",
                    None,
                    json!({
                        "pair_code": code,
                        "label": rec.label,
                        "expires_at": rec.expires_at,
                        "max_attempts": rec.max_attempts,
                        "server_url": server_url,
                        "jeobts_uri": jeobts_uri
                    }),
                ),
                Err(e) => {
                    let (st, reason, msg) = map_store_err(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        PcLinkAdminRoute::DevicePermissions(id) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let Some(v) = parse_obj(body) else {
                return (400, "Bad Request", None, json!({ "error": "invalid_json" }));
            };
            let perms_val = v.get("permissions").cloned().unwrap_or_else(|| v.clone());
            let perms = match serde_json::from_value::<PcPermissions>(perms_val) {
                Ok(p) => p,
                Err(e) => {
                    return (
                        400,
                        "Bad Request",
                        None,
                        json!({ "error": "invalid_pc_permissions", "detail": e.to_string() }),
                    );
                }
            };
            let folder_hash = v.get("shared_folder_hash").and_then(Value::as_str);
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return (
                        500,
                        "Internal Server Error",
                        None,
                        json!({ "error": e.to_string() }),
                    );
                }
            };
            match db.update_pc_device_permissions(id, &perms, folder_hash) {
                Ok(d) => (
                    200,
                    "OK",
                    None,
                    json!({
                        "device_id": d.device_id,
                        "permissions": perms,
                        "state": d.state
                    }),
                ),
                Err(e) => {
                    let (st, reason, msg) = map_store_err(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        PcLinkAdminRoute::DeviceJobs(id) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let Some(v) = parse_obj(body) else {
                return (400, "Bad Request", None, json!({ "error": "invalid_json" }));
            };
            let Some(action_kind) = v.get("action_kind").and_then(Value::as_str) else {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "missing_action_kind" }),
                );
            };
            let req_val = v.get("request").cloned().unwrap_or_else(|| json!({}));
            let req_json = serde_json::to_string(&req_val).unwrap_or_else(|_| "{}".into());
            let sub_id = v.get("subagent_run_id").and_then(Value::as_str);
            let receipt = v.get("approval_receipt_sha256").and_then(Value::as_str);
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return (
                        500,
                        "Internal Server Error",
                        None,
                        json!({ "error": e.to_string() }),
                    );
                }
            };
            match db.enqueue_pc_job(id, sub_id, action_kind, &req_json, receipt) {
                Ok(job) => (200, "OK", None, json!({ "job": job })),
                Err(e) => {
                    let (st, reason, msg) = map_store_err(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        PcLinkAdminRoute::DeviceRevoke(id) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return (
                        500,
                        "Internal Server Error",
                        None,
                        json!({ "error": e.to_string() }),
                    );
                }
            };
            match db.revoke_pc_device(id) {
                Ok(d) => (
                    200,
                    "OK",
                    None,
                    json!({
                        "ok": true,
                        "device_id": d.device_id,
                        "state": d.state
                    }),
                ),
                Err(e) => {
                    let (st, reason, msg) = map_store_err(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_ui(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    caller: &hosting::Caller,
    method: &str,
    path: &str,
    body: &[u8],
    server_token: &str,
) -> Option<Result<(), std::io::Error>> {
    let _route = match_route(path)?;
    if method == "POST" && !caller.is_owner() {
        return Some(write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "owner_session_required" }),
            &[],
            Some(server_token),
        ));
    }
    let (status, reason, extra_hdr, payload) =
        execute_admin(home, Some(ui_state.bound_addr), method, path, body);
    let hdrs: Vec<(&str, &str)> = extra_hdr.into_iter().collect();
    Some(write_ui_json_scrub(
        stream,
        status,
        reason,
        &payload,
        &hdrs,
        Some(server_token),
    ))
}

pub(crate) fn handle_v1(
    home: &BotHome,
    stream: &TcpStream,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<(), std::io::Error> {
    let bound = stream.local_addr().ok();
    let (status, reason, extra_hdr, payload) = execute_admin(home, bound, method, path, body);
    crate::write_http_json(stream, status, reason, &payload, extra_hdr)
}
