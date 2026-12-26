#![forbid(unsafe_code)]

use jeo_bot_bots::{dispatch_channel_prompt, AskOptions, BotOrchestrator};
use jeo_bot_policy::{
    constant_time_eq, is_quiet_reply, prepare_outbound_chunks, run_policy_verification,
    verify_discord_signature, verify_slack_signature, MAX_CHANNEL_WEBHOOK_BODY_BYTES,
};
use jeo_bot_store::{
    random_hex, write_private_file, BotHome, StoreError, CHANNEL_EVENTS_MAX_PER_CHANNEL,
};
use jeo_bot_types::{ChannelConfig, ChannelKind, OrchBackendKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 7878;
pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_BODY_BYTES: usize = 1024 * 1024;
pub const MAX_RATE_BUCKETS: usize = 1024;
pub const MAX_CONNS: usize = 32;
pub const MIN_NON_LOOPBACK_TOKEN_LEN: usize = 32;

#[derive(Debug, Error)]
pub enum OrchError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("refusing non-loopback bind '{0}' without allow_non_loopback and token >= 32 chars")]
    UnsafeBind(String),
    #[error("invalid listen address '{0}': {1}")]
    BadAddr(String, String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendDescriptor {
    pub kind: OrchBackendKind,
    pub available: bool,
    pub opt_in_only: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchStatus {
    pub home: String,
    pub configured: OrchBackendKind,
    pub resolved: OrchBackendKind,
    pub tmux_available: bool,
    pub bot_count: usize,
    pub room_count: usize,
}

struct ActiveConnGuard(Arc<Mutex<usize>>);

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        let mut count = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *count = count.saturating_sub(1);
    }
}

pub fn probe_tmux() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Resolve native standalone backend.
/// Order: explicit non-`auto` → `JEO_BOT_ORCH_BACKEND` → `JEO_ORCH_BACKEND` → `tmux` → `headless`.
pub fn resolve_backend(
    requested: Option<OrchBackendKind>,
    env: &BTreeMap<String, String>,
    tmux_available: bool,
) -> OrchBackendKind {
    if let Some(kind) = requested {
        if kind != OrchBackendKind::Auto {
            return kind;
        }
    }
    for key in ["JEO_BOT_ORCH_BACKEND", "JEO_ORCH_BACKEND"] {
        if let Some(val) = env.get(key) {
            if let Ok(kind) = OrchBackendKind::from_str(val) {
                if kind != OrchBackendKind::Auto {
                    return kind;
                }
            }
        }
    }
    if tmux_available {
        OrchBackendKind::Tmux
    } else {
        OrchBackendKind::Headless
    }
}

pub fn list_backends() -> Vec<BackendDescriptor> {
    let tmux_ok = probe_tmux();
    vec![
        BackendDescriptor {
            kind: OrchBackendKind::Tmux,
            available: tmux_ok,
            opt_in_only: false,
            description: "Default interactive terminal multiplexer backend when tmux is installed"
                .to_string(),
        },
        BackendDescriptor {
            kind: OrchBackendKind::Headless,
            available: true,
            opt_in_only: false,
            description:
                "Always-available background process fallback (zero external dependencies)"
                    .to_string(),
        },
    ]
}

pub fn orch_status(home: &BotHome, requested: Option<OrchBackendKind>) -> OrchStatus {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let tmux_available = probe_tmux();
    let configured = requested
        .or_else(|| {
            env.get("JEO_BOT_ORCH_BACKEND")
                .or_else(|| env.get("JEO_ORCH_BACKEND"))
                .and_then(|v| OrchBackendKind::from_str(v).ok())
        })
        .unwrap_or(OrchBackendKind::Auto);
    let resolved = resolve_backend(requested, &env, tmux_available);
    let bot_count = home.list_bots().map_or(0, |b| b.len());
    let room_count = home
        .open_db()
        .and_then(|db| db.list_rooms())
        .map_or(0, |r| r.len());
    OrchStatus {
        home: home.root.to_string_lossy().to_string(),
        configured,
        resolved,
        tmux_available,
        bot_count,
        room_count,
    }
}

#[derive(Debug, Clone)]
pub struct ServeConfig {
    pub host: String,
    pub port: u16,
    pub token: Option<String>,
    pub rate_limit_per_min: u32,
    pub allow_non_loopback: bool,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_string(),
            port: DEFAULT_PORT,
            token: None,
            rate_limit_per_min: 60,
            allow_non_loopback: false,
        }
    }
}

struct RateLimiter {
    limit_per_min: u32,
    buckets: BTreeMap<String, (Instant, u32)>,
}

impl RateLimiter {
    fn new(limit_per_min: u32) -> Self {
        Self {
            limit_per_min: limit_per_min.max(1),
            buckets: BTreeMap::new(),
        }
    }

