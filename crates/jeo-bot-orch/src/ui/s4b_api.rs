//! Phase S4-B REST routes for both `/v1/...` (Bearer, no Origin, Host checked)
//! and `/api/ui/...` (Cookie/Bearer, CSRF on POST, Origin/Host/Sec-Fetch-Site, Owner-only POST):
//! - `GET  /bots/:slug/verified-skills`
//! - `POST /bots/:slug/verified-skills/distill`
//! - `POST /bots/:slug/verified-skills/:id/replay`
//! - `POST /bots/:slug/verified-skills/:id/confirm`
//! - `POST /bots/:slug/verified-skills/:id/promote-central`
//! - `POST /bots/:slug/verified-skills/:id/prune`
//! - `GET  /skills/central`

use super::*;
use crate::sandbox::OrchSandboxRunner;
use jeo_bot_bots::DistillRequest;
use jeo_bot_plugins::{project_unified_skill_registry, KgSkillSnapshot};
use jeo_bot_policy::validate_bot_slug;

fn strip_prefix_pair(path: &str) -> Option<&str> {
    path.strip_prefix("/api/ui")
        .or_else(|| path.strip_prefix("/v1"))
}

enum S4bRoute<'a> {
    BotVerifiedSkills(&'a str),
    Distill(&'a str),
    Replay(&'a str, &'a str),
    Confirm(&'a str, &'a str),
    PromoteCentral(&'a str, &'a str),
    Prune(&'a str, &'a str),
    CentralSkills,
}

fn match_route(path: &str) -> Option<S4bRoute<'_>> {
    let rel = strip_prefix_pair(path)?;
    if rel == "/skills/central" {
        return Some(S4bRoute::CentralSkills);
    }
    let rest = rel.strip_prefix("/bots/")?;
    let (slug, tail) = rest.split_once("/verified-skills")?;
    if slug.is_empty() || slug.contains('/') {
        return None;
    }
    if tail.is_empty() {
        return Some(S4bRoute::BotVerifiedSkills(slug));
    }
    if tail == "/distill" {
        return Some(S4bRoute::Distill(slug));
    }
    let inner = tail.strip_prefix('/')?;
    let (id, action) = inner.split_once('/')?;
    if id.is_empty() || id.contains('/') {
        return None;
    }
    match action {
        "replay" => Some(S4bRoute::Replay(slug, id)),
        "confirm" => Some(S4bRoute::Confirm(slug, id)),
        "promote-central" => Some(S4bRoute::PromoteCentral(slug, id)),
        "prune" => Some(S4bRoute::Prune(slug, id)),
        _ => None,
    }
}

pub(crate) fn is_v1_route(path: &str) -> bool {
    path.starts_with("/v1/") && match_route(path).is_some()
}

pub(super) fn is_get_only_route(path: &str) -> bool {
    matches!(
        match_route(path),
        Some(S4bRoute::BotVerifiedSkills(_) | S4bRoute::CentralSkills)
    )
}

