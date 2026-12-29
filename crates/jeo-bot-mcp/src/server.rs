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
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct McpServerOptions {
    pub allow_writes: bool,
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
            let actor = args
                .get("actor")
                .and_then(Value::as_str)
                .unwrap_or("mcp:client");
            let clean_text = redact_secrets_and_pii(text).text;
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
            let turns = kg
                .search_episodic_turns(bot, "a", limit)
                .unwrap_or_default();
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
                        "name": s.name,
                        "description": s.description,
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
                ok_rpc(
                    id_val,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": serde_json::to_string_pretty(&data).unwrap_or_default()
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

fn write_http_json(stream: &mut TcpStream, status: u16, reason: &str, body: &Value) {
    let data = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        data.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&data);
    let _ = stream.flush();
}

fn handle_http_conn(
    mut stream: TcpStream,
    home: &BotHome,
    expected_token: &str,
    opts: &McpServerOptions,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let hdr_end = loop {
        match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break p + 4;
                }
                if raw.len() > MAX_MCP_HEADER_BYTES {
                    write_http_json(
                        &mut stream,
                        431,
                        "Headers Too Large",
                        &json!({"error":"headers_too_large"}),
                    );
                    return;
                }
            }
            Err(_) => return,
        }
    };
    let head_txt = String::from_utf8_lossy(&raw[..hdr_end]);
    let mut lines = head_txt.split("\r\n");
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut content_length: usize = 0;
    let mut auth_header: Option<String> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "content-length" {
                content_length = vt.parse::<usize>().unwrap_or(0);
            } else if kl == "authorization" {
                auth_header = Some(vt.to_string());
            }
        }
    }
    if content_length > MAX_MCP_FRAME_BYTES {
        write_http_json(
            &mut stream,
            413,
            "Payload Too Large",
            &json!({"error":"body_too_large"}),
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
        write_http_json(
            &mut stream,
            401,
            "Unauthorized",
            &json!({"error":"unauthorized"}),
        );
        return;
    }

    if method == "GET" && path == "/health" {
        write_http_json(
            &mut stream,
            200,
            "OK",
            &json!({"ok": true, "allow_writes": opts.allow_writes}),
        );
        return;
    }
    if method != "POST" || (path != "/mcp" && path != "/") {
        write_http_json(&mut stream, 404, "Not Found", &json!({"error":"not_found"}));
        return;
    }

    let mut body = raw[hdr_end..].to_vec();
    while body.len() < content_length {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
            Err(_) => return,
        }
    }
    body.truncate(content_length);
    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            write_http_json(
                &mut stream,
                400,
                "Bad Request",
                &err_rpc(Value::Null, -32700, &e.to_string()),
            );
            return;
        }
    };
    match handle_mcp_jsonrpc_message(home, &parsed, opts) {
        Some(resp) => write_http_json(&mut stream, 200, "OK", &resp),
        None => write_http_json(&mut stream, 202, "Accepted", &json!({"ok": true})),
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

    let join = thread::spawn(move || {
        while !shut_c.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    handle_http_conn(stream, &home, &bearer_token, &opts);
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
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => handle_http_conn(stream, &home, &bearer_token, &opts),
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

        // Allow-writes server permits jeo_item_comment
        let wr_v = handle_mcp_jsonrpc_message(
            &home,
            &json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"jeo_item_comment","arguments":{"id":item.id,"text":"allowed comment"}}}),
            &McpServerOptions { allow_writes: true },
        )
        .unwrap();
        assert_eq!(wr_v["result"]["isError"], json!(false));

        let _ = std::fs::remove_dir_all(&base);
    }
}
