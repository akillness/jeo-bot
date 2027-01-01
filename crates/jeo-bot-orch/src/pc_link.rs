//! Phase S4-C remote PC companion pull-only device protocol (`/api/pc-link/*`).
//!
//! Security contract:
//! - Runs AFTER `Origin` (`403 browser_origin_forbidden`) and `Host` (`403 invalid_host`)
//!   checks, and BEFORE owner Bearer token auth.
//! - Zero inbound ports required on the companion PC (device initiates all HTTP calls).
//! - Constant-time device Bearer token verification on every route except `/pair`.
//! - Strict `#[serde(deny_unknown_fields)]` `PcPermissions` on `/pair` (rejects `""`,
//!   missing fields, and unknown fields fail-closed).
//! - `GET` or any non-`POST` method returns `405 Method Not Allowed` with `Allow: POST`.
//! - Body capped at 64 KiB; poll long-hold clamped to `POLL_HOLD_MAX_SECS` (25s).

use crate::{
    parse_content_length, read_exact_body_with_deadline, write_http_json_and_close, ActiveConnGuard,
};
use jeo_bot_policy::{
    clamp_poll_hold_secs, normalize_crockford_pair_code, validate_companion_server_url, PcJobState,
    PcPermissions, CROCKFORD_BASE32_ALPHABET, MAX_COMPANION_URL_LEN,
};
use jeo_bot_store::{random_hex, BotHome, StoreError};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::BufReader;
use std::net::TcpStream;
use std::thread;
use std::time::{Duration, Instant};

pub const MAX_PC_LINK_BODY_BYTES: usize = 64 * 1024;

pub(crate) fn is_device_route(path: &str) -> bool {
    matches!(
        path,
        "/api/pc-link/pair"
            | "/api/pc-link/ready"
            | "/api/pc-link/poll"
            | "/api/pc-link/result"
            | "/api/pc-link/heartbeat"
            | "/api/pc-link/leave"
    )
}

/// Generate a CSPRNG 8-character Crockford base32 pairing code.
pub fn generate_crockford_pair_code() -> Result<String, StoreError> {
    let hex = random_hex(8)?;
    let alphabet = CROCKFORD_BASE32_ALPHABET.as_bytes();
    let mut out = String::with_capacity(8);
    let raw = hex.as_bytes();
    for i in 0..8 {
        let hi = (raw[i * 2] as char).to_digit(16).unwrap_or(0) as u8;
        let lo = (raw[i * 2 + 1] as char).to_digit(16).unwrap_or(0) as u8;
        let byte = (hi << 4) | lo;
        out.push(alphabet[(byte as usize) % alphabet.len()] as char);
    }
    Ok(out)
}

fn percent_encode_uri_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() * 2);
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn make_jeobts_pair_uri(
    server_url: &str,
    pair_code: &str,
    allow_loopback: bool,
) -> Result<String, String> {
    let validated = validate_companion_server_url(server_url, allow_loopback)?;
    let norm_code = normalize_crockford_pair_code(pair_code)
        .ok_or_else(|| "invalid Crockford pairing code".to_string())?;
    let uri = format!(
        "jeobts://pair?server={}&code={}",
        percent_encode_uri_component(&validated.normalized_url),
        norm_code
    );
    if validated.normalized_url.len() > MAX_COMPANION_URL_LEN as usize {
        return Err("companion server URL too long".to_string());
    }
    Ok(uri)
}

fn extract_device_bearer(headers: &BTreeMap<String, String>) -> Option<&str> {
    let raw = headers.get("authorization")?.trim();
    let tok = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?;
    let tok = tok.trim();
    if tok.is_empty() {
        None
    } else {
        Some(tok)
    }
}

