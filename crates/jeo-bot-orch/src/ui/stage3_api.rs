//! Stage 3 Web UI REST routes for Plugin Ecosystem v2 (`jeo-bot-plugins`) and
//! Cross-OS Sandbox (`macOS Seatbelt` / `Linux bwrap` / `WindowsGuard`).
//! All mutating routes enforce POST + Auth + CSRF + Origin + Host + Owner (`GET` -> `405`).

use super::*;
use crate::sandbox::{detect_sandbox_status, run_sandbox_self_check};
use jeo_bot_plugins::{PluginError, PluginManager};
use jeo_bot_policy::SandboxPolicyMode;
use std::path::Path;
use std::str::FromStr;

pub(super) fn is_csrf_post_route(path: &str) -> bool {
    is_post_only_route(path)
}

pub(super) fn is_post_only_route(path: &str) -> bool {
    matches!(
        path,
        "/api/ui/plugins/install"
            | "/api/ui/plugins/verify"
            | "/api/ui/plugins/enable"
            | "/api/ui/plugins/disable"
            | "/api/ui/plugins/rm"
            | "/api/ui/sandbox/mode"
            | "/api/ui/sandbox/check"
    )
}

pub(super) fn is_get_only_route(path: &str) -> bool {
    matches!(path, "/api/ui/plugins" | "/api/ui/sandbox/status")
}

fn parse_obj(body: &[u8]) -> Option<Value> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
}

fn require_owner(
    stream: &UiStream,
    caller: &hosting::Caller,
    server_token: &str,
) -> Option<Result<(), std::io::Error>> {
    if caller.is_owner() {
        None
    } else {
        Some(write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "owner_session_required" }),
            &[],
            Some(server_token),
        ))
    }
}

fn json_err(
    stream: &UiStream,
    status: u16,
    reason: &str,
    msg: &str,
    token: &str,
) -> Result<(), std::io::Error> {
    write_ui_json_scrub(
        stream,
        status,
        reason,
        &json!({ "error": msg }),
        &[],
        Some(token),
    )
}

fn map_plugin_err(stream: &UiStream, err: PluginError, token: &str) -> Result<(), std::io::Error> {
    let (status, reason) = match err {
        PluginError::NotFound(_) => (404, "Not Found"),
        PluginError::ManifestInvalid(_)
        | PluginError::SecurityRejected(_)
        | PluginError::IntegrityMismatch(_)
        | PluginError::InvalidTransition(_) => (400, "Bad Request"),
        _ => (500, "Internal Server Error"),
    };
    json_err(stream, status, reason, &err.to_string(), token)
}

pub(super) fn handle_get(
    home: &BotHome,
    stream: &UiStream,
    caller: &hosting::Caller,
    path: &str,
    server_token: &str,
) -> Option<Result<(), std::io::Error>> {
    match path {
        "/api/ui/plugins" => Some(match home.open_db() {
            Ok(db) => {
                let mgr = PluginManager::new(&db);
                match mgr.list() {
                    Ok(mut plugins) => {
                        if !caller.is_owner() {
                            for p in &mut plugins {
                                if p.source_kind == "folder" {
                                    p.source_ref = "[redacted-folder]".to_string();
                                }
                            }
                        }
                        let events = mgr.events(None, 25).unwrap_or_default();
                        write_ui_json_scrub(
                            stream,
                            200,
                            "OK",
                            &json!({ "plugins": plugins, "events": events }),
                            &[],
                            Some(server_token),
                        )
                    }
                    Err(e) => map_plugin_err(stream, e, server_token),
                }
            }
            Err(e) => json_err(
                stream,
                500,
                "Internal Server Error",
                &e.to_string(),
                server_token,
            ),
        }),
        "/api/ui/sandbox/status" => Some(match home.open_db() {
            Ok(db) => {
                let mode = db
                    .get_sandbox_mode_setting()
                    .unwrap_or(SandboxPolicyMode::Observe);
                let status = detect_sandbox_status(mode);
                let audit = db.list_sandbox_audit(20).unwrap_or_default();
                write_ui_json_scrub(
                    stream,
                    200,
                    "OK",
                    &json!({ "status": status, "audit": audit }),
                    &[],
                    Some(server_token),
                )
            }
            Err(e) => json_err(
                stream,
                500,
                "Internal Server Error",
                &e.to_string(),
                server_token,
            ),
        }),
        _ => None,
    }
}

