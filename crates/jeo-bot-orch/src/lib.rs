#![forbid(unsafe_code)]

use jeo_bot_bots::{AskOptions, BotOrchestrator};
use jeo_bot_policy::{constant_time_eq, run_policy_verification};
use jeo_bot_store::{random_hex, write_private_file, BotHome, StoreError};
use jeo_bot_types::OrchBackendKind;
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
    pub orca_opt_in_only: bool,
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

/// Resolve backend strictly without auto-selecting `orca`.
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
        BackendDescriptor {
            kind: OrchBackendKind::Orca,
            available: false,
            opt_in_only: true,
            description: "Explicit opt-in only; never auto-selected or required by jeo-bot"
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
        orca_opt_in_only: true,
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
        } else if matches!(kl.as_str(), "authorization" | "host") && headers.contains_key(&kl) {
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

    let content_len: usize = match headers.get("content-length") {
        None => 0,
        Some(raw) => {
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return write_http_json(
                    &stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_content_length" }),
                    None,
                );
            }
            match raw.parse::<usize>() {
                Ok(n) => n,
                Err(_) => {
                    return write_http_json(
                        &stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_content_length" }),
                        None,
                    );
                }
            }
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
    fn backend_resolver_never_auto_selects_orca() {
        let env = BTreeMap::new();
        assert_eq!(resolve_backend(None, &env, true), OrchBackendKind::Tmux);
        assert_eq!(
            resolve_backend(None, &env, false),
            OrchBackendKind::Headless
        );
        assert_eq!(
            resolve_backend(Some(OrchBackendKind::Orca), &env, true),
            OrchBackendKind::Orca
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
}