    fn allow(&mut self, ip: &str) -> bool {
        let now = Instant::now();
        let window = Duration::from_secs(60);
        if self.buckets.len() >= MAX_RATE_BUCKETS && !self.buckets.contains_key(ip) {
            self.buckets
                .retain(|_, (start, _)| now.duration_since(*start) < window);
            if self.buckets.len() >= MAX_RATE_BUCKETS {
                // Evict the oldest bucket rather than lexicographically smallest IP.
                if let Some(oldest_key) = self
                    .buckets
                    .iter()
                    .min_by_key(|(_, (start, _))| *start)
                    .map(|(k, _)| k.clone())
                {
                    self.buckets.remove(&oldest_key);
                }
            }
        }
        let entry = self.buckets.entry(ip.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= window {
            *entry = (now, 1);
            true
        } else if entry.1 < self.limit_per_min {
            entry.1 += 1;
            true
        } else {
            false
        }
    }
}

pub fn load_or_create_token(home: &BotHome, explicit: Option<&str>) -> Result<String, OrchError> {
    if let Some(tok) = explicit {
        if !tok.trim().is_empty() {
            return Ok(tok.to_string());
        }
    }
    let path = home.token_path();
    if path.exists() {
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(OrchError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "daemon.token must be a regular file",
            )));
        }
        let existing = fs::read_to_string(&path)?.trim().to_string();
        if existing.len() >= MIN_NON_LOOPBACK_TOKEN_LEN {
            return Ok(existing);
        }
    }
    let generated = random_hex(32)?;
    write_private_file(&path, generated.as_bytes())?;
    Ok(generated)
}

pub fn bind_server(
    home: BotHome,
    cfg: &ServeConfig,
) -> Result<(TcpListener, SocketAddr, String), OrchError> {
    let ip: IpAddr = cfg.host.parse().map_err(|e: std::net::AddrParseError| {
        OrchError::BadAddr(cfg.host.clone(), e.to_string())
    })?;
    if !(ip.is_loopback()
        || (cfg.allow_non_loopback
            && cfg
                .token
                .as_deref()
                .is_some_and(|t| t.trim().len() >= MIN_NON_LOOPBACK_TOKEN_LEN)))
    {
        return Err(OrchError::UnsafeBind(cfg.host.clone()));
    }
    let token = load_or_create_token(&home, cfg.token.as_deref())?;
    let listener = TcpListener::bind(SocketAddr::new(ip, cfg.port))?;
    let addr = listener.local_addr()?;
    Ok((listener, addr, token))
}

pub fn serve_forever(home: BotHome, cfg: ServeConfig) -> Result<(), OrchError> {
    let (listener, addr, token) = bind_server(home.clone(), &cfg)?;
    eprintln!(
        "jeo-bot serve listening on http://{addr} (bearer token stored at {})",
        home.token_path().display()
    );
    serve_with_listener(home, listener, token, cfg.rate_limit_per_min, None)
}

pub fn serve_with_listener(
    home: BotHome,
    listener: TcpListener,
    token: String,
    rate_limit_per_min: u32,
    max_requests: Option<usize>,
) -> Result<(), OrchError> {
    let limiter = Arc::new(Mutex::new(RateLimiter::new(rate_limit_per_min)));
    let token = Arc::new(token);
    let active = Arc::new(Mutex::new(0usize));
    let mut handled = 0usize;

    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(s) => s,
            Err(_) => continue,
        };
        {
            let mut count = active.lock().unwrap_or_else(|e| e.into_inner());
            if *count >= MAX_CONNS {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                let _ = write_http_json(
                    &stream,
                    503,
                    "Service Unavailable",
                    &json!({ "error": "too_many_connections" }),
                    None,
                );
                continue;
            }
            *count += 1;
        }
        let home_c = home.clone();
        let token_c = Arc::clone(&token);
        let limiter_c = Arc::clone(&limiter);
        let guard = ActiveConnGuard(Arc::clone(&active));

        let handle = thread::spawn(move || {
            let _guard = guard;
            let _ = handle_connection(&home_c, stream, &token_c, &limiter_c);
        });
        if max_requests.is_some() {
            let _ = handle.join();
        }
        handled += 1;
        if let Some(limit) = max_requests {
            if handled >= limit {
                break;
            }
        }
    }
    Ok(())
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, std::io::Error> {
    let mut buf = Vec::new();
    let n = reader
        .take((max_bytes as u64).saturating_add(1))
        .read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "line_too_long",
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid_utf8"))
}