pub(super) fn is_post_only_route(path: &str) -> bool {
    matches!(
        match_route(path),
        Some(
            S4bRoute::Distill(_)
                | S4bRoute::Replay(_, _)
                | S4bRoute::Confirm(_, _)
                | S4bRoute::PromoteCentral(_, _)
                | S4bRoute::Prune(_, _)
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

fn load_bridge_projection(home: &BotHome, orch: &BotOrchestrator, bot_slug: Option<&str>) -> Value {
    let kg_snaps: Vec<KgSkillSnapshot> = orch
        .open_kg()
        .ok()
        .and_then(|kg| kg.list_skills(bot_slug).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|s| KgSkillSnapshot {
            bot_slug: s.bot_slug,
            name: s.name,
            state: s.state,
            content_sha256: s.content_sha256,
        })
        .collect();
    match home.open_db().map_err(|e| e.to_string()).and_then(|db| {
        project_unified_skill_registry(&db, bot_slug, &kg_snaps).map_err(|e| e.to_string())
    }) {
        Ok(p) => json!(p),
        Err(e) => {
            json!({ "error": e, "total_entries": 0, "consistent_entries": 0, "drift_count": 0, "entries": [] })
        }
    }
}

type S4bResp = (
    u16,
    &'static str,
    Option<(&'static str, &'static str)>,
    Value,
);

fn verify_bot_owns_contract(home: &BotHome, slug: &str, id: &str) -> Option<S4bResp> {
    let db = match home.open_db() {
        Ok(db) => db,
        Err(e) => {
            return Some((
                500,
                "Internal Server Error",
                None,
                json!({ "error": e.to_string() }),
            ));
        }
    };
    match db.get_verified_skill_contract(id) {
        Ok(Some(c)) if c.owner_bot_slug.as_deref() == Some(slug) => None,
        Ok(_) => Some((
            404,
            "Not Found",
            None,
            json!({ "error": "contract_not_found" }),
        )),
        Err(e) => Some((
            500,
            "Internal Server Error",
            None,
            json!({ "error": e.to_string() }),
        )),
    }
}

fn execute_s4b(
    home: &BotHome,
    orch: &BotOrchestrator,
    method: &str,
    path: &str,
    body: &[u8],
) -> S4bResp {
    let Some(route) = match_route(path) else {
        return (404, "Not Found", None, json!({ "error": "not_found" }));
    };

    match route {
        S4bRoute::BotVerifiedSkills(slug) => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            if validate_bot_slug(slug).is_err() {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_bot_slug" }),
                );
            }
            match orch.list_verified_skills(slug) {
                Ok(contracts) => {
                    let bridge = load_bridge_projection(home, orch, Some(slug));
                    let contract_rows: Vec<Value> = contracts
                        .into_iter()
                        .map(|c| {
                            let score = c.last_replay_rubric_bps;
                            let mut obj = json!(c);
                            if let Some(m) = obj.as_object_mut() {
                                m.insert("last_replay_rubric_score_bps".to_string(), json!(score));
                            }
                            obj
                        })
                        .collect();
                    (
                        200,
                        "OK",
                        None,
                        json!({
                            "bot": slug,
                            "contracts": contract_rows,
                            "bridge": bridge
                        }),
                    )
                }
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4bRoute::CentralSkills => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            match orch.list_central_verified_skills() {
                Ok(skills) => {
                    let bridge = load_bridge_projection(home, orch, None);
                    (
                        200,
                        "OK",
                        None,
                        json!({
                            "scope": "central",
                            "skills": skills,
                            "bridge": bridge
                        }),
                    )
                }
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4bRoute::Distill(slug) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            if validate_bot_slug(slug).is_err() {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_bot_slug" }),
                );
            }
            let Some(v) = parse_obj(body) else {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_json_body" }),
                );
            };
            let runner = OrchSandboxRunner;
            let req = DistillRequest {
                bot_slug: slug.to_string(),
                intent_cluster: v
                    .get("intent_cluster")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                skill_slug_override: v
                    .get("skill_slug")
                    .or_else(|| v.get("skill_slug_override"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                min_evidence: v
                    .get("min_evidence")
                    .and_then(Value::as_u64)
                    .map(|n| n as u32),
                sandbox_backend: Some(
                    jeo_bot_bots::SkillSandboxRunner::backend_name(&runner).to_string(),
                ),
            };
            match orch.distill_verified_skill(&req) {
                Ok(out) => (200, "OK", None, json!(out)),
                Err(e) => {
                    let msg = e.to_string();
                    let status = if msg.contains("HSEG duplicate") {
                        409
                    } else if msg.contains("not found") {
                        404
                    } else {
                        422
                    };
                    let reason = match status {
                        409 => "Conflict",
                        404 => "Not Found",
                        _ => "Unprocessable Entity",
                    };
                    (status, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4bRoute::Replay(slug, id) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            if validate_bot_slug(slug).is_err() || !is_safe_path_id(id) {
                return (400, "Bad Request", None, json!({ "error": "invalid_id" }));
            }
            if let Some(err_resp) = verify_bot_owns_contract(home, slug, id) {
                return err_resp;
            }
            let runner = OrchSandboxRunner;
            match orch.replay_verified_skill(&runner, id) {
                Ok(rep) => {
                    let st = if rep.passed { 200 } else { 422 };
                    let reason = if rep.passed {
                        "OK"
                    } else {
                        "Unprocessable Entity"
                    };
                    (st, reason, None, json!(rep))
                }
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4bRoute::Confirm(slug, id) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            if validate_bot_slug(slug).is_err() || !is_safe_path_id(id) {
                return (400, "Bad Request", None, json!({ "error": "invalid_id" }));
            }
            if let Some(err_resp) = verify_bot_owns_contract(home, slug, id) {
                return err_resp;
            }
            let Some(v) = parse_obj(body) else {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_json_body" }),
                );
            };
            let owner_confirmed = v
                .get("owner_confirmed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match orch.confirm_verified_skill(id, owner_confirmed) {
                Ok(contract) => (200, "OK", None, json!({ "contract": contract })),
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4bRoute::PromoteCentral(slug, id) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            if validate_bot_slug(slug).is_err() || !is_safe_path_id(id) {
                return (400, "Bad Request", None, json!({ "error": "invalid_id" }));
            }
            if let Some(err_resp) = verify_bot_owns_contract(home, slug, id) {
                return err_resp;
            }
            let Some(v) = parse_obj(body) else {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_json_body" }),
                );
            };
            let secondary = v
                .get("secondary_bot_slug")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if validate_bot_slug(secondary).is_err() {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_or_missing_secondary_bot_slug" }),
                );
            }
            let owner_confirmed = v
                .get("owner_confirmed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let runner = OrchSandboxRunner;
            match orch.promote_verified_skill_to_central(&runner, id, secondary, owner_confirmed) {
                Ok(rep) => {
                    let st = if rep.approved { 200 } else { 422 };
                    let reason = if rep.approved {
                        "OK"
                    } else {
                        "Unprocessable Entity"
                    };
                    (st, reason, None, json!(rep))
                }
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4bRoute::Prune(slug, id) => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            if validate_bot_slug(slug).is_err() || !is_safe_path_id(id) {
                return (400, "Bad Request", None, json!({ "error": "invalid_id" }));
            }
            if let Some(err_resp) = verify_bot_owns_contract(home, slug, id) {
                return err_resp;
            }
            let Some(v) = parse_obj(body) else {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_json_body" }),
                );
            };
            if let Some(turn_obj) = v.get("record_turn").and_then(Value::as_object) {
                let succeeded = turn_obj
                    .get("succeeded")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let error_text = turn_obj.get("error_text").and_then(Value::as_str);
                let repeat = turn_obj
                    .get("repeat")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 20);
                for _ in 0..repeat {
                    if let Err(e) = orch.record_verified_skill_execution(id, succeeded, error_text)
                    {
                        let (st, reason, msg) = map_bots_error(e);
                        return (st, reason, None, json!({ "error": msg }));
                    }
                }
            }
            let idle_days = v.get("idle_days").and_then(Value::as_u64).map(|n| n as u32);
            match orch.prune_verified_skill(id, idle_days) {
                Ok(rep) => (200, "OK", None, json!(rep)),
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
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
    let orch = make_orch(home, ui_state);
    let (status, reason, extra_hdr, payload) = execute_s4b(home, &orch, method, path, body);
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
    orch: &BotOrchestrator,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<(), std::io::Error> {
    let (status, reason, extra_hdr, payload) = execute_s4b(home, orch, method, path, body);
    crate::write_http_json(stream, status, reason, &payload, extra_hdr)
}
