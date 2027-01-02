//! Stage 2 Web UI REST routes for Connectors v2, Per-Bot Skills v2, Milestones,
//! Multi-Repo Workspaces, and Layer-1 Safety Screening.
//! All mutating paths enforce POST + Auth + CSRF + Origin + Host (`GET` -> `405`).

use super::*;
use jeo_bot_bots::SkillInstallRequest;
use jeo_bot_policy::screen_layer1;
use jeo_bot_types::SafetySource;
use std::time::Instant;

pub(super) fn is_csrf_post_route(path: &str) -> bool {
    path == "/api/ui/milestones" || is_post_only_route(path)
}

pub(super) fn is_post_only_route(path: &str) -> bool {
    matches!(
        path,
        "/api/ui/connectors/offer"
            | "/api/ui/connectors/configure"
            | "/api/ui/connectors/assign"
            | "/api/ui/connectors/ingest"
            | "/api/ui/skills/v2/install"
            | "/api/ui/skills/v2/toggle"
            | "/api/ui/skills/v2/rm"
            | "/api/ui/workspaces/repos"
            | "/api/ui/workspaces/repos/rm"
            | "/api/ui/workspaces/assign"
            | "/api/ui/safety/screen"
    ) || (path.starts_with("/api/ui/milestones/")
        && (path.ends_with("/update") || path.ends_with("/link") || path.ends_with("/rm")))
}

pub(super) fn is_get_only_route(path: &str) -> bool {
    matches!(
        path,
        "/api/ui/connectors" | "/api/ui/skills/v2" | "/api/ui/workspaces"
    )
}

pub(super) fn is_get_or_post_collection_route(path: &str) -> bool {
    path == "/api/ui/milestones"
}

fn parse_obj(body: &[u8]) -> Option<Value> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
}

fn bad_req(stream: &UiStream, msg: &str, token: &str) -> Result<(), std::io::Error> {
    write_ui_json_scrub(
        stream,
        400,
        "Bad Request",
        &json!({ "error": msg }),
        &[],
        Some(token),
    )
}

fn map_err_resp(stream: &UiStream, err: BotsError, token: &str) -> Result<(), std::io::Error> {
    let (status, reason, msg) = map_bots_error(err);
    write_ui_json_scrub(
        stream,
        status,
        reason,
        &json!({ "error": msg }),
        &[],
        Some(token),
    )
}

pub(super) fn handle_get(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    caller: &hosting::Caller,
    path: &str,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Option<Result<(), std::io::Error>> {
    let orch = make_orch(home, ui_state);
    match path {
        "/api/ui/connectors" => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            Some(match orch.connector_catalog(bot) {
                Ok(v) => write_ui_json_scrub(stream, 200, "OK", &json!(v), &[], Some(server_token)),
                Err(e) => map_err_resp(stream, e, server_token),
            })
        }
        "/api/ui/skills/v2" => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            Some(match orch.bot_skill_list(bot) {
                Ok(mut skills) => {
                    if !caller.is_owner() {
                        for sk in &mut skills {
                            if sk.source_kind == "folder" {
                                sk.source_ref = "[redacted-folder]".to_string();
                            }
                        }
                    }
                    write_ui_json_scrub(
                        stream,
                        200,
                        "OK",
                        &json!({ "skills": skills }),
                        &[],
                        Some(server_token),
                    )
                }
                Err(e) => map_err_resp(stream, e, server_token),
            })
        }
        "/api/ui/milestones" => Some(match orch.milestone_list() {
            Ok(milestones) => write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "milestones": milestones }),
                &[],
                Some(server_token),
            ),
            Err(e) => map_err_resp(stream, e, server_token),
        }),
        "/api/ui/workspaces" => {
            if !caller.is_owner() {
                return Some(write_ui_json_scrub(
                    stream,
                    403,
                    "Forbidden",
                    &json!({ "error": "owner_session_required" }),
                    &[],
                    Some(server_token),
                ));
            }
            Some(match orch.workspace_overview() {
                Ok(v) => write_ui_json_scrub(stream, 200, "OK", &json!(v), &[], Some(server_token)),
                Err(e) => map_err_resp(stream, e, server_token),
            })
        }
        _ => None,
    }
}

