//! Authenticated REST endpoints for Wave 1:
//! - `/v1/items` (list/create/show/set/comment/link/answer/done/cancel)
//! - `/v1/worktrees` (list/create/rm/prune)
//! - `/v1/orchestration/*` (runs/workers/start/stop/mail/send/reply)
//! - `/v1/automations` (list/create/show/pause/resume/remove/watch-pr/watch-workflow/trigger-options/tick)
//! - `/v1/events/ingest` (authenticated event ingress)

use crate::ui::UiServerState;
use crate::worktree::{
    worktree_create, worktree_list, worktree_prune, worktree_remove, WorktreeCreateRequest,
};
use jeo_bot_bots::{
    AskOptions, AutomationCreateRequest, BotOrchestrator, BotsError, ItemAnswerInput,
    ItemQuestionDraft, ItemSetRequest, MailSendRequest, WorkerStartRequest,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    AgentMailKind, AutomationKind, IngestedEvent, ItemState, MailPriority, WorktreePlacement,
    WorktreeSetupMode,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::Ordering;

pub(crate) fn is_wave1_v1_route(path: &str) -> bool {
    path == "/v1/items"
        || path.starts_with("/v1/items/")
        || path == "/v1/worktrees"
        || path.starts_with("/v1/worktrees/")
        || path.starts_with("/v1/orchestration/")
        || path == "/v1/automations"
        || path.starts_with("/v1/automations/")
        || path == "/v1/events/ingest"
}

fn parse_u64_id(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>().ok()
}

fn bots_err_response(err: BotsError) -> (u16, &'static str, Value) {
    match err {
        BotsError::Conflict(msg) => {
            if let Ok(parsed) = serde_json::from_str::<Value>(&msg) {
                (409, "Conflict", parsed)
            } else {
                (409, "Conflict", json!({ "error": msg }))
            }
        }
        other => (400, "Bad Request", json!({ "error": other.to_string() })),
    }
}

fn parse_json_obj(body: &[u8]) -> Result<Value, (u16, &'static str, Value)> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err((400, "Bad Request", json!({ "error": "invalid_json_body" }))),
    }
}