fn map_store_error_status(err: &StoreError) -> (u16, &'static str, String) {
    let msg = err.to_string();
    if msg.contains("pair_code_locked") {
        (429, "Too Many Requests", "pair_code_locked".into())
    } else if msg.contains("pair_code_expired") {
        (401, "Unauthorized", "pair_code_expired".into())
    } else if msg.contains("pair_code_invalid") || msg.contains("invalid_pair_code_format") {
        (401, "Unauthorized", "pair_code_invalid".into())
    } else if msg.contains("device_revoked") {
        (403, "Forbidden", "device_revoked".into())
    } else if msg.contains("job_device_mismatch") {
        (403, "Forbidden", "job_device_mismatch".into())
    } else if msg.contains("oob_approval_receipt_missing") {
        (403, "Forbidden", "oob_approval_receipt_missing".into())
    } else if msg.contains("oob_approval_receipt_mismatch") {
        (403, "Forbidden", "oob_approval_receipt_mismatch".into())
    } else if msg.contains("job_not_found") || msg.contains("device_not_found") {
        (404, "Not Found", msg)
    } else if msg.contains("device_job_queue_full") {
        (429, "Too Many Requests", "device_job_queue_full".into())
    } else if msg.contains("invalid_") || msg.contains("job_cas_conflict") {
        (400, "Bad Request", msg)
    } else {
        (500, "Internal Server Error", msg)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_device_request<R: std::io::Read>(
    home: &BotHome,
    stream: &TcpStream,
    reader: &mut BufReader<R>,
    deadline: Instant,
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
    _conn_guard: &mut ActiveConnGuard,
) -> Result<(), std::io::Error> {
    if method != "POST" {
        return write_http_json_and_close(
            stream,
            405,
            "Method Not Allowed",
            &json!({ "error": "method_not_allowed" }),
            Some(("Allow", "POST")),
            false,
        );
    }

    let content_len = match parse_content_length(headers) {
        Ok(n) => n,
        Err(()) => {
            return write_http_json_and_close(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_content_length" }),
                None,
                false,
            );
        }
    };
    if content_len > MAX_PC_LINK_BODY_BYTES {
        return write_http_json_and_close(
            stream,
            413,
            "Payload Too Large",
            &json!({ "error": "pc_link_body_too_large" }),
            None,
            false,
        );
    }

    let body = read_exact_body_with_deadline(reader, content_len, deadline)?;
    let payload: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice::<Value>(&body) {
            Ok(v) if v.is_object() => v,
            _ => {
                return write_http_json_and_close(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_json" }),
                    None,
                    false,
                );
            }
        }
    };

    if path == "/api/pc-link/pair" {
        let Some(code) = payload.get("code").and_then(Value::as_str) else {
            return write_http_json_and_close(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "missing_pair_code" }),
                None,
                false,
            );
        };
        let perms = match payload.get("permissions") {
            Some(pv) => match serde_json::from_value::<PcPermissions>(pv.clone()) {
                Ok(p) => p,
                Err(e) => {
                    return write_http_json_and_close(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_pc_permissions", "detail": e.to_string() }),
                        None,
                        false,
                    );
                }
            },
            None => PcPermissions::safe_default(),
        };
        let label = payload
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or("companion-pc");
        let os_kind = payload
            .get("os_kind")
            .and_then(Value::as_str)
            .unwrap_or("other");
        let requested_device_id = payload.get("device_id").and_then(Value::as_str);
        let prev_token = payload.get("prev_token").and_then(Value::as_str);
        let shared_folder_hash = payload.get("shared_folder_hash").and_then(Value::as_str);
        let new_token = match random_hex(24) {
            Ok(t) => format!("jbp_{t}"),
            Err(e) => {
                return write_http_json_and_close(
                    stream,
                    500,
                    "Internal Server Error",
                    &json!({ "error": e.to_string() }),
                    None,
                    false,
                );
            }
        };
        let db = match home.open_db() {
            Ok(db) => db,
            Err(e) => {
                return write_http_json_and_close(
                    stream,
                    500,
                    "Internal Server Error",
                    &json!({ "error": e.to_string() }),
                    None,
                    false,
                );
            }
        };
        return match db.consume_pc_pair_code_and_pair_device(
            code,
            requested_device_id,
            prev_token,
            label,
            os_kind,
            &new_token,
            &perms,
            shared_folder_hash,
        ) {
            Ok(outcome) => write_http_json_and_close(
                stream,
                200,
                "OK",
                &json!({
                    "device_id": outcome.device.device_id,
                    "device_token": new_token,
                    "state": outcome.device.state,
                    "label": outcome.device.label,
                    "os_kind": outcome.device.os_kind,
                    "permissions": perms,
                    "reconnected_from_parted": outcome.reconnected_from_parted
                }),
                None,
                false,
            ),
            Err(e) => {
                let (st, reason, code_str) = map_store_error_status(&e);
                write_http_json_and_close(
                    stream,
                    st,
                    reason,
                    &json!({ "error": code_str }),
                    None,
                    false,
                )
            }
        };
    }

    // All remaining /api/pc-link/* routes require valid non-revoked device Bearer token.
    let Some(tok) = extract_device_bearer(headers) else {
        return write_http_json_and_close(
            stream,
            401,
            "Unauthorized",
            &json!({ "error": "missing_device_token" }),
            None,
            false,
        );
    };
    let device = {
        let db = match home.open_db() {
            Ok(db) => db,
            Err(e) => {
                return write_http_json_and_close(
                    stream,
                    500,
                    "Internal Server Error",
                    &json!({ "error": e.to_string() }),
                    None,
                    false,
                );
            }
        };
        match db.verify_pc_device_token(tok) {
            Ok(Some(dev)) => dev,
            Ok(None) => {
                return write_http_json_and_close(
                    stream,
                    401,
                    "Unauthorized",
                    &json!({ "error": "invalid_device_token" }),
                    None,
                    false,
                );
            }
            Err(e) => {
                return write_http_json_and_close(
                    stream,
                    500,
                    "Internal Server Error",
                    &json!({ "error": e.to_string() }),
                    None,
                    false,
                );
            }
        }
    };

    match path {
        "/api/pc-link/ready" | "/api/pc-link/heartbeat" => {
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return write_http_json_and_close(
                        stream,
                        500,
                        "Internal Server Error",
                        &json!({ "error": e.to_string() }),
                        None,
                        false,
                    );
                }
            };
            match db.heartbeat_pc_device(&device.device_id) {
                Ok(updated) => {
                    let pending = db
                        .list_pc_jobs(Some(&device.device_id), 100)
                        .map(|jobs| jobs.iter().filter(|j| j.state == "queued").count())
                        .unwrap_or(0);
                    let perms: Value = serde_json::from_str(&updated.permissions_json)
                        .unwrap_or_else(|_| json!({}));
                    write_http_json_and_close(
                        stream,
                        200,
                        "OK",
                        &json!({
                            "ok": true,
                            "device_id": updated.device_id,
                            "state": updated.state,
                            "pending_jobs": pending,
                            "permissions": perms,
                            "last_seen_at": updated.last_seen_at
                        }),
                        None,
                        false,
                    )
                }
                Err(e) => {
                    let (st, reason, msg) = map_store_error_status(&e);
                    write_http_json_and_close(
                        stream,
                        st,
                        reason,
                        &json!({ "error": msg }),
                        None,
                        false,
                    )
                }
            }
        }
        "/api/pc-link/poll" => {
            let requested_hold = payload
                .get("hold_secs")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let hold_secs = clamp_poll_hold_secs(requested_hold);
            let poll_deadline = Instant::now() + Duration::from_secs(hold_secs);
            loop {
                let db = match home.open_db() {
                    Ok(db) => db,
                    Err(e) => {
                        return write_http_json_and_close(
                            stream,
                            500,
                            "Internal Server Error",
                            &json!({ "error": e.to_string() }),
                            None,
                            false,
                        );
                    }
                };
                // Fail closed if revoked mid-poll.
                match db.get_pc_device(&device.device_id) {
                    Ok(Some(d)) if d.state != "revoked" => {}
                    _ => {
                        return write_http_json_and_close(
                            stream,
                            403,
                            "Forbidden",
                            &json!({ "error": "device_revoked" }),
                            None,
                            false,
                        );
                    }
                }
                let _ = db.heartbeat_pc_device(&device.device_id);
                match db.lease_next_pc_job(&device.device_id) {
                    Ok(Some(job)) => {
                        let req_val: Value =
                            serde_json::from_str(&job.request_json).unwrap_or_else(|_| json!({}));
                        return write_http_json_and_close(
                            stream,
                            200,
                            "OK",
                            &json!({
                                "job": {
                                    "job_id": job.job_id,
                                    "device_id": job.device_id,
                                    "subagent_run_id": job.subagent_run_id,
                                    "action_kind": job.action_kind,
                                    "request": req_val,
                                    "approval_receipt_sha256": job.approval_receipt_sha256,
                                    "state": job.state,
                                    "created_at": job.created_at
                                }
                            }),
                            None,
                            false,
                        );
                    }
                    Ok(None) => {}
                    Err(e) => {
                        let (st, reason, msg) = map_store_error_status(&e);
                        return write_http_json_and_close(
                            stream,
                            st,
                            reason,
                            &json!({ "error": msg }),
                            None,
                            false,
                        );
                    }
                }
                drop(db);
                if Instant::now() >= poll_deadline {
                    return write_http_json_and_close(
                        stream,
                        200,
                        "OK",
                        &json!({ "job": Value::Null, "hold_secs": hold_secs }),
                        None,
                        false,
                    );
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
        "/api/pc-link/result" => {
            let Some(job_id) = payload.get("job_id").and_then(Value::as_str) else {
                return write_http_json_and_close(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "missing_job_id" }),
                    None,
                    false,
                );
            };
            let state_raw = payload
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("done");
            let target_state = match state_raw {
                "done" => PcJobState::Done,
                "failed" => PcJobState::Failed,
                "cancelled" => PcJobState::Cancelled,
                _ => {
                    return write_http_json_and_close(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_job_result_state" }),
                        None,
                        false,
                    );
                }
            };
            let result_val = payload.get("result").cloned().unwrap_or_else(|| json!({}));
            let result_json = serde_json::to_string(&result_val).unwrap_or_else(|_| "{}".into());
            let receipt = payload
                .get("approval_receipt_sha256")
                .and_then(Value::as_str);
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return write_http_json_and_close(
                        stream,
                        500,
                        "Internal Server Error",
                        &json!({ "error": e.to_string() }),
                        None,
                        false,
                    );
                }
            };
            match db.complete_pc_job(
                &device.device_id,
                job_id,
                target_state,
                &result_json,
                receipt,
            ) {
                Ok(job) => {
                    let stored_res: Value = job
                        .result_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or(Value::Null);
                    write_http_json_and_close(
                        stream,
                        200,
                        "OK",
                        &json!({
                            "ok": true,
                            "job_id": job.job_id,
                            "device_id": job.device_id,
                            "state": job.state,
                            "result": stored_res,
                            "updated_at": job.updated_at
                        }),
                        None,
                        false,
                    )
                }
                Err(e) => {
                    let (st, reason, msg) = map_store_error_status(&e);
                    write_http_json_and_close(
                        stream,
                        st,
                        reason,
                        &json!({ "error": msg }),
                        None,
                        false,
                    )
                }
            }
        }
        "/api/pc-link/leave" => {
            let db = match home.open_db() {
                Ok(db) => db,
                Err(e) => {
                    return write_http_json_and_close(
                        stream,
                        500,
                        "Internal Server Error",
                        &json!({ "error": e.to_string() }),
                        None,
                        false,
                    );
                }
            };
            match db.leave_pc_device(&device.device_id) {
                Ok(left) => write_http_json_and_close(
                    stream,
                    200,
                    "OK",
                    &json!({
                        "ok": left,
                        "device_id": device.device_id,
                        "parted_recorded": left
                    }),
                    None,
                    false,
                ),
                Err(e) => {
                    let (st, reason, msg) = map_store_error_status(&e);
                    write_http_json_and_close(
                        stream,
                        st,
                        reason,
                        &json!({ "error": msg }),
                        None,
                        false,
                    )
                }
            }
        }
        _ => write_http_json_and_close(
            stream,
            404,
            "Not Found",
            &json!({ "error": "not_found" }),
            None,
            false,
        ),
    }
}
