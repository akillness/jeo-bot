//! MCP Server mode (`stdio` + loopback HTTP with constant-time bearer auth).
//!
//! - Read-only by default; `jeo_item_comment` is write-gated behind `allow_writes = true`.
//! - All outputs pass through secret/PII redaction and prompt-fence sanitization.
//! - JSON-RPC 2.0 methods: `initialize`, `tools/list`, `tools/call`,
//!   `resources/list`, `resources/read`, `prompts/list`.

use crate::{
    sanitize_mcp_json_value, McpError, MAX_MCP_FRAME_BYTES, MAX_MCP_HEADER_BYTES,
    MCP_PROTOCOL_VERSION,
};
use jeo_bot_kg::{get_standalone_skill, list_standalone_skills, KgDb};
use jeo_bot_policy::{ct_eq, is_exact_loopback_host, redact_secrets_and_pii};
use jeo_bot_store::{now_iso, BotHome};
use jeo_bot_types::ItemState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_MCP_HTTP_CONCURRENT: usize = 64;
const MCP_HTTP_UNAUTH_HEADER_DEADLINE: Duration = Duration::from_secs(2);
const MCP_HTTP_REQ_DEADLINE: Duration = Duration::from_secs(10);
const MAX_DRAIN_BYTES: usize = 6 * 1024 * 1024;
const DRAIN_IDLE_TIMEOUT: Duration = Duration::from_millis(1500);
const DRAIN_TOTAL_BUDGET: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct McpServerOptions {
    pub allow_writes: bool,
}

/// Canonical path to `<JEO_BOT_HOME>/mcp-server.json` shared by Web UI and `jeo-bot mcp serve`.
pub fn mcp_server_config_path(home: &BotHome) -> std::path::PathBuf {
    home.root.join("mcp-server.json")
}

/// Loads `allow_writes` from `<JEO_BOT_HOME>/mcp-server.json` (fail-closed `false` when missing,
/// symlinked, unreadable, corrupt, or non-boolean).
pub fn load_mcp_server_allow_writes(home: &BotHome) -> bool {
    let path = mcp_server_config_path(home);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return false;
    }
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    v.get("allow_writes")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Exported canonical list of MCP server tool definitions for the Web UI (`GET /api/ui/mcp/server`).
pub fn mcp_server_tool_definitions() -> Value {
    tool_definitions()
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "jeo_items_list",
            "description": "List work items (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bot": { "type": "string" },
                    "status": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200 }
                }
            }
        },
        {
            "name": "jeo_item_show",
            "description": "Show a single item with events, links, and questions (read-only).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "integer", "minimum": 1 } }
            }
        },
        {
            "name": "jeo_item_comment",
            "description": "Append a comment to an item (write-gated: requires --allow-writes).",
            "inputSchema": {
                "type": "object",
                "required": ["id", "text"],
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "text": { "type": "string" },
                    "actor": { "type": "string" }
                }
            }
        },
        {
            "name": "jeo_kg_search",
            "description": "Search the isolated kg.db knowledge graph & episodic turns (read-only).",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "bot": { "type": "string" },
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                }
            }
        },
        {
            "name": "jeo_kg_timeline",
            "description": "List recent kg.db episodic turns (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bot": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                }
            }
        },
        {
            "name": "jeo_memory_search",
            "description": "Search state.db FTS5 recall memory entries (read-only).",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "bot": { "type": "string" },
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                }
            }
        },
        {
            "name": "jeo_skills_list",
            "description": "List standalone Orca-independent jeo-bot skills (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": { "bot": { "type": "string" } }
            }
        },
        {
            "name": "jeo_skill_get",
            "description": "Read a standalone skill SKILL.md or bounded reference file (read-only).",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string" },
                    "reference": { "type": "string" }
                }
            }
        },
        {
            "name": "jeo_orch_status",
            "description": "Show orchestrator bots, active workers, runs, and items summary (read-only).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "jeo_sessions_list",
            "description": "List persistent multi-turn provider sessions (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bot": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200 }
                }
            }
        }
    ])
}

fn ok_rpc(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err_rpc(id: Value, code: i64, msg: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": redact_secrets_and_pii(msg).text }
    })
}

fn tool_text_result(val: &Value, is_error: bool) -> Value {
    let clean = sanitize_mcp_json_value(val.clone());
    let text =
        redact_secrets_and_pii(&serde_json::to_string_pretty(&clean).unwrap_or_default()).text;
    json!({
        "isError": is_error,
        "content": [{ "type": "text", "text": text }]
    })
}