fn handle_connection(
    home: &BotHome,
    stream: TcpStream,
    token: &str,
    limiter: &Mutex<RateLimiter>,
) -> Result<(), std::io::Error> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let peer_ip = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    let mut reader = BufReader::new(stream.try_clone()?);
    let Some(request_line) = (match read_bounded_line(&mut reader, MAX_HEADER_BYTES) {
        Ok(line) => line,
        Err(_) => {
            return write_http_json(
                &stream,
                431,
                "Request Header Fields Too Large",
                &json!({ "error": "request_line_too_large" }),
                None,
            );
        }
    }) else {
        return Ok(());
    };
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return write_http_json(
            &stream,
            400,
            "Bad Request",
            &json!({ "error": "malformed_request_line" }),
            None,
        );
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or(parts[1]);

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut headers = BTreeMap::new();
    let mut total_hdr = request_line.len();
    let mut duplicate_cl = false;
    let mut duplicate_auth_or_host = false;
    let mut has_transfer_encoding = false;
    loop {
        if Instant::now() >= deadline {
            return write_http_json(
                &stream,
                408,
                "Request Timeout",
                &json!({ "error": "request_timeout" }),
                None,
            );
        }
        let remaining = MAX_HEADER_BYTES.saturating_sub(total_hdr);
        let line = match read_bounded_line(&mut reader, remaining) {
            Ok(Some(l)) => l,
            Ok(None) => break,
            Err(_) => {
                return write_http_json(
                    &stream,
                    431,
                    "Request Header Fields Too Large",
                    &json!({ "error": "headers_too_large" }),
                    None,
                );
            }
        };
        if line.trim().is_empty() {
            break;
        }
        total_hdr += line.len();
        if total_hdr > MAX_HEADER_BYTES {
            return write_http_json(
                &stream,
                431,
                "Request Header Fields Too Large",
                &json!({ "error": "headers_too_large" }),
                None,
            );
        }
        let Some((k, v)) = line.split_once(':') else {
            return write_http_json(
                &stream,
                400,
                "Bad Request",
                &json!({ "error": "malformed_header_line" }),
                None,
            );
        };
        let kl = k.trim().to_ascii_lowercase();
        if kl == "transfer-encoding" {
            has_transfer_encoding = true;
        } else if kl == "content-length" && headers.contains_key(&kl) {
            duplicate_cl = true;
        } else if matches!(
            kl.as_str(),
            "authorization"
                | "host"
                | "x-slack-signature"
                | "x-slack-request-timestamp"
                | "x-signature-ed25519"
                | "x-signature-timestamp"
        ) && headers.contains_key(&kl)
        {
            duplicate_auth_or_host = true;
        }
        headers.insert(kl, v.trim().to_string());
    }

    if duplicate_cl || duplicate_auth_or_host {
        return write_http_json(
            &stream,
            400,
            "Bad Request",
            &json!({ "error": "duplicate_header" }),
            None,
        );
    }
    if has_transfer_encoding {
        return write_http_json(
            &stream,
            501,
            "Not Implemented",
            &json!({ "error": "transfer_encoding_not_supported" }),
            None,
        );
    }

    // Unauthenticated liveness probe (never reads request body)
    if method == "GET" && path == "/healthz" {
        return write_http_json(
            &stream,
            200,
            "OK",
            &json!({ "status": "ok", "service": "jeo-bot" }),
            None,
        );
    }

    // CSRF guard for authenticated endpoints (before reading body)
    if headers.contains_key("origin") {
        return write_http_json(
            &stream,
            403,
            "Forbidden",
            &json!({ "error": "browser_origin_forbidden" }),
            None,
        );
    }

    // Rate limit (before reading body)
    let allowed = limiter
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .allow(&peer_ip);
    if !allowed {
        return write_http_json(
            &stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            Some(("Retry-After", "60")),
        );
    }

    // Signed channel webhook ingress routes run BEFORE internal bearer-token auth
    // and enforce a stricter 256 KiB payload cap plus signature verification before JSON parsing.
    let is_slack_ingress = method == "POST" && path == "/v1/channels/slack/events";
    let is_discord_ingress = method == "POST" && path == "/v1/channels/discord/interactions";
    if is_slack_ingress || is_discord_ingress {
        let content_len = match parse_content_length(&headers) {
            Ok(n) => n,
            Err(()) => {
                return write_http_json(
                    &stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_content_length" }),
                    None,
                );
            }
        };
        if content_len > MAX_CHANNEL_WEBHOOK_BODY_BYTES as usize {
            return write_http_json(
                &stream,
                413,
                "Payload Too Large",
                &json!({ "error": "channel_webhook_body_too_large" }),
                None,
            );
        }
        let mut body = vec![0u8; content_len];
        if content_len > 0 {
            reader.read_exact(&mut body)?;
        }
        if is_slack_ingress {
            return handle_slack_events(home, &stream, &headers, &body);
        }
        return handle_discord_interactions(home, &stream, &headers, &body);
    }

    // Bearer auth verified in constant time (before reading body)
    let auth_header = headers
        .get("authorization")
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .unwrap_or("");
    if !constant_time_eq(auth_header.as_bytes(), token.as_bytes()) {
        return write_http_json(
            &stream,
            401,
            "Unauthorized",
            &json!({ "error": "invalid_bearer_token" }),
            None,
        );
    }

    let content_len = match parse_content_length(&headers) {
        Ok(n) => n,
        Err(()) => {
            return write_http_json(
                &stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_content_length" }),
                None,
            );
        }
    };
    if content_len > MAX_BODY_BYTES {
        return write_http_json(
            &stream,
            413,
            "Payload Too Large",
            &json!({ "error": "body_too_large" }),
            None,
        );
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body)?;
    }

    let orch = BotOrchestrator::new(home.clone());
    match (method, path) {
        ("GET", "/v1/bots") => match orch.list_bots() {
            Ok(bots) => write_http_json(&stream, 200, "OK", &json!({ "bots": bots }), None),
            Err(e) => write_http_json(
                &stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            ),
        },
        ("GET", "/v1/rooms") => match orch.room_list() {
            Ok(rooms) => write_http_json(&stream, 200, "OK", &json!({ "rooms": rooms }), None),
            Err(e) => write_http_json(
                &stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            ),
        },
        ("POST", "/v1/rooms") => {
            let parsed = match serde_json::from_slice::<Value>(&body) {
                Ok(v) if v.is_object() => v,
                _ => {
                    return write_http_json(
                        &stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_json_body" }),
                        None,
                    );
                }
            };
            let name = parsed["name"].as_str().unwrap_or("room");
            let members: Vec<String> = parsed["members"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let max_hops = match parsed.get("max_hops") {
                None => 4u32,
                Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                    Some(n) => n,
                    None => {
                        return write_http_json(
                            &stream,
                            400,
                            "Bad Request",
                            &json!({ "error": "invalid max_hops" }),
                            None,
                        );
                    }
                },
            };
            let max_turns = match parsed.get("max_turns") {
                None => 12u32,
                Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                    Some(n) => n,
                    None => {
                        return write_http_json(
                            &stream,
                            400,
                            "Bad Request",
                            &json!({ "error": "invalid max_turns" }),
                            None,
                        );
                    }
                },
            };
            match orch.room_create(name, &members, max_hops, max_turns) {
                Ok(room) => write_http_json(&stream, 201, "Created", &json!(room), None),
                Err(e) => write_http_json(
                    &stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e.to_string() }),
                    None,
                ),
            }
        }
        ("GET", "/v1/policy") => {
            let report = run_policy_verification();
            write_http_json(&stream, 200, "OK", &json!(report), None)
        }
        ("POST", "/v1/bots") => {
            let parsed = match serde_json::from_slice::<Value>(&body) {
                Ok(v) if v.is_object() => v,
                _ => {
                    return write_http_json(
                        &stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_json_body" }),
                        None,
                    );
                }
            };
            let bot = parsed["bot"].as_str().unwrap_or("");
            let prompt = parsed["prompt"].as_str().unwrap_or("");
            let dry_run = parsed["dry_run"].as_bool().unwrap_or(true);
            match orch.ask(
                bot,
                prompt,
                &AskOptions {
                    dry_run,
                    ..Default::default()
                },
            ) {
                Ok(resp) => write_http_json(&stream, 200, "OK", &json!(resp), None),
                Err(e) => write_http_json(
                    &stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e.to_string() }),
                    None,
                ),
            }
        }
        ("POST", "/rpc") => {
            let parsed = match serde_json::from_slice::<Value>(&body) {
                Ok(v) if v.is_object() => v,
                _ => {
                    return write_http_json(
                        &stream,
                        400,
                        "Bad Request",
                        &json!({
                            "jsonrpc": "2.0",
                            "id": Value::Null,
                            "error": { "code": -32700, "message": "Parse error" }
                        }),
                        None,
                    );
                }
            };
            let id = parsed.get("id").cloned().unwrap_or(Value::Null);
            let rpc_method = parsed["method"].as_str().unwrap_or("");
            let result = match rpc_method {
                "health" => Ok(json!({ "status": "ok" })),
                "bots.list" => orch
                    .list_bots()
                    .map(|b| json!({ "bots": b }))
                    .map_err(|e| e.to_string()),
                "rooms.list" => orch
                    .room_list()
                    .map(|r| json!({ "rooms": r }))
                    .map_err(|e| e.to_string()),
                "policy.verify" => Ok(json!(run_policy_verification())),
                "orch.status" => Ok(json!(orch_status(home, None))),
                other => Err(format!("unknown rpc method '{other}'")),
            };
            match result {
                Ok(res) => write_http_json(
                    &stream,
                    200,
                    "OK",
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                    None,
                ),
                Err(msg) => write_http_json(
                    &stream,
                    200,
                    "OK",
                    &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": msg } }),
                    None,
                ),
            }
        }
        _ => write_http_json(
            &stream,
            404,
            "Not Found",
            &json!({ "error": "not_found" }),
            None,
        ),
    }
}

