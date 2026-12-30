//! Reaching this host from other devices: one exact public https origin, pairing codes,
//! paired devices, and the rule for what a remote caller may change.
//!
//! JeoBts never terminates TLS itself. A tunnel or reverse proxy on this machine forwards the
//! public origin to the loopback listener, so the socket peer is always loopback and proves
//! nothing. Whether a request is remote is therefore decided from its headers.

use super::*;
use jeo_bot_policy::{hmac_sha256, normalize_public_origin, sha256_hex, validate_hosting_config};
use jeo_bot_types::HostingConfigFile;
use std::sync::RwLock;

pub(crate) const UI_DEVICE_COOKIE_NAME: &str = "jeo_ui_device";

const PAIR_CODE_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_LIVE_PAIR_CODES: usize = 3;
/// Attempts are counted for everyone together: behind a tunnel all clients share one address.
const MAX_PAIR_ATTEMPTS: usize = 10;
const PAIR_ATTEMPT_WINDOW: Duration = Duration::from_secs(60);
/// 32 symbols without 0, O, 1 and I, so ten of them carry 50 bits.
const PAIR_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const PAIR_CODE_LEN: usize = 10;
const DEVICE_CSRF_CONTEXT: &[u8] = b"jeobts paired device csrf v1";
/// How long a device check is reused; a revoke in this process takes effect at once.
const DEVICE_RECHECK: Duration = Duration::from_secs(1);
/// A device that was valid stays connected through a short database problem, but not longer.
const DEVICE_DB_ERROR_GRACE: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Public origin
// ---------------------------------------------------------------------------

/// The one https origin that may reach this host besides the bind address.
#[derive(Debug, Default)]
pub(crate) struct PublicOrigin {
    from_flag: Option<String>,
    from_config: RwLock<Option<String>>,
}

impl PublicOrigin {
    /// `--public-origin` wins over `hosting.json`. A broken `hosting.json` leaves the host
    /// reachable on the bind address only.
    pub(crate) fn resolve(home: &BotHome, flag: Option<&str>) -> Result<Self, OrchError> {
        let from_flag = match flag {
            Some(raw) => {
                let cfg = HostingConfigFile {
                    public_origin: Some(normalize_public_origin(raw)),
                    ..Default::default()
                };
                validate_hosting_config(&cfg)
                    .map_err(|e| OrchError::InvalidArg(format!("--public-origin: {e}")))?;
                cfg.public_origin
            }
            None => None,
        };
        let from_config = match home.load_hosting_config() {
            Ok(cfg) => cfg.and_then(|c| c.public_origin),
            Err(e) => {
                eprintln!(
                    "Ignoring hosting.json: {}",
                    sanitize_agent_text(&e.to_string())
                );
                None
            }
        };
        Ok(Self {
            from_flag,
            from_config: RwLock::new(from_config),
        })
    }

    #[cfg(test)]
    pub(crate) fn fixed(origin: &str) -> Self {
        Self {
            from_flag: Some(origin.to_string()),
            from_config: RwLock::new(None),
        }
    }

    pub(crate) fn current(&self) -> Option<String> {
        self.from_flag.clone().or_else(|| {
            self.from_config
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        })
    }

    fn set_from_config(&self, origin: Option<String>) {
        *self.from_config.write().unwrap_or_else(|e| e.into_inner()) = origin;
    }

    fn source(&self) -> &'static str {
        if self.from_flag.is_some() {
            "flag"
        } else if self.current().is_some() {
            "config"
        } else {
            "none"
        }
    }

    pub(crate) fn is_host(&self, host: &str) -> bool {
        self.current().is_some_and(|origin| {
            let authority = origin.trim_start_matches("https://");
            let host = host.trim();
            // Browsers omit the default port, some proxies add it back.
            let host = if authority.contains(':') {
                host
            } else {
                host.strip_suffix(":443").unwrap_or(host)
            };
            host.eq_ignore_ascii_case(authority)
        })
    }

    pub(crate) fn is_origin(&self, origin: &str) -> bool {
        self.current()
            .is_some_and(|own| origin.trim().eq_ignore_ascii_case(&own))
    }

    /// Did this request come through the public origin? A proxy that rewrites `Host` to the
    /// local address still gives itself away by the browser's `Origin` or a forwarding header.
    pub(crate) fn is_public_request(&self, headers: &BTreeMap<String, String>) -> bool {
        if self.current().is_none() {
            return false;
        }
        headers.get("host").is_some_and(|h| self.is_host(h))
            || headers.get("origin").is_some_and(|o| self.is_origin(o))
            || [
                "forwarded",
                "x-forwarded-for",
                "x-forwarded-host",
                "x-real-ip",
                "cf-connecting-ip",
            ]
            .iter()
            .any(|h| headers.contains_key(*h))
    }
}