fn call_server_tool(
    home: &BotHome,
    name: &str,
    args: &Value,
    opts: &McpServerOptions,
) -> Result<Value, String> {
    match name {
        "jeo_items_list" => {
            let bot = args.get("bot").and_then(Value::as_str);
            let status = match args.get("status").and_then(Value::as_str) {
                Some(s) => Some(ItemState::from_str(s)?),
                None => None,
            };
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(50)
                .min(200);
            let db = home.open_db().map_err(|e| e.to_string())?;
            let items = db
                .list_items(bot, status, limit)
                .map_err(|e| e.to_string())?;
            let counts = db.item_counts().map_err(|e| e.to_string())?;
            Ok(json!({ "items": items, "counts": counts }))
        }
        "jeo_item_show" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "missing integer 'id'".to_string())?;
            let db = home.open_db().map_err(|e| e.to_string())?;
            let detail = db
                .get_item_detail(id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("item #{id} not found"))?;
            Ok(serde_json::to_value(detail).unwrap_or(Value::Null))
        }
        "jeo_item_comment" => {
            if !opts.allow_writes {
                return Err(
                    "write-gated tool 'jeo_item_comment' rejected (server started read-only; pass --allow-writes)"
                        .into(),
                );
            }
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "missing integer 'id'".to_string())?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "missing non-empty 'text'".to_string())?;
            // L5: Always record non-owner actor for MCP client writes.
            let actor = "mcp:client";
            let clean_text = redact_secrets_and_pii(text).text;
            // R2-H3: Enforce plugin on_item_change hook before mutating the DB via MCP.
            let phost = jeo_bot_plugins::PluginHost::new(home.clone());
            let hk = phost
                .dispatch_hook(
                    jeo_bot_types::PluginHookEvent::OnItemChange,
                    json!({
                        "action": "comment",
                        "source": "mcp",
                        "item_id": id,
                        "actor": actor,
                    }),
                )
                .map_err(|e| e.to_string())?;
            if !hk.allowed {
                let reason = hk
                    .outcomes
                    .iter()
                    .find_map(|o| o.reason.clone())
                    .unwrap_or_else(|| "denied by plugin on_item_change hook".to_string());
                return Err(format!("item comment blocked: {reason}"));
            }
            let db = home.open_db().map_err(|e| e.to_string())?;
            let ev = db
                .append_item_event(id, "commented", actor, &clean_text, None)
                .map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(ev).unwrap_or(Value::Null))
        }
        "jeo_kg_search" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing 'query'".to_string())?;
            let bot = args
                .get("bot")
                .and_then(Value::as_str)
                .unwrap_or("secretary");
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(10)
                .min(50);
            let kg = KgDb::open(&home.kg_db_path()).map_err(|e| e.to_string())?;
            let hits = kg
                .search_episodic_turns(bot, query, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "bot": bot, "hits": hits }))
        }
        "jeo_kg_timeline" => {
            let bot = args
                .get("bot")
                .and_then(Value::as_str)
                .unwrap_or("secretary");
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(20)
                .min(50);
            let kg = KgDb::open(&home.kg_db_path()).map_err(|e| e.to_string())?;
            // M9: Real chronological recent episodic turns query propagating DB errors.
            let turns = kg
                .list_recent_episodic_turns(bot, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "bot": bot, "timeline": turns }))
        }
        "jeo_memory_search" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing 'query'".to_string())?;
            let bot = args.get("bot").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(20)
                .min(50);
            let db = home.open_db().map_err(|e| e.to_string())?;
            let hits = db
                .search_memories(query, bot, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "memories": hits }))
        }
        "jeo_skills_list" => {
            let bot = args.get("bot").and_then(Value::as_str);
            let skills = list_standalone_skills(home, None, bot).map_err(|e| e.to_string())?;
            Ok(json!({ "skills": skills }))
        }
        "jeo_skill_get" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing 'name'".to_string())?;
            let reference = args.get("reference").and_then(Value::as_str);
            let detail =
                get_standalone_skill(home, None, name, reference).map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(detail).unwrap_or(Value::Null))
        }
        "jeo_orch_status" => {
            let db = home.open_db().map_err(|e| e.to_string())?;
            let bots = home.list_bots().unwrap_or_default();
            let runs = db.list_orch_runs(20).unwrap_or_default();
            let workers = db.list_worker_dispatches(None).unwrap_or_default();
            let counts = db.item_counts().ok();
            let sessions = db
                .list_provider_sessions(None, None, 20)
                .unwrap_or_default();
            Ok(json!({
                "timestamp": now_iso(),
                "bot_count": bots.len(),
                "run_count": runs.len(),
                "active_workers": workers.iter().filter(|w| w.state.is_active()).count(),
                "session_count": sessions.len(),
                "items_counts": counts
            }))
        }
        "jeo_sessions_list" => {
            let bot = args.get("bot").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(50)
                .min(200);
            let db = home.open_db().map_err(|e| e.to_string())?;
            let sessions = db
                .list_provider_sessions(bot, None, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "sessions": sessions }))
        }
        other => Err(format!("unknown tool '{other}'")),
    }
}