pub(super) fn handle_post(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    path: &str,
    body: &[u8],
    server_token: &str,
) -> Option<Result<(), std::io::Error>> {
    let orch = make_orch(home, ui_state);
    if path == "/api/ui/connectors/offer" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
                let status = v
                    .get("offer_status")
                    .and_then(Value::as_str)
                    .unwrap_or("offered");
                match orch.connector_offer(slug, status) {
                    Ok(c) => {
                        ui_state
                            .broadcast
                            .publish_json("connector_update", &json!({ "connector": c }));
                        write_ui_json_scrub(
                            stream,
                            200,
                            "OK",
                            &json!({ "connector": c }),
                            &[],
                            Some(server_token),
                        )
                    }
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/connectors/configure" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
                let cfg_json = v
                    .get("config")
                    .map(|c| serde_json::to_string(c).unwrap_or_else(|_| "{}".into()))
                    .unwrap_or_else(|| "{}".into());
                let secret_ref = v
                    .get("secret_ref")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let enabled = v.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                match orch.connector_configure(slug, &cfg_json, secret_ref, enabled) {
                    Ok(c) => write_ui_json_scrub(
                        stream,
                        200,
                        "OK",
                        &json!({ "connector": c }),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/connectors/assign" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let bot = v
                    .get("bot")
                    .or_else(|| v.get("bot_slug"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let conn = v
                    .get("connector")
                    .or_else(|| v.get("connector_slug"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let enabled = v.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let scopes = v
                    .get("scopes")
                    .map(|s| serde_json::to_string(s).unwrap_or_else(|_| "[]".into()))
                    .unwrap_or_else(|| "[]".into());
                match orch.connector_assign_bot(bot, conn, enabled, &scopes) {
                    Ok(a) => write_ui_json_scrub(
                        stream,
                        200,
                        "OK",
                        &json!({ "assignment": a }),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/connectors/ingest" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let conn = v
                    .get("connector_slug")
                    .and_then(Value::as_str)
                    .unwrap_or("generic");
                let payload = v.get("payload").and_then(Value::as_str).unwrap_or("");
                match orch.connector_ingest_event(conn, payload) {
                    Ok(out) => write_ui_json_scrub(
                        stream,
                        if out.accepted { 200 } else { 403 },
                        if out.accepted { "OK" } else { "Forbidden" },
                        &json!(out),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/skills/v2/install" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let bot = v
                    .get("bot")
                    .or_else(|| v.get("bot_slug"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| ui_state.active_bot.clone())
                    .unwrap_or_default();
                let source_kind = v
                    .get("source_kind")
                    .and_then(Value::as_str)
                    .unwrap_or("doc")
                    .to_string();
                let source = v
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let req = SkillInstallRequest {
                    bot_slug: bot,
                    source_kind,
                    source,
                    title: v.get("title").and_then(Value::as_str).map(str::to_string),
                    slug: v.get("slug").and_then(Value::as_str).map(str::to_string),
                    allow_loopback: v
                        .get("allow_loopback")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                };
                match orch.bot_skill_install(req) {
                    Ok(res) => {
                        ui_state
                            .broadcast
                            .publish_json("skills_v2_update", &json!({ "skill": res.skill }));
                        write_ui_json_scrub(
                            stream,
                            201,
                            "Created",
                            &json!(res),
                            &[],
                            Some(server_token),
                        )
                    }
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/skills/v2/toggle" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let bot = v
                    .get("bot")
                    .or_else(|| v.get("bot_slug"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
                let enabled = v.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                match orch.bot_skill_toggle(bot, slug, enabled) {
                    Ok(skill) => write_ui_json_scrub(
                        stream,
                        200,
                        "OK",
                        &json!({ "skill": skill }),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/skills/v2/rm" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let bot = v
                    .get("bot")
                    .or_else(|| v.get("bot_slug"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let slug = v.get("slug").and_then(Value::as_str).unwrap_or("");
                match orch.bot_skill_rm(bot, slug) {
                    Ok(removed) => write_ui_json_scrub(
                        stream,
                        if removed { 200 } else { 404 },
                        if removed { "OK" } else { "Not Found" },
                        &json!({ "removed": removed }),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/milestones" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let title = v.get("title").and_then(Value::as_str).unwrap_or("");
                let desc = v.get("description").and_then(Value::as_str).unwrap_or("");
                let status = v.get("status").and_then(Value::as_str).unwrap_or("planned");
                let due_at = v.get("due_at").and_then(Value::as_str);
                let owner_bot = v.get("owner_bot").and_then(Value::as_str);
                match orch.milestone_create(title, desc, status, due_at, owner_bot) {
                    Ok(ms) => {
                        ui_state
                            .broadcast
                            .publish_json("milestone_update", &json!({ "milestone": ms }));
                        write_ui_json_scrub(
                            stream,
                            201,
                            "Created",
                            &json!({ "milestone": ms }),
                            &[],
                            Some(server_token),
                        )
                    }
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if let Some(rest) = path.strip_prefix("/api/ui/milestones/") {
        if let Some(id) = rest.strip_suffix("/update") {
            if !is_safe_path_id(id) {
                return Some(bad_req(stream, "invalid_milestone_id", server_token));
            }
            return Some(match parse_obj(body) {
                None => bad_req(stream, "invalid_json_body", server_token),
                Some(v) => {
                    match orch.milestone_update(
                        id,
                        v.get("title").and_then(Value::as_str),
                        v.get("description").and_then(Value::as_str),
                        v.get("status").and_then(Value::as_str),
                        v.get("due_at").map(|x| x.as_str()),
                        v.get("owner_bot").map(|x| x.as_str()),
                    ) {
                        Ok(ms) => write_ui_json_scrub(
                            stream,
                            200,
                            "OK",
                            &json!({ "milestone": ms }),
                            &[],
                            Some(server_token),
                        ),
                        Err(e) => map_err_resp(stream, e, server_token),
                    }
                }
            });
        }
        if let Some(id) = rest.strip_suffix("/link") {
            if !is_safe_path_id(id) {
                return Some(bad_req(stream, "invalid_milestone_id", server_token));
            }
            return Some(match parse_obj(body) {
                None => bad_req(stream, "invalid_json_body", server_token),
                Some(v) => {
                    let kind = v.get("link_kind").and_then(Value::as_str).unwrap_or("todo");
                    let target = v.get("target_id").and_then(Value::as_str).unwrap_or("");
                    let label = v.get("label").and_then(Value::as_str).unwrap_or("");
                    let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
                    match orch.milestone_link(id, kind, target, label, done) {
                        Ok(ms) => write_ui_json_scrub(
                            stream,
                            200,
                            "OK",
                            &json!({ "milestone": ms }),
                            &[],
                            Some(server_token),
                        ),
                        Err(e) => map_err_resp(stream, e, server_token),
                    }
                }
            });
        }
        if let Some(id) = rest.strip_suffix("/rm") {
            if !is_safe_path_id(id) {
                return Some(bad_req(stream, "invalid_milestone_id", server_token));
            }
            return Some(match orch.milestone_delete(id) {
                Ok(removed) => write_ui_json_scrub(
                    stream,
                    if removed { 200 } else { 404 },
                    if removed { "OK" } else { "Not Found" },
                    &json!({ "removed": removed }),
                    &[],
                    Some(server_token),
                ),
                Err(e) => map_err_resp(stream, e, server_token),
            });
        }
    }
    if path == "/api/ui/workspaces/repos" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let name = v.get("name").and_then(Value::as_str);
                let repo_path = v.get("repo_path").and_then(Value::as_str).unwrap_or("");
                let default_branch = v.get("default_branch").and_then(Value::as_str);
                match orch.workspace_repo_add(name, repo_path, default_branch) {
                    Ok(repo) => write_ui_json_scrub(
                        stream,
                        201,
                        "Created",
                        &json!({ "repo": repo }),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/workspaces/repos/rm" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let target = v
                    .get("id")
                    .or_else(|| v.get("name"))
                    .or_else(|| v.get("repo_path"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                match orch.workspace_repo_rm(target) {
                    Ok(removed) => write_ui_json_scrub(
                        stream,
                        if removed { 200 } else { 404 },
                        if removed { "OK" } else { "Not Found" },
                        &json!({ "removed": removed }),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/workspaces/assign" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let repo = v.get("repo").and_then(Value::as_str).unwrap_or("");
                let wt = v.get("worktree_path").and_then(Value::as_str).unwrap_or("");
                let bot = v
                    .get("bot")
                    .or_else(|| v.get("bot_slug"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let mode = v.get("mode").and_then(Value::as_str).unwrap_or("readonly");
                match orch.workspace_assign_bot(repo, wt, bot, mode) {
                    Ok(a) => write_ui_json_scrub(
                        stream,
                        200,
                        "OK",
                        &json!({ "assignment": a }),
                        &[],
                        Some(server_token),
                    ),
                    Err(e) => map_err_resp(stream, e, server_token),
                }
            }
        });
    }
    if path == "/api/ui/safety/screen" {
        return Some(match parse_obj(body) {
            None => bad_req(stream, "invalid_json_body", server_token),
            Some(v) => {
                let text = v.get("text").and_then(Value::as_str).unwrap_or("");
                let source = v
                    .get("source")
                    .and_then(Value::as_str)
                    .map(SafetySource::parse_loose)
                    .unwrap_or(SafetySource::Webhook);
                let canary = v.get("canary").and_then(Value::as_str);
                let t0 = Instant::now();
                let res = screen_layer1(text, source, canary);
                let latency_ms = t0.elapsed().as_secs_f64() * 1000.0;
                write_ui_json_scrub(
                    stream,
                    200,
                    "OK",
                    &json!({ "result": res, "latency_ms": latency_ms }),
                    &[],
                    Some(server_token),
                )
            }
        });
    }
    None
}
