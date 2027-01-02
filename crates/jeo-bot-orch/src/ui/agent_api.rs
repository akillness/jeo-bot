//! Stage 1 Web UI REST endpoints for:
//! - Dedicated Agent Layer (`POST /api/ui/agent/dispatch`, `GET /api/ui/agent/runs/<id>`,
//!   `POST /api/ui/agent/runs/<id>/steer`)
//! - Persistent Todos (`GET/POST /api/ui/todos`, `POST /api/ui/todos/<id>/toggle`,
//!   `POST /api/ui/todos/<id>/rm`)
//! - Live task steering (`POST /api/ui/tasks/<id>/steer`)
//! - Official CLI login launcher (`POST /api/ui/agents/login`)

use super::broadcast::BroadcastHub;
use super::*;
use jeo_bot_ai::resolve_cli_agent_binary;
use jeo_bot_bots::{
    AgentDispatchRequest, AgentTelemetryEvent, IntentCapability, SteerCommand,
    StepTelemetryPublisher,
};
use jeo_bot_types::CliAgentKind;
use std::io::BufRead;
use std::process::{Command, Stdio};
use std::sync::mpsc;

const ALLOWED_LOGIN_AGENTS: &[&str] =
    &["claude", "codex", "agy", "gemini", "kimi", "opencode", "pi"];

struct BroadcastTelemetry {
    hub: BroadcastHub,
}

impl StepTelemetryPublisher for BroadcastTelemetry {
    fn publish(&self, event: AgentTelemetryEvent) {
        let ev_type = event.event_type.clone();
        let payload = json!(event);
        self.hub.publish_json(&ev_type, &payload);
    }
}

pub(super) fn is_csrf_post_route(path: &str) -> bool {
    path == "/api/ui/todos" || is_post_only_route(path)
}

pub(super) fn is_post_only_route(path: &str) -> bool {
    matches!(path, "/api/ui/agent/dispatch" | "/api/ui/agents/login")
        || (path.starts_with("/api/ui/agent/runs/") && path.ends_with("/steer"))
        || (path.starts_with("/api/ui/tasks/") && path.ends_with("/steer"))
        || (path.starts_with("/api/ui/todos/")
            && (path.ends_with("/toggle") || path.ends_with("/rm")))
}

pub(super) fn is_get_only_route(path: &str) -> bool {
    path.strip_prefix("/api/ui/agent/runs/")
        .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
}

pub(super) fn handle_agent_dispatch(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = make_orch(home, ui_state);
    let bot_slug = parsed
        .get("bot")
        .or_else(|| parsed.get("bot_slug"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| ui_state.active_bot.clone())
        .or_else(|| {
            orch.list_bots()
                .ok()
                .and_then(|l| l.into_iter().next().map(|b| b.slug))
        })
        .unwrap_or_default();
    if bot_slug.is_empty() || validate_bot_slug(&bot_slug).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_or_missing_bot" }),
            &[],
            Some(server_token),
        );
    }
    let prompt_raw = parsed.get("prompt").and_then(Value::as_str).unwrap_or("");
    let prompt = sanitize_and_redact_text(prompt_raw, Some(server_token))
        .trim()
        .to_string();
    if prompt.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "prompt_cannot_be_empty" }),
            &[],
            Some(server_token),
        );
    }
    let force_capability = parsed
        .get("capability")
        .and_then(Value::as_str)
        .and_then(IntentCapability::parse_strict);
    let req = AgentDispatchRequest {
        bot_slug,
        prompt,
        session_id: parsed
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        tool_override: parsed
            .get("tool")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        model_override: parsed
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        provider_override: parsed
            .get("provider")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        force_capability,
        dry_run: parsed
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(ui_state.dry_run),
        owner_confirmed: parsed
            .get("owner_confirmed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        url: parsed
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        cua_action: parsed
            .get("cua_action")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        selector: parsed
            .get("selector")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        input_text: parsed
            .get("input_text")
            .and_then(Value::as_str)
            .map(str::to_string),
        field_type: parsed
            .get("field_type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        allow_loopback: parsed
            .get("allow_loopback")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        step_budget: parsed
            .get("step_budget")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok()),
        subagent_roles: parsed
            .get("subagent_roles")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            }),
    };

    let telemetry = Arc::new(BroadcastTelemetry {
        hub: ui_state.broadcast.clone(),
    });
    let layer = orch.agent_layer(telemetry);
    let accepted = match layer.begin_dispatch(&req) {
        Ok(a) => a,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };

    let run_id_bg = accepted.run_id.clone();
    let intent_bg = accepted.initial_intent.clone();
    let home_bg = home.clone();
    let bcast_bg = ui_state.broadcast.clone();
    let bins_bg = ui_state.agent_bins.clone();
    let _ = thread::Builder::new()
        .name("jbs-agent-run".to_string())
        .spawn(move || {
            let orch_bg = BotOrchestrator::new(home_bg).with_binary_overrides(bins_bg);
            let tel = Arc::new(BroadcastTelemetry { hub: bcast_bg });
            let bg_layer = orch_bg.agent_layer(tel);
            let _ = bg_layer.execute_run(&run_id_bg, &req, &intent_bg);
        });

    write_ui_json_scrub(
        stream,
        202,
        "Accepted",
        &json!(accepted),
        &[],
        Some(server_token),
    )
}