pub fn handle_mcp_jsonrpc_message(
    home: &BotHome,
    msg: &Value,
    opts: &McpServerOptions,
) -> Option<Value> {
    // L6: Support JSON-RPC 2.0 batch arrays cleanly.
    if let Some(arr) = msg.as_array() {
        if arr.is_empty() {
            return Some(err_rpc(Value::Null, -32600, "invalid empty batch request"));
        }
        let mut responses = Vec::new();
        for item in arr {
            if let Some(r) = handle_mcp_jsonrpc_single(home, item, opts) {
                responses.push(r);
            }
        }
        return if responses.is_empty() {
            None
        } else {
            Some(Value::Array(responses))
        };
    }
    handle_mcp_jsonrpc_single(home, msg, opts)
}

fn handle_mcp_jsonrpc_single(
    home: &BotHome,
    msg: &Value,
    opts: &McpServerOptions,
) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let id = msg.get("id").cloned();
    // Notifications have no `id`
    if id.is_none() || method == "notifications/initialized" {
        return None;
    }
    let id_val = id.unwrap_or(Value::Null);
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

    let resp = match method {
        "initialize" => ok_rpc(
            id_val,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "listChanged": false },
                    "prompts": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "jeo-bot-mcp-server",
                    "version": env!("CARGO_PKG_VERSION"),
                    "allow_writes": opts.allow_writes
                }
            }),
        ),
        "ping" => ok_rpc(id_val, json!({})),
        "tools/list" => ok_rpc(id_val, json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let tname = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_server_tool(home, tname, &args, opts) {
                Ok(v) => ok_rpc(id_val, tool_text_result(&v, false)),
                Err(e) => ok_rpc(id_val, tool_text_result(&json!({ "error": e }), true)),
            }
        }
        "resources/list" => {
            let mut resources = vec![
                json!({
                    "uri": "jeo-bot://items",
                    "name": "Items Inbox",
                    "mimeType": "application/json"
                }),
                json!({
                    "uri": "jeo-bot://sessions",
                    "name": "Persistent Provider Sessions",
                    "mimeType": "application/json"
                }),
                json!({
                    "uri": "jeo-bot://skills",
                    "name": "Standalone Skills",
                    "mimeType": "application/json"
                }),
            ];
            if let Ok(skills) = list_standalone_skills(home, None, None) {
                for s in skills {
                    resources.push(json!({
                        "uri": format!("jeo-bot://skills/{}", s.name),
                        "name": redact_secrets_and_pii(&s.name).text,
                        "description": redact_secrets_and_pii(&s.description).text,
                        "mimeType": "text/markdown"
                    }));
                }
            }
            ok_rpc(id_val, json!({ "resources": resources }))
        }
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            if uri == "jeo-bot://items" {
                let db = home.open_db();
                let data = db
                    .and_then(|d| d.list_items(None, None, 100))
                    .unwrap_or_default();
                ok_rpc(
                    id_val,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": redact_secrets_and_pii(&serde_json::to_string_pretty(&data).unwrap_or_default()).text
                        }]
                    }),
                )
            } else if uri == "jeo-bot://sessions" {
                let db = home.open_db();
                let data = db
                    .and_then(|d| d.list_provider_sessions(None, None, 100))
                    .unwrap_or_default();
                ok_rpc(
                    id_val,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": redact_secrets_and_pii(&serde_json::to_string_pretty(&data).unwrap_or_default()).text
                        }]
                    }),
                )
            } else if uri == "jeo-bot://skills" {
                let data = list_standalone_skills(home, None, None).unwrap_or_default();
                // M7: Redact ALL resources/read outputs including skills listing.
                ok_rpc(
                    id_val,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": redact_secrets_and_pii(&serde_json::to_string_pretty(&data).unwrap_or_default()).text
                        }]
                    }),
                )
            } else if let Some(skill_name) = uri.strip_prefix("jeo-bot://skills/") {
                match get_standalone_skill(home, None, skill_name, None) {
                    Ok(d) => ok_rpc(
                        id_val,
                        json!({
                            "contents": [{
                                "uri": uri,
                                "mimeType": "text/markdown",
                                "text": redact_secrets_and_pii(&d.content).text
                            }]
                        }),
                    ),
                    Err(e) => err_rpc(id_val, -32002, &e.to_string()),
                }
            } else {
                err_rpc(id_val, -32002, &format!("resource not found: {uri}"))
            }
        }
        "prompts/list" => ok_rpc(
            id_val,
            json!({
                "prompts": [
                    {
                        "name": "triage_open_items",
                        "description": "Summarize open items and needs-you decisions across bots."
                    },
                    {
                        "name": "review_active_sessions",
                        "description": "Inspect active persistent sessions and suggest compaction candidates."
                    }
                ]
            }),
        ),
        other => err_rpc(id_val, -32601, &format!("method not found: {other}")),
    };
    Some(resp)
}

