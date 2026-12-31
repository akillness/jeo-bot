//! Authenticated Wave 5A REST API routes (`/api/ui/*`):
//! - Host/Cell UDS & PeerACL: `GET /api/ui/host/status`, `POST /api/ui/host/acl/issue`, `POST /api/ui/host/acl/revoke`
//! - Backup / DB / Telemetry: `GET /api/ui/backup/status`, `POST /api/ui/backup/create`, `POST /api/ui/backup/verify`, `GET /api/ui/telemetry/export`
//! - Self-Update: `GET /api/ui/self-update/status`, `POST /api/ui/self-update/check`
//! - Artifact Builder: `GET/POST /api/ui/artifacts`, `GET /api/ui/artifacts/:id`,
//!   `GET /api/ui/artifacts/:id/versions`, `POST /api/ui/artifacts/:id/update`,
//!   `POST /api/ui/artifacts/:id/rollback`, `POST /api/ui/artifacts/:id/delete`
//! - Your files vault: `GET /api/ui/files`, `POST /api/ui/files/put`,
//!   `GET /api/ui/files/download`, `POST /api/ui/files/delete`

use crate::uds_host::{
    default_host_uds_path, issue_peer_token_for_bot, list_peer_tokens,
    resolve_peer_capture_request, revoke_peer_token,
};
use jeo_bot_bots::{ArtifactCreateRequest, BotOrchestrator, SelfUpdateRequest};
use jeo_bot_policy::{
    base64_decode, sanitize_download_filename, CONNECTOR_PEER_METHODS, READONLY_PEER_METHODS,
    UDS_DEFAULT_TTL_SECS, UDS_MAX_CONCURRENT_PEERS, UDS_MAX_FRAME_BYTES, WORKER_PEER_METHODS,
};
use jeo_bot_store::{db_encryption_status, BotHome};
use jeo_bot_types::{ArtifactFormat, PeerRole};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

pub const MAX_ARTIFACT_UI_BODY_BYTES: usize = 768 * 1024;
pub const MAX_FILE_UPLOAD_UI_BODY_BYTES: usize = 14 * 1024 * 1024;

pub(crate) enum Wave5aOutcome {
    Json(u16, &'static str, Value),
    Download {
        status: u16,
        reason: &'static str,
        content_type: String,
        filename: String,
        bytes: Vec<u8>,
    },
}

fn strip_prefix(path: &str) -> Option<&str> {
    path.strip_prefix("/api/ui")
}

fn parse_artifact_route(rest: &str) -> Option<(&str, &str)> {
    let after = rest.strip_prefix("/artifacts/")?;
    if after.is_empty() {
        return None;
    }
    if let Some((id, sub)) = after.split_once('/') {
        if id.is_empty() || sub.contains('/') {
            return None;
        }
        Some((id, sub))
    } else {
        Some((after, ""))
    }
}

pub(crate) fn is_wave5a_route(path: &str) -> bool {
    let Some(rest) = strip_prefix(path) else {
        return false;
    };
    parse_artifact_route(rest).is_some()
        || matches!(
            rest,
            "/host/status"
                | "/host/acl/issue"
                | "/host/acl/revoke"
                | "/host/captures/resolve"
                | "/backup/status"
                | "/backup/create"
                | "/backup/verify"
                | "/telemetry/export"
                | "/self-update/status"
                | "/self-update/check"
                | "/artifacts"
                | "/files"
                | "/files/put"
                | "/files/download"
                | "/files/delete"
        )
}

pub(crate) fn is_wave5a_post_route(path: &str) -> bool {
    let Some(rest) = strip_prefix(path) else {
        return false;
    };
    if let Some((_, sub)) = parse_artifact_route(rest) {
        return matches!(sub, "update" | "rollback" | "delete");
    }
    matches!(
        rest,
        "/host/acl/issue"
            | "/host/acl/revoke"
            | "/host/captures/resolve"
            | "/backup/create"
            | "/backup/verify"
            | "/self-update/check"
            | "/artifacts"
            | "/files/put"
            | "/files/delete"
    )
}

pub(crate) fn is_wave5a_post_only_route(path: &str) -> bool {
    let Some(rest) = strip_prefix(path) else {
        return false;
    };
    if let Some((_, sub)) = parse_artifact_route(rest) {
        return matches!(sub, "update" | "rollback" | "delete");
    }
    matches!(
        rest,
        "/host/acl/issue"
            | "/host/acl/revoke"
            | "/host/captures/resolve"
            | "/backup/create"
            | "/backup/verify"
            | "/self-update/check"
            | "/files/put"
            | "/files/delete"
    )
}

pub(crate) fn is_wave5a_no_store_route(path: &str) -> bool {
    matches!(
        strip_prefix(path),
        Some("/host/acl/issue" | "/files/download" | "/backup/create")
    )
}

pub(crate) fn max_body_bytes_for_wave5a(path: &str) -> Option<usize> {
    let rest = strip_prefix(path)?;
    if rest == "/files/put" {
        return Some(MAX_FILE_UPLOAD_UI_BODY_BYTES);
    }
    if rest == "/artifacts" || parse_artifact_route(rest).is_some() {
        return Some(MAX_ARTIFACT_UI_BODY_BYTES);
    }
    None
}

fn parse_json(body: &[u8]) -> Result<Value, Wave5aOutcome> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| {
            Wave5aOutcome::Json(400, "Bad Request", json!({ "error": "invalid_json_body" }))
        })
}