/// Everything the public origin can reach. The rest of the server answers 403 there, even with
/// a valid token.
pub(crate) fn is_public_route(method: &str, path: &str) -> bool {
    is_ui_route(path)
        || matches!(
            (method, path),
            ("GET", "/healthz")
                | ("POST", "/v1/channels/slack/events")
                | ("POST", "/v1/channels/discord/interactions")
        )
}

// ---------------------------------------------------------------------------
// Who is calling, and what may they change
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub(crate) struct Caller {
    /// The request came through the public origin.
    pub(crate) public: bool,
    /// A token login (cookie session), as opposed to a bearer client.
    pub(crate) token_session: bool,
    pub(crate) device_id: Option<String>,
}

impl Caller {
    /// Token login or bearer client on the bind address. Paired devices, and anyone coming
    /// through the public origin, are remote callers.
    pub(crate) fn is_owner(&self) -> bool {
        !self.public && self.device_id.is_none()
    }

    /// A person signed in on the bind address, not a program that holds the bearer token.
    pub(crate) fn is_owner_session(&self) -> bool {
        self.is_owner() && self.token_session
    }

    pub(crate) fn rate_key(&self, peer_ip: &str) -> String {
        match &self.device_id {
            Some(id) => id.clone(),
            None if self.public => "public".to_string(),
            None => peer_ip.to_string(),
        }
    }
}

/// The complete list of changes a remote caller may make: chat, start and stop work, and answer
/// confirmations. Any other mutation is refused, including routes added later.
pub(crate) fn remote_may_post(path: &str, own_device_id: Option<&str>) -> bool {
    fn item<'a>(path: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
        path.strip_prefix(prefix)?
            .split_once('/')
            .filter(|(id, _)| is_safe_path_id(id))
    }
    if matches!(
        path,
        "/api/ui/logout"
            | "/api/ui/tasks"
            | "/api/ui/code"
            | "/api/ui/sessions"
            | "/api/ui/rooms"
            | "/api/ui/team/run"
            | "/api/ui/team/route-preview"
    ) {
        return true;
    }
    if let Some((_, action)) = item(path, "/api/ui/tasks/") {
        return matches!(action, "confirm" | "cancel");
    }
    if let Some((_, action)) = item(path, "/api/ui/sessions/") {
        return matches!(action, "update" | "dispatch");
    }
    if let Some((_, action)) = item(path, "/api/ui/rooms/") {
        return matches!(action, "post" | "stop");
    }
    if let Some((_, action)) = item(path, "/api/ui/bots/") {
        return action == "reset-chat";
    }
    if let Some((_, action)) = item(path, "/api/ui/team/runs/") {
        return matches!(action, "approve" | "cancel");
    }
    if let Some((id, action)) = item(path, "/api/ui/hosting/devices/") {
        return action == "revoke" && own_device_id == Some(id);
    }
    false
}

/// A remote caller may only work in folders the owner has already given to that bot, through
/// the bot itself or one of its sessions.
pub(crate) fn remote_workspace_allowed(
    home: &BotHome,
    active_bot: Option<&str>,
    body: &[u8],
) -> bool {
    let Ok(parsed) = serde_json::from_slice::<Value>(body) else {
        // Not JSON: the handler answers with its own error.
        return true;
    };
    let wanted = match parsed.get("workspace") {
        None | Some(Value::Null) => return true,
        Some(Value::String(s)) if s.trim().is_empty() => return true,
        Some(Value::String(s)) => s.trim(),
        Some(_) => return false,
    };
    let slug = ["bot", "bot_slug"]
        .iter()
        .find_map(|k| parsed.get(*k).and_then(Value::as_str))
        .or(active_bot)
        .unwrap_or_default()
        .trim();
    let Ok(bot) = home.load_bot(slug) else {
        return false;
    };
    if wanted == bot.workspace || bot.coding_workspace.as_deref() == Some(wanted) {
        return true;
    }
    home.open_db()
        .and_then(|db| db.list_sessions(Some(slug), None, true))
        .is_ok_and(|sessions| {
            sessions
                .iter()
                .any(|s| s.workspace.as_deref() == Some(wanted))
        })
}