/// Serve MCP JSON-RPC 2.0 over stdio (NDJSON and `Content-Length:` frames supported).
pub fn serve_mcp_stdio(home: &BotHome, opts: &McpServerOptions) -> Result<(), McpError> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut out = stdout.lock();

    loop {
        let mut line = Vec::new();
        let n = reader
            .by_ref()
            .take((MAX_MCP_FRAME_BYTES as u64) + 1)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if line.len() > MAX_MCP_FRAME_BYTES {
            return Err(McpError::Protocol(
                "MCP stdio frame exceeded 4 MiB cap".into(),
            ));
        }
        let text = String::from_utf8_lossy(&line);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (use_cl, payload_bytes) =
            if let Some(rest) = trimmed.to_ascii_lowercase().strip_prefix("content-length:") {
                let cl: usize = rest
                    .trim()
                    .parse()
                    .map_err(|_| McpError::Protocol("invalid Content-Length header".into()))?;
                if cl > MAX_MCP_FRAME_BYTES {
                    return Err(McpError::Protocol(
                        "Content-Length exceeded 4 MiB cap".into(),
                    ));
                }
                loop {
                    let mut hdr = String::new();
                    if reader.read_line(&mut hdr)? == 0 {
                        return Ok(());
                    }
                    if hdr.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0u8; cl];
                reader.read_exact(&mut body)?;
                (true, body)
            } else {
                (false, trimmed.as_bytes().to_vec())
            };

        let parsed: Value = match serde_json::from_slice(&payload_bytes) {
            Ok(v) => v,
            Err(e) => {
                let err = err_rpc(Value::Null, -32700, &format!("parse error: {e}"));
                let data = serde_json::to_vec(&err)?;
                out.write_all(&data)?;
                out.write_all(b"\n")?;
                out.flush()?;
                continue;
            }
        };
        if let Some(resp) = handle_mcp_jsonrpc_message(home, &parsed, opts) {
            let data = serde_json::to_vec(&resp)?;
            if use_cl {
                write!(out, "Content-Length: {}\r\n\r\n", data.len())?;
                out.write_all(&data)?;
            } else {
                out.write_all(&data)?;
                out.write_all(b"\n")?;
            }
            out.flush()?;
        }
    }
    Ok(())
}

pub fn validate_loopback_bind_addr(addr_str: &str) -> Result<SocketAddr, McpError> {
    let addr: SocketAddr = addr_str.parse().map_err(|e| {
        McpError::Policy(format!("invalid MCP HTTP listen address '{addr_str}': {e}"))
    })?;
    let is_loopback = match addr.ip() {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback(),
    };
    if !is_loopback || !is_exact_loopback_host(&addr.ip().to_string()) {
        return Err(McpError::Policy(format!(
            "MCP HTTP server strictly requires loopback bind (127.0.0.1 or ::1), got '{addr_str}'"
        )));
    }
    Ok(addr)
}

fn write_http_json_and_close(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    body: &Value,
    drain_bytes: usize,
) {
    let data = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        data.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&data);
    let _ = stream.flush();
    // H7 + R2-M6: Half-close write side and drain unread request bytes with generous idle gap
    // timeout (1500ms) and bounded total budget (4s) so split-write POST bodies arriving after
    // headers (>= 150ms..700ms) do NOT trigger TCP RST on 401/413/431 responses.
    let _ = stream.shutdown(Shutdown::Write);
    if drain_bytes == 0 {
        return;
    }
    let drain_deadline = Instant::now() + DRAIN_TOTAL_BUDGET;
    let mut drained = 0usize;
    let cap = drain_bytes.min(MAX_DRAIN_BYTES);
    let mut scratch = [0u8; 32768];
    while drained < cap {
        let rem = drain_deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        let _ = stream.set_read_timeout(Some(rem.min(DRAIN_IDLE_TIMEOUT)));
        match stream.read(&mut scratch) {
            Ok(0) => break,
            Ok(n) => drained = drained.saturating_add(n),
            Err(_) => break,
        }
    }
}