fn s_opt<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn handle_wave5a_request(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
) -> Wave5aOutcome {
    let Some(rest) = strip_prefix(path) else {
        return Wave5aOutcome::Json(404, "Not Found", json!({ "error": "not_found" }));
    };
    let orch = BotOrchestrator::new(home.clone());

    if let Some((art_id, sub)) = parse_artifact_route(rest) {
        return match (method, sub) {
            ("GET", "") => {
                let ver = query.get("version").and_then(|v| v.parse::<u32>().ok());
                match orch.artifact_show(art_id, ver) {
                    Ok(Some(detail)) => Wave5aOutcome::Json(200, "OK", json!(detail)),
                    Ok(None) => Wave5aOutcome::Json(
                        404,
                        "Not Found",
                        json!({ "error": "artifact_not_found" }),
                    ),
                    Err(e) => {
                        Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                    }
                }
            }
            ("GET", "versions") => match orch.artifact_versions(art_id) {
                Ok(vers) => Wave5aOutcome::Json(200, "OK", json!({ "versions": vers })),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            },
            ("POST", "update") => {
                let v = match parse_json(body) {
                    Ok(x) => x,
                    Err(r) => return r,
                };
                let Some(content) = v.get("content").and_then(Value::as_str) else {
                    return Wave5aOutcome::Json(
                        400,
                        "Bad Request",
                        json!({ "error": "missing_content" }),
                    );
                };
                match orch.artifact_update(
                    art_id,
                    s_opt(&v, "title"),
                    s_opt(&v, "language"),
                    content,
                    s_opt(&v, "note"),
                    "owner_ui",
                ) {
                    Ok(Some(detail)) => Wave5aOutcome::Json(200, "OK", json!(detail)),
                    Ok(None) => Wave5aOutcome::Json(
                        404,
                        "Not Found",
                        json!({ "error": "artifact_not_found" }),
                    ),
                    Err(e) => {
                        Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                    }
                }
            }
            ("POST", "rollback") => {
                let v = match parse_json(body) {
                    Ok(x) => x,
                    Err(r) => return r,
                };
                // L-3: Use u32::try_from so overflowing values like 4294967297 return 400.
                let Some(raw_ver) = v.get("version").and_then(Value::as_u64) else {
                    return Wave5aOutcome::Json(
                        400,
                        "Bad Request",
                        json!({ "error": "missing_version" }),
                    );
                };
                let Ok(target_ver) = u32::try_from(raw_ver) else {
                    return Wave5aOutcome::Json(
                        400,
                        "Bad Request",
                        json!({ "error": "invalid_version" }),
                    );
                };
                if target_ver == 0 {
                    return Wave5aOutcome::Json(
                        400,
                        "Bad Request",
                        json!({ "error": "invalid_version" }),
                    );
                }
                match orch.artifact_rollback(art_id, target_ver, "owner_ui") {
                    Ok(Some(detail)) => Wave5aOutcome::Json(200, "OK", json!(detail)),
                    Ok(None) => Wave5aOutcome::Json(
                        404,
                        "Not Found",
                        json!({ "error": "artifact_or_version_not_found" }),
                    ),
                    Err(e) => {
                        Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                    }
                }
            }
            ("POST", "delete") => match orch.artifact_rm(art_id) {
                Ok(deleted) => Wave5aOutcome::Json(200, "OK", json!({ "deleted": deleted })),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            },
            _ => Wave5aOutcome::Json(
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            ),
        };
    }

    match (method, rest) {
        ("GET", "/host/status") => {
            let uds_path = default_host_uds_path(home);
            let sock_exists = fs::symlink_metadata(&uds_path).is_ok();
            let tokens = list_peer_tokens(home, true).unwrap_or_default();
            let capture_requests = home
                .open_db()
                .and_then(|db| db.list_pending_peer_capture_requests())
                .unwrap_or_default();
            Wave5aOutcome::Json(
                200,
                "OK",
                json!({
                    "uds_path": uds_path.to_string_lossy(),
                    "socket_exists": sock_exists,
                    "max_frame_bytes": UDS_MAX_FRAME_BYTES,
                    "max_concurrent_peers": UDS_MAX_CONCURRENT_PEERS,
                    "default_ttl_secs": UDS_DEFAULT_TTL_SECS,
                    "peer_acl": {
                        "readonly": READONLY_PEER_METHODS,
                        "worker": WORKER_PEER_METHODS,
                        "connector": CONNECTOR_PEER_METHODS,
                    },
                    "tokens": tokens,
                    "capture_requests": capture_requests,
                }),
            )
        }
        ("POST", "/host/acl/issue") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let role = match s_opt(&v, "role").map(PeerRole::from_str).transpose() {
                Ok(r) => r.unwrap_or(PeerRole::Readonly),
                Err(e) => return Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e })),
            };
            let scope = s_opt(&v, "scope").unwrap_or("default");
            let space = s_opt(&v, "space_slug").unwrap_or("main");
            let bot_slug = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot"));
            let label = s_opt(&v, "label").unwrap_or("ui_issued");
            let ttl = v
                .get("ttl_secs")
                .and_then(Value::as_u64)
                .unwrap_or(UDS_DEFAULT_TTL_SECS);
            match issue_peer_token_for_bot(home, role, scope, space, bot_slug, label, ttl) {
                Ok((raw_token, summary)) => Wave5aOutcome::Json(
                    200,
                    "OK",
                    json!({ "token_once": raw_token, "summary": summary }),
                ),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("POST", "/host/acl/revoke") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return Wave5aOutcome::Json(400, "Bad Request", json!({ "error": "missing_id" }));
            };
            match revoke_peer_token(home, id) {
                Ok(revoked) => Wave5aOutcome::Json(200, "OK", json!({ "revoked": revoked })),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("POST", "/host/captures/resolve") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return Wave5aOutcome::Json(400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let status = s_opt(&v, "status").unwrap_or("resolved");
            if !matches!(status, "resolved" | "dismissed") {
                return Wave5aOutcome::Json(
                    400,
                    "Bad Request",
                    json!({ "error": "invalid_status" }),
                );
            }
            match resolve_peer_capture_request(home, id, status) {
                Ok(true) => Wave5aOutcome::Json(
                    200,
                    "OK",
                    json!({ "ok": true, "id": id, "status": status, "resolved": true }),
                ),
                Ok(false) => Wave5aOutcome::Json(
                    404,
                    "Not Found",
                    json!({ "error": "capture_request_not_found" }),
                ),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("GET", "/backup/status") => {
            let db_st = db_encryption_status(home);
            let tel_st = orch.telemetry_status().ok();
            let backups_dir = home.root.join("backups");
            let mut files = Vec::new();
            if backups_dir.is_dir() {
                if let Ok(rd) = fs::read_dir(&backups_dir) {
                    for e in rd.flatten() {
                        if let Ok(m) = fs::symlink_metadata(e.path()) {
                            if m.is_file() && !m.file_type().is_symlink() {
                                files.push(json!({
                                    "name": e.file_name().to_string_lossy(),
                                    "size_bytes": m.len(),
                                }));
                            }
                        }
                    }
                }
            }
            Wave5aOutcome::Json(
                200,
                "OK",
                json!({
                    "db_encryption": db_st,
                    "telemetry": tel_st,
                    "backups": files,
                }),
            )
        }
        ("POST", "/backup/create") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let encrypt = v.get("encrypt").and_then(Value::as_bool).unwrap_or(false);
            let pass_env = s_opt(&v, "passphrase_env");
            let pass_val = match (encrypt, pass_env) {
                (true, Some(var)) => match std::env::var(var) {
                    Ok(p) if !p.trim().is_empty() => Some(p),
                    _ => {
                        return Wave5aOutcome::Json(
                            400,
                            "Bad Request",
                            json!({ "error": "passphrase_env_unset" }),
                        );
                    }
                },
                (true, None) => {
                    return Wave5aOutcome::Json(
                        400,
                        "Bad Request",
                        json!({ "error": "encrypt_requires_passphrase_env" }),
                    );
                }
                (false, _) => None,
            };
            let ext = if encrypt { "jeobkp.enc" } else { "jeobkp" };
            let suffix = jeo_bot_store::random_hex(4).unwrap_or_else(|_| "00000000".into());
            let name = format!(
                "backup-{}-{suffix}.{ext}",
                chrono::Utc::now().format("%Y%m%dT%H%M%SZ")
            );
            let out_path = home.root.join("backups").join(&name);
            // L-2: Random hex suffix + exclusive create_new(true) so same-second backups never overwrite.
            match orch.backup_create_with_options(&out_path, encrypt, pass_val.as_deref(), true) {
                Ok(manifest) => Wave5aOutcome::Json(
                    200,
                    "OK",
                    json!({ "name": name, "path": out_path.to_string_lossy(), "manifest": manifest }),
                ),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("POST", "/backup/verify") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(name) = s_opt(&v, "name") else {
                return Wave5aOutcome::Json(400, "Bad Request", json!({ "error": "missing_name" }));
            };
            if name.contains('/') || name.contains('\\') || name.contains("..") {
                return Wave5aOutcome::Json(
                    400,
                    "Bad Request",
                    json!({ "error": "invalid_backup_name" }),
                );
            }
            let target = home.root.join("backups").join(name);
            let pass_val = s_opt(&v, "passphrase_env").and_then(|var| std::env::var(var).ok());
            match orch.backup_verify(&target, pass_val.as_deref()) {
                Ok(report) => Wave5aOutcome::Json(200, "OK", json!(report)),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("GET", "/telemetry/export") => {
            let fmt = query
                .get("format")
                .map(String::as_str)
                .unwrap_or("otel-json");
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            match orch.telemetry_export(fmt, limit) {
                Ok(exported) => {
                    Wave5aOutcome::Json(200, "OK", json!({ "format": fmt, "content": exported }))
                }
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("GET", "/self-update/status") => {
            let st = orch.self_update_status(None, env!("CARGO_PKG_VERSION"));
            Wave5aOutcome::Json(200, "OK", json!(st))
        }
        ("POST", "/self-update/check") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(manifest_url) = s_opt(&v, "manifest_url") else {
                return Wave5aOutcome::Json(
                    400,
                    "Bad Request",
                    json!({ "error": "missing_manifest_url" }),
                );
            };
            let Some(pubkey_hex) = s_opt(&v, "pubkey_hex") else {
                return Wave5aOutcome::Json(
                    400,
                    "Bad Request",
                    json!({ "error": "missing_pubkey_hex" }),
                );
            };
            let target_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("jeo-bot"));
            let req = SelfUpdateRequest {
                manifest_url,
                pubkey_hex,
                target_bin: &target_bin,
                target_triple: s_opt(&v, "target"),
                current_version: env!("CARGO_PKG_VERSION"),
                allow_downgrade: v
                    .get("allow_downgrade")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                allow_loopback_http: v
                    .get("allow_loopback_http")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            match orch.self_update_check(&req) {
                Ok((st, manifest)) => {
                    Wave5aOutcome::Json(200, "OK", json!({ "status": st, "manifest": manifest }))
                }
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("GET", "/artifacts") => {
            let space = query.get("space").map(String::as_str);
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100);
            match orch.artifact_list(space, limit) {
                Ok(list) => Wave5aOutcome::Json(200, "OK", json!({ "artifacts": list })),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("POST", "/artifacts") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let space = s_opt(&v, "space_slug").unwrap_or("main");
            let Some(title) = s_opt(&v, "title") else {
                return Wave5aOutcome::Json(
                    400,
                    "Bad Request",
                    json!({ "error": "missing_title" }),
                );
            };
            let format = match s_opt(&v, "format")
                .map(ArtifactFormat::from_str)
                .transpose()
            {
                Ok(f) => f.unwrap_or(ArtifactFormat::Markdown),
                Err(e) => return Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e })),
            };
            let content = v.get("content").and_then(Value::as_str).unwrap_or("");
            match orch.artifact_create(ArtifactCreateRequest {
                space_slug: space,
                bot_slug: s_opt(&v, "bot_slug"),
                title,
                format,
                language: s_opt(&v, "language"),
                content,
                note: s_opt(&v, "note"),
                actor: "owner_ui",
            }) {
                Ok(detail) => Wave5aOutcome::Json(200, "OK", json!(detail)),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("GET", "/files") => {
            let space = query.get("space").map(String::as_str).unwrap_or("main");
            match orch.space_files_list(space) {
                Ok(files) => {
                    Wave5aOutcome::Json(200, "OK", json!({ "space_slug": space, "files": files }))
                }
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("POST", "/files/put") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let space = s_opt(&v, "space_slug").unwrap_or("main");
            let Some(rel_path) = s_opt(&v, "path") else {
                return Wave5aOutcome::Json(400, "Bad Request", json!({ "error": "missing_path" }));
            };
            let bytes = if let Some(b64) = v.get("content_base64").and_then(Value::as_str) {
                match base64_decode(b64.trim()) {
                    Some(raw) => raw,
                    None => {
                        return Wave5aOutcome::Json(
                            400,
                            "Bad Request",
                            json!({ "error": "invalid_base64" }),
                        );
                    }
                }
            } else if let Some(txt) = v.get("content").and_then(Value::as_str) {
                txt.as_bytes().to_vec()
            } else {
                return Wave5aOutcome::Json(
                    400,
                    "Bad Request",
                    json!({ "error": "missing_content" }),
                );
            };
            match orch.space_file_put(space, rel_path, &bytes, s_opt(&v, "mime_type")) {
                Ok(rec) => Wave5aOutcome::Json(200, "OK", json!({ "file": rec })),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("GET", "/files/download") => {
            let space = query.get("space").map(String::as_str).unwrap_or("main");
            let rel_path = query.get("path").map(String::as_str).unwrap_or("");
            match orch.space_file_get(space, rel_path) {
                Ok((rec, bytes)) => {
                    let filename = sanitize_download_filename(&rec.rel_path);
                    Wave5aOutcome::Download {
                        status: 200,
                        reason: "OK",
                        content_type: rec.mime_type,
                        filename,
                        bytes,
                    }
                }
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        ("POST", "/files/delete") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let space = s_opt(&v, "space_slug").unwrap_or("main");
            let Some(rel_path) = s_opt(&v, "path") else {
                return Wave5aOutcome::Json(400, "Bad Request", json!({ "error": "missing_path" }));
            };
            match orch.space_file_rm(space, rel_path) {
                Ok(deleted) => Wave5aOutcome::Json(200, "OK", json!({ "deleted": deleted })),
                Err(e) => {
                    Wave5aOutcome::Json(400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        _ if is_wave5a_route(path) => Wave5aOutcome::Json(
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
        _ => Wave5aOutcome::Json(404, "Not Found", json!({ "error": "not_found" })),
    }
}
