//! Phase S4-A REST routes for both `/v1/...` (Bearer, no Origin, Host checked)
//! and `/api/ui/...` (Cookie/Bearer, CSRF on POST, Origin/Host/Sec-Fetch-Site, Owner-only POST):
//! - `GET  /bots/:slug/subagents`
//! - `GET  /subagents/:id`
//! - `GET  /bots/:slug/memory-blocks`
//! - `POST /bots/:slug/memory-blocks`
//! - `GET  /ontology/central` (`?as_of=&q=`)
//! - `POST /ontology/promote` (`GET` -> `405`, `Allow: POST`)
//! - `GET  /ontology/promotions`

use super::*;
use jeo_bot_bots::CentralPromotionRequest;
use jeo_bot_policy::{validate_bot_slug, MemorySensitivity, ProvenanceTier};
use std::str::FromStr;

fn strip_prefix_pair(path: &str) -> Option<&str> {
    path.strip_prefix("/api/ui")
        .or_else(|| path.strip_prefix("/v1"))
}

enum S4aRoute<'a> {
    BotSubagents(&'a str),
    SubagentDetail(&'a str),
    BotMemoryBlocks(&'a str),
    CentralOntology,
    OntologyPromote,
    OntologyPromotions,
}

fn match_route(path: &str) -> Option<S4aRoute<'_>> {
    let rel = strip_prefix_pair(path)?;
    if rel == "/ontology/central" {
        return Some(S4aRoute::CentralOntology);
    }
    if rel == "/ontology/promote" {
        return Some(S4aRoute::OntologyPromote);
    }
    if rel == "/ontology/promotions" {
        return Some(S4aRoute::OntologyPromotions);
    }
    if let Some(id) = rel.strip_prefix("/subagents/") {
        if !id.is_empty() && !id.contains('/') {
            return Some(S4aRoute::SubagentDetail(id));
        }
    }
    if let Some(rest) = rel.strip_prefix("/bots/") {
        if let Some(slug) = rest.strip_suffix("/subagents") {
            if !slug.is_empty() && !slug.contains('/') {
                return Some(S4aRoute::BotSubagents(slug));
            }
        }
        if let Some(slug) = rest.strip_suffix("/memory-blocks") {
            if !slug.is_empty() && !slug.contains('/') {
                return Some(S4aRoute::BotMemoryBlocks(slug));
            }
        }
    }
    None
}

pub(crate) fn is_v1_route(path: &str) -> bool {
    path.starts_with("/v1/") && match_route(path).is_some()
}

pub(super) fn is_get_only_route(path: &str) -> bool {
    matches!(
        match_route(path),
        Some(
            S4aRoute::BotSubagents(_)
                | S4aRoute::SubagentDetail(_)
                | S4aRoute::CentralOntology
                | S4aRoute::OntologyPromotions
        )
    )
}

pub(super) fn is_post_only_route(path: &str) -> bool {
    matches!(match_route(path), Some(S4aRoute::OntologyPromote))
}

pub(super) fn is_get_or_post_collection_route(path: &str) -> bool {
    matches!(match_route(path), Some(S4aRoute::BotMemoryBlocks(_)))
}

pub(super) fn is_csrf_post_route(path: &str) -> bool {
    matches!(
        match_route(path),
        Some(S4aRoute::BotMemoryBlocks(_) | S4aRoute::OntologyPromote)
    )
}

fn parse_provenance(raw: &str) -> Result<ProvenanceTier, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "user_direct" => Ok(ProvenanceTier::UserDirect),
        "local_workspace" => Ok(ProvenanceTier::LocalWorkspace),
        "channel_verified" => Ok(ProvenanceTier::ChannelVerified),
        "external_tool" => Ok(ProvenanceTier::ExternalTool),
        "model_inferred" => Ok(ProvenanceTier::ModelInferred),
        "untrusted" => Ok(ProvenanceTier::Untrusted),
        other => Err(format!("invalid provenance_tier '{other}'")),
    }
}

fn parse_obj(body: &[u8]) -> Option<Value> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
}