pub(crate) fn handle_wave1_v1_request(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
    ui_state: Option<&UiServerState>,
) -> (u16, &'static str, Value) {
    let orch = BotOrchestrator::new(home.clone());

    // ---------------- /v1/items ----------------
    if path == "/v1/items" {
        return match method {
            "GET" => {
                let bot = query
                    .get("bot")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty());
                let status = match query
                    .get("status")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                {
                    Some(s) => match ItemState::from_str(s) {
                        Ok(st) => Some(st),
                        Err(e) => return (400, "Bad Request", json!({ "error": e })),
                    },
                    None => None,
                };
                let limit = query
                    .get("limit")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(100)
                    .min(500);
                match orch.item_list(bot, status, limit) {
                    Ok((items, counts)) => (200, "OK", json!({ "items": items, "counts": counts })),
                    Err(e) => bots_err_response(e),
                }
            }
            "POST" => {
                let v = match parse_json_obj(body) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                let bot = v["bot"].as_str().unwrap_or("secretary");
                let title = v["title"].as_str().unwrap_or("");
                let status = match v.get("status").and_then(Value::as_str) {
                    Some(s) => match ItemState::from_str(s) {
                        Ok(st) => st,
                        Err(e) => return (400, "Bad Request", json!({ "error": e })),
                    },
                    None => ItemState::Planned,
                };
                let desc = v["description"].as_str().unwrap_or("");
                let done_means = v["done_means"].as_str().unwrap_or("");
                let assignee = v["assignee"].as_str().unwrap_or("bot");
                match orch.item_add(bot, title, status, desc, done_means, assignee) {
                    Ok(item) => {
                        if let Some(ui) = ui_state {
                            ui.items_version.fetch_add(1, Ordering::SeqCst);
                        }
                        (201, "Created", json!({ "item": item }))
                    }
                    Err(e) => bots_err_response(e),
                }
            }
            _ => (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            ),
        };
    }

    if let Some(rest) = path.strip_prefix("/v1/items/") {
        if let Some((id_s, action)) = rest.split_once('/') {
            let Some(item_id) = parse_u64_id(id_s) else {
                return (400, "Bad Request", json!({ "error": "invalid_item_id" }));
            };
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let v = match parse_json_obj(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let res = match action {
                "set" => {
                    let status = match v.get("status").and_then(Value::as_str) {
                        Some(s) => match ItemState::from_str(s) {
                            Ok(st) => Some(st),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        None => None,
                    };
                    let mut questions = Vec::new();
                    if let Some(arr) = v.get("questions").and_then(Value::as_array) {
                        for qv in arr {
                            let prompt = qv["prompt"].as_str().unwrap_or("").to_string();
                            let options: Vec<String> = qv["options"]
                                .as_array()
                                .map(|oa| {
                                    oa.iter()
                                        .filter_map(|x| x.as_str().map(str::to_string))
                                        .collect()
                                })
                                .unwrap_or_default();
                            let recommended = qv
                                .get("recommended")
                                .and_then(Value::as_u64)
                                .map(|n| n as u32);
                            let multi = qv.get("multi").and_then(Value::as_bool).unwrap_or(false);
                            questions.push(ItemQuestionDraft {
                                prompt,
                                options,
                                recommended,
                                multi,
                            });
                        }
                    }
                    orch.item_set(&ItemSetRequest {
                        item_id,
                        expected_version: v.get("expected_version").and_then(Value::as_i64),
                        status,
                        comment: v.get("comment").and_then(Value::as_str).map(str::to_string),
                        waiting_note: v
                            .get("waiting_note")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        actor: v
                            .get("actor")
                            .and_then(Value::as_str)
                            .unwrap_or("owner")
                            .to_string(),
                        questions,
                    })
                    .map(|item| (200, "OK", json!({ "item": item })))
                }
                "comment" => orch
                    .item_comment(
                        item_id,
                        v.get("actor").and_then(Value::as_str).unwrap_or("owner"),
                        v.get("message").and_then(Value::as_str).unwrap_or(""),
                    )
                    .map(|detail| (200, "OK", json!(detail))),
                "link" => orch
                    .item_link(
                        item_id,
                        v.get("kind").and_then(Value::as_str).unwrap_or(""),
                        v.get("target").and_then(Value::as_str).unwrap_or(""),
                        v.get("label").and_then(Value::as_str),
                        v.get("state").and_then(Value::as_str).unwrap_or("open"),
                        v.get("actor").and_then(Value::as_str).unwrap_or("owner"),
                    )
                    .map(|link| (200, "OK", json!({ "link": link }))),
                "answer" => {
                    let mut answers = Vec::new();
                    if let Some(arr) = v.get("answers").and_then(Value::as_array) {
                        for av in arr {
                            let qid = av.get("question_id").and_then(Value::as_u64).unwrap_or(0);
                            let selected_options: Vec<u32> = av
                                .get("selected_options")
                                .and_then(Value::as_array)
                                .map(|sa| {
                                    sa.iter()
                                        .filter_map(|x| x.as_u64().map(|n| n as u32))
                                        .collect()
                                })
                                .unwrap_or_default();
                            let custom_text = av
                                .get("custom_text")
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            answers.push(ItemAnswerInput {
                                question_id: qid,
                                selected_options,
                                custom_text,
                            });
                        }
                    } else if let Some(qid) = v.get("question_id").and_then(Value::as_u64) {
                        let selected_options: Vec<u32> = v
                            .get("selected_options")
                            .and_then(Value::as_array)
                            .map(|sa| {
                                sa.iter()
                                    .filter_map(|x| x.as_u64().map(|n| n as u32))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let custom_text = v
                            .get("custom_text")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        answers.push(ItemAnswerInput {
                            question_id: qid,
                            selected_options,
                            custom_text,
                        });
                    }
                    orch.item_answer(
                        item_id,
                        &answers,
                        v.get("actor").and_then(Value::as_str).unwrap_or("owner"),
                    )
                    .map(|r| {
                        (
                            200,
                            "OK",
                            json!({
                                "item": r.item,
                                "all_answered": r.all_answered,
                                "mail_emitted": r.mail_emitted,
                            }),
                        )
                    })
                }
                "done" | "cancel" => {
                    let target = if action == "done" {
                        ItemState::Done
                    } else {
                        ItemState::Canceled
                    };
                    orch.item_close(
                        item_id,
                        target,
                        v.get("expected_version").and_then(Value::as_i64),
                        v.get("force").and_then(Value::as_bool).unwrap_or(false),
                        v.get("reason").and_then(Value::as_str),
                        v.get("actor").and_then(Value::as_str).unwrap_or("owner"),
                    )
                    .map(|item| (200, "OK", json!({ "item": item })))
                }
                _ => return (404, "Not Found", json!({ "error": "not_found" })),
            };
            return match res {
                Ok(out) => {
                    if let Some(ui) = ui_state {
                        ui.items_version.fetch_add(1, Ordering::SeqCst);
                        if action == "answer" {
                            ui.mail_version.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    out
                }
                Err(e) => bots_err_response(e),
            };
        } else if let Some(item_id) = parse_u64_id(rest) {
            return if method == "GET" {
                match orch.item_show(item_id) {
                    Ok(detail) => (200, "OK", json!(detail)),
                    Err(e) => bots_err_response(e),
                }
            } else {
                (
                    405,
                    "Method Not Allowed",
                    json!({ "error": "method_not_allowed" }),
                )
            };
        }
        return (404, "Not Found", json!({ "error": "not_found" }));
    }

    // ---------------- /v1/worktrees ----------------
    if path == "/v1/worktrees" {
        return match method {
            "GET" => {
                let repo = query.get("repo").map(PathBuf::from);
                match worktree_list(home, repo.as_deref()) {
                    Ok(entries) => (200, "OK", json!({ "worktrees": entries })),
                    Err(e) => (400, "Bad Request", json!({ "error": e })),
                }
            }
            "POST" => {
                let v = match parse_json_obj(body) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                let placement = v
                    .get("placement")
                    .and_then(Value::as_str)
                    .and_then(|s| WorktreePlacement::from_str(s).ok())
                    .unwrap_or(WorktreePlacement::NewChild);
                let setup_mode = v
                    .get("setup")
                    .and_then(Value::as_str)
                    .and_then(|s| WorktreeSetupMode::from_str(s).ok())
                    .unwrap_or(WorktreeSetupMode::Skip);
                let req = WorktreeCreateRequest {
                    name: v["name"].as_str().unwrap_or("").to_string(),
                    repo_dir: PathBuf::from(v["repo"].as_str().unwrap_or(".")),
                    managed_root: v.get("root").and_then(Value::as_str).map(PathBuf::from),
                    branch: v.get("branch").and_then(Value::as_str).map(str::to_string),
                    base_branch: v
                        .get("base_branch")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    placement,
                    parent_worktree_id: v
                        .get("parent_worktree_id")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    bot_slug: v.get("bot").and_then(Value::as_str).map(str::to_string),
                    setup_mode,
                };
                match worktree_create(home, &req) {
                    Ok(res) => {
                        if let Some(ui) = ui_state {
                            ui.workers_version.fetch_add(1, Ordering::SeqCst);
                        }
                        (201, "Created", json!(res))
                    }
                    Err(e) => (400, "Bad Request", json!({ "error": e })),
                }
            }
            _ => (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            ),
        };
    }

    if path == "/v1/worktrees/prune" {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = match parse_json_obj(body) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let repo = v.get("repo").and_then(Value::as_str).map(PathBuf::from);
        return match worktree_prune(home, repo.as_deref()) {
            Ok(rep) => {
                if let Some(ui) = ui_state {
                    ui.workers_version.fetch_add(1, Ordering::SeqCst);
                }
                (200, "OK", json!(rep))
            }
            Err(e) => (400, "Bad Request", json!({ "error": e })),
        };
    }

    if let Some(sel) = path.strip_prefix("/v1/worktrees/") {
        if let Some(wt_id) = sel.strip_suffix("/rm") {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let v = match parse_json_obj(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            return match worktree_remove(
                home,
                wt_id,
                v.get("force").and_then(Value::as_bool).unwrap_or(false),
                v.get("delete_branch")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                v.get("run_archive_hook")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ) {
                Ok(res) => {
                    if let Some(ui) = ui_state {
                        ui.workers_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!(res))
                }
                Err(e) => (409, "Conflict", json!({ "error": e })),
            };
        }
        if method == "DELETE" {
            let force = query.get("force").is_some_and(|s| s == "1" || s == "true");
            let delete_branch = query
                .get("delete_branch")
                .is_some_and(|s| s == "1" || s == "true");
            return match worktree_remove(home, sel, force, delete_branch, false) {
                Ok(res) => {
                    if let Some(ui) = ui_state {
                        ui.workers_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!(res))
                }
                Err(e) => (409, "Conflict", json!({ "error": e })),
            };
        }
        return (404, "Not Found", json!({ "error": "not_found" }));
    }

    // ---------------- /v1/orchestration/* ----------------
    if let Some(sub) = path.strip_prefix("/v1/orchestration/") {
        return match (method, sub) {
            ("GET", "runs") => match orch.orch_run_list(100) {
                Ok(runs) => (200, "OK", json!({ "runs": runs })),
                Err(e) => bots_err_response(e),
            },
            ("POST", "runs") => {
                let v = match parse_json_obj(body) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                match orch.orch_run_create(
                    v["objective"].as_str().unwrap_or(""),
                    v.get("bot").and_then(Value::as_str),
                    v.get("coordinator_id").and_then(Value::as_str),
                ) {
                    Ok(run) => (201, "Created", json!({ "run": run })),
                    Err(e) => bots_err_response(e),
                }
            }
            ("GET", "workers") => {
                let rid = query
                    .get("run_id")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty());
                match orch.orch_worker_list(rid) {
                    Ok(workers) => (200, "OK", json!({ "workers": workers })),
                    Err(e) => bots_err_response(e),
                }
            }
            ("POST", "workers/start") => {
                let v = match parse_json_obj(body) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                let req = WorkerStartRequest {
                    run_id: v.get("run_id").and_then(Value::as_str).map(str::to_string),
                    task_id: v.get("task_id").and_then(Value::as_str).map(str::to_string),
                    parent_dispatch_id: v
                        .get("parent_dispatch_id")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    bot_slug: v
                        .get("bot")
                        .and_then(Value::as_str)
                        .unwrap_or("secretary")
                        .to_string(),
                    agent: v.get("agent").and_then(Value::as_str).map(str::to_string),
                    command: v
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    worktree_id: v
                        .get("worktree_id")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    worktree_path: v
                        .get("worktree_path")
                        .and_then(Value::as_str)
                        .unwrap_or(".")
                        .to_string(),
                    item_id: v.get("item_id").and_then(Value::as_u64),
                    prompt: v.get("prompt").and_then(Value::as_str).map(str::to_string),
                    wait: v.get("wait").and_then(Value::as_bool).unwrap_or(false),
                    force_spawn_fail_for_test: false,
                };
                match orch.orch_worker_start(&req) {
                    Ok(w) => {
                        if let Some(ui) = ui_state {
                            ui.workers_version.fetch_add(1, Ordering::SeqCst);
                            if req.item_id.is_some() {
                                ui.items_version.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        (201, "Created", json!({ "worker": w }))
                    }
                    Err(e) => bots_err_response(e),
                }
            }
            ("POST", s) if s.starts_with("workers/") && s.ends_with("/stop") => {
                let id = &s["workers/".len()..s.len() - "/stop".len()];
                match orch.orch_worker_stop(id) {
                    Ok(res) => {
                        if let Some(ui) = ui_state {
                            ui.workers_version.fetch_add(1, Ordering::SeqCst);
                            ui.mail_version.fetch_add(1, Ordering::SeqCst);
                        }
                        (200, "OK", json!(res))
                    }
                    Err(e) => bots_err_response(e),
                }
            }
            ("GET", s) if s.starts_with("workers/") => {
                let id = &s["workers/".len()..];
                match orch.orch_worker_status(id) {
                    Ok(w) => (200, "OK", json!({ "worker": w })),
                    Err(e) => bots_err_response(e),
                }
            }
            ("GET", "mail") => {
                let rid = query
                    .get("run_id")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty());
                let to = query
                    .get("to")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty());
                let unread = query.get("unread").is_some_and(|s| s == "1" || s == "true");
                let limit = query
                    .get("limit")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(100)
                    .min(500);
                match orch.orch_mail_list(rid, to, unread, limit) {
                    Ok(mail) => (200, "OK", json!({ "mail": mail })),
                    Err(e) => bots_err_response(e),
                }
            }
            ("POST", "mail/send") | ("POST", "send") => {
                let v = match parse_json_obj(body) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                let kind = v
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(|s| AgentMailKind::from_str(s).ok())
                    .unwrap_or(AgentMailKind::Status);
                let priority = v
                    .get("priority")
                    .and_then(Value::as_str)
                    .and_then(|s| MailPriority::from_str(s).ok())
                    .unwrap_or(MailPriority::Normal);
                let req = MailSendRequest {
                    run_id: v.get("run_id").and_then(Value::as_str).map(str::to_string),
                    task_id: v.get("task_id").and_then(Value::as_str).map(str::to_string),
                    dispatch_id: v
                        .get("dispatch_id")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    item_id: v.get("item_id").and_then(Value::as_u64),
                    thread_id: v
                        .get("thread_id")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    reply_to_id: v.get("reply_to_id").and_then(Value::as_u64),
                    from_addr: v
                        .get("from")
                        .and_then(Value::as_str)
                        .unwrap_or("owner")
                        .to_string(),
                    to_addr: v
                        .get("to")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    kind,
                    priority,
                    subject: v
                        .get("subject")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    body: v
                        .get("body")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    payload_json: v.get("payload").map(Value::to_string),
                };
                match orch.orch_mail_send(&req) {
                    Ok(m) => {
                        if let Some(ui) = ui_state {
                            ui.mail_version.fetch_add(1, Ordering::SeqCst);
                        }
                        (201, "Created", json!({ "mail": m }))
                    }
                    Err(e) => bots_err_response(e),
                }
            }
            ("POST", "mail/reply") | ("POST", "reply") => {
                let v = match parse_json_obj(body) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                let reply_to = v.get("reply_to_id").and_then(Value::as_u64).unwrap_or(0);
                let prio = v
                    .get("priority")
                    .and_then(Value::as_str)
                    .and_then(|s| MailPriority::from_str(s).ok());
                match orch.orch_mail_reply(
                    reply_to,
                    v.get("from").and_then(Value::as_str).unwrap_or("owner"),
                    v.get("body").and_then(Value::as_str).unwrap_or(""),
                    prio,
                ) {
                    Ok(m) => {
                        if let Some(ui) = ui_state {
                            ui.mail_version.fetch_add(1, Ordering::SeqCst);
                        }
                        (201, "Created", json!({ "mail": m }))
                    }
                    Err(e) => bots_err_response(e),
                }
            }
            _ => (404, "Not Found", json!({ "error": "not_found" })),
        };
    }

    // ---------------- /v1/automations ----------------
    if path == "/v1/automations/trigger-options" {
        return if method == "GET" {
            (
                200,
                "OK",
                json!({ "trigger_options": orch.automation_trigger_options() }),
            )
        } else {
            (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            )
        };
    }
    if path == "/v1/automations/watch-pr" {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = match parse_json_obj(body) {
            Ok(v) => v,
            Err(r) => return r,
        };
        return match orch.automation_watch_pr(
            v.get("bot").and_then(Value::as_str).unwrap_or("secretary"),
            v.get("pr").and_then(Value::as_str).unwrap_or(""),
            v.get("for").and_then(Value::as_str),
            v.get("by").and_then(Value::as_str),
            v.get("item_id").and_then(Value::as_u64),
            v.get("prompt").and_then(Value::as_str),
        ) {
            Ok(rule) => {
                if let Some(ui) = ui_state {
                    ui.automations_version.fetch_add(1, Ordering::SeqCst);
                }
                (201, "Created", json!({ "automation": rule }))
            }
            Err(e) => bots_err_response(e),
        };
    }
    if path == "/v1/automations/watch-workflow" {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = match parse_json_obj(body) {
            Ok(v) => v,
            Err(r) => return r,
        };
        return match orch.automation_watch_workflow(
            v.get("bot").and_then(Value::as_str).unwrap_or("secretary"),
            v.get("run_url").and_then(Value::as_str).unwrap_or(""),
            v.get("repo_id").and_then(Value::as_str),
            v.get("contains").and_then(Value::as_str),
            v.get("by").and_then(Value::as_str),
            v.get("item_id").and_then(Value::as_u64),
            v.get("prompt").and_then(Value::as_str),
        ) {
            Ok(rule) => {
                if let Some(ui) = ui_state {
                    ui.automations_version.fetch_add(1, Ordering::SeqCst);
                }
                (201, "Created", json!({ "automation": rule }))
            }
            Err(e) => bots_err_response(e),
        };
    }
    if path == "/v1/automations/tick" {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = match parse_json_obj(body) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let dry_run = v.get("dry_run").and_then(Value::as_bool).unwrap_or(true);
        return match orch.automation_tick(
            &AskOptions {
                dry_run,
                ..Default::default()
            },
            None,
        ) {
            Ok(rep) => {
                if let Some(ui) = ui_state {
                    ui.automations_version.fetch_add(1, Ordering::SeqCst);
                }
                (200, "OK", json!(rep))
            }
            Err(e) => bots_err_response(e),
        };
    }

    if path == "/v1/automations" {
        return match method {
            "GET" => {
                let bot = query
                    .get("bot")
                    .map(String::as_str)
                    .filter(|s| !s.is_empty());
                let kind = query
                    .get("kind")
                    .and_then(|s| AutomationKind::from_str(s).ok());
                match orch.automation_list(bot, kind) {
                    Ok(automations) => (200, "OK", json!({ "automations": automations })),
                    Err(e) => bots_err_response(e),
                }
            }
            "POST" => {
                let v = match parse_json_obj(body) {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                let req = AutomationCreateRequest {
                    bot_slug: v
                        .get("bot")
                        .and_then(Value::as_str)
                        .unwrap_or("secretary")
                        .to_string(),
                    name: v
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    prompt: v
                        .get("prompt")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    cron_expr: v.get("cron").and_then(Value::as_str).map(str::to_string),
                    every_ms: v.get("every_ms").and_then(Value::as_u64),
                    precheck_cmd: v
                        .get("precheck")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    precheck_timeout_secs: v.get("precheck_timeout_secs").and_then(Value::as_u64),
                    on_spec: v.get("on").and_then(Value::as_str).map(str::to_string),
                    once: v.get("once").and_then(Value::as_bool).unwrap_or(false),
                    by_iso: v.get("by").and_then(Value::as_str).map(str::to_string),
                    for_dur: v.get("for").and_then(Value::as_str).map(str::to_string),
                    item_id: v.get("item_id").and_then(Value::as_u64),
                    worktree_id: v
                        .get("worktree_id")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                };
                match orch.automation_create(&req) {
                    Ok(rule) => {
                        if let Some(ui) = ui_state {
                            ui.automations_version.fetch_add(1, Ordering::SeqCst);
                        }
                        (201, "Created", json!({ "automation": rule }))
                    }
                    Err(e) => bots_err_response(e),
                }
            }
            _ => (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            ),
        };
    }

    if let Some(rest) = path.strip_prefix("/v1/automations/") {
        if let Some((id, action)) = rest.split_once('/') {
            if method != "POST" {
                return (
                    405,
                    "Method Not Allowed",
                    json!({ "error": "method_not_allowed" }),
                );
            }
            let v = match parse_json_obj(body) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let res = match action {
                "pause" => orch
                    .automation_pause(id, v.get("reason").and_then(Value::as_str))
                    .map(|a| (200, "OK", json!({ "automation": a }))),
                "resume" => orch
                    .automation_resume(id)
                    .map(|a| (200, "OK", json!({ "automation": a }))),
                "remove" => orch
                    .automation_remove(id)
                    .map(|removed| (200, "OK", json!({ "removed": removed }))),
                _ => return (404, "Not Found", json!({ "error": "not_found" })),
            };
            return match res {
                Ok(out) => {
                    if let Some(ui) = ui_state {
                        ui.automations_version.fetch_add(1, Ordering::SeqCst);
                    }
                    out
                }
                Err(e) => bots_err_response(e),
            };
        }
        return match method {
            "GET" => match orch.automation_show(rest) {
                Ok((rule, runs)) => (200, "OK", json!({ "automation": rule, "runs": runs })),
                Err(e) => bots_err_response(e),
            },
            "DELETE" => match orch.automation_remove(rest) {
                Ok(removed) => {
                    if let Some(ui) = ui_state {
                        ui.automations_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!({ "removed": removed }))
                }
                Err(e) => bots_err_response(e),
            },
            _ => (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            ),
        };
    }

    // ---------------- /v1/events/ingest ----------------
    if path == "/v1/events/ingest" {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = match parse_json_obj(body) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let ev = IngestedEvent {
            event_id: v
                .get("event_id")
                .and_then(Value::as_str)
                .map(str::to_string),
            source: v
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            event: v
                .get("event")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            subject: v.get("subject").and_then(Value::as_str).map(str::to_string),
            from: v.get("from").and_then(Value::as_str).map(str::to_string),
            repo: v.get("repo").and_then(Value::as_str).map(str::to_string),
            run: v.get("run").and_then(Value::as_str).map(str::to_string),
            text: v.get("text").and_then(Value::as_str).map(str::to_string),
            from_owner: v
                .get("from_owner")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            payload: v.get("payload").cloned().unwrap_or_else(|| json!({})),
        };
        if ev.source.trim().is_empty() || ev.event.trim().is_empty() {
            return (
                400,
                "Bad Request",
                json!({ "error": "source and event are required" }),
            );
        }
        let dry_run = v.get("dry_run").and_then(Value::as_bool).unwrap_or(true);
        return match orch.automation_ingest_event(
            &ev,
            &AskOptions {
                dry_run,
                ..Default::default()
            },
        ) {
            Ok(rep) => {
                if let Some(ui) = ui_state {
                    if rep.fired_count > 0 {
                        ui.automations_version.fetch_add(1, Ordering::SeqCst);
                        ui.items_version.fetch_add(1, Ordering::SeqCst);
                        ui.mail_version.fetch_add(1, Ordering::SeqCst);
                    }
                }
                (200, "OK", json!(rep))
            }
            Err(e) => bots_err_response(e),
        };
    }

    (404, "Not Found", json!({ "error": "not_found" }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bind_server, serve_with_listener, ServeConfig};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::thread;

    #[test]
    fn events_ingest_requires_bearer_auth_and_fires_matching_wait() {
        let base = std::env::temp_dir().join(format!(
            "jeo-w1-api-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let home = BotHome::new(base.clone());
        let token = "WAVE1_TEST_TOKEN_0123456789ABCDEF0123".to_string();
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some(token.clone()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
            scheduler_tick_secs: crate::DEFAULT_SCHEDULER_TICK_SECS,
        };
        let (listener, addr, tok) = bind_server(home.clone(), &cfg).unwrap();
        let srv = thread::spawn(move || {
            let _ = serve_with_listener(home, listener, tok, 100, Some(3));
        });

        let orch = BotOrchestrator::new(BotHome::new(base.clone()));
        orch.automation_watch_pr("alpha", "org/repo#12", None, None, None, None)
            .unwrap();

        let post = |auth: Option<&str>, body_s: &str| -> String {
            let mut s = TcpStream::connect(addr).unwrap();
            let auth_hdr = auth
                .map(|a| format!("Authorization: Bearer {a}\r\n"))
                .unwrap_or_default();
            let req = format!(
                "POST /v1/events/ingest HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{auth_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_s}",
                addr.port(),
                body_s.len()
            );
            s.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            resp
        };

        let body = r#"{"event_id":"ev1","source":"github","event":"ci_finished","subject":"org/repo#12","from_owner":false,"dry_run":true}"#;
        let r_unauth = post(None, body);
        assert!(r_unauth.starts_with("HTTP/1.1 401"), "{r_unauth}");

        let r_ok = post(Some(&token), body);
        assert!(r_ok.starts_with("HTTP/1.1 200"), "{r_ok}");
        assert!(r_ok.contains("\"fired_count\":1"), "{r_ok}");

        // Second identical event must not re-fire once wait
        let r_dup = post(Some(&token), body);
        assert!(r_dup.starts_with("HTTP/1.1 200"), "{r_dup}");
        assert!(r_dup.contains("\"fired_count\":0"), "{r_dup}");

        let _ = srv.join();
        let _ = std::fs::remove_dir_all(&base);
    }
}