pub(super) fn handle_agent_run_get(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    run_id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(run_id) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_run_id" }),
            &[],
            Some(server_token),
        );
    }
    let orch = make_orch(home, ui_state);
    let tel = Arc::new(BroadcastTelemetry {
        hub: ui_state.broadcast.clone(),
    });
    match orch.agent_layer(tel).get_run_detail(run_id) {
        Ok(detail) => {
            write_ui_json_scrub(stream, 200, "OK", &json!(detail), &[], Some(server_token))
        }
        Err(msg) if msg.contains("not found") => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        ),
        Err(msg) => write_ui_json_scrub(
            stream,
            500,
            "Internal Server Error",
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        ),
    }
}

pub(super) fn handle_agent_run_steer(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    run_id: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(run_id) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_run_id" }),
            &[],
            Some(server_token),
        );
    }
    let cmd: SteerCommand = match serde_json::from_slice(body) {
        Ok(c) => c,
        Err(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_steer_command" }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = make_orch(home, ui_state);
    let tel = Arc::new(BroadcastTelemetry {
        hub: ui_state.broadcast.clone(),
    });
    match orch
        .agent_layer(tel)
        .steer_run(run_id, &cmd, "owner_web_ui")
    {
        Ok(detail) => {
            write_ui_json_scrub(stream, 200, "OK", &json!(detail), &[], Some(server_token))
        }
        Err(msg) if msg.contains("not found") => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        ),
        Err(msg) => write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        ),
    }
}

pub(super) fn handle_task_steer(
    _home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    task_id: u64,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let cmd: SteerCommand = match serde_json::from_slice(body) {
        Ok(c) => c,
        Err(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_steer_command" }),
                &[],
                Some(server_token),
            );
        }
    };
    let Some(ref exec) = ui_state.executor else {
        return write_ui_json_scrub(
            stream,
            503,
            "Service Unavailable",
            &json!({ "error": "executor_unavailable" }),
            &[],
            Some(server_token),
        );
    };
    match exec.steer_task(task_id, &cmd) {
        Ok(task) => {
            let safe_task = sanitize_task_for_ui_with_home(_home, &task);
            ui_state.broadcast.publish_json(
                "agent_recovery_applied",
                &json!({
                    "run_id": format!("task-{task_id}"),
                    "task_id": task_id,
                    "step_index": 0,
                    "step_name": cmd.action_name(),
                    "elapsed_ms": task.latency_ms.unwrap_or(0),
                    "mascot_state": if task.state == TaskState::Done { "done" } else { "thinking" },
                    "speech": format!("Applied {} to #{task_id}", cmd.action_name()),
                    "task": safe_task,
                }),
            );
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "action": cmd.action_name(), "task": safe_task }),
                &[],
                Some(server_token),
            )
        }
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            )
        }
    }
}

pub(super) fn handle_todos_list(
    home: &BotHome,
    stream: &UiStream,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let bot = query.get("bot").map(|s| s.trim()).filter(|s| !s.is_empty());
    match home.open_db().and_then(|db| db.list_todo_items(bot, 200)) {
        Ok(todos) => write_ui_json_scrub(
            stream,
            200,
            "OK",
            &json!({ "todos": todos }),
            &[],
            Some(server_token),
        ),
        Err(e) => write_ui_json_scrub(
            stream,
            500,
            "Internal Server Error",
            &json!({ "error": e.to_string() }),
            &[],
            Some(server_token),
        ),
    }
}

pub(super) fn handle_todos_create(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
                Some(server_token),
            );
        }
    };
    let title = parsed
        .get("title")
        .and_then(Value::as_str)
        .map(|s| {
            sanitize_and_redact_text(s, Some(server_token))
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    if title.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "title_cannot_be_empty" }),
            &[],
            Some(server_token),
        );
    }
    let body_text = parsed
        .get("body")
        .and_then(Value::as_str)
        .map(|s| sanitize_and_redact_text(s, Some(server_token)))
        .unwrap_or_default();
    let bot_slug = parsed
        .get("bot")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| ui_state.active_bot.clone())
        .unwrap_or_else(|| "default".to_string());
    let due_at = parsed
        .get("due_at")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match home
        .open_db()
        .and_then(|db| db.create_todo_item(&bot_slug, &title, &body_text, due_at, None))
    {
        Ok(todo) => {
            ui_state
                .broadcast
                .publish_json("todo_update", &json!({ "todo": todo }));
            write_ui_json_scrub(
                stream,
                201,
                "Created",
                &json!({ "todo": todo }),
                &[],
                Some(server_token),
            )
        }
        Err(e) => write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": e.to_string() }),
            &[],
            Some(server_token),
        ),
    }
}