struct ConnSlotGuard(Arc<AtomicUsize>);
impl Drop for ConnSlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn spawn_http_conn(
    mut stream: TcpStream,
    home: BotHome,
    expected_token: String,
    opts: McpServerOptions,
    active_conns: Arc<AtomicUsize>,
) {
    loop {
        let cur = active_conns.load(Ordering::SeqCst);
        if cur >= MAX_MCP_HTTP_CONCURRENT {
            write_http_json_and_close(
                &mut stream,
                503,
                "Service Unavailable",
                &json!({"error":"server_busy"}),
                0,
            );
            return;
        }
        if active_conns
            .compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            break;
        }
    }
    let guard = ConnSlotGuard(active_conns);
    thread::spawn(move || {
        let _guard = guard;
        handle_http_conn(stream, &home, &expected_token, &opts);
    });
}

fn handle_http_conn(
    mut stream: TcpStream,
    home: &BotHome,
    expected_token: &str,
    opts: &McpServerOptions,
) {
    // H6 + R2-M7: Enforce a short 2s header+auth deadline before authentication succeeds
    // (preventing slow unauthenticated clients from pinning worker slots for 10s),
    // and keep the 10s whole-request deadline after auth.
    let auth_deadline = Instant::now() + MCP_HTTP_UNAUTH_HEADER_DEADLINE;
    let deadline = Instant::now() + MCP_HTTP_REQ_DEADLINE;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let hdr_end = loop {
        let rem = auth_deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            write_http_json_and_close(
                &mut stream,
                408,
                "Request Timeout",
                &json!({"error":"request_timeout"}),
                0,
            );
            return;
        }
        let _ = stream.set_read_timeout(Some(rem));
        match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break p + 4;
                }
                if raw.len() > MAX_MCP_HEADER_BYTES {
                    write_http_json_and_close(
                        &mut stream,
                        431,
                        "Headers Too Large",
                        &json!({"error":"headers_too_large"}),
                        MAX_DRAIN_BYTES,
                    );
                    return;
                }
            }
            Err(_) => {
                write_http_json_and_close(
                    &mut stream,
                    408,
                    "Request Timeout",
                    &json!({"error":"request_timeout"}),
                    0,
                );
                return;
            }
        }
    };
    let head_txt = String::from_utf8_lossy(&raw[..hdr_end]);
    let mut lines = head_txt.split("\r\n");
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut content_length: usize = 0;
    let mut has_transfer_encoding = false;
    let mut auth_header: Option<String> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "content-length" {
                content_length = vt.parse::<usize>().unwrap_or(0);
            } else if kl == "transfer-encoding" {
                has_transfer_encoding = true;
            } else if kl == "authorization" {
                auth_header = Some(vt.to_string());
            }
        }
    }
    let already_read_body = raw.len().saturating_sub(hdr_end);
    let unread_hint = if has_transfer_encoding {
        MAX_DRAIN_BYTES
    } else {
        content_length.saturating_sub(already_read_body)
    };
    if content_length > MAX_MCP_FRAME_BYTES {
        write_http_json_and_close(
            &mut stream,
            413,
            "Payload Too Large",
            &json!({"error":"body_too_large"}),
            unread_hint,
        );
        return;
    }

    let provided_tok = auth_header
        .as_deref()
        .and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        })
        .unwrap_or("");
    if !ct_eq(provided_tok.as_bytes(), expected_token.as_bytes()) {
        write_http_json_and_close(
            &mut stream,
            401,
            "Unauthorized",
            &json!({"error":"unauthorized"}),
            unread_hint,
        );
        return;
    }

    if method == "GET" && path == "/health" {
        write_http_json_and_close(
            &mut stream,
            200,
            "OK",
            &json!({"ok": true, "allow_writes": opts.allow_writes}),
            0,
        );
        return;
    }
    if method != "POST" || (path != "/mcp" && path != "/") {
        write_http_json_and_close(
            &mut stream,
            404,
            "Not Found",
            &json!({"error":"not_found"}),
            unread_hint,
        );
        return;
    }

    let mut body = raw[hdr_end..].to_vec();
    while body.len() < content_length {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            write_http_json_and_close(
                &mut stream,
                408,
                "Request Timeout",
                &json!({"error":"request_timeout"}),
                0,
            );
            return;
        }
        let _ = stream.set_read_timeout(Some(rem));
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
            Err(_) => {
                write_http_json_and_close(
                    &mut stream,
                    408,
                    "Request Timeout",
                    &json!({"error":"request_timeout"}),
                    0,
                );
                return;
            }
        }
    }
    body.truncate(content_length);
    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            write_http_json_and_close(
                &mut stream,
                400,
                "Bad Request",
                &err_rpc(Value::Null, -32700, &e.to_string()),
                0,
            );
            return;
        }
    };
    match handle_mcp_jsonrpc_message(home, &parsed, opts) {
        Some(resp) => write_http_json_and_close(&mut stream, 200, "OK", &resp, 0),
        None => write_http_json_and_close(&mut stream, 202, "Accepted", &json!({"ok": true}), 0),
    }
}