fn parse_content_length(headers: &BTreeMap<String, String>) -> Result<usize, ()> {
    match headers.get("content-length") {
        None => Ok(0),
        Some(raw) => {
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err(());
            }
            raw.parse::<usize>().map_err(|_| ())
        }
    }
}

fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn select_verified_channel(
    verified: Vec<ChannelConfig>,
    external_channel_id: &str,
) -> ChannelConfig {
    if !external_channel_id.is_empty() {
        if let Some(found) = verified.iter().find(|ch| {
            ch.channel_id.as_deref() == Some(external_channel_id)
                || ch.allowed_channels.iter().any(|c| c == external_channel_id)
        }) {
            return found.clone();
        }
    }
    verified
        .into_iter()
        .next()
        .expect("verified list checked non-empty")
}

fn handle_slack_events(
    home: &BotHome,
    stream: &TcpStream,
    headers: &BTreeMap<String, String>,
    raw_body: &[u8],
) -> Result<(), std::io::Error> {
    let Some(ts) = headers.get("x-slack-request-timestamp") else {
        return write_http_json(
            stream,
            401,
            "Unauthorized",
            &json!({ "error": "missing_slack_signature_headers" }),
            None,
        );
    };
    let Some(sig) = headers.get("x-slack-signature") else {
        return write_http_json(
            stream,
            401,
            "Unauthorized",
            &json!({ "error": "missing_slack_signature_headers" }),
            None,
        );
    };

    let db = match home.open_db() {
        Ok(db) => db,
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    };
    let slack_channels = match db.list_channels(Some(ChannelKind::Slack)) {
        Ok(list) => list,
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    };

    let now = unix_now_secs();
    let mut verified_channels = Vec::new();
    for ch in slack_channels {
        if let Some(ref env_name) = ch.signing_secret_env {
            if let Ok(secret) = std::env::var(env_name) {
                if !secret.trim().is_empty()
                    && verify_slack_signature(secret.trim(), ts, sig, raw_body, now).is_ok()
                {
                    verified_channels.push(ch);
                }
            }
        }
    }
    if verified_channels.is_empty() {
        return write_http_json(
            stream,
            401,
            "Unauthorized",
            &json!({ "error": "invalid_slack_signature" }),
            None,
        );
    }

    let parsed = match serde_json::from_slice::<Value>(raw_body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_http_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                None,
            );
        }
    };

    let payload_type = parsed["type"].as_str().unwrap_or("");
    if payload_type == "url_verification" {
        let challenge = parsed["challenge"].as_str().unwrap_or("");
        return write_http_json(stream, 200, "OK", &json!({ "challenge": challenge }), None);
    }
    if payload_type != "event_callback" {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "unsupported_event_type" }),
            None,
        );
    }

    let event = &parsed["event"];
    let event_type = event["type"].as_str().unwrap_or("");
    let channel_type = event["channel_type"].as_str().unwrap_or("");
    if event_type != "app_mention" && event_type != "message" {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "unsupported_event" }),
            None,
        );
    }

    let event_channel = event["channel"].as_str().unwrap_or("");
    let channel = select_verified_channel(verified_channels, event_channel);

    let user_id = event["user"].as_str().unwrap_or("");
    let is_bot = event.get("bot_id").is_some_and(|v| !v.is_null())
        || event.get("bot_profile").is_some_and(|v| !v.is_null())
        || event["subtype"].as_str() == Some("bot_message")
        || user_id.is_empty();
    if is_bot {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "bot_message" }),
            None,
        );
    }

    if !channel.allowed_channels.is_empty()
        && !channel.allowed_channels.iter().any(|c| c == event_channel)
    {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "channel_not_allowed" }),
            None,
        );
    }
    if !channel.allowed_users.is_empty() && !channel.allowed_users.iter().any(|u| u == user_id) {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "user_not_allowed" }),
            None,
        );
    }

    let text = event["text"].as_str().unwrap_or("");
    let is_im = channel_type == "im";
    let mentioned = event_type == "app_mention"
        || is_im
        || text.contains("<@")
        || text
            .to_ascii_lowercase()
            .contains(&format!("@{}", channel.bot_slug.to_ascii_lowercase()));
    if channel.require_mention && !mentioned {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "mention_required" }),
            None,
        );
    }

    let event_id = parsed["event_id"]
        .as_str()
        .or_else(|| event["ts"].as_str())
        .unwrap_or("")
        .trim();
    if event_id.is_empty() {
        return write_http_json(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "missing_event_id" }),
            None,
        );
    }
    match db.record_channel_event_if_new(&channel.name, event_id, CHANNEL_EVENTS_MAX_PER_CHANNEL) {
        Ok(true) => {}
        Ok(false) => {
            return write_http_json(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "duplicate": true, "event_id": event_id }),
                None,
            );
        }
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    }

    let orch = BotOrchestrator::new(home.clone());
    let raw_reply = match dispatch_channel_prompt(
        &orch,
        &channel,
        &format!("slack:{user_id}"),
        text,
        &AskOptions::default(),
    ) {
        Ok(r) => r,
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    };
    if raw_reply.trim().is_empty() || is_quiet_reply(&raw_reply) {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "channel": channel.name, "event_id": event_id, "quiet": true }),
            None,
        );
    }

    let prepared = prepare_outbound_chunks(ChannelKind::Slack, &raw_reply);
    let preview = prepared.chunks.first().cloned().unwrap_or_default();
    let thread_ts = event["thread_ts"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| event["ts"].as_str().filter(|s| !s.is_empty()));
    let has_token = channel
        .token_env
        .as_deref()
        .and_then(|k| std::env::var(k).ok())
        .is_some_and(|v| !v.trim().is_empty());
    if has_token && !event_channel.is_empty() {
        match orch.send_slack_reply_to_target(&channel, event_channel, &raw_reply, thread_ts, false)
        {
            Ok(res) => {
                return write_http_json(
                    stream,
                    200,
                    "OK",
                    &json!({
                        "ok": true,
                        "channel": channel.name,
                        "event_id": event_id,
                        "reply_sent": true,
                        "chunks_sent": res.chunks_sent,
                    }),
                    None,
                );
            }
            Err(e) => {
                return write_http_json(
                    stream,
                    200,
                    "OK",
                    &json!({
                        "ok": true,
                        "channel": channel.name,
                        "event_id": event_id,
                        "reply_sent": false,
                        "reply_error": e.to_string(),
                        "preview": preview,
                    }),
                    None,
                );
            }
        }
    }

    write_http_json(
        stream,
        200,
        "OK",
        &json!({
            "ok": true,
            "channel": channel.name,
            "event_id": event_id,
            "reply_sent": false,
            "preview": preview,
        }),
        None,
    )
}

