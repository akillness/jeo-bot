//! Phase S4-D REST twins for both `/v1/...` (Bearer, no Origin, Host checked)
//! and `/api/ui/...` (Cookie/Bearer, CSRF on POST, Origin/Host/Sec-Fetch-Site, Owner-only POST):
//! - `GET  /trust/profiles` (optional `?bot=<slug>`)
//! - `POST /trust/evaluate`
//! - `POST /trust/record-approval`
//! - `POST /trust/undo/:receipt_id`
//! - `GET  /companion/preferences`
//! - `POST /companion/preferences`
//! - `POST /companion/preferences/reset`
//! - `GET  /companion/mascot-brief` (optional `?bot=<slug>&lang=ko|en`)

use super::*;
use jeo_bot_policy::{
    ApprovalSteeringChoice, BlastRadius, CompanionPreferencesInput, MIN_CONSECUTIVE_CLEAN_APPROVALS,
};
use jeo_bot_store::RecordTrustApprovalInput;
use std::str::FromStr;

fn strip_prefix_pair(path: &str) -> Option<&str> {
    path.strip_prefix("/api/ui")
        .or_else(|| path.strip_prefix("/v1"))
}

enum TrustRoute<'a> {
    TrustProfiles,
    TrustEvaluate,
    TrustRecordApproval,
    TrustUndo(&'a str),
    CompanionPrefsGetPost,
    CompanionPrefsReset,
    MascotBrief,
}

fn match_route(path: &str) -> Option<TrustRoute<'_>> {
    let rel = strip_prefix_pair(path)?;
    match rel {
        "/trust/profiles" => Some(TrustRoute::TrustProfiles),
        "/trust/evaluate" => Some(TrustRoute::TrustEvaluate),
        "/trust/record-approval" => Some(TrustRoute::TrustRecordApproval),
        "/companion/preferences" => Some(TrustRoute::CompanionPrefsGetPost),
        "/companion/preferences/reset" => Some(TrustRoute::CompanionPrefsReset),
        "/companion/mascot-brief" => Some(TrustRoute::MascotBrief),
        _ => {
            let id = rel.strip_prefix("/trust/undo/")?;
            if !id.is_empty() && !id.contains('/') {
                Some(TrustRoute::TrustUndo(id))
            } else {
                None
            }
        }
    }
}

pub(crate) fn is_v1_route(path: &str) -> bool {
    path.starts_with("/v1/") && match_route(path).is_some()
}

pub(super) fn is_get_only_route(path: &str) -> bool {
    matches!(
        match_route(path),
        Some(TrustRoute::TrustProfiles | TrustRoute::MascotBrief)
    )
}

pub(super) fn is_post_only_route(path: &str) -> bool {
    matches!(
        match_route(path),
        Some(
            TrustRoute::TrustEvaluate
                | TrustRoute::TrustRecordApproval
                | TrustRoute::TrustUndo(_)
                | TrustRoute::CompanionPrefsReset
        )
    )
}

pub(super) fn is_get_or_post_collection_route(path: &str) -> bool {
    matches!(match_route(path), Some(TrustRoute::CompanionPrefsGetPost))
}

pub(super) fn is_csrf_post_route(path: &str) -> bool {
    is_post_only_route(path) || is_get_or_post_collection_route(path)
}