pub struct McpHttpServerHandle {
    pub local_addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl McpHttpServerHandle {
    pub fn shutdown(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.local_addr, Duration::from_millis(100));
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

pub fn start_mcp_http_server(
    home: BotHome,
    addr_str: &str,
    bearer_token: String,
    opts: McpServerOptions,
) -> Result<McpHttpServerHandle, McpError> {
    if bearer_token.trim().is_empty() {
        return Err(McpError::Policy(
            "MCP HTTP server requires a non-empty bearer token".into(),
        ));
    }
    let addr = validate_loopback_bind_addr(addr_str)?;
    let listener = TcpListener::bind(addr)?;
    let local_addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let shut_c = Arc::clone(&shutdown);
    let active_conns = Arc::new(AtomicUsize::new(0));

    let join = thread::spawn(move || {
        while !shut_c.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    spawn_http_conn(
                        stream,
                        home.clone(),
                        bearer_token.clone(),
                        opts.clone(),
                        Arc::clone(&active_conns),
                    );
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    });

    Ok(McpHttpServerHandle {
        local_addr,
        shutdown,
        join: Some(join),
    })
}

pub fn serve_mcp_http(
    home: BotHome,
    addr_str: &str,
    bearer_token: String,
    opts: McpServerOptions,
) -> Result<(), McpError> {
    if bearer_token.trim().is_empty() {
        return Err(McpError::Policy(
            "MCP HTTP server requires a non-empty bearer token".into(),
        ));
    }
    let addr = validate_loopback_bind_addr(addr_str)?;
    let listener = TcpListener::bind(addr)?;
    let bound = listener.local_addr()?;
    eprintln!(
        "jeo-bot MCP HTTP server listening on http://{bound}/mcp (allow_writes={})",
        opts.allow_writes
    );
    let active_conns = Arc::new(AtomicUsize::new(0));
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                spawn_http_conn(
                    stream,
                    home.clone(),
                    bearer_token.clone(),
                    opts.clone(),
                    Arc::clone(&active_conns),
                );
            }
            Err(e) => eprintln!("mcp accept error: {e}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::random_hex;

    #[test]
    fn mcp_server_http_enforces_loopback_bearer_auth_readonly_and_redaction() {
        let base = std::env::temp_dir().join(format!("jeo-mcpsrv-{}", random_hex(5).unwrap()));
        let home = BotHome::new(base.clone());
        home.init().unwrap();
        let db = home.open_db().unwrap();
        let item = db
            .create_item(
                "alpha",
                "Test secret sk-proj-SHOULDNOTLEAK1234567890",
                ItemState::Planned,
                "desc",
                "done",
                "bot",
            )
            .unwrap();
        drop(db);

        // Non-loopback bind strictly refused
        assert!(validate_loopback_bind_addr("0.0.0.0:7890").is_err());

        // Read-only server
        let tok = "test-mcp-bearer-token-12345".to_string();
        let srv = start_mcp_http_server(
            home.clone(),
            "127.0.0.1:0",
            tok.clone(),
            McpServerOptions {
                allow_writes: false,
            },
        )
        .unwrap();
        let addr = srv.local_addr;

        let post = |auth: Option<&str>, body: &Value| -> (u16, Value) {
            let mut s = TcpStream::connect(addr).unwrap();
            let raw = serde_json::to_vec(body).unwrap();
            let auth_line = auth
                .map(|t| format!("Authorization: Bearer {t}\r\n"))
                .unwrap_or_default();
            let req = format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n{auth_line}Content-Length: {}\r\nConnection: close\r\n\r\n",
                raw.len()
            );
            s.write_all(req.as_bytes()).unwrap();
            s.write_all(&raw).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            let status: u16 = resp
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            let (_, body_s) = resp.split_once("\r\n\r\n").unwrap();
            (status, serde_json::from_str(body_s).unwrap())
        };

        // 401 without token
        let (st, _) = post(None, &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}));
        assert_eq!(st, 401);