// ---------------------------------------------------------------------------
// Pairing codes and devices
// ---------------------------------------------------------------------------

struct PairingCode {
    hash: String,
    expires_at: Instant,
}

#[derive(Debug, PartialEq, Eq)]
enum Redeem {
    Accepted,
    Invalid,
    TooManyAttempts,
}

/// Live codes (only their hashes) and recent attempts. Memory only: a restart forgets them.
#[derive(Default)]
struct PairingCodes {
    live: VecDeque<PairingCode>,
    attempts: VecDeque<Instant>,
}

fn hash_pair_code(normalized: &str) -> String {
    sha256_hex(format!("jeobts pairing code {normalized}").as_bytes())
}

/// Codes are typed by hand, so case, spaces and dashes do not matter.
fn normalize_pair_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .take(64)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn new_pair_code() -> Result<String, OrchError> {
    let hex = random_hex(PAIR_CODE_LEN)?;
    let code: String = (0..PAIR_CODE_LEN)
        .map(|i| {
            let byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0);
            char::from(PAIR_ALPHABET[usize::from(byte % 32)])
        })
        .collect();
    Ok(format!("{}-{}", &code[..5], &code[5..]))
}

impl PairingCodes {
    fn create(&mut self, now: Instant) -> Result<String, OrchError> {
        let shown = new_pair_code()?;
        self.live.retain(|c| c.expires_at > now);
        while self.live.len() >= MAX_LIVE_PAIR_CODES {
            self.live.pop_front();
        }
        self.live.push_back(PairingCode {
            hash: hash_pair_code(&normalize_pair_code(&shown)),
            expires_at: now + PAIR_CODE_TTL,
        });
        Ok(shown)
    }

    fn redeem(&mut self, raw: &str, now: Instant) -> Redeem {
        self.attempts
            .retain(|at| now.duration_since(*at) < PAIR_ATTEMPT_WINDOW);
        if self.attempts.len() >= MAX_PAIR_ATTEMPTS {
            return Redeem::TooManyAttempts;
        }
        self.attempts.push_back(now);
        self.live.retain(|c| c.expires_at > now);
        let candidate = hash_pair_code(&normalize_pair_code(raw));
        let mut hit = None;
        for (i, code) in self.live.iter().enumerate() {
            if constant_time_eq(candidate.as_bytes(), code.hash.as_bytes()) {
                hit = Some(i);
            }
        }
        match hit {
            Some(i) => {
                self.live.remove(i);
                Redeem::Accepted
            }
            None => Redeem::Invalid,
        }
    }
}

#[derive(Clone)]
pub(crate) struct DeviceAuth {
    pub(crate) id: String,
    /// Derived from the device secret, so the server stores nothing extra for it.
    pub(crate) csrf: String,
    secret_hash: String,
    home: BotHome,
}

struct DeviceCheck {
    id: String,
    valid: bool,
    checked_at: Instant,
    last_valid_at: Instant,
}

#[derive(Default)]
pub(crate) struct HostingState {
    pub(crate) public: PublicOrigin,
    codes: Mutex<PairingCodes>,
    /// Recent device checks by secret hash, so an open event stream does not query the
    /// database on every poll.
    checks: Mutex<BTreeMap<String, DeviceCheck>>,
}

impl HostingState {
    /// The active device behind a cookie value, if any.
    pub(crate) fn authenticate(&self, home: &BotHome, secret: &str) -> Option<DeviceAuth> {
        if secret.len() != 64 || !secret.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let secret_hash = sha256_hex(secret.as_bytes());
        let id = self.active_device_id(home, &secret_hash)?;
        Some(DeviceAuth {
            id,
            csrf: device_csrf(secret),
            secret_hash,
            home: home.clone(),
        })
    }

    pub(crate) fn is_still_valid(&self, auth: &DeviceAuth) -> bool {
        self.active_device_id(&auth.home, &auth.secret_hash)
            .is_some()
    }