fn parse_obj(body: &[u8]) -> Option<Value> {
    if body.is_empty() {
        return Some(json!({}));
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
}

type TrustResp = (
    u16,
    &'static str,
    Option<(&'static str, &'static str)>,
    Value,
);

fn map_store_err(e: StoreError) -> (u16, &'static str, String) {
    let msg = e.to_string();
    if msg.contains("not_found") {
        (404, "Not Found", msg)
    } else if msg.contains("already_undone") {
        (409, "Conflict", msg)
    } else if msg.contains("not_reversible") || msg.contains("invalid_") {
        (400, "Bad Request", msg)
    } else {
        (500, "Internal Server Error", msg)
    }
}

fn execute_trust(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
) -> TrustResp {
    let Some(route) = match_route(path) else {
        return (404, "Not Found", None, json!({ "error": "not_found" }));
    };
    match route {
        TrustRoute::TrustProfiles => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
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
            let profiles = db.list_trust_profiles(bot).unwrap_or_default();
            let receipts = db.list_trust_receipts(bot, 25).unwrap_or_default();
            (
                200,
                "OK",
                None,
                json!({ "profiles": profiles, "receipts": receipts }),
            )
        }
        TrustRoute::TrustEvaluate => {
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
            let bot = v
                .get("bot_slug")
                .or_else(|| v.get("bot"))
                .and_then(Value::as_str)
                .unwrap_or("default");
            let Some(action) = v.get("action_class").and_then(Value::as_str) else {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "missing_action_class" }),
                );
            };
            let scope = v
                .get("target_scope")
                .and_then(Value::as_str)
                .unwrap_or("global");
            let reversible = v.get("reversible").and_then(Value::as_bool).unwrap_or(true);
            let explicit_blast = match v.get("blast_radius").and_then(Value::as_str) {
                Some(b) => match BlastRadius::from_str(b) {
                    Ok(br) => Some(br),
                    Err(e) => {
                        return (400, "Bad Request", None, json!({ "error": e }));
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
            match db.evaluate_trust_action(bot, action, scope, reversible, explicit_blast) {
                Ok((evaluation, profile)) => (
                    200,
                    "OK",
                    None,
                    json!({ "evaluation": evaluation, "profile": profile }),
                ),
                Err(e) => {
                    let (st, reason, msg) = map_store_err(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        TrustRoute::TrustRecordApproval => {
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
            let bot = v
                .get("bot_slug")
                .or_else(|| v.get("bot"))
                .and_then(Value::as_str)
                .unwrap_or("default")
                .to_string();
            let Some(action) = v.get("action_class").and_then(Value::as_str) else {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "missing_action_class" }),
                );
            };
            let scope = v
                .get("target_scope")
                .and_then(Value::as_str)
                .unwrap_or("global")
                .to_string();
            let intent_summary = v
                .get("intent_summary")
                .and_then(Value::as_str)
                .unwrap_or("Approved action")
                .to_string();
            let rationale = v
                .get("rationale")
                .and_then(Value::as_str)
                .unwrap_or("Requested by owner")
                .to_string();
            let reversible = v.get("reversible").and_then(Value::as_bool).unwrap_or(true);
            let explicit_blast = match v.get("blast_radius").and_then(Value::as_str) {
                Some(b) => match BlastRadius::from_str(b) {
                    Ok(br) => Some(br),
                    Err(e) => {
                        return (400, "Bad Request", None, json!({ "error": e }));
                    }
                },
                None => None,
            };
            let raw_steer = v
                .get("steering_choice")
                .and_then(Value::as_str)
                .unwrap_or("proceed_as_requested");
            let steering_choice = match ApprovalSteeringChoice::from_str(raw_steer) {
                Ok(c) => c,
                Err(e) => {
                    return (400, "Bad Request", None, json!({ "error": e }));
                }
            };
            let delta_preview_json = v
                .get("delta_preview")
                .map(|dv| serde_json::to_string(dv).unwrap_or_else(|_| "{}".into()))
                .or_else(|| {
                    v.get("delta_preview_json")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "{}".to_string());
            let incident_reason = v
                .get("incident_reason")
                .and_then(Value::as_str)
                .map(str::to_string);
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
            match db.record_trust_approval_and_receipt(&RecordTrustApprovalInput {
                bot_slug: bot,
                action_class: action.to_string(),
                target_scope: scope,
                intent_summary,
                rationale,
                reversible,
                explicit_blast,
                delta_preview_json,
                steering_choice,
                incident_reason,
            }) {
                Ok(out) => (200, "OK", None, json!(out)),
                Err(e) => {
                    let (st, reason, msg) = map_store_err(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        TrustRoute::TrustUndo(receipt_id) => {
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
            match db.undo_trust_receipt(receipt_id) {
                Ok(out) => (
                    200,
                    "OK",
                    None,
                    json!({ "ok": true, "receipt": out.receipt, "profile": out.profile }),
                ),
                Err(e) => {
                    let (st, reason, msg) = map_store_err(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        TrustRoute::CompanionPrefsGetPost => match method {
            "GET" => {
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
                match db.get_companion_preferences() {
                    Ok(prefs) => (200, "OK", None, json!({ "preferences": prefs })),
                    Err(e) => (
                        500,
                        "Internal Server Error",
                        None,
                        json!({ "error": e.to_string() }),
                    ),
                }
            }
            "POST" => {
                let parsed = match CompanionPreferencesInput::from_strict_json_bytes(body) {
                    Ok(p) => p,
                    Err(e) => {
                        return (
                            400,
                            "Bad Request",
                            None,
                            json!({ "error": "invalid_companion_preferences", "detail": e }),
                        );
                    }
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
                match db.upsert_companion_preferences(&parsed) {
                    Ok(prefs) => (200, "OK", None, json!({ "ok": true, "preferences": prefs })),
                    Err(e) => {
                        let (st, reason, msg) = map_store_err(e);
                        (st, reason, None, json!({ "error": msg }))
                    }
                }
            }
            _ => (
                405,
                "Method Not Allowed",
                Some(("Allow", "GET, POST")),
                json!({ "error": "method_not_allowed" }),
            ),
        },
        TrustRoute::CompanionPrefsReset => {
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
            match db.reset_companion_preferences() {
                Ok(prefs) => (200, "OK", None, json!({ "ok": true, "preferences": prefs })),
                Err(e) => (
                    500,
                    "Internal Server Error",
                    None,
                    json!({ "error": e.to_string() }),
                ),
            }
        }
        TrustRoute::MascotBrief => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty());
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
            let prefs = db.get_companion_preferences().ok();
            let profiles = db.list_trust_profiles(bot).unwrap_or_default();
            let receipts = db.list_trust_receipts(bot, 12).unwrap_or_default();
            let todos = db.list_todo_items(bot, 20).unwrap_or_default();
            let open_todos: Vec<Value> = todos
                .iter()
                .filter(|t| t.state == "open")
                .take(5)
                .map(|t| json!({ "id": t.id, "title": t.title, "bot_slug": t.bot_slug }))
                .collect();
            let open_todos_count = todos.iter().filter(|t| t.state == "open").count();
            let subagents = bot
                .and_then(|slug| db.list_subagent_runs_for_bot(slug, 8).ok())
                .unwrap_or_default();
            let subagent_summary: Vec<Value> = subagents
                .iter()
                .map(|s| {
                    json!({
                        "id": s.id,
                        "role": s.role,
                        "state": s.state,
                        "steps_used": s.steps_used,
                        "step_budget": s.step_budget
                    })
                })
                .collect();
            let undoable_count = receipts
                .iter()
                .filter(|r| {
                    r.reversible
                        && r.undone_at.is_none()
                        && r.execution_mode == "autonomous_undoable"
                })
                .count();
            let promo_candidate = profiles.iter().find(|p| {
                !p.hard_gate_locked
                    && p.trust_level < 2
                    && p.consecutive_clean_approvals > 0
                    && p.consecutive_clean_approvals < MIN_CONSECUTIVE_CLEAN_APPROVALS
            });
            let (trust_hint_ko, trust_hint_en) = if let Some(p) = promo_candidate {
                let rem =
                    MIN_CONSECUTIVE_CLEAN_APPROVALS.saturating_sub(p.consecutive_clean_approvals);
                (
                    format!("{} 작업을 {rem}번 더 승인하면 비슷한 일은 자동 진행 후 알려드릴 수 있어요.", p.action_class),
                    format!("{rem} more clean approvals for {} will unlock autonomous run with 1-click Undo.", p.action_class),
                )
            } else if profiles.iter().any(|p| p.trust_level == 2) {
                (
                    "익숙한 가역 작업은 자동 진행 후 바로 되돌릴 수 있게 알려드려요.".to_string(),
                    "Familiar reversible actions run autonomously with 1-click Undo.".to_string(),
                )
            } else {
                (
                    "모든 변경 작업은 미리 확인받고 안전하게 진행해요.".to_string(),
                    "Changes wait for your preview approval before running.".to_string(),
                )
            };
            let callsign_prefix = prefs
                .as_ref()
                .and_then(|p| p.display_callsign.as_deref())
                .filter(|s| !s.is_empty())
                .map(|s| format!("{s}님, "))
                .unwrap_or_default();
            let running_sub = subagents.iter().filter(|s| s.state == "running").count();
            let mood = if running_sub > 0 {
                "listening"
            } else if undoable_count > 0 {
                "celebrating"
            } else if promo_candidate.is_some() {
                "tip"
            } else {
                "listening"
            };
            let headline_ko = if running_sub > 0 {
                format!("{callsign_prefix}보조 작업 {running_sub}건을 차분히 진행하고 있어요.")
            } else if promo_candidate.is_some() {
                format!("{callsign_prefix}자주 하시는 작업을 더 편하게 도와드릴 수 있어요.")
            } else if open_todos_count > 0 {
                format!("{callsign_prefix}열린 할 일이 {open_todos_count}건 있어요. 함께 정리해 볼까요?")
            } else {
                format!("{callsign_prefix}편하게 말씀해 주세요. 곁에서 조용히 기다리고 있어요.")
            };
            let headline_en = if running_sub > 0 {
                format!("Working steadily on {running_sub} helper steps.")
            } else if promo_candidate.is_some() {
                "A routine task is close to autonomous mode with Undo.".to_string()
            } else if open_todos_count > 0 {
                format!("You have {open_todos_count} open todos ready when you are.")
            } else {
                "Listening quietly and ready whenever you need help.".to_string()
            };
            (
                200,
                "OK",
                None,
                json!({
                    "mood": mood,
                    "headline_ko": headline_ko,
                    "headline_en": headline_en,
                    "trust_hint_ko": trust_hint_ko,
                    "trust_hint_en": trust_hint_en,
                    "open_todos_count": open_todos_count,
                    "open_todos": open_todos,
                    "subagents": subagent_summary,
                    "undoable_receipts_count": undoable_count,
                    "preferences": prefs
                }),
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_ui(
    home: &BotHome,
    stream: &UiStream,
    _ui_state: &UiServerState,
    caller: &hosting::Caller,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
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
    let (status, reason, extra_hdr, payload) = execute_trust(home, method, path, query, body);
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
    query_str: &str,
    body: &[u8],
) -> Result<(), std::io::Error> {
    let query = match parse_query_params(query_str) {
        Ok(q) => q,
        Err(()) => {
            return crate::write_http_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_query" }),
                None,
            );
        }
    };
    let (status, reason, extra_hdr, payload) = execute_trust(home, method, path, &query, body);
    crate::write_http_json(stream, status, reason, &payload, extra_hdr)
}