        // tools/list returns 10 tools
        let (st, list_v) = post(
            Some(&tok),
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        );
        assert_eq!(st, 200);
        assert_eq!(list_v["result"]["tools"].as_array().unwrap().len(), 10);

        // Secret redaction on jeo_items_list
        let (st, items_v) = post(
            Some(&tok),
            &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"jeo_items_list","arguments":{}}}),
        );
        assert_eq!(st, 200);
        assert!(!items_v.to_string().contains("SHOULDNOTLEAK1234567890"));

        // Write-gated jeo_item_comment rejected in read-only mode
        let (_, w_ro) = post(
            Some(&tok),
            &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"jeo_item_comment","arguments":{"id":item.id,"text":"hi"}}}),
        );
        assert_eq!(w_ro["result"]["isError"], json!(true));

        // Standalone skills list via MCP
        let (_, sk_v) = post(
            Some(&tok),
            &json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"jeo_skills_list","arguments":{}}}),
        );
        assert_eq!(sk_v["result"]["isError"], json!(false));
        assert!(sk_v.to_string().contains("git-worktree"));

        srv.shutdown();

        // Allow-writes server permits jeo_item_comment AND forces non-owner actor (L5)
        let wr_v = handle_mcp_jsonrpc_message(
            &home,
            &json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"jeo_item_comment","arguments":{"id":item.id,"text":"allowed comment","actor":"owner"}}}),
            &McpServerOptions { allow_writes: true },
        )
        .unwrap();
        assert_eq!(wr_v["result"]["isError"], json!(false));
        let detail = home
            .open_db()
            .unwrap()
            .get_item_detail(item.id)
            .unwrap()
            .unwrap();
        assert!(detail
            .events
            .iter()
            .any(|e| e.kind == "commented" && e.actor == "mcp:client"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mcp_http_rejects_large_401_413_split_writes_without_rst_and_survives_slowloris() {
        let base = std::env::temp_dir().join(format!("jeo-mcpsrv-h67-{}", random_hex(5).unwrap()));
        let home = BotHome::new(base.clone());
        home.init().unwrap();
        let tok = "test-mcp-bearer-h67-token".to_string();
        let srv = start_mcp_http_server(
            home.clone(),
            "127.0.0.1:0",
            tok.clone(),
            McpServerOptions {
                allow_writes: false,
            },
        )
        .unwrap();
        let addr = srv.local_addr;

        // H7: 20x 1 MiB POST 401 -> 0 connection resets, all return 401 JSON
        let big_1m = vec![b'x'; 1024 * 1024];
        for i in 0..20 {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let head = format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                big_1m.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&big_1m);
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            assert!(
                resp.starts_with("HTTP/1.1 401 "),
                "1MB 401 attempt {i} got: {}",
                resp.lines().next().unwrap_or("<empty>")
            );
        }

        // H7: 20x 5 MiB Content-Length 413 -> 0 resets, all return 413 JSON
        let chunk_5m = vec![b'y'; 5 * 1024 * 1024];
        for i in 0..20 {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let head = format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                chunk_5m.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&chunk_5m[..65536]);
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            assert!(
                resp.starts_with("HTTP/1.1 413 "),
                "5MB 413 attempt {i} got: {}",
                resp.lines().next().unwrap_or("<empty>")
            );
        }

        // H7: 20x split-write 401
        for i in 0..20 {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            s.write_all(b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n")
                .unwrap();
            s.write_all(b"Content-Length: 2\r\nConnection: close\r\n\r\n")
                .unwrap();
            s.write_all(b"{}").unwrap();
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            assert!(
                resp.starts_with("HTTP/1.1 401 "),
                "split-write 401 attempt {i} got: {}",
                resp.lines().next().unwrap_or("<empty>")
            );
        }

        // H6 + R2-M7: 16 idle unauthenticated connections must NOT starve authenticated requests into 503.
        let mut idles = Vec::new();
        for _ in 0..16 {
            let mut s = TcpStream::connect(addr).unwrap();
            s.write_all(b"POST /mcp HTTP/1.1\r\n").unwrap();
            idles.push(s);
        }
        let mut ok_conn = TcpStream::connect(addr).unwrap();
        ok_conn
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let req = format!(
            "GET /health HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {tok}\r\nConnection: close\r\n\r\n"
        );
        ok_conn.write_all(req.as_bytes()).unwrap();
        let mut ok_resp = String::new();
        ok_conn.read_to_string(&mut ok_resp).unwrap();
        assert!(ok_resp.starts_with("HTTP/1.1 200 "), "{ok_resp}");
        drop(idles);

        // R2-M6: delayed split-write 401 (200ms and 500ms header-to-body gap) returns clean 401 without RST.
        for gap_ms in [200u64, 500u64] {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let body = vec![b'z'; 16384];
            let head = format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).unwrap();
            s.flush().unwrap();
            thread::sleep(Duration::from_millis(gap_ms));
            let _ = s.write_all(&body);
            let mut resp = String::new();
            let _ = s.read_to_string(&mut resp);
            assert!(
                resp.starts_with("HTTP/1.1 401 "),
                "delayed {gap_ms}ms split-write 401 got: {}",
                resp.lines().next().unwrap_or("<empty>")
            );
        }

        srv.shutdown();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mcp_resources_redaction_timeline_and_batch_jsonrpc() {
        let base = std::env::temp_dir().join(format!("jeo-mcpsrv-m79-{}", random_hex(5).unwrap()));
        let home = BotHome::new(base.clone());
        home.init().unwrap();
        let db = home.open_db().unwrap();
        db.create_item(
            "alpha",
            "Item token ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890",
            ItemState::Planned,
            "desc",
            "done",
            "bot",
        )
        .unwrap();
        drop(db);

        // M9: populate a real episodic turn in kg.db and verify jeo_kg_timeline returns it
        let kg = KgDb::open(&home.kg_db_path()).unwrap();
        kg.record_episodic_turn("alpha", "sess_1", "user", "real timeline marker")
            .unwrap();
        drop(kg);

        let ro = McpServerOptions {
            allow_writes: false,
        };
        // M7: resources/read redacts secrets
        let read_v = handle_mcp_jsonrpc_message(
            &home,
            &json!({"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"jeo-bot://items"}}),
            &ro,
        )
        .unwrap();
        assert!(!read_v
            .to_string()
            .contains("ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890"));

        // M9: jeo_kg_timeline returns actual turn
        let tl_v = handle_mcp_jsonrpc_message(
            &home,
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"jeo_kg_timeline","arguments":{"bot":"alpha","limit":5}}}),
            &ro,
        )
        .unwrap();
        assert!(tl_v.to_string().contains("real timeline marker"));

        // L6: empty batch returns -32600; non-empty batch returns array response
        let empty_batch = handle_mcp_jsonrpc_message(&home, &json!([]), &ro).unwrap();
        assert_eq!(empty_batch["error"]["code"], json!(-32600));
        let batch = handle_mcp_jsonrpc_message(
            &home,
            &json!([
                {"jsonrpc":"2.0","id":10,"method":"ping"},
                {"jsonrpc":"2.0","method":"notifications/initialized"},
                {"jsonrpc":"2.0","id":11,"method":"tools/list"}
            ]),
            &ro,
        )
        .unwrap();
        let arr = batch.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["id"], json!(10));
        assert_eq!(arr[1]["id"], json!(11));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn load_mcp_server_allow_writes_fails_closed_and_reads_config() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-mcp-cfg-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.clone());
        home.init().unwrap();
        let cfg = mcp_server_config_path(&home);

        // Missing -> false
        assert!(!load_mcp_server_allow_writes(&home));
        // Corrupt -> false
        std::fs::write(&cfg, "{bad json").unwrap();
        assert!(!load_mcp_server_allow_writes(&home));
        // Non-boolean -> false
        std::fs::write(&cfg, r#"{"allow_writes":"true"}"#).unwrap();
        assert!(!load_mcp_server_allow_writes(&home));
        // Explicit false -> false
        std::fs::write(&cfg, r#"{"allow_writes":false}"#).unwrap();
        assert!(!load_mcp_server_allow_writes(&home));
        // Explicit true -> true
        std::fs::write(&cfg, r#"{"allow_writes":true}"#).unwrap();
        assert!(load_mcp_server_allow_writes(&home));

        // Symlink -> fail closed false
        #[cfg(unix)]
        {
            let target = base.join("other.json");
            std::fs::write(&target, r#"{"allow_writes":true}"#).unwrap();
            std::fs::remove_file(&cfg).unwrap();
            std::os::unix::fs::symlink(&target, &cfg).unwrap();
            assert!(!load_mcp_server_allow_writes(&home));
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