    fn active_device_id(&self, home: &BotHome, secret_hash: &str) -> Option<String> {
        let now = Instant::now();
        {
            let checks = self.checks.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = checks.get(secret_hash) {
                if now.duration_since(c.checked_at) < DEVICE_RECHECK {
                    return c.valid.then(|| c.id.clone());
                }
            }
        }
        let found = home.open_db().and_then(|db| {
            let device = db.find_paired_device_by_hash(secret_hash)?;
            if let Some(d) = &device {
                db.touch_paired_device(&d.id)?;
            }
            Ok(device)
        });
        let mut checks = self.checks.lock().unwrap_or_else(|e| e.into_inner());
        match found {
            Ok(Some(device)) => {
                if checks.len() >= MAX_UI_SESSIONS {
                    checks.retain(|_, c| now.duration_since(c.checked_at) < DEVICE_DB_ERROR_GRACE);
                }
                checks.insert(
                    secret_hash.to_string(),
                    DeviceCheck {
                        id: device.id.clone(),
                        valid: true,
                        checked_at: now,
                        last_valid_at: now,
                    },
                );
                Some(device.id)
            }
            // Unknown secrets are not remembered, so made-up cookies cannot fill the map.
            Ok(None) => {
                checks.remove(secret_hash);
                None
            }
            Err(_) => checks
                .get(secret_hash)
                .filter(|c| c.valid && now.duration_since(c.last_valid_at) < DEVICE_DB_ERROR_GRACE)
                .map(|c| c.id.clone()),
        }
    }

    /// Revoke in the database first, then make every open connection of the device notice.
    pub(crate) fn revoke(&self, home: &BotHome, device_id: &str) -> Result<bool, StoreError> {
        let revoked = home.open_db()?.revoke_paired_device(device_id)?;
        let mut checks = self.checks.lock().unwrap_or_else(|e| e.into_inner());
        for check in checks.values_mut().filter(|c| c.id == device_id) {
            check.valid = false;
            check.checked_at = Instant::now();
        }
        Ok(revoked)
    }

    /// Drop the device a browser was using before it signed in another way.
    pub(crate) fn revoke_previous(&self, home: &BotHome, headers: &BTreeMap<String, String>) {
        if let Ok(Some(secret)) = extract_cookie(headers, UI_DEVICE_COOKIE_NAME) {
            if let Some(old) = self.authenticate(home, &secret) {
                let _ = self.revoke(home, &old.id);
            }
        }
    }
}