pub(super) fn handle_post(
    home: &BotHome,
    stream: &UiStream,
    caller: &hosting::Caller,
    path: &str,
    body: &[u8],
    server_token: &str,
) -> Option<Result<(), std::io::Error>> {
    if !is_post_only_route(path) {
        return None;
    }
    if let Some(resp) = require_owner(stream, caller, server_token) {
        return Some(resp);
    }
    let Some(v) = parse_obj(body) else {
        return Some(json_err(
            stream,
            400,
            "Bad Request",
            "invalid_json_body",
            server_token,
        ));
    };
    let db = match home.open_db() {
        Ok(db) => db,
        Err(e) => {
            return Some(json_err(
                stream,
                500,
                "Internal Server Error",
                &e.to_string(),
                server_token,
            ));
        }
    };
    let mgr = PluginManager::new(&db);

    if path == "/api/ui/plugins/install" {
        let source_kind = v
            .get("source_kind")
            .and_then(Value::as_str)
            .unwrap_or("manifest");
        let source = v.get("source").and_then(Value::as_str).unwrap_or("");
        if source.trim().is_empty() {
            return Some(json_err(
                stream,
                400,
                "Bad Request",
                "missing_source",
                server_token,
            ));
        }
        let res = match source_kind {
            "folder" => mgr.install_from_folder(Path::new(source.trim()), "owner"),
            "manifest" => mgr.install_from_manifest_json(source, "owner"),
            other => {
                return Some(json_err(
                    stream,
                    400,
                    "Bad Request",
                    &format!("unsupported source_kind '{other}' (expected folder|manifest)"),
                    server_token,
                ));
            }
        };
        return Some(match res {
            Ok(out) => {
                write_ui_json_scrub(stream, 201, "Created", &json!(out), &[], Some(server_token))
            }
            Err(e) => map_plugin_err(stream, e, server_token),
        });
    }

    if path == "/api/ui/plugins/verify" {
        let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
        return Some(match mgr.verify(slug, "owner") {
            Ok(out) => write_ui_json_scrub(stream, 200, "OK", &json!(out), &[], Some(server_token)),
            Err(e) => map_plugin_err(stream, e, server_token),
        });
    }

    if path == "/api/ui/plugins/enable" {
        let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
        return Some(match mgr.enable(slug, "owner") {
            Ok(p) => write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "plugin": p }),
                &[],
                Some(server_token),
            ),
            Err(e) => map_plugin_err(stream, e, server_token),
        });
    }

    if path == "/api/ui/plugins/disable" {
        let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
        return Some(match mgr.disable(slug, "owner") {
            Ok(p) => write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "plugin": p }),
                &[],
                Some(server_token),
            ),
            Err(e) => map_plugin_err(stream, e, server_token),
        });
    }

    if path == "/api/ui/plugins/rm" {
        let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
        return Some(match mgr.remove(slug) {
            Ok(removed) => write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "removed": removed, "slug": slug }),
                &[],
                Some(server_token),
            ),
            Err(e) => map_plugin_err(stream, e, server_token),
        });
    }

    if path == "/api/ui/sandbox/mode" {
        let raw_mode = v.get("mode").and_then(Value::as_str).unwrap_or("");
        let mode = match SandboxPolicyMode::from_str(raw_mode) {
            Ok(m) => m,
            Err(e) => return Some(json_err(stream, 400, "Bad Request", &e, server_token)),
        };
        return Some(match db.set_sandbox_mode_setting(mode) {
            Ok(()) => {
                let status = detect_sandbox_status(mode);
                write_ui_json_scrub(
                    stream,
                    200,
                    "OK",
                    &json!({ "status": status }),
                    &[],
                    Some(server_token),
                )
            }
            Err(e) => json_err(
                stream,
                500,
                "Internal Server Error",
                &e.to_string(),
                server_token,
            ),
        });
    }

    if path == "/api/ui/sandbox/check" {
        let mode = db
            .get_sandbox_mode_setting()
            .unwrap_or(SandboxPolicyMode::Observe);
        let ws = v
            .get("workspace")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .unwrap_or_else(|| {
                let fallback = home.root.join("workspaces").join("sandbox-check");
                let _ = std::fs::create_dir_all(&fallback);
                fallback
            });
        let user_home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let report = run_sandbox_self_check(&home.root, &ws, user_home.as_deref(), mode, Some(&db));
        return Some(write_ui_json_scrub(
            stream,
            200,
            "OK",
            &json!(report),
            &[],
            Some(server_token),
        ));
    }

    None
}