fn handle_discord_interactions(
    home: &BotHome,
    stream: &TcpStream,
    headers: &BTreeMap<String, String>,
    raw_body: &[u8],
) -> Result<(), std::io::Error> {
    let Some(ts) = headers.get("x-signature-timestamp") else {
        return write_http_json(
            stream,
            401,
            "Unauthorized",
            &json!({ "error": "missing_discord_signature_headers" }),
            None,
        );
    };
    let Some(sig) = headers.get("x-signature-ed25519") else {
        return write_http_json(
            stream,
            401,
            "Unauthorized",
            &json!({ "error": "missing_discord_signature_headers" }),
            None,
        );
    };

    let db = match home.open_db() {
        Ok(db) => db,
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    };
    let discord_channels = match db.list_channels(Some(ChannelKind::Discord)) {
        Ok(list) => list,
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    };

    let now = unix_now_secs();
    let mut verified_channels = Vec::new();
    for ch in discord_channels {
        if let Some(ref env_name) = ch.public_key_env {
            if let Ok(pk) = std::env::var(env_name) {
                if !pk.trim().is_empty()
                    && verify_discord_signature(pk.trim(), ts, sig, raw_body, now).is_ok()
                {
                    verified_channels.push(ch);
                }
            }
        }
    }
    if verified_channels.is_empty() {
        return write_http_json(
            stream,
            401,
            "Unauthorized",
            &json!({ "error": "invalid_discord_signature" }),
            None,
        );
    }

    let parsed = match serde_json::from_slice::<Value>(raw_body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_http_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                None,
            );
        }
    };

    let interaction_type = parsed["type"].as_u64().unwrap_or(0);
    if interaction_type == 1 {
        return write_http_json(stream, 200, "OK", &json!({ "type": 1 }), None);
    }
    if interaction_type != 2 {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "unsupported_interaction_type" }),
            None,
        );
    }

    let channel_id = parsed["channel_id"].as_str().unwrap_or("");
    let channel = select_verified_channel(verified_channels, channel_id);

    let user = parsed
        .get("member")
        .and_then(|m| m.get("user"))
        .or_else(|| parsed.get("user"));
    let is_bot = user
        .and_then(|u| u.get("bot"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if is_bot {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "bot_author" }),
            None,
        );
    }
    let author_id = user
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !channel.allowed_channels.is_empty()
        && !channel.allowed_channels.iter().any(|c| c == channel_id)
    {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "channel_not_allowed" }),
            None,
        );
    }
    if !channel.allowed_users.is_empty() && !channel.allowed_users.iter().any(|u| u == author_id) {
        return write_http_json(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "user_not_allowed" }),
            None,
        );
    }

    let interaction_id = parsed["id"].as_str().unwrap_or("").trim();
    if interaction_id.is_empty() {
        return write_http_json(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "missing_interaction_id" }),
            None,
        );
    }
    match db.record_channel_event_if_new(
        &channel.name,
        interaction_id,
        CHANNEL_EVENTS_MAX_PER_CHANNEL,
    ) {
        Ok(true) => {}
        Ok(false) => {
            return write_http_json(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "duplicate": true, "interaction_id": interaction_id }),
                None,
            );
        }
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    }

    let cmd_name = parsed["data"]["name"].as_str().unwrap_or("ask");
    let prompt = extract_discord_command_prompt(cmd_name, &parsed["data"]);
    let orch = BotOrchestrator::new(home.clone());
    let raw_reply = match dispatch_channel_prompt(
        &orch,
        &channel,
        &format!("discord:{author_id}"),
        &prompt,
        &AskOptions::default(),
    ) {
        Ok(r) => r,
        Err(e) => {
            return write_http_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                None,
            );
        }
    };
    let prepared = prepare_outbound_chunks(ChannelKind::Discord, &raw_reply);
    let content = prepared.chunks.into_iter().next().unwrap_or_default();
    write_http_json(
        stream,
        200,
        "OK",
        &json!({
            "type": 4,
            "data": {
                "content": content,
                "allowed_mentions": { "parse": [] },
            }
        }),
        None,
    )
}