fn device_csrf(secret: &str) -> String {
    hmac_sha256(secret.as_bytes(), DEVICE_CSRF_CONTEXT)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `Set-Cookie` value for a UI cookie. `Secure` whenever the request came over https.
pub(crate) fn cookie_header(name: &str, value: &str, max_age: Option<u64>, secure: bool) -> String {
    let max_age = max_age.map_or(String::new(), |s| format!("; Max-Age={s}"));
    let secure = if secure { "; Secure" } else { "" };
    format!("{name}={value}; HttpOnly; SameSite=Strict; Path=/{max_age}{secure}")
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

fn respond(
    stream: &TcpStream,
    status: u16,
    reason: &str,
    payload: &Value,
    server_token: &str,
) -> Result<(), std::io::Error> {
    write_ui_json_scrub(stream, status, reason, payload, &[], Some(server_token))
}

fn respond_store_error(
    stream: &TcpStream,
    err: &StoreError,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let (status, reason, code) = match err {
        StoreError::Conflict(_) => (409, "Conflict", "conflict"),
        StoreError::TeamPolicy(_) | StoreError::InvalidArg(_) => {
            (400, "Bad Request", "invalid_hosting_config")
        }
        _ => (500, "Internal Server Error", "hosting_store_error"),
    };
    let message = sanitize_agent_text(&err.to_string());
    respond(
        stream,
        status,
        reason,
        &json!({ "error": code, "message": message }),
        server_token,
    )
}

fn bound_origin(ui_state: &UiServerState) -> String {
    format!("http://{}", format_bound_host(ui_state.bound_addr))
}

fn hosting_payload(
    home: &BotHome,
    ui_state: &UiServerState,
    caller: &Caller,
    peer_is_loopback: bool,
) -> Result<Value, StoreError> {
    let config = home.load_hosting_config()?.unwrap_or_default();
    let now = now_iso();
    let mut devices = home.open_db()?.list_paired_devices()?;
    devices.retain(|d| {
        d.revoked_at.is_none()
            && d.expires_at > now
            // A device sees itself; the full list belongs to the owner.
            && (caller.is_owner() || caller.device_id.as_deref() == Some(d.id.as_str()))
    });
    let public = &ui_state.hosting.public;
    Ok(json!({
        "config": config,
        "devices": devices,
        "bound": format_bound_host(ui_state.bound_addr),
        "is_loopback_session": !caller.public && peer_is_loopback,
        "can_manage": caller.is_owner(),
        "current_device_id": caller.device_id,
        "public_origin": public.current(),
        "public_origin_source": public.source(),
        "service": if caller.is_owner() {
            crate::service::status_json(home, ui_state.bound_addr.port())
        } else {
            Value::Null
        },
    }))
}

pub(super) fn handle_get(
    home: &BotHome,
    stream: &TcpStream,
    ui_state: &UiServerState,
    caller: &Caller,
    peer_is_loopback: bool,
    server_token: &str,
) -> Result<(), std::io::Error> {
    match hosting_payload(home, ui_state, caller, peer_is_loopback) {
        Ok(payload) => respond(stream, 200, "OK", &payload, server_token),
        Err(e) => respond_store_error(stream, &e, server_token),
    }
}

pub(super) fn handle_config(
    home: &BotHome,
    stream: &TcpStream,
    ui_state: &UiServerState,
    body: &[u8],
    caller: &Caller,
    peer_is_loopback: bool,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let bad = |error: &str| {
        respond(
            stream,
            400,
            "Bad Request",
            &json!({ "error": error }),
            server_token,
        )
    };
    let Ok(parsed) = parse_json_object(body) else {
        return bad("invalid_json_body");
    };
    let public_origin = match parsed.get("public_origin") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(s)) => {
            Some(Some(normalize_public_origin(s)).filter(|origin| !origin.is_empty()))
        }
        Some(_) => return bad("invalid_public_origin"),
    };
    let device_ttl_days = match parsed.get("device_ttl_days") {
        None => None,
        Some(v) => match v.as_u64().and_then(|n| u16::try_from(n).ok()) {
            Some(days) => Some(days),
            None => return bad("invalid_device_ttl_days"),
        },
    };
    let mut switches = [None, None];
    for (slot, key) in switches
        .iter_mut()
        .zip(["run_schedules", "resume_channels"])
    {
        *slot = match parsed.get(key) {
            None => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => return bad(&format!("invalid_{key}")),
        };
    }
    let expected = match parsed.get("expected_updated_at") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return bad("invalid_expected_updated_at"),
    };
    let saved = home.update_hosting_config(|cfg| {
        if expected.is_some_and(|e| e != cfg.updated_at) {
            return Err(StoreError::Conflict(
                "hosting settings changed in another window; reload and try again".to_string(),
            ));
        }
        if let Some(origin) = public_origin {
            cfg.public_origin = origin;
        }
        if let Some(days) = device_ttl_days {
            cfg.device_ttl_days = days;
        }
        if let Some(on) = switches[0] {
            cfg.run_schedules = on;
        }
        if let Some(on) = switches[1] {
            cfg.resume_channels = on;
        }
        Ok(true)
    });
    match saved {
        Ok(cfg) => {
            ui_state.hosting.public.set_from_config(cfg.public_origin);
            handle_get(
                home,
                stream,
                ui_state,
                caller,
                peer_is_loopback,
                server_token,
            )
        }
        Err(e) => respond_store_error(stream, &e, server_token),
    }
}

pub(super) fn handle_pair_code(
    stream: &TcpStream,
    ui_state: &UiServerState,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let created = ui_state
        .hosting
        .codes
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .create(Instant::now());
    let Ok(code) = created else {
        return respond(
            stream,
            500,
            "Internal Server Error",
            &json!({ "error": "pair_code_failed" }),
            server_token,
        );
    };
    let public = ui_state.hosting.public.current();
    let origin = public.clone().unwrap_or_else(|| bound_origin(ui_state));
    let payload = json!({
        "code": code,
        "url": format!("{origin}/#pair={code}"),
        "expires_at": iso_utc(unix_now_secs() + PAIR_CODE_TTL.as_secs() as i64),
        "expires_in_secs": PAIR_CODE_TTL.as_secs(),
        // Without a public address the link only opens where this host is directly reachable.
        "is_public": public.is_some(),
    });
    // The one answer that is meant to show a secret; the scrubber would blank the link.
    write_ui_bytes(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        payload.to_string().as_bytes(),
        &[],
    )
}

