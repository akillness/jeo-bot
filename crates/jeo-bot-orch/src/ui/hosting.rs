//! Reaching this host from other devices: one exact public https origin, pairing codes,
//! paired devices, and the rule for what a remote caller may change.
//!
//! JeoBts never terminates TLS itself. A tunnel or reverse proxy on this machine forwards the
//! public origin to the loopback listener, so the socket peer is always loopback and proves
//! nothing. Whether a request is remote is therefore decided from its headers. A proxy that adds
//! no header and sends a local `Host` cannot be told from a program on this computer.

use super::*;
use crate::tailscale::account_key;
use jeo_bot_policy::{
    hmac_sha256, normalize_public_origin, sha256_hex, validate_hosting_config, TeamPolicyError,
};
use jeo_bot_store::{device_label, StateDb, MAX_DEVICE_LABEL_CHARS};
use jeo_bot_types::{HostingConfigFile, PairedDevice, PhoneAccess};
use std::cell::OnceCell;
use std::sync::{OnceLock, RwLock, RwLockReadGuard};
use std::time::SystemTime;

pub(crate) const UI_DEVICE_COOKIE_NAME: &str = "jeo_ui_device";

const PAIR_CODE_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_LIVE_PAIR_CODES: usize = 3;
/// Attempts are counted for everyone together: behind a tunnel all clients share one address.
const MAX_PAIR_ATTEMPTS: usize = 10;
const PAIR_ATTEMPT_WINDOW: Duration = Duration::from_secs(60);
/// 32 symbols without 0, O, 1 and I, so ten of them carry 50 bits.
const PAIR_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const PAIR_CODE_LEN: usize = 10;
const DEVICE_CSRF_CONTEXT: &str = "jeobts paired device csrf v1";
/// How long a device check is reused; a revoke in this process takes effect at once.
const DEVICE_RECHECK: Duration = Duration::from_secs(1);
/// A device that was valid stays connected through a short database problem, but not longer.
const DEVICE_DB_ERROR_GRACE: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Public origin
// ---------------------------------------------------------------------------

/// What proxies and tunnels add to a request that they pass on. The name alone counts: a header
/// without a value was still put there by a proxy.
const FORWARDING_HEADERS: [&str; 7] = [
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "via",
    "x-real-ip",
    "cf-connecting-ip",
];

/// The answer of the Web UI to a forwarded request while no public address is saved.
pub(super) const NO_PUBLIC_ADDRESS: &str = "This request came through a tunnel or proxy, but no public address is saved yet: on the computer that runs JeoBts, open the local address, go to \"Use on your phone\", then \"Other ways to connect\", and save the public address first.";

/// What somebody gets who may not open the page of phone access. It is the only 403 without JSON;
/// the page of a paired phone knows by that what happened.
/// Without the viewport line a phone shows it in tiny letters.
const PRIVATE_PAGE: &str = "\
<!doctype html>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>Private page</title>
<p>This page is private. If it is yours: open the Tailscale app on this device and sign in
with the account that your computer uses.</p>
<p lang=\"ko\">비공개 페이지입니다. 내 페이지라면 이 기기의 Tailscale 앱에서 컴퓨터와 같은 계정으로 로그인하세요.</p>
";

/// When a file was written and how long it is. Every save makes another one.
type Stamp = Option<(SystemTime, u64)>;

/// The part of `hosting.json` that decides who gets in.
#[derive(Debug, Default)]
struct SavedAddress {
    origin: Option<String>,
    phone: Option<PhoneAccess>,
    /// Of the file that this comes from.
    stamp: Stamp,
}

impl SavedAddress {
    /// With a broken `hosting.json` there is no public address, so forwarded requests are refused.
    fn read(home: &BotHome) -> Self {
        // First the stamp: a file that is replaced right now is read again next time.
        let stamp = Self::stamp(home).unwrap_or_default();
        match home.load_hosting_config() {
            Ok(config) => {
                let config = config.unwrap_or_default();
                Self {
                    origin: config.public_origin,
                    phone: config.phone,
                    stamp,
                }
            }
            Err(e) => {
                eprintln!(
                    "Ignoring hosting.json: {}",
                    sanitize_agent_text(&e.to_string())
                );
                Self {
                    stamp,
                    ..Self::default()
                }
            }
        }
    }