pub(super) fn handle_todo_toggle(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(id) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_todo_id" }),
            &[],
            Some(server_token),
        );
    }
    match home.open_db().and_then(|db| db.toggle_todo_item(id)) {
        Ok(todo) => {
            ui_state
                .broadcast
                .publish_json("todo_update", &json!({ "todo": todo }));
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "todo": todo }),
                &[],
                Some(server_token),
            )
        }
        Err(e) => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": e.to_string() }),
            &[],
            Some(server_token),
        ),
    }
}

pub(super) fn handle_todo_rm(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(id) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_todo_id" }),
            &[],
            Some(server_token),
        );
    }
    match home.open_db().and_then(|db| db.delete_todo_item(id)) {
        Ok(true) => {
            ui_state
                .broadcast
                .publish_json("todo_update", &json!({ "removed": id }));
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "removed": true, "id": id }),
                &[],
                Some(server_token),
            )
        }
        Ok(false) => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": "todo_not_found" }),
            &[],
            Some(server_token),
        ),
        Err(e) => write_ui_json_scrub(
            stream,
            500,
            "Internal Server Error",
            &json!({ "error": e.to_string() }),
            &[],
            Some(server_token),
        ),
    }
}

/// Spawn an official allow-listed CLI login command cleanly in the background.
/// Never leaks secrets/tokens; only returns safe status, login hint, and any HTTPS auth URL.
pub(super) fn handle_agents_login(
    _home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_agent = parsed
        .get("agent")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_LOGIN_AGENTS.contains(&raw_agent.as_str()) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "unsupported_agent" }),
            &[],
            Some(server_token),
        );
    }
    let Some(kind) = CliAgentKind::from_str(&raw_agent).ok() else {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "unsupported_agent" }),
            &[],
            Some(server_token),
        );
    };
    let override_bin = ui_state.agent_bins.bins.get(&kind).map(String::as_str);
    let bin = resolve_cli_agent_binary(kind, override_bin);
    let args: Vec<&str> = match kind {
        CliAgentKind::Claude => vec!["auth", "login"],
        CliAgentKind::Codex => vec!["login"],
        CliAgentKind::Agy => vec!["auth", "login"],
        CliAgentKind::Gemini => vec!["auth", "login"],
        CliAgentKind::Kimi => vec!["login"],
        CliAgentKind::OpenCode => vec!["auth", "login"],
        CliAgentKind::Pi => vec!["auth", "login"],
        CliAgentKind::Jeo => vec!["auth", "login"],
    };
    let mut cmd = Command::new(&bin);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": false,
                    "agent": kind.as_str(),
                    "status": "not_installed",
                    "login_hint": kind.login_hint(),
                    "instructions": format!("Run `{}` in a terminal ({e}).", kind.login_hint()),
                }),
                &[],
                Some(server_token),
            );
        }
    };

    let (tx, rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        let tx_out = tx.clone();
        let _ = thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines().take(20).flatten() {
                let _ = tx_out.send(line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let tx_err = tx;
        let _ = thread::spawn(move || {
            for line in std::io::BufReader::new(stderr).lines().take(20).flatten() {
                let _ = tx_err.send(line);
            }
        });
    }
    let deadline = Instant::now() + Duration::from_millis(400);
    let mut lines = Vec::new();
    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(rem) {
            Ok(line) => lines.push(sanitize_agent_text(&redact_secrets(&line).text)),
            Err(_) => break,
        }
    }
    let auth_url = lines.iter().find_map(|l| {
        l.split_whitespace()
            .find(|tok| tok.starts_with("https://") || tok.starts_with("http://127.0.0.1"))
            .map(|tok| tok.trim_end_matches(&[')', '.', ','][..]).to_string())
    });
    let exited_ok = child.try_wait().ok().flatten().map(|s| s.success());
    let _ = thread::spawn(move || {
        let _ = child.wait();
    });

    let instructions = if !lines.is_empty() {
        lines.join("\n")
    } else {
        format!(
            "Started `{}` login flow. Follow prompts or run `{}`.",
            kind.as_str(),
            kind.login_hint()
        )
    };
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({
            "ok": exited_ok.unwrap_or(true),
            "agent": kind.as_str(),
            "status": match exited_ok {
                Some(true) => "completed",
                Some(false) => "exited_nonzero",
                None => "launched",
            },
            "auth_url": auth_url,
            "instructions": instructions,
            "login_hint": kind.login_hint(),
        }),
        &[],
        Some(server_token),
    )
}