pub(super) fn handle_revoke(
    home: &BotHome,
    stream: &TcpStream,
    ui_state: &UiServerState,
    device_id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(device_id) {
        return respond(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_device_id" }),
            server_token,
        );
    }
    match ui_state.hosting.revoke(home, device_id) {
        Ok(true) => respond(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "revoked": device_id }),
            server_token,
        ),
        Ok(false) => respond(
            stream,
            404,
            "Not Found",
            &json!({ "error": "device_not_found" }),
            server_token,
        ),
        Err(e) => respond_store_error(stream, &e, server_token),
    }
}

/// `POST /api/ui/pair`: the only change an unauthenticated caller can make.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_pair<R: BufRead>(
    home: &BotHome,
    stream: &TcpStream,
    reader: &mut R,
    deadline: Instant,
    headers: &BTreeMap<String, String>,
    rate_key: &str,
    limiters: &RateLimiters,
    runtime: &RuntimeIngressConfig,
    ui_state: &UiServerState,
    public: bool,
) -> Result<(), std::io::Error> {
    let too_many = || {
        write_ui_json(
            stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            &[("Retry-After", "60")],
        )
    };
    let error = |status: u16, reason: &str, code: &str| {
        write_ui_json(stream, status, reason, &json!({ "error": code }), &[])
    };
    let content_len = parse_content_length(headers).unwrap_or(usize::MAX);
    if content_len > MAX_UI_AUTH_BODY_BYTES || !is_json_content_type(headers) {
        if !limiters.allow_unauth(rate_key) {
            return too_many();
        }
        let (status, reason, code) = if content_len > MAX_UI_AUTH_BODY_BYTES {
            (413, "Payload Too Large", "body_too_large")
        } else {
            (415, "Unsupported Media Type", "content_type_must_be_json")
        };
        return write_ui_reject_and_drain(
            stream,
            status,
            reason,
            &json!({ "error": code }),
            None,
            runtime.drain_deadline,
        );
    }
    let body = match read_exact_body_with_deadline(reader, content_len, deadline) {
        Ok(b) => b,
        Err(e) if crate::is_timeout_error(&e) => {
            return error(408, "Request Timeout", "request_timeout");
        }
        Err(e) => return Err(e),
    };
    let parsed = parse_json_object(&body).unwrap_or(Value::Null);
    let Some(code) = parsed.get("code").and_then(Value::as_str) else {
        if !limiters.allow_unauth(rate_key) {
            return too_many();
        }
        return error(400, "Bad Request", "invalid_json_body");
    };
    let redeemed = ui_state
        .hosting
        .codes
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .redeem(code, Instant::now());
    match redeemed {
        Redeem::TooManyAttempts => return too_many(),
        Redeem::Invalid => return error(401, "Unauthorized", "invalid_or_expired_code"),
        Redeem::Accepted => {}
    }

    let label = parsed.get("label").and_then(Value::as_str).unwrap_or("");
    // Someone may paste the code into the name field; the name is stored and shown.
    let label = if normalize_pair_code(label).contains(&normalize_pair_code(code)) {
        ""
    } else {
        label
    };
    let ttl_days = home
        .load_hosting_config()
        .ok()
        .flatten()
        .unwrap_or_default()
        .device_ttl_days;
    let added = random_hex(32).and_then(|secret| {
        let device =
            home.open_db()?
                .add_paired_device(label, &sha256_hex(secret.as_bytes()), ttl_days)?;
        Ok((secret, device))
    });
    let Ok((secret, device)) = added else {
        return error(500, "Internal Server Error", "pairing_failed");
    };
    ui_state.hosting.revoke_previous(home, headers);
    if let Ok(Some(sid)) = extract_cookie(headers, UI_SESSION_COOKIE_NAME) {
        let mut store = ui_state.sessions.lock().unwrap_or_else(|e| e.into_inner());
        store.revoke(&sid);
    }
    let device_cookie = cookie_header(
        UI_DEVICE_COOKIE_NAME,
        &secret,
        Some(u64::from(ttl_days) * 24 * 60 * 60),
        public,
    );
    let clear_session = cookie_header(UI_SESSION_COOKIE_NAME, "", Some(0), public);
    write_ui_json(
        stream,
        200,
        "OK",
        &json!({
            "ok": true,
            "authenticated": true,
            "csrf_token": device_csrf(&secret),
            "csrf_header": "X-Jeo-Csrf-Token",
            "device": device,
        }),
        &[
            ("Set-Cookie", device_cookie.as_str()),
            ("Set-Cookie", clear_session.as_str()),
        ],
    )
}