fn extract_discord_command_prompt(cmd_name: &str, data: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(opts) = data.get("options").and_then(Value::as_array) {
        for opt in opts {
            if let Some(v) = opt.get("value") {
                if let Some(s) = v.as_str() {
                    if !s.trim().is_empty() {
                        parts.push(s.trim().to_string());
                    }
                } else if v.is_number() || v.is_boolean() {
                    parts.push(v.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        cmd_name.to_string()
    } else {
        parts.join(" ")
    }
}

fn write_http_json(
    mut stream: &TcpStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_header: Option<(&str, &str)>,
) -> Result<(), std::io::Error> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let mut header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some((k, v)) = extra_header {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes())?;
    stream.write_all(&body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send_raw(addr: SocketAddr, req: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn backend_resolver_selects_native_standalone_backends() {
        let env = BTreeMap::new();
        assert_eq!(resolve_backend(None, &env, true), OrchBackendKind::Tmux);
        assert_eq!(
            resolve_backend(None, &env, false),
            OrchBackendKind::Headless
        );
        assert_eq!(
            resolve_backend(Some(OrchBackendKind::Headless), &env, true),
            OrchBackendKind::Headless
        );
    }

    #[test]
    fn daemon_enforces_healthz_auth_origin_and_rate_limit() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-test-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 2,
            allow_non_loopback: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let handle = thread::spawn(move || {
            let _ = serve_with_listener(home, listener, token, 2, Some(5));
        });

        let r1 = send_raw(addr, "GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r1.starts_with("HTTP/1.1 200 OK"));

        let r2 = send_raw(
            addr,
            "GET /v1/bots HTTP/1.1\r\nHost: localhost\r\nOrigin: https://evil.example\r\n\r\n",
        );
        assert!(r2.starts_with("HTTP/1.1 403 Forbidden"));

        let r3 = send_raw(addr, "GET /v1/bots HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r3.starts_with("HTTP/1.1 401 Unauthorized"));

        let r4 = send_raw(
            addr,
            "GET /v1/policy HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer 0123456789abcdef0123456789abcdef\r\n\r\n",
        );
        assert!(r4.starts_with("HTTP/1.1 200 OK"));

        let r5 = send_raw(
            addr,
            "GET /v1/bots HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer 0123456789abcdef0123456789abcdef\r\n\r\n",
        );
        assert!(r5.starts_with("HTTP/1.1 429 Too Many Requests"));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rate_limiter_evicts_oldest_bucket() {
        let mut rl = RateLimiter::new(1);
        for i in 0..MAX_RATE_BUCKETS {
            assert!(rl.allow(&format!("10.0.{}.{}", i / 256, i % 256)));
        }
        // New IP evicts oldest rather than crashing or letting lexicographic attacker win
        assert!(rl.allow("192.168.1.1"));
        assert_eq!(rl.buckets.len(), MAX_RATE_BUCKETS);
    }

    fn send_post_with_headers(
        addr: SocketAddr,
        path: &str,
        extra_headers: &[(&str, &str)],
        body: &str,
    ) -> String {
        let mut req = format!(
            "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (k, v) in extra_headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(body);
        send_raw(addr, &req)
    }

    #[test]
    fn slack_signed_ingress_enforces_sig_challenge_dedupe_bot_loop_and_allowlists() {
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::compute_slack_signature;
        use jeo_bot_types::AccessMode;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-slack-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(CreateBotParams {
            name: "sbot".into(),
            slug: Some("sbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let secret_env = "TEST_ORCH_SLACK_SIGNING_SECRET";
        let secret = "slack-test-secret-0123456789";
        std::env::set_var(secret_env, secret);

        // First test unconfigured rejection on a fresh server? Here we verify missing/bad/origin/oversize/TE.
        orch.channel_add(AddChannelParams {
            name: "slack-in".into(),
            kind: ChannelKind::Slack,
            bot_slug: "sbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C111111".into()),
            allowed_channels: vec!["C111111".into()],
            allowed_users: vec!["U111111".into()],
            require_mention: true,
        })
        .unwrap();

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let handle = thread::spawn(move || {
            let _ = serve_with_listener(home, listener, token, 100, Some(10));
        });

        let ts_now = unix_now_secs().to_string();
        let challenge_body = r#"{"type":"url_verification","challenge":"abc-123"}"#;

        // 1. Missing sig -> 401
        let r1 = send_post_with_headers(addr, "/v1/channels/slack/events", &[], challenge_body);
        assert!(r1.starts_with("HTTP/1.1 401"));

        // 2. Bad sig -> 401 (url_verification never bypassed)
        let r2 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                (
                    "X-Slack-Signature",
                    "v0=0000000000000000000000000000000000000000000000000000000000000000",
                ),
            ],
            challenge_body,
        );
        assert!(r2.starts_with("HTTP/1.1 401"));

        // 3. Valid sig -> url_verification challenge echoed
        let valid_chal_sig = compute_slack_signature(secret, &ts_now, challenge_body.as_bytes());
        let r3 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &valid_chal_sig),
            ],
            challenge_body,
        );
        assert!(r3.starts_with("HTTP/1.1 200 OK"));
        assert!(r3.contains("abc-123"));

        // 4. Bot loop suppressed
        let bot_ev = r#"{"type":"event_callback","event_id":"EvBot1","event":{"type":"message","channel":"C111111","channel_type":"im","user":"U111111","bot_id":"B9","text":"loop"}}"#;
        let bot_sig = compute_slack_signature(secret, &ts_now, bot_ev.as_bytes());
        let r4 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &bot_sig),
            ],
            bot_ev,
        );
        assert!(r4.contains("bot_message"));

        // 5. Wrong channel rejected by allowed_channels
        let bad_ch_ev = r#"{"type":"event_callback","event_id":"EvCh","event":{"type":"app_mention","channel":"C999999","user":"U111111","text":"<@UBOT> hi"}}"#;
        let bad_ch_sig = compute_slack_signature(secret, &ts_now, bad_ch_ev.as_bytes());
        let r5 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &bad_ch_sig),
            ],
            bad_ch_ev,
        );
        assert!(r5.contains("channel_not_allowed"));

        // 6. Wrong user rejected by allowed_users
        let bad_user_ev = r#"{"type":"event_callback","event_id":"EvUsr","event":{"type":"app_mention","channel":"C111111","user":"U999999","text":"<@UBOT> hi"}}"#;
        let bad_user_sig = compute_slack_signature(secret, &ts_now, bad_user_ev.as_bytes());
        let r6 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &bad_user_sig),
            ],
            bad_user_ev,
        );
        assert!(r6.contains("user_not_allowed"));

        // 7. Valid app_mention processed
        let ok_ev = r#"{"type":"event_callback","event_id":"EvOk1","event":{"type":"app_mention","channel":"C111111","user":"U111111","text":"<@UBOT> status"}}"#;
        let ok_sig = compute_slack_signature(secret, &ts_now, ok_ev.as_bytes());
        let r7 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &ok_sig),
            ],
            ok_ev,
        );
        assert!(r7.starts_with("HTTP/1.1 200 OK"));
        assert!(r7.contains("dry-run:sbot"));

        // 8. Duplicate event_id deduplicated
        let r8 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &ok_sig),
            ],
            ok_ev,
        );
        assert!(r8.contains("\"duplicate\":true"));

        // 9. Browser Origin blocked (403)
        let r9 = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[("Origin", "https://evil.example")],
            challenge_body,
        );
        assert!(r9.starts_with("HTTP/1.1 403"));

        // 10. Transfer-Encoding rejected (501)
        let r10 = send_raw(
            addr,
            "POST /v1/channels/slack/events HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        );
        assert!(r10.starts_with("HTTP/1.1 501"));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn slack_shared_secret_routes_to_matching_channel() {
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::compute_slack_signature;
        use jeo_bot_types::AccessMode;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-slack-multi-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        for slug in ["alpha", "beta"] {
            orch.create_bot(CreateBotParams {
                name: slug.into(),
                slug: Some(slug.into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider: Some("mock".into()),
                thinking: None,
                template_id: None,
                soul: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap();
        }

        let secret_env = "TEST_ORCH_SLACK_SHARED_SECRET";
        let secret = "shared-slack-secret-9876543210";
        std::env::set_var(secret_env, secret);

        orch.channel_add(AddChannelParams {
            name: "a-slack".into(),
            kind: ChannelKind::Slack,
            bot_slug: "alpha".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C111111".into()),
            allowed_channels: vec!["C111111".into()],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "b-slack".into(),
            kind: ChannelKind::Slack,
            bot_slug: "beta".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C222222".into()),
            allowed_channels: vec!["C222222".into()],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 50,
            allow_non_loopback: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let handle = thread::spawn(move || {
            let _ = serve_with_listener(home, listener, token, 50, Some(2));
        });

        let ts_now = unix_now_secs().to_string();
        let body_b = r#"{"type":"event_callback","event_id":"EvMultiB","event":{"type":"app_mention","channel":"C222222","user":"U222","text":"<@UB> hi"}}"#;
        let sig_b = compute_slack_signature(secret, &ts_now, body_b.as_bytes());
        let rb = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &sig_b),
            ],
            body_b,
        );
        assert!(rb.starts_with("HTTP/1.1 200 OK"));
        assert!(rb.contains(r#""channel":"b-slack""#), "got: {rb}");
        assert!(rb.contains("dry-run:beta"), "got: {rb}");

        // Missing event_id rejected 400
        let body_noid = r#"{"type":"event_callback","event":{"type":"app_mention","channel":"C222222","user":"U222","text":"<@UB> hi"}}"#;
        let sig_noid = compute_slack_signature(secret, &ts_now, body_noid.as_bytes());
        let rn = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &sig_noid),
            ],
            body_noid,
        );
        assert!(rn.starts_with("HTTP/1.1 400"), "got: {rn}");

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn discord_signed_ingress_enforces_ed25519_ping_dedupe_and_oversize() {
        use ed25519_dalek::{Signer, SigningKey};
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::hex_encode;
        use jeo_bot_types::AccessMode;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-disc-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(CreateBotParams {
            name: "dbot".into(),
            slug: Some("dbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let sk = SigningKey::from_bytes(&[0x77u8; 32]);
        let pk_hex = hex_encode(sk.verifying_key().as_bytes());
        let pk_env = "TEST_ORCH_DISCORD_PUBLIC_KEY";
        std::env::set_var(pk_env, &pk_hex);

        orch.channel_add(AddChannelParams {
            name: "disc-in".into(),
            kind: ChannelKind::Discord,
            bot_slug: "dbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: Some(pk_env.into()),
            channel_id: Some("1234567890".into()),
            allowed_channels: vec!["1234567890".into()],
            allowed_users: vec!["424242".into()],
            require_mention: true,
        })
        .unwrap();

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let handle = thread::spawn(move || {
            let _ = serve_with_listener(home, listener, token, 100, Some(6));
        });

        let sign = |ts: &str, body: &str| {
            let mut msg = Vec::new();
            msg.extend_from_slice(ts.as_bytes());
            msg.extend_from_slice(body.as_bytes());
            hex_encode(&sk.sign(&msg).to_bytes())
        };

        let ts_now = unix_now_secs().to_string();
        let ping_body = r#"{"type":1}"#;

        // 1. Bad sig rejected before JSON parsing
        let r1 = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &"0".repeat(128)),
            ],
            "not-even-json",
        );
        assert!(r1.starts_with("HTTP/1.1 401"));

        // 2. Valid PING returns {"type":1}
        let ping_sig = sign(&ts_now, ping_body);
        let r2 = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &ping_sig),
            ],
            ping_body,
        );
        assert!(r2.starts_with("HTTP/1.1 200 OK"));
        assert!(r2.contains(r#"{"type":1}"#));

        // 3. Valid APPLICATION_COMMAND returns type 4 with allowed_mentions: { parse: [] }
        let cmd_body = r#"{"id":"int-1","type":2,"channel_id":"1234567890","member":{"user":{"id":"424242","bot":false}},"data":{"name":"ask","options":[{"name":"prompt","value":"hello"}]}}"#;
        let cmd_sig = sign(&ts_now, cmd_body);
        let r3 = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &cmd_sig),
            ],
            cmd_body,
        );
        assert!(r3.starts_with("HTTP/1.1 200 OK"));
        assert!(r3.contains(r#""type":4"#));
        assert!(r3.contains(r#""allowed_mentions":{"parse":[]}"#));
        assert!(r3.contains("dry-run:dbot"));

        // 4. Duplicate interaction.id deduplicated
        let r4 = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &cmd_sig),
            ],
            cmd_body,
        );
        assert!(r4.contains("\"duplicate\":true"));

        // 5. Bot author ignored
        let bot_body = r#"{"id":"int-bot","type":2,"channel_id":"1234567890","member":{"user":{"id":"424242","bot":true}},"data":{"name":"ask"}}"#;
        let bot_sig = sign(&ts_now, bot_body);
        let r5 = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &bot_sig),
            ],
            bot_body,
        );
        assert!(r5.contains("bot_author"));

        // 6. Oversized body (> 262144 bytes) rejected 413
        let r6 = send_raw(
            addr,
            "POST /v1/channels/discord/interactions HTTP/1.1\r\nHost: localhost\r\nContent-Length: 300000\r\n\r\n",
        );
        assert!(r6.starts_with("HTTP/1.1 413"));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }
}