    fn stamp(home: &BotHome) -> std::io::Result<Stamp> {
        match std::fs::metadata(home.hosting_config_path()) {
            Ok(meta) => Ok(Some((meta.modified()?, meta.len()))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// The one https origin that may reach this host besides the bind address.
#[derive(Debug, Default)]
pub(crate) struct PublicOrigin {
    from_flag: Option<String>,
    saved: RwLock<SavedAddress>,
}

impl PublicOrigin {
    /// `--public-origin` wins over `hosting.json`.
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
        Ok(Self {
            from_flag,
            saved: RwLock::new(SavedAddress::read(home)),
        })
    }

    #[cfg(test)]
    pub(crate) fn fixed(origin: &str) -> Self {
        Self {
            from_flag: Some(origin.to_string()),
            ..Self::default()
        }
    }

    fn saved(&self) -> RwLockReadGuard<'_, SavedAddress> {
        self.saved.read().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn current(&self) -> Option<String> {
        self.from_flag
            .clone()
            .or_else(|| self.saved().origin.clone())
    }

    /// `--public-origin`.
    pub(super) fn flag(&self) -> Option<&str> {
        self.from_flag.as_deref()
    }

    /// Takes over what is saved now. It is read under the lock: of two changes at the same time,
    /// the one that comes later here finds both.
    pub(super) fn follow(&self, home: &BotHome) {
        let mut saved = self.saved.write().unwrap_or_else(|e| e.into_inner());
        *saved = SavedAddress::read(home);
    }

    /// Another JeoBts of the same home may have switched phone access off, and nobody tells this
    /// one. So it looks at the file before it lets somebody in.
    pub(crate) fn keep_up(&self, home: &BotHome) {
        if SavedAddress::stamp(home).is_ok_and(|now| now != self.saved().stamp) {
            self.follow(home);
        }
    }

    /// Phone access is for devices of the owner's own Tailscale network, and with `only_me` for
    /// those of the owner's account. An address of another tunnel has no such rule.
    pub(crate) fn shuts_out(&self, visitor: &Visitor) -> bool {
        let saved = self.saved();
        let Some(phone) = &saved.phone else {
            return false;
        };
        if self.flag().is_some_and(|flag| flag != phone.origin()) {
            return false;
        }
        // Without a saved account nobody has the right one.
        visitor.funnel || phone.only_me && visitor.account.as_ref() != Some(&phone.owner)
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

    /// The public host name with any port or a trailing dot. `is_host` decides what is let in;
    /// this only makes sure that no spelling of the name counts as local.
    fn names_public_host(&self, host: &str) -> bool {
        fn name(authority: &str) -> &str {
            let name = authority.split(':').next().unwrap_or_default();
            name.strip_suffix('.').unwrap_or(name)
        }
        self.current().is_some_and(|origin| {
            name(host.trim()).eq_ignore_ascii_case(name(origin.trim_start_matches("https://")))
        })
    }

    pub(crate) fn is_origin(&self, origin: &str) -> bool {
        self.current()
            .is_some_and(|own| origin.trim().eq_ignore_ascii_case(&own))
    }

    /// Did this request come from outside? A proxy that rewrites `Host` to the local address still
    /// gives itself away by a forwarding header or the browser's `Origin`. A forwarding header
    /// counts without a public address too, so that removing the address gives nobody more rights.
    pub(crate) fn is_public_request(&self, headers: &BTreeMap<String, String>) -> bool {
        FORWARDING_HEADERS.iter().any(|h| headers.contains_key(*h))
            || headers
                .get("host")
                .is_some_and(|h| self.names_public_host(h))
            || headers.get("origin").is_some_and(|o| self.is_origin(o))
    }
}

/// What Tailscale adds about the person behind a request. It only ever keeps somebody out, so a
/// program that writes these headers itself gains nothing.
pub(crate) struct Visitor {
    /// Came from the internet, through Tailscale Funnel.
    funnel: bool,
    /// The account in the form of `hosting.json`.
    account: Option<String>,
}

impl Visitor {
    pub(crate) fn of(headers: &BTreeMap<String, String>) -> Self {
        Self {
            funnel: headers.contains_key("tailscale-funnel-request"),
            account: headers
                .get("tailscale-user-login")
                .and_then(|login| account_key(login)),
        }
    }
}

/// Does phone access keep the sender of this public request out? Slack and Discord call their
/// signed webhooks from the internet and have no account.
pub(crate) fn visitor_refused(
    public: &PublicOrigin,
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
) -> bool {
    !is_signed_webhook(method, path) && public.shuts_out(&Visitor::of(headers))
}

pub(crate) fn refuse_visitor(
    stream: &TcpStream,
    headers: &BTreeMap<String, String>,
    drain_deadline: Duration,
) -> Result<(), std::io::Error> {
    let html = "text/html; charset=utf-8";
    write_ui_bytes(stream, 403, "Forbidden", html, PRIVATE_PAGE.as_bytes(), &[])?;
    // Closing a connection with something unread in it can take the answer away from Tailscale,
    // and the phone would be told that JeoBts is not running.
    if headers.contains_key("transfer-encoding") || parse_content_length(headers) != Ok(0) {
        drain(stream, drain_deadline);
    }
    Ok(())
}

/// Refuses a request from outside while the owner has not saved where people may come in. Without
/// an address, no cookie and no token counts on the way through a proxy.
pub(super) fn refuse_without_address(stream: &UiStream) -> Result<(), std::io::Error> {
    let error = json!({ "error": "public_address_not_saved", "message": NO_PUBLIC_ADDRESS });
    write_ui_json(stream, 403, "Forbidden", &error, &[])
}

/// Everything the public origin can reach. The rest of the server answers 403 there, even with
/// a valid token.
pub(crate) fn is_public_route(method: &str, path: &str) -> bool {
    is_ui_route(path) || (method, path) == ("GET", "/healthz") || is_signed_webhook(method, path)
}

fn is_signed_webhook(method: &str, path: &str) -> bool {
    let is_webhook = matches!(
        path,
        "/v1/channels/slack/events" | "/v1/channels/discord/interactions"
    );
    method == "POST" && is_webhook
}

// ---------------------------------------------------------------------------
// Who is calling, and what may they change
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub(crate) struct Caller {
    /// The request came from outside, see `PublicOrigin::is_public_request`.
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
        // The answers to a run: approve or cancel it, and settle one of its parts.
        let part = action
            .strip_prefix("items/")
            .and_then(|rest| rest.split_once('/'))
            .filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        return matches!(action, "approve" | "cancel")
            || part.is_some_and(|(_, verb)| matches!(verb, "resolve" | "worker"));
    }
    if let Some((id, action)) = item(path, "/api/ui/hosting/devices/") {
        return action == "revoke" && own_device_id == Some(id);
    }
    false
}

/// Does this change speak or listen in Slack or Discord through a session? Like
/// `/api/ui/channels/*`, that is up to the owner at this computer: a message sent there cannot
/// be taken back, and a paired device may be lost or lent. Rooms, chats and tasks never send
/// anything to a channel, also when a channel is bound to the room.
pub(crate) fn dispatches_to_channel(home: &BotHome, path: &str) -> bool {
    let session = path
        .strip_prefix("/api/ui/sessions/")
        .and_then(|rest| rest.strip_suffix("/dispatch"));
    let Some(id) = session.filter(|id| is_safe_path_id(id)) else {
        return false;
    };
    match home.open_db().and_then(|db| db.get_session(id)) {
        Ok(Some(s)) => matches!(s.kind, SessionKind::Slack | SessionKind::Discord),
        // The handler answers for a session that does not exist.
        Ok(None) => false,
        Err(_) => true,
    }
}

/// Would this change where the messages of a conversation go? That is up to the owner too: the next
/// one from the computer would land in the other channel or thread. A new conversation has no
/// messages of the owner yet, so a phone may begin one with the bot of a channel.
pub(crate) fn re_aims_channel(path: &str, body: &[u8]) -> bool {
    let is_update = path
        .strip_prefix("/api/ui/sessions/")
        .is_some_and(|rest| rest.ends_with("/update"));
    // Not JSON: the handler answers with its own error.
    is_update
        && serde_json::from_slice::<Value>(body).is_ok_and(|change| {
            ["channel_name", "external_thread_id"]
                .iter()
                .any(|key| change.get(key).is_some())
        })
}

/// A remote caller may only work in folders the owner has already given to that bot, through
/// the bot itself or one of its sessions.
pub(crate) fn remote_workspace_allowed(
    home: &BotHome,
    active_bot: Option<&str>,
    path: &str,
    body: &[u8],
) -> bool {
    let Ok(parsed) = serde_json::from_slice::<Value>(body) else {
        // Not JSON: the handler answers with its own error.
        return true;
    };
    let session = path
        .strip_prefix("/api/ui/sessions/")
        .and_then(|rest| rest.strip_suffix("/update"))
        .map(|id| home.open_db().and_then(|db| db.get_session(id)));
    let session = match session {
        None => None,
        // The handler answers for a session that does not exist.
        Some(Ok(None)) => return true,
        Some(Ok(found)) => found,
        Some(Err(_)) => return false,
    };
    let text = |key: &str| {
        let value = parsed.get(key).and_then(Value::as_str).map(str::trim);
        value.filter(|s| !s.is_empty())
    };
    // Each route reads the bot from its own key and has its own default. Every bot this body
    // names, and the default when the route's key is missing, must have been given the folder.
    let creates_for_slug = path == "/api/ui/sessions" && parsed.get("bot_slug").is_some();
    let key = if session.is_some() || creates_for_slug {
        "bot_slug"
    } else {
        "bot"
    };
    let mut bots: Vec<&str> = ["bot", "bot_slug"].iter().filter_map(|k| text(k)).collect();
    if text(key).is_none() {
        let default = session.as_ref().map(|s| s.bot_slug.as_str());
        bots.push(default.or(active_bot).unwrap_or_default());
    }
    let wanted = match parsed.get("workspace") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim(),
        Some(Value::Null | Value::String(_)) => return true,
        Some(_) => return false,
        // A session that moves to another bot takes its folder along.
        None => match session.as_ref().and_then(|s| s.workspace.as_deref()) {
            Some(kept) if text("bot_slug").is_some() => kept,
            _ => return true,
        },
    };
    bots.iter()
        .all(|slug| owner_gave_folder(home, slug, wanted))
}

fn owner_gave_folder(home: &BotHome, slug: &str, folder: &str) -> bool {
    let Ok(bot) = home.load_bot(slug) else {
        return false;
    };
    if folder == bot.workspace || bot.coding_workspace.as_deref() == Some(folder) {
        return true;
    }
    home.open_db()
        .and_then(|db| db.list_sessions(Some(slug), None, true))
        .is_ok_and(|sessions| {
            sessions
                .iter()
                .any(|s| s.workspace.as_deref() == Some(folder))
        })
}

// ---------------------------------------------------------------------------
// Pairing codes and devices
// ---------------------------------------------------------------------------

struct PairingCode {
    hash: String,
    expires_at: Instant,
    /// The chat that was open on the computer; the new device opens the same one.
    open: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Redeem {
    /// With the `open` of the code.
    Accepted(Option<String>),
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
    fn create(&mut self, now: Instant, open: Option<String>) -> Result<String, OrchError> {
        let shown = new_pair_code()?;
        self.live.retain(|c| c.expires_at > now);
        while self.live.len() >= MAX_LIVE_PAIR_CODES {
            self.live.pop_front();
        }
        self.live.push_back(PairingCode {
            hash: hash_pair_code(&normalize_pair_code(&shown)),
            expires_at: now + PAIR_CODE_TTL,
            open,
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
        match hit.and_then(|i| self.live.remove(i)) {
            Some(code) => Redeem::Accepted(code.open),
            None => Redeem::Invalid,
        }
    }
}

#[derive(Clone)]
pub(crate) struct DeviceAuth {
    pub(crate) id: String,
    /// Derived, so the server stores nothing extra for it (see `HostingState::device_csrf`).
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
struct DeviceChecks {
    by_secret: BTreeMap<String, DeviceCheck>,
    /// Ids revoked by this process, for a check that read the database just before.
    revoked: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct HostingState {
    pub(crate) public: PublicOrigin,
    codes: Mutex<PairingCodes>,
    /// Recent device checks by secret hash, so an open event stream does not query the
    /// database on every poll.
    checks: Mutex<DeviceChecks>,
    csrf_key: OnceLock<String>,
    /// Two devices that arrive at the same moment do not get the same name.
    naming: Mutex<()>,
}

/// The database, opened once at most, and only if a check needs it.
type LazyDb = OnceCell<Option<StateDb>>;

impl HostingState {
    /// The active device behind a cookie value, if any.
    fn authenticate(&self, home: &BotHome, db: &LazyDb, secret: &str) -> Option<DeviceAuth> {
        let secret_hash = sha256_hex(secret.as_bytes());
        let id = self.active_device_id(home, db, &secret_hash)?;
        Some(DeviceAuth {
            id,
            csrf: self.device_csrf(home, secret)?,
            secret_hash,
            home: home.clone(),
        })
    }

    pub(crate) fn is_still_valid(&self, auth: &DeviceAuth) -> bool {
        self.active_device_id(&auth.home, &LazyDb::new(), &auth.secret_hash)
            .is_some()
    }

    fn active_device_id(&self, home: &BotHome, db: &LazyDb, secret_hash: &str) -> Option<String> {
        let now = Instant::now();
        {
            let checks = self.checks.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = checks.by_secret.get(secret_hash) {
                if now.duration_since(c.checked_at) < DEVICE_RECHECK {
                    return c.valid.then(|| c.id.clone());
                }
            }
        }
        let db = db.get_or_init(|| home.open_db().ok()).as_ref();
        let found = db.and_then(|db| {
            let device = db.find_paired_device_by_hash(secret_hash).ok()?;
            if let Some(d) = &device {
                db.touch_paired_device(&d.id).ok()?;
            }
            Some(device)
        });
        self.settle_check(secret_hash, found, now)
    }

    /// Remember what the database said at `now`, unless this process revoked the device since.
    /// `None`: it could not be read.
    fn settle_check(
        &self,
        secret_hash: &str,
        found: Option<Option<PairedDevice>>,
        now: Instant,
    ) -> Option<String> {
        let mut guard = self.checks.lock().unwrap_or_else(|e| e.into_inner());
        let DeviceChecks { by_secret, revoked } = &mut *guard;
        match found {
            Some(Some(device)) if !revoked.contains(&device.id) => {
                if by_secret.len() >= MAX_UI_SESSIONS {
                    by_secret
                        .retain(|_, c| now.duration_since(c.checked_at) < DEVICE_DB_ERROR_GRACE);
                }
                by_secret.insert(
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
            Some(_) => {
                by_secret.remove(secret_hash);
                None
            }
            None => by_secret
                .get(secret_hash)
                .filter(|c| c.valid && now.duration_since(c.last_valid_at) < DEVICE_DB_ERROR_GRACE)
                .map(|c| c.id.clone()),
        }
    }

    /// CSRF token of a device. The cookie holds the secret and reaches every port of the host
    /// name, so the key is something only this host has: `daemon.token`. It survives a restart;
    /// replacing that file means pairing again.
    fn device_csrf(&self, home: &BotHome, secret: &str) -> Option<String> {
        let key = match self.csrf_key.get() {
            Some(key) => key,
            None => {
                let key = crate::load_or_create_token(home, None).ok()?;
                self.csrf_key.get_or_init(|| key)
            }
        };
        let message = format!("{DEVICE_CSRF_CONTEXT}\n{secret}");
        Some(
            hmac_sha256(key.as_bytes(), message.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        )
    }

    /// Revoke in the database first, then make every open connection of the device notice.
    pub(crate) fn revoke(&self, home: &BotHome, device_id: &str) -> Result<bool, StoreError> {
        let revoked = home.open_db()?.revoke_paired_device(device_id)?;
        let mut checks = self.checks.lock().unwrap_or_else(|e| e.into_inner());
        if revoked {
            checks.revoked.insert(device_id.to_string());
        }
        for check in checks.by_secret.values_mut().filter(|c| c.id == device_id) {
            check.valid = false;
            check.checked_at = Instant::now();
        }
        Ok(revoked)
    }

    /// The paired device that sent this.
    pub(crate) fn device_of(
        &self,
        home: &BotHome,
        headers: &BTreeMap<String, String>,
    ) -> Option<DeviceAuth> {
        let db = LazyDb::new();
        cookie_values(headers, UI_DEVICE_COOKIE_NAME)
            .find_map(|secret| self.authenticate(home, &db, secret))
    }

    /// Drop the device a browser was using before it signed in another way.
    pub(crate) fn revoke_previous(&self, home: &BotHome, headers: &BTreeMap<String, String>) {
        if let Some(old) = self.device_of(home, headers) {
            let _ = self.revoke(home, &old.id);
        }
    }
}

/// The devices that can still sign in, the newest first.
pub(super) fn valid_devices(home: &BotHome) -> Result<Vec<PairedDevice>, StoreError> {
    let now = now_iso();
    let mut devices = home.open_db()?.list_paired_devices()?;
    devices.retain(|d| d.revoked_at.is_none() && d.expires_at > now);
    Ok(devices)
}

/// `label`, or `label 2` and so on if one of `others` is called so already: in a list with two
/// "Android" nobody could tell which one to remove.
fn free_label(label: &str, others: &[PairedDevice]) -> String {
    let label = device_label(label);
    let is_free = |name: &String| others.iter().all(|d| d.label != *name);
    let numbered = (2..).map(|n| {
        let end = format!(" {n}");
        let start: String = label
            .chars()
            .take(MAX_DEVICE_LABEL_CHARS - end.len())
            .collect();
        format!("{}{end}", start.trim_end())
    });
    std::iter::once(label.clone())
        .chain(numbered)
        .find(is_free)
        .unwrap_or(label)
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
    stream: &UiStream,
    status: u16,
    reason: &str,
    payload: &Value,
    server_token: &str,
) -> Result<(), std::io::Error> {
    write_ui_json_scrub(stream, status, reason, payload, &[], Some(server_token))
}

pub(super) fn respond_store_error(
    stream: &UiStream,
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
    let mut payload = json!({ "error": code, "message": message });
    if let StoreError::TeamPolicy(TeamPolicyError::InvalidHosting { reason, .. }) = err {
        payload["reason"] = json!(reason);
    }
    respond(stream, status, reason, &payload, server_token)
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
    let mut config = json!(home.load_hosting_config()?.unwrap_or_default());
    // Which account it is stays in the file, also in this form.
    if let Some(phone) = config.get_mut("phone").and_then(Value::as_object_mut) {
        phone.remove("owner");
    }
    let mut devices = valid_devices(home)?;
    // A device sees itself; the full list belongs to the owner.
    devices.retain(|d| caller.is_owner() || caller.device_id.as_deref() == Some(d.id.as_str()));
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
    stream: &UiStream,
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
    stream: &UiStream,
    ui_state: &Arc<UiServerState>,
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
            None => {
                let error = json!({ "error": "invalid_device_ttl_days", "reason": "days" });
                return respond(stream, 400, "Bad Request", &error, server_token);
            }
        },
    };
    let mut switches = [None; 3];
    for (slot, key) in
        switches
            .iter_mut()
            .zip(["run_schedules", "resume_channels", "phone_only_me"])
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
    let changes_phone = public_origin.is_some() || switches[2].is_some();
    let owner = match switches[2].map(|on| phone::account_for(home, ui_state, on)) {
        None => None,
        Some(Ok(owner)) => owner,
        Some(Err(refusal)) => return phone::write(stream, Err(refusal), server_token),
    };
    // Kept until the end: no `start` or `stop` gets in between.
    let job = match &public_origin {
        None => None,
        Some(origin) => match phone::before_other_address(home, ui_state, origin.as_deref()) {
            Ok(job) => job,
            Err(refusal) => return phone::write(stream, Err(refusal), server_token),
        },
    };
    let mut ended = None;
    let saved = home.update_hosting_config(|cfg| {
        if expected.is_some_and(|e| e != cfg.updated_at) {
            return Err(StoreError::Conflict(
                "hosting settings changed in another window; reload and try again".to_string(),
            ));
        }
        if let Some(origin) = public_origin {
            // What is known about phone access belongs to its own address.
            if cfg.public_origin != origin {
                ended = cfg.phone.take();
            }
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
        if let Some(on) = switches[2] {
            let phone = cfg.phone.as_mut().ok_or_else(|| {
                StoreError::Conflict("phone access was switched off just now".to_string())
            })?;
            phone.only_me = on;
            if let Some(owner) = owner {
                phone.owner = owner;
            }
        }
        Ok(true)
    });
    match saved {
        Ok(cfg) => {
            // From here on nobody gets in at the old address, whatever Tailscale does.
            ui_state.hosting.public.follow(home);
            let left = ended.map_or(Ok(()), |old| phone::after_other_address(ui_state, &old));
            drop(job);
            if changes_phone {
                ui_state.phone.forget(&cfg);
            }
            if let Err(left) = left {
                return phone::write(stream, Err(left), server_token);
            }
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

/// Is this the key of a chat that the page could open? `bot:<slug>`, `sess-...` or `room:<id>`.
pub(super) fn is_known_chat(home: &BotHome, key: &str, server_token: &str) -> bool {
    if let Some(id) = key.strip_prefix("room:") {
        let room = || home.open_db()?.get_room(id);
        return is_safe_path_id(id) && room().is_ok();
    }
    match parse_conversation(key, server_token) {
        Some(Conversation::First(slug)) => home.load_bot(slug).is_ok(),
        Some(Conversation::Session(id)) => {
            let session = home.open_db().and_then(|db| db.get_session(id));
            session.is_ok_and(|s| s.is_some())
        }
        None => false,
    }
}

pub(super) fn handle_pair_code(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = parse_json_object(body).unwrap_or(Value::Null);
    // A chat that is not there is no reason to have no code.
    let open = parsed["open"]["key"]
        .as_str()
        .filter(|key| is_known_chat(home, key, server_token));
    let created = ui_state
        .hosting
        .codes
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .create(Instant::now(), open.map(str::to_string));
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
    let url = format!("{origin}/#pair={code}");
    let payload = json!({
        "code": code,
        "url": url,
        // One text per row. A longer link has no picture.
        "qr": crate::qr::rows(&url),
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
    stream: &UiStream,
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
    stream: &UiStream,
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
    let open = match redeemed {
        Redeem::TooManyAttempts => return too_many(),
        Redeem::Invalid => return error(401, "Unauthorized", "invalid_or_expired_code"),
        Redeem::Accepted(open) => open,
    };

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
    let added = random_hex(32).ok().and_then(|secret| {
        let csrf = ui_state.hosting.device_csrf(home, &secret)?;
        let hash = sha256_hex(secret.as_bytes());
        let _one_at_a_time = ui_state.hosting.naming.lock();
        let mut others = valid_devices(home).ok()?;
        // The device that this browser was before goes away below.
        let previous = ui_state.hosting.device_of(home, headers);
        others.retain(|d| previous.as_ref().is_none_or(|p| d.id != p.id));
        let db = home.open_db().ok()?;
        let label = free_label(label, &others);
        let device = db.add_paired_device(&label, &hash, ttl_days).ok()?;
        Some((secret, csrf, device))
    });
    let Some((secret, csrf, device)) = added else {
        return error(500, "Internal Server Error", "pairing_failed");
    };
    ui_state.hosting.revoke_previous(home, headers);
    for sid in cookie_values(headers, UI_SESSION_COOKIE_NAME) {
        let mut store = ui_state.sessions.lock().unwrap_or_else(|e| e.into_inner());
        store.revoke(sid);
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
            "csrf_token": csrf,
            "csrf_header": "X-Jeo-Csrf-Token",
            "device": device,
            "open": open.map(|key| json!({ "key": key })),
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
        let first = codes.create(now, None).unwrap();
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
        assert_eq!(codes.redeem(&typed, now), Redeem::Accepted(None));
        assert_eq!(codes.redeem(&first, now), Redeem::Invalid, "single use");

        let late = codes.create(now, None).unwrap();
        let after = now + PAIR_CODE_TTL;
        assert_eq!(codes.redeem(&late, after), Redeem::Invalid, "expired");
    }

    #[test]
    fn only_three_codes_are_live_and_attempts_are_limited_globally() {
        let mut codes = PairingCodes::default();
        let now = Instant::now();
        let made: Vec<String> = (0..4).map(|_| codes.create(now, None).unwrap()).collect();
        assert_eq!(codes.live.len(), MAX_LIVE_PAIR_CODES);
        assert_eq!(codes.redeem(&made[0], now), Redeem::Invalid, "evicted");
        for _ in 1..MAX_PAIR_ATTEMPTS {
            assert_eq!(codes.redeem("wrong", now), Redeem::Invalid);
        }
        assert_eq!(codes.redeem(&made[3], now), Redeem::TooManyAttempts);
        assert_eq!(
            codes.redeem(&made[3], now + PAIR_ATTEMPT_WINDOW),
            Redeem::Accepted(None)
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
        let no_address = PublicOrigin::default();
        for headers in [
            request(&[("host", "team.example.ts.net")]),
            request(&[("host", "TEAM.example.ts.net:443")]),
            request(&[local, ("origin", "https://team.example.ts.net")]),
        ] {
            assert!(public.is_public_request(&headers), "{headers:?}");
            assert!(!no_address.is_public_request(&headers), "{headers:?}");
        }
        // A forwarding header needs neither an address nor a value.
        for name in FORWARDING_HEADERS {
            for value in ["", "127.0.0.1", "203.0.113.9"] {
                let headers = request(&[local, (name, value)]);
                assert!(public.is_public_request(&headers), "{headers:?}");
                assert!(no_address.is_public_request(&headers), "{headers:?}");
            }
        }
        assert!(!no_address.is_public_request(&request(&[local])));
        assert!(!public.is_public_request(&request(&[local])));
        // Not let in as the public address, and not taken for a local request either.
        for host in [
            "team.example.ts.net:8443",
            "Team.example.ts.net.",
            "team.example.ts.net.:443",
        ] {
            assert!(!public.is_host(host), "{host}");
            assert!(
                public.is_public_request(&request(&[("host", host)])),
                "{host}"
            );
        }
        assert!(!public.is_public_request(&request(&[("host", "x.team.example.ts.net")])));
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
    fn a_device_check_that_raced_with_a_revoke_does_not_bring_the_device_back() {
        let base = std::env::temp_dir().join(format!("jeo-bot-revoke-{}", random_hex(6).unwrap()));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let hash = sha256_hex(b"secret");
        let db = home.open_db().unwrap();
        let device = db.add_paired_device("phone", &hash, 1).unwrap();
        let hosting = HostingState::default();
        // The database is read, then the owner revokes, then the answer is stored.
        let read_before = db.find_paired_device_by_hash(&hash).ok();
        assert!(hosting.revoke(&home, &device.id).unwrap());
        assert_eq!(
            hosting.settle_check(&hash, read_before, Instant::now()),
            None
        );
        assert_eq!(hosting.active_device_id(&home, &LazyDb::new(), &hash), None);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn iso_time_matches_known_dates() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_798_675_199), "2026-12-30T23:59:59Z");
    }
}