/// `YYYY-MM-DDTHH:MM:SSZ` for a Unix time (days-from-civil, inverted).
fn iso_utc(unix_secs: i64) -> String {
    let (days, secs) = (unix_secs.div_euclid(86_400), unix_secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_codes_are_readable_single_use_and_short_lived() {
        let mut codes = PairingCodes::default();
        let now = Instant::now();
        let first = codes.create(now).unwrap();
        assert_eq!(first.len(), 11, "{first}");
        assert!(first.bytes().enumerate().all(|(i, b)| if i == 5 {
            b == b'-'
        } else {
            PAIR_ALPHABET.contains(&b)
        }));
        assert!(!PAIR_ALPHABET.iter().any(|b| b"0O1I".contains(b)));
        assert!((PAIR_ALPHABET.len() as f64).log2() * PAIR_CODE_LEN as f64 >= 40.0);
        // Only the hash is kept.
        assert!(codes.live.iter().all(|c| c.hash.len() == 64));

        assert_eq!(codes.redeem("AAAAA-AAAAA", now), Redeem::Invalid);
        let typed = format!(" {} ", first.to_ascii_lowercase().replace('-', " "));
        assert_eq!(codes.redeem(&typed, now), Redeem::Accepted);
        assert_eq!(codes.redeem(&first, now), Redeem::Invalid, "single use");

        let late = codes.create(now).unwrap();
        let after = now + PAIR_CODE_TTL;
        assert_eq!(codes.redeem(&late, after), Redeem::Invalid, "expired");
    }

    #[test]
    fn only_three_codes_are_live_and_attempts_are_limited_globally() {
        let mut codes = PairingCodes::default();
        let now = Instant::now();
        let made: Vec<String> = (0..4).map(|_| codes.create(now).unwrap()).collect();
        assert_eq!(codes.live.len(), MAX_LIVE_PAIR_CODES);
        assert_eq!(codes.redeem(&made[0], now), Redeem::Invalid, "evicted");
        for _ in 1..MAX_PAIR_ATTEMPTS {
            assert_eq!(codes.redeem("wrong", now), Redeem::Invalid);
        }
        assert_eq!(codes.redeem(&made[3], now), Redeem::TooManyAttempts);
        assert_eq!(
            codes.redeem(&made[3], now + PAIR_ATTEMPT_WINDOW),
            Redeem::Accepted
        );
    }

    #[test]
    fn public_requests_are_recognised_even_when_a_proxy_rewrites_the_host() {
        let public = PublicOrigin::fixed("https://team.example.ts.net");
        let request = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<BTreeMap<_, _>>()
        };
        let local = ("host", "127.0.0.1:4789");
        for headers in [
            request(&[("host", "team.example.ts.net")]),
            request(&[("host", "TEAM.example.ts.net:443")]),
            request(&[local, ("origin", "https://team.example.ts.net")]),
            request(&[local, ("x-forwarded-for", "203.0.113.9")]),
            request(&[local, ("cf-connecting-ip", "203.0.113.9")]),
        ] {
            assert!(public.is_public_request(&headers), "{headers:?}");
            assert!(!PublicOrigin::default().is_public_request(&headers));
        }
        assert!(!public.is_public_request(&request(&[local])));
        for host in [
            "evil.example",
            "team.example.ts.net.evil.example",
            "team.example.ts.net:8443",
            "x.team.example.ts.net",
        ] {
            assert!(!public.is_host(host), "{host}");
        }
        for origin in [
            "http://team.example.ts.net",
            "https://team.example.ts.net:8443",
            "https://team.example.ts.net/",
            "null",
        ] {
            assert!(!public.is_origin(origin), "{origin}");
        }
    }

    #[test]
    fn iso_time_matches_known_dates() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_798_675_199), "2026-12-30T23:59:59Z");
    }
}