fn execute_s4a(
    orch: &BotOrchestrator,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
) -> (
    u16,
    &'static str,
    Option<(&'static str, &'static str)>,
    Value,
) {
    let Some(route) = match_route(path) else {
        return (404, "Not Found", None, json!({ "error": "not_found" }));
    };

    match route {
        S4aRoute::BotSubagents(slug) => {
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
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            match orch.list_bot_subagents(slug, limit) {
                Ok(runs) => (200, "OK", None, json!({ "bot": slug, "subagents": runs })),
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4aRoute::SubagentDetail(id) => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            if !is_safe_path_id(id) {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_subagent_id" }),
                );
            }
            match orch.get_subagent_detail(id) {
                Ok(Some((run, traces))) => (
                    200,
                    "OK",
                    None,
                    json!({ "subagent": run, "traces": traces }),
                ),
                Ok(None) => (
                    404,
                    "Not Found",
                    None,
                    json!({ "error": format!("subagent '{id}' not found") }),
                ),
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4aRoute::BotMemoryBlocks(slug) => {
            if validate_bot_slug(slug).is_err() {
                return (
                    400,
                    "Bad Request",
                    None,
                    json!({ "error": "invalid_bot_slug" }),
                );
            }
            match method {
                "GET" => match orch.list_bot_memory_blocks(slug) {
                    Ok(blocks) => (200, "OK", None, json!({ "bot": slug, "blocks": blocks })),
                    Err(e) => {
                        let (st, reason, msg) = map_bots_error(e);
                        (st, reason, None, json!({ "error": msg }))
                    }
                },
                "POST" => {
                    let Some(v) = parse_obj(body) else {
                        return (
                            400,
                            "Bad Request",
                            None,
                            json!({ "error": "invalid_json_body" }),
                        );
                    };
                    let block_key = v
                        .get("block_key")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let content = v.get("content").and_then(Value::as_str).unwrap_or("");
                    let append = v
                        .get("mode")
                        .and_then(Value::as_str)
                        .is_some_and(|m| m.eq_ignore_ascii_case("append"));
                    let sensitivity = match v.get("sensitivity").and_then(Value::as_str) {
                        Some(raw) if !raw.trim().is_empty() => {
                            match MemorySensitivity::from_str(raw) {
                                Ok(s) => Some(s),
                                Err(e) => {
                                    return (400, "Bad Request", None, json!({ "error": e }));
                                }
                            }
                        }
                        _ => None,
                    };
                    let char_cap = v
                        .get("char_cap")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize);
                    match orch.update_bot_memory_block(
                        slug,
                        block_key,
                        content,
                        append,
                        sensitivity,
                        char_cap,
                    ) {
                        Ok(block) => (200, "OK", None, json!({ "block": block })),
                        Err(e) => {
                            let (st, reason, msg) = map_bots_error(e);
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
            }
        }
        S4aRoute::CentralOntology => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let q = query.get("q").map(String::as_str).filter(|s| !s.is_empty());
            let as_of = query
                .get("as_of")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            match orch.query_central_ontology(q, as_of, limit) {
                Ok(entries) => (
                    200,
                    "OK",
                    None,
                    json!({
                        "namespace": jeo_bot_policy::RESERVED_CENTRAL_BOT_SLUG,
                        "as_of": as_of,
                        "entries": entries
                    }),
                ),
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4aRoute::OntologyPromote => {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "POST")),
                    json!({ "error": "method_not_allowed" }),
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
            let canonical_name = v
                .get("canonical_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let summary = v
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let aliases = v
                .get("aliases")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let sens_raw = v
                .get("sensitivity")
                .and_then(Value::as_str)
                .unwrap_or("bot_local");
            let sensitivity = match MemorySensitivity::from_str(sens_raw) {
                Ok(s) => s,
                Err(e) => return (400, "Bad Request", None, json!({ "error": e })),
            };
            let prov_raw = v
                .get("provenance_tier")
                .and_then(Value::as_str)
                .unwrap_or("model_inferred");
            let provenance_tier = match parse_provenance(prov_raw) {
                Ok(p) => p,
                Err(e) => return (400, "Bad Request", None, json!({ "error": e })),
            };
            let source_bot_slugs = v
                .get("source_bot_slugs")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let source_session_count = v
                .get("source_session_count")
                .and_then(Value::as_u64)
                .unwrap_or(1) as u32;
            let confidence_bps =
                v.get("confidence_bps").and_then(Value::as_u64).unwrap_or(0) as u32;
            let effective_at = v
                .get("effective_at")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let req = CentralPromotionRequest {
                canonical_name,
                summary,
                aliases,
                sensitivity,
                provenance_tier,
                source_bot_slugs,
                source_session_count,
                confidence_bps,
                effective_at,
                schema_type_name: v
                    .get("schema_type_name")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                parent_type_name: v
                    .get("parent_type_name")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            };
            match orch.promote_to_central_ontology(&req) {
                Ok(res) => {
                    let status = if res.approved { 200 } else { 422 };
                    let reason = if res.approved {
                        "OK"
                    } else {
                        "Unprocessable Entity"
                    };
                    (status, reason, None, json!(res))
                }
                Err(e) => {
                    let (st, reason, msg) = map_bots_error(e);
                    (st, reason, None, json!({ "error": msg }))
                }
            }
        }
        S4aRoute::OntologyPromotions => {
            if method != "GET" {
                return (
                    405,
                    "Method Not Allowed",
                    Some(("Allow", "GET")),
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            match orch.list_central_promotions(limit) {
                Ok(promotions) => (200, "OK", None, json!({ "promotions": promotions })),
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
    let orch = make_orch(home, ui_state);
    let (status, reason, extra_hdr, payload) = execute_s4a(&orch, method, path, query, body);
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
    query_str: &str,
    body: &[u8],
) -> Result<(), std::io::Error> {
    let _ = home;
    let query = match parse_query_params(query_str) {
        Ok(q) => q,
        Err(()) => {
            return crate::write_http_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_query_string" }),
                None,
            );
        }
    };
    let (status, reason, extra_hdr, payload) = execute_s4a(orch, method, path, &query, body);
    crate::write_http_json(stream, status, reason, &payload, extra_hdr)
}
