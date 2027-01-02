//! Embedded local Web Dashboard (`jbs ui`) HTTP REST & SSE server.
//!
//! Security contract:
//! - Loopback-only default (`127.0.0.1:4789`). Non-loopback bind fails closed unless
//!   `allow_non_loopback` is true AND an explicit token (`>= 32` chars) is supplied.
//! - Dedicated `MAX_SSE_CONNS` counter completely separate from `MAX_CONNS` and
//!   `MAX_PROXY_CONNS`, released deterministically by an RAII drop guard.
//! - Strict `Host` validation (DNS-rebinding protection), exact loopback `Origin`
//!   validation, and `Sec-Fetch-Site` check on all UI/API/SSE routes. Zero `*` CORS.
//!   One configured public https origin is accepted besides the bind address (see `hosting`).
//! - Constant-time Bearer token and `HttpOnly; SameSite=Strict; Path=/` cookie auth.
//!   Query-string tokens are rejected with HTTP `400`.
//! - Strict CSP, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`,
//!   and `Cache-Control: no-store` on static, JSON, error, and SSE responses.
//! - All JSON and SSE payloads pass through `redact_secrets` and ANSI/OSC 52 stripping.
//! - Short WAL reads only: `StateDb` is dropped before writing to sockets or sleeping.

use self::page_files::{UI_APP_CSS, UI_APP_JS};
use self::reader::UiStream;
use crate::{
    list_backends_for_tmux, orch_status_with_counts, parse_content_length, probe_tmux,
    read_exact_body_with_deadline, try_acquire_slot, unix_now_secs, ActiveConnGuard,
    BackendDescriptor, ChannelWorkerPool, OrchError, OrchStatus, RateLimiters,
    RuntimeIngressConfig, MIN_NON_LOOPBACK_TOKEN_LEN,
};
use jeo_bot_ai::AgentBinaryOverrides;
use jeo_bot_bots::{
    channel_env_status, dispatch_owner_channel_prompt, AddChannelParams, AskOptions,
    AuthSelectParams, AuthSelectRole, BotOrchestrator, BotsError, CancelToken,
    ChannelListenOptions, ChatOutcome, ChatSubmission, CodingTaskOptions, CreateBotParams,
    CreateSessionParams, EditBotParams, KgError, ProviderKind, SkillHitlAction, SubmitTaskOptions,
    TaskExecutor, UpdateChannelParams, UpdateSessionParams,
};
use jeo_bot_policy::env_filter::{is_invisible_or_bidi_char, REDACTED_LINE_MARKER};
use jeo_bot_policy::{
    can_dispatch_in_session, clean_written_text, constant_time_eq, is_valid_channel_poll_interval,
    joiner_may_follow, redact_secrets, redact_secrets_and_pii, validate_agent_model_id,
    validate_bot_slug, validate_channel_id, validate_channel_name, validate_cli_agent_name,
    validate_coding_workspace_path, validate_env_var_name, validate_orca_account_selector,
    RoomCalls, CHANNEL_POLL_MAX_INTERVAL_SECS, CHANNEL_POLL_MIN_INTERVAL_SECS,
    MAX_CHANNEL_LISTENERS,
};
use jeo_bot_store::{
    now_iso, random_hex, BotHome, Conversation, ConversationMark, StateDb, StoreError,
    SCHEMA_VERSION,
};
use jeo_bot_types::{
    home_as_tilde, mask_email_in_text, parse_execution_mode, redact_workspace_display,
    sanitize_agent_text, AccessMode, AgentRole, BotConfig, BotSessionRecord, ChannelKind,
    ChannelListenerSnapshot, CliAgentKind, DelegationOrigin, ExecutionMode, JevRuntimeMode,
    LoginRouterSnapshot, RequestOrigin, RoomMessage, RoomState, RouterConfig, RouterProfile,
    SessionKind, SessionStatus, TaskEventRecord, TaskRecord, TaskState, ThinkingLevel,
};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{BufRead, ErrorKind, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod agent_api;
mod bot_folders;
mod broadcast;
mod chat_links;
mod host_loops;
pub(crate) mod hosting;
mod once;
mod page_files;
pub(crate) mod pc_link_api;
pub(crate) mod phone;
pub(crate) mod reader;
pub(crate) mod s4a_api;
pub(crate) mod s4b_api;
mod skill_text;
mod stage3_api;
pub(crate) mod static_assets;
mod superagent_api;
pub(crate) mod team;
pub(crate) mod trust_api;
mod workspace_view;

pub const DEFAULT_UI_PORT: u16 = 4789;
pub const MAX_SSE_CONNS: usize = 16;
pub const MAX_UI_BODY_BYTES: usize = 256 * 1024;
pub const MAX_UI_AUTH_BODY_BYTES: usize = 4096;
pub const MAX_UI_SESSIONS: usize = 64;
pub const UI_SESSION_TTL_SECS: u64 = 24 * 60 * 60;
pub const MIN_LOOPBACK_TOKEN_LEN: usize = 16;
pub const UI_SESSION_COOKIE_NAME: &str = "jeo_ui_session";
pub const UI_CSRF_HEADER_NAME: &str = "x-jeo-csrf-token";
pub const UI_CSP_HEADER: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'";
/// Longest text of the newest message in the short form of a room.
const ROOM_LINE_CHARS: usize = 120;

const EVOLVE_HASH_FIELDS: &[&str] = &[
    "content_sha256",
    "on_disk_sha256",
    "expected_content_sha256",
    "jev_receipt_sha256",
    "receipt_sha256",
    "schema_hash",
    "charter_sha256",
    "recall_sha256",
    "csrf_token",
];

const UI_INDEX_HTML: &str = include_str!("../assets/index.html");
const UI_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

const FORBIDDEN_QUERY_TOKEN_KEYS: &[&str] = &[
    "token",
    "auth",
    "api_key",
    "api-key",
    "x-api-key",
    "apikey",
    "access_token",
    "authorization",
    "bearer",
    "jeo_ui_session",
    "session",
    "key",
];

#[derive(Debug, Clone)]
pub struct UiServeConfig {
    pub host: String,
    pub port: u16,
    pub bot: Option<String>,
    pub token: Option<String>,
    pub token_env_name: Option<String>,
    pub dry_run: bool,
    pub no_executor: bool,
    pub allow_non_loopback: bool,
    pub rate_limit_per_min: u32,
}

impl Default for UiServeConfig {
    fn default() -> Self {
        Self {
            host: crate::DEFAULT_HOST.to_string(),
            port: DEFAULT_UI_PORT,
            bot: None,
            token: None,
            token_env_name: None,
            dry_run: false,
            no_executor: false,
            allow_non_loopback: false,
            rate_limit_per_min: 120,
        }
    }
}

pub(crate) struct UiSessionStore {
    sessions: VecDeque<(String, String, Instant)>,
    session_ttl: Duration,
}

impl UiSessionStore {
    pub(crate) fn new() -> Self {
        Self {
            sessions: VecDeque::new(),
            session_ttl: Duration::from_secs(UI_SESSION_TTL_SECS),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_ttl(&mut self, ttl: Duration) {
        self.session_ttl = ttl;
    }

    fn prune_expired(&mut self, now: Instant) {
        self.sessions.retain(|(_, _, expires_at)| *expires_at > now);
    }

    fn insert(&mut self, sid: String, csrf_token: String) {
        let now = Instant::now();
        self.prune_expired(now);
        while self.sessions.len() >= MAX_UI_SESSIONS {
            self.sessions.pop_front();
        }
        self.sessions
            .push_back((sid, csrf_token, now + self.session_ttl));
    }

    fn verify_constant_time(&mut self, candidate: &str) -> bool {
        self.verify_and_get_csrf(candidate).is_some()
    }

    fn verify_and_get_csrf(&mut self, candidate: &str) -> Option<String> {
        let now = Instant::now();
        self.prune_expired(now);
        let cand_bytes = candidate.as_bytes();
        let mut matched_csrf: Option<String> = None;
        for (sid, csrf, _) in &self.sessions {
            if constant_time_eq(cand_bytes, sid.as_bytes()) {
                matched_csrf = Some(csrf.clone());
            }
        }
        matched_csrf
    }

    fn revoke(&mut self, candidate: &str) {
        let cand_bytes = candidate.as_bytes();
        self.sessions
            .retain(|(sid, _, _)| !constant_time_eq(cand_bytes, sid.as_bytes()));
    }
}

enum UiAuthKind {
    Bearer,
    Cookie(String),
    Device(hosting::DeviceAuth),
}

/// Who opened an event stream, and through which public address if not on this computer.
struct StreamAuth {
    who: UiAuthKind,
    address: Option<String>,
    visitor: hosting::Visitor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListenerLifecycle {
    Running,
    Stopping,
    Stopped,
}

pub(crate) struct ManagedChannelListener {
    generation: u64,
    state: Arc<(Mutex<ListenerLifecycle>, Condvar)>,
    stop: Arc<AtomicBool>,
    /// Stops the agent that is answering a message. The message is asked again later.
    turn: CancelToken,
    status: Arc<Mutex<ChannelListenerSnapshot>>,
    handle: Option<thread::JoinHandle<()>>,
}

struct BotUpdateCacheEntry {
    bot_ver: u64,
    bots_fp: Vec<(String, String)>,
    latest_event_id: u64,
    active_token: Option<String>,
    data: Arc<String>,
}

struct OrchUpdateCacheEntry {
    orch_ver: u64,
    latest_room_seq: i64,
    team_mark: String,
    active_token: Option<String>,
    data: Arc<String>,
}

#[derive(Default)]
pub(crate) struct SseBroadcastCache {
    bot_update: Option<BotUpdateCacheEntry>,
    orch_update: Option<OrchUpdateCacheEntry>,
}

impl SseBroadcastCache {
    fn get_bot_update(
        &self,
        bot_ver: u64,
        bots_fp: &[(String, String)],
        latest_event_id: u64,
        active_token: Option<&str>,
    ) -> Option<Arc<String>> {
        let entry = self.bot_update.as_ref()?;
        if entry.bot_ver == bot_ver
            && entry.latest_event_id == latest_event_id
            && entry.active_token.as_deref() == active_token
            && entry.bots_fp.as_slice() == bots_fp
        {
            Some(Arc::clone(&entry.data))
        } else {
            None
        }
    }

    fn set_bot_update(
        &mut self,
        bot_ver: u64,
        bots_fp: Vec<(String, String)>,
        latest_event_id: u64,
        active_token: Option<&str>,
        data: Arc<String>,
    ) {
        self.bot_update = Some(BotUpdateCacheEntry {
            bot_ver,
            bots_fp,
            latest_event_id,
            active_token: active_token.map(str::to_string),
            data,
        });
    }

    fn get_orch_update(
        &self,
        orch_ver: u64,
        latest_room_seq: i64,
        team_mark: &str,
        active_token: Option<&str>,
    ) -> Option<Arc<String>> {
        let entry = self.orch_update.as_ref()?;
        if entry.orch_ver == orch_ver
            && entry.latest_room_seq == latest_room_seq
            && entry.team_mark == team_mark
            && entry.active_token.as_deref() == active_token
        {
            Some(Arc::clone(&entry.data))
        } else {
            None
        }
    }

    fn set_orch_update(
        &mut self,
        orch_ver: u64,
        latest_room_seq: i64,
        team_mark: &str,
        active_token: Option<&str>,
        data: Arc<String>,
    ) {
        self.orch_update = Some(OrchUpdateCacheEntry {
            orch_ver,
            latest_room_seq,
            team_mark: team_mark.to_string(),
            active_token: active_token.map(str::to_string),
            data,
        });
    }
}

pub(crate) struct UiServerState {
    pub(crate) bound_addr: SocketAddr,
    pub(crate) active_bot: Option<String>,
    pub(crate) dry_run: bool,
    pub(crate) executor: Option<Arc<TaskExecutor>>,
    pub(crate) sessions: Mutex<UiSessionStore>,
    pub(crate) bearer_csrf_token: String,
    pub(crate) bot_profiles: Mutex<BTreeMap<String, RouterProfile>>,
    pub(crate) bot_reset_after: Mutex<BTreeMap<String, u64>>,
    pub(crate) bot_state_version: AtomicU64,
    pub(crate) evolve_state_version: AtomicU64,
    pub(crate) orch_state_version: Arc<AtomicU64>,
    pub(crate) sse_cache: Mutex<SseBroadcastCache>,
    pub(crate) channel_listeners: Mutex<BTreeMap<String, ManagedChannelListener>>,
    pub(crate) listener_generation: AtomicU64,
    pub(crate) shutdown: Arc<AtomicBool>,
    pub(crate) broadcast: broadcast::BroadcastHub,
    pub(crate) automation_exec: Arc<jeo_bot_bots::AutomationExecutor>,
    pub(crate) schedule_tick_in_flight: AtomicBool,
    pub(crate) active_token_scrub: Option<String>,
    pub(crate) agent_bins: AgentBinaryOverrides,
    pub(crate) hosting: hosting::HostingState,
    pub(crate) phone: phone::Phone,
    once: once::Once,
    /// Stops agents that answer outside of tasks: rooms, channels, schedules, requests.
    pub(crate) work: CancelToken,
}

impl UiServerState {
    pub(crate) fn with_token_scrub(
        bound_addr: SocketAddr,
        active_bot: Option<String>,
        dry_run: bool,
        executor: Option<Arc<TaskExecutor>>,
        shutdown: Arc<AtomicBool>,
        active_token_scrub: Option<String>,
    ) -> Self {
        Self::with_token_scrub_and_bins(
            bound_addr,
            active_bot,
            dry_run,
            executor,
            shutdown,
            active_token_scrub,
            AgentBinaryOverrides::default(),
        )
    }

    pub(crate) fn with_token_scrub_and_bins(
        bound_addr: SocketAddr,
        active_bot: Option<String>,
        dry_run: bool,
        executor: Option<Arc<TaskExecutor>>,
        shutdown: Arc<AtomicBool>,
        active_token_scrub: Option<String>,
        agent_bins: AgentBinaryOverrides,
    ) -> Self {
        let bearer_csrf_token = random_hex(32).unwrap_or_default();
        Self {
            bound_addr,
            active_bot,
            dry_run,
            executor,
            sessions: Mutex::new(UiSessionStore::new()),
            bearer_csrf_token,
            bot_profiles: Mutex::new(BTreeMap::new()),
            bot_reset_after: Mutex::new(BTreeMap::new()),
            bot_state_version: AtomicU64::new(0),
            evolve_state_version: AtomicU64::new(0),
            orch_state_version: Arc::new(AtomicU64::new(0)),
            sse_cache: Mutex::new(SseBroadcastCache::default()),
            channel_listeners: Mutex::new(BTreeMap::new()),
            listener_generation: AtomicU64::new(0),
            shutdown,
            broadcast: broadcast::BroadcastHub::new(),
            automation_exec: Arc::new(
                jeo_bot_bots::AutomationExecutor::start(jeo_bot_bots::AUTOMATION_EXECUTOR_WORKERS)
                    .expect("automation executor threads"),
            ),
            schedule_tick_in_flight: AtomicBool::new(false),
            active_token_scrub,
            agent_bins,
            hosting: hosting::HostingState::default(),
            phone: phone::Phone::from_env(),
            once: once::Once::default(),
            work: CancelToken::new(),
        }
    }

    pub(crate) fn with_public_origin(mut self, public: hosting::PublicOrigin) -> Self {
        self.hosting.public = public;
        self
    }

    pub(crate) fn listener_snapshot(&self, name: &str) -> Option<ChannelListenerSnapshot> {
        let guard = self
            .channel_listeners
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.get(name).map(|entry| {
            entry
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        })
    }

    pub(crate) fn all_listener_snapshots(&self) -> BTreeMap<String, ChannelListenerSnapshot> {
        let guard = self
            .channel_listeners
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .map(|(k, entry)| {
                let snap = entry
                    .status
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                (k.clone(), snap)
            })
            .collect()
    }

    pub(crate) fn stop_channel_listener(&self, name: &str) -> Option<ChannelListenerSnapshot> {
        let (gen, state, status) = {
            let mut guard = self
                .channel_listeners
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let entry = guard.get_mut(name)?;
            entry.stop.store(true, Ordering::Relaxed);
            entry.turn.cancel();
            let mut life = entry.state.0.lock().unwrap_or_else(|e| e.into_inner());
            match *life {
                ListenerLifecycle::Stopping => {
                    // Another caller is already stopping this listener; do not remove while alive.
                    let snap = entry
                        .status
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    return Some(snap);
                }
                ListenerLifecycle::Running => {
                    *life = ListenerLifecycle::Stopping;
                }
                ListenerLifecycle::Stopped => {}
            }
            (
                entry.generation,
                Arc::clone(&entry.state),
                Arc::clone(&entry.status),
            )
        };

        let deadline = Instant::now() + Duration::from_secs(1);
        let exited = {
            let (lock, cvar) = &*state;
            let mut life = lock.lock().unwrap_or_else(|e| e.into_inner());
            while *life != ListenerLifecycle::Stopped {
                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    break;
                };
                if rem.is_zero() {
                    break;
                }
                let (next, _) = cvar
                    .wait_timeout(life, rem)
                    .unwrap_or_else(|e| e.into_inner());
                life = next;
            }
            *life == ListenerLifecycle::Stopped
        };

        let handle_to_join = if exited {
            let mut guard = self
                .channel_listeners
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if guard.get(name).is_some_and(|e| e.generation == gen) {
                guard.remove(name).and_then(|mut e| e.handle.take())
            } else {
                None
            }
        } else {
            // Worker is still alive after 1s grace wait; leave entry in `Stopping`
            // so `/listen/start` rejects duplicates with 409 Conflict.
            None
        };
        if let Some(h) = handle_to_join {
            let _ = h.join();
        }
        let final_snap = {
            let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
            if exited {
                st.running = false;
            }
            st.clone()
        };
        self.orch_state_version.fetch_add(1, Ordering::SeqCst);
        Some(final_snap)
    }

    /// No listener reads another message. The one it answers now may be finished.
    pub(crate) fn ask_channel_listeners_to_stop(&self) {
        let listeners = self
            .channel_listeners
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for listener in listeners.values() {
            listener.stop.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn shutdown_channel_listeners(&self) {
        let drained: Vec<ManagedChannelListener> = {
            let mut guard = self
                .channel_listeners
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let keys: Vec<String> = guard.keys().cloned().collect();
            let mut out = Vec::with_capacity(keys.len());
            for k in keys {
                if let Some(entry) = guard.remove(&k) {
                    entry.stop.store(true, Ordering::Relaxed);
                    {
                        let mut life = entry.state.0.lock().unwrap_or_else(|e| e.into_inner());
                        if *life == ListenerLifecycle::Running {
                            *life = ListenerLifecycle::Stopping;
                        }
                    }
                    out.push(entry);
                }
            }
            out
        };
        for mut entry in drained {
            if let Some(h) = entry.handle.take() {
                let _ = h.join();
            }
            {
                let mut st = entry.status.lock().unwrap_or_else(|e| e.into_inner());
                st.running = false;
            }
            {
                let (lock, cvar) = &*entry.state;
                let mut life = lock.lock().unwrap_or_else(|e| e.into_inner());
                *life = ListenerLifecycle::Stopped;
                cvar.notify_all();
            }
        }
        self.orch_state_version.fetch_add(1, Ordering::SeqCst);
    }

    fn resolve_expected_csrf(&self, auth: &UiAuthKind) -> Option<String> {
        match auth {
            UiAuthKind::Bearer => {
                (!self.bearer_csrf_token.is_empty()).then(|| self.bearer_csrf_token.clone())
            }
            UiAuthKind::Cookie(sid) => {
                let mut store = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
                store.verify_and_get_csrf(sid)
            }
            UiAuthKind::Device(device) => Some(device.csrf.clone()),
        }
    }

    fn is_sse_auth_still_valid(&self, auth: &StreamAuth) -> bool {
        let public = &self.hosting.public;
        if auth.address.is_some()
            && (auth.address != public.current() || public.shuts_out(&auth.visitor))
        {
            return false;
        }
        match &auth.who {
            UiAuthKind::Bearer => true,
            UiAuthKind::Cookie(sid) => {
                let mut store = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
                store.verify_constant_time(sid)
            }
            UiAuthKind::Device(device) => self.hosting.is_still_valid(device),
        }
    }
}

pub fn is_ui_route(path: &str) -> bool {
    matches!(
        path,
        "/" | "/index.html"
            | "/favicon.ico"
            | "/assets/app.css"
            | "/assets/app.js"
            | "/assets/icon.png"
            | "/api/ui"
    ) || path.starts_with("/api/ui/")
        || static_assets::lookup(path).is_some()
}

fn parse_bind_ip(host: &str) -> Result<IpAddr, OrchError> {
    let trimmed = host.trim();
    if trimmed.eq_ignore_ascii_case("localhost") {
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    trimmed
        .parse::<IpAddr>()
        .map_err(|e| OrchError::BadAddr(host.to_string(), e.to_string()))
}

fn resolve_ui_token(ip: IpAddr, cfg: &UiServeConfig) -> Result<(String, bool), OrchError> {
    let is_loopback = ip.is_loopback();
    if !is_loopback {
        let valid_token = cfg.token.as_deref().is_some_and(|raw| {
            let trimmed = raw.trim();
            trimmed.len() >= MIN_NON_LOOPBACK_TOKEN_LEN
                && !trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
        });
        if !(cfg.allow_non_loopback && valid_token) {
            return Err(OrchError::UnsafeBind(cfg.host.clone()));
        }
    }

    if let Some(raw) = cfg.token.as_deref() {
        let trimmed = raw.trim();
        if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(OrchError::InvalidArg(
                "UI token must not contain whitespace or control characters".to_string(),
            ));
        }
        let min_len = if is_loopback {
            MIN_LOOPBACK_TOKEN_LEN
        } else {
            MIN_NON_LOOPBACK_TOKEN_LEN
        };
        if trimmed.len() < min_len {
            return Err(OrchError::InvalidArg(format!(
                "UI token must be at least {min_len} characters"
            )));
        }
        Ok((trimmed.to_string(), false))
    } else {
        Ok((random_hex(32)?, true))
    }
}

pub(crate) fn resolve_ui_serve_bind(
    home: &BotHome,
    cfg: &crate::ServeConfig,
) -> Result<(TcpListener, SocketAddr, String), OrchError> {
    let ip = parse_bind_ip(&cfg.host)?;
    let ui_cfg = UiServeConfig {
        host: cfg.host.clone(),
        port: cfg.port,
        token: cfg.token.clone(),
        allow_non_loopback: cfg.allow_non_loopback,
        ..Default::default()
    };
    let token = if cfg.token.is_some() || !ip.is_loopback() {
        resolve_ui_token(ip, &ui_cfg)?.0
    } else {
        crate::load_or_create_token(home, None)?
    };
    let listener = TcpListener::bind(SocketAddr::new(ip, cfg.port))?;
    let addr = listener.local_addr()?;
    Ok((listener, addr, token))
}

/// Bind the UI listener, validating any explicit `--bot` before creating resources
/// or starting a `TaskExecutor` (matching Stage 1 N1).
/// Returns `(listener, bound_addr, token, token_was_generated)`.
pub fn bind_ui_server(
    home: BotHome,
    cfg: &UiServeConfig,
) -> Result<(TcpListener, SocketAddr, String, bool), OrchError> {
    if let Some(ref slug) = cfg.bot {
        if home.load_bot(slug).is_err() {
            return Err(OrchError::InvalidArg(format!(
                "bot '@{slug}' not found; run `jbs list` to see available bots or `jbs setup --default-bot {slug}` to create it"
            )));
        }
    }
    let ip = parse_bind_ip(&cfg.host)?;
    let (token, generated) = resolve_ui_token(ip, cfg)?;
    let listener = TcpListener::bind(SocketAddr::new(ip, cfg.port))?;
    let addr = listener.local_addr()?;
    Ok((listener, addr, token, generated))
}

pub fn serve_ui_forever(home: BotHome, cfg: UiServeConfig) -> Result<(), OrchError> {
    serve_ui_with(home, cfg, crate::HostOptions::default())
}

/// `serve_ui_forever` with a public origin and a stop flag. Once `host.shutdown` is set the
/// server stops accepting, gives running work a bounded time to finish, and returns.
pub fn serve_ui_with(
    home: BotHome,
    cfg: UiServeConfig,
    host: crate::HostOptions,
) -> Result<(), OrchError> {
    let public = hosting::PublicOrigin::resolve(&home, host.public_origin.as_deref())?;
    let (listener, addr, token, generated) = bind_ui_server(home.clone(), &cfg)?;
    let display_host = match addr.ip() {
        IpAddr::V6(v6) => format!("[{v6}]"),
        IpAddr::V4(v4) => v4.to_string(),
    };
    eprintln!(
        "jbs ui listening on http://{display_host}:{} (mode={})",
        addr.port(),
        if cfg.no_executor {
            "observer"
        } else if cfg.dry_run {
            "dry-run"
        } else {
            "live"
        }
    );
    phone::TokenFile::tidy_up(&home, addr.port());
    // `jbs mobile` finds a token there that nobody else knows. It goes away with this server.
    let _token_file = generated
        .then(|| phone::TokenFile::write(&home, addr.port(), &token))
        .flatten();
    if generated {
        eprintln!("Auth token (printed once): {token}");
    } else if let Some(ref env_name) = cfg.token_env_name {
        eprintln!("Auth token loaded from environment variable {env_name}");
    }
    if let Some(origin) = public.current() {
        eprintln!("Also reachable through your tunnel at {origin}");
    }

    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<jeo_bot_types::TaskActivityEvent>();
    let executor = if cfg.no_executor {
        drop(ev_tx);
        None
    } else {
        let exec = TaskExecutor::start_with_options(
            BotOrchestrator::new(home.clone()),
            Some(ev_tx),
            cfg.dry_run,
        )?;
        Some(Arc::new(exec))
    };

    let shutdown = host.shutdown;
    let ui_state = Arc::new(
        UiServerState::with_token_scrub(
            addr,
            cfg.bot,
            cfg.dry_run,
            executor.clone(),
            Arc::clone(&shutdown),
            Some(token.clone()),
        )
        .with_public_origin(public),
    );
    let bridge_hub = ui_state.broadcast.clone();
    let bridge_home = home.clone();
    let bridge_scrub = ui_state.active_token_scrub.clone();
    let bridge_shutdown = Arc::clone(&shutdown);
    let bridge_thread = executor
        .is_some()
        .then(|| {
            thread::Builder::new()
                .name("jbs-bcast-bridge".to_string())
                .spawn(move || {
                    let mut hb_seq = 0u64;
                    loop {
                        let ev = match ev_rx.recv_timeout(Duration::from_millis(50)) {
                            Ok(ev) => ev,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                if bridge_shutdown.load(Ordering::Acquire) {
                                    break;
                                }
                                continue;
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        };
                        hb_seq = hb_seq.wrapping_add(1);
                        let counts = bridge_home
                            .open_db_readonly()
                            .ok()
                            .and_then(|db| db.task_counts().ok())
                            .unwrap_or_default();
                        let queue_depth = counts.queued;
                        let (task_opt, ev_opt, is_confirm) = match ev {
                            jeo_bot_types::TaskActivityEvent::Submitted(t)
                            | jeo_bot_types::TaskActivityEvent::Updated(t)
                            | jeo_bot_types::TaskActivityEvent::Completed(t)
                            | jeo_bot_types::TaskActivityEvent::Failed(t)
                            | jeo_bot_types::TaskActivityEvent::Cancelled(t) => {
                                (Some(t), None, false)
                            }
                            jeo_bot_types::TaskActivityEvent::NeedsConfirm(t) => {
                                (Some(t), None, true)
                            }
                            jeo_bot_types::TaskActivityEvent::Event(e) => (None, Some(e), false),
                        };
                        let task_id = task_opt
                            .as_ref()
                            .map(|t| t.id)
                            .or_else(|| ev_opt.as_ref().map(|e| e.task_id))
                            .unwrap_or(0);
                        let (step_name, mascot_state, elapsed_ms) = if let Some(ref t) = task_opt {
                            let ms = match t.state {
                                TaskState::Queued => "thinking",
                                TaskState::Running => "responding",
                                TaskState::Done => "done",
                                TaskState::Failed | TaskState::NeedsConfirm => "alert",
                                TaskState::Cancelled => "idle",
                            };
                            (t.stage.clone(), ms, t.latency_ms.unwrap_or(0))
                        } else if let Some(ref e) = ev_opt {
                            (
                                e.stage.clone().unwrap_or_else(|| e.event_kind.clone()),
                                "thinking",
                                0,
                            )
                        } else {
                            ("update".to_string(), "idle", 0)
                        };
                        let safe_task = task_opt
                            .as_ref()
                            .map(|t| sanitize_task_for_ui_with_home(&bridge_home, t));
                        let safe_ev = ev_opt.as_ref().map(|e| sanitize_task_event_for_ui(e, &[]));
                        let payload = json!({
                            "run_id": format!("task-{task_id}"),
                            "task_id": task_id,
                            "step_index": 0,
                            "step_name": step_name,
                            "active_tool": Value::Null,
                            "active_subagent": Value::Null,
                            "queue_position": 0,
                            "queue_depth": queue_depth,
                            "elapsed_ms": elapsed_ms,
                            "heartbeat_seq": hb_seq,
                            "mascot_state": mascot_state,
                            "task": safe_task,
                            "event": safe_ev,
                            "counts": counts,
                        });
                        let scrub = bridge_scrub.as_deref();
                        let encoded =
                            Arc::<str>::from(encode_ui_sse_data(&payload, scrub).as_str());
                        if is_confirm {
                            bridge_hub.publish_raw("needs_confirm", Arc::clone(&encoded));
                        }
                        bridge_hub.publish_raw("task_update", encoded);
                    }
                })
                .ok()
        })
        .flatten();
    phone::look_at_start(&home, &ui_state);
    let host_loop = (executor.is_some() && !cfg.dry_run)
        .then(|| host_loops::spawn(home.clone(), Arc::clone(&ui_state)))
        .flatten();
    let work = ui_state.work.clone();
    let bcast_close = ui_state.broadcast.clone();
    let auto_exec = Arc::clone(&ui_state.automation_exec);
    let runtime = RuntimeIngressConfig {
        ui: Some(ui_state),
        shutdown: Some(shutdown),
        stop_grace: Some(crate::STOP_GRACE),
        ..Default::default()
    };
    let serve_res =
        crate::serve_with_runtime(home, listener, token, cfg.rate_limit_per_min, None, runtime);
    bcast_close.close();
    let deadline = Instant::now() + crate::STOP_GRACE;
    if let Some(exec) = executor {
        crate::finish_or_cancel_tasks(&exec, crate::STOP_GRACE);
    }
    auto_exec.shutdown_and_join();
    if let Some(h) = bridge_thread {
        let _ = h.join();
    }
    // A scheduled job gets the same time.
    let wait_for_jobs = |until: Instant| {
        while host_loop.as_ref().is_some_and(|h| !h.is_finished()) && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
    };
    wait_for_jobs(deadline);
    work.cancel();
    wait_for_jobs(Instant::now() + crate::STOP_KILL_WAIT);
    serve_res
}

#[allow(clippy::too_many_arguments)]
pub fn serve_ui_with_listener(
    home: BotHome,
    listener: TcpListener,
    bound_addr: SocketAddr,
    token: String,
    active_bot: Option<String>,
    dry_run: bool,
    executor: Option<Arc<TaskExecutor>>,
    rate_limit_per_min: u32,
    max_requests: Option<usize>,
    shutdown: Arc<AtomicBool>,
) -> Result<(), OrchError> {
    let ui_state = Arc::new(UiServerState::with_token_scrub(
        bound_addr,
        active_bot,
        dry_run,
        executor,
        Arc::clone(&shutdown),
        Some(token.clone()),
    ));
    let runtime = RuntimeIngressConfig {
        ui: Some(ui_state),
        shutdown: Some(shutdown),
        ..Default::default()
    };
    crate::serve_with_runtime(
        home,
        listener,
        token,
        rate_limit_per_min,
        max_requests,
        runtime,
    )
}

fn format_bound_host(addr: SocketAddr) -> String {
    match addr.ip() {
        IpAddr::V6(v6) => format!("[{v6}]:{}", addr.port()),
        IpAddr::V4(v4) => format!("{v4}:{}", addr.port()),
    }
}

pub(crate) fn is_allowed_host(host: &str, bound_addr: SocketAddr) -> bool {
    let h = host.trim();
    if h.is_empty() {
        return false;
    }
    let port = bound_addr.port();
    if bound_addr.ip().is_loopback() {
        let mut allowed = vec![
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
            format!("[::1]:{port}"),
        ];
        if port == 80 {
            allowed.push("127.0.0.1".to_string());
            allowed.push("localhost".to_string());
            allowed.push("[::1]".to_string());
        }
        allowed.iter().any(|a| h.eq_ignore_ascii_case(a))
    } else {
        let exact = format_bound_host(bound_addr);
        if h.eq_ignore_ascii_case(&exact) {
            return true;
        }
        if port == 80 {
            let bare = match bound_addr.ip() {
                IpAddr::V6(v6) => format!("[{v6}]"),
                IpAddr::V4(v4) => v4.to_string(),
            };
            return h.eq_ignore_ascii_case(&bare);
        }
        false
    }
}

/// May a program call the `/v1` routes under this `Host`? On a loopback address: any IP address,
/// a name without a dot, `*.localhost`, and the names that containers have for this computer,
/// such as `host.docker.internal`. A server on another address may have any name.
pub(crate) fn is_local_api_host(host: &str, bound_addr: SocketAddr) -> bool {
    if !bound_addr.ip().is_loopback() || is_allowed_host(host, bound_addr) {
        return true;
    }
    let host = host.trim().to_ascii_lowercase();
    if host.parse::<SocketAddr>().is_ok() || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
    {
        return true;
    }
    let name = host.split(':').next().unwrap_or_default();
    !name.is_empty()
        && (!name.contains('.')
            || name.ends_with(".localhost")
            || name.ends_with(".internal")
                && (name.starts_with("host.") || name.starts_with("gateway.")))
}

fn is_allowed_origin(origin: &str, bound_addr: SocketAddr) -> bool {
    let o = origin.trim();
    if o.is_empty() {
        return false;
    }
    let port = bound_addr.port();
    if bound_addr.ip().is_loopback() {
        let mut allowed = vec![
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
            format!("http://[::1]:{port}"),
        ];
        if port == 80 {
            allowed.push("http://127.0.0.1".to_string());
            allowed.push("http://localhost".to_string());
            allowed.push("http://[::1]".to_string());
        }
        allowed.iter().any(|a| o.eq_ignore_ascii_case(a))
    } else {
        let exact = format!("http://{}", format_bound_host(bound_addr));
        if o.eq_ignore_ascii_case(&exact) {
            return true;
        }
        if port == 80 {
            let bare = match bound_addr.ip() {
                IpAddr::V6(v6) => format!("http://[{v6}]"),
                IpAddr::V4(v4) => format!("http://{v4}"),
            };
            return o.eq_ignore_ascii_case(&bare);
        }
        false
    }
}

fn is_allowed_sec_fetch_site(val: &str, is_api: bool) -> bool {
    let lower = val.trim().to_ascii_lowercase();
    if is_api {
        lower == "same-origin"
    } else {
        matches!(lower.as_str(), "same-origin" | "none")
    }
}

fn decode_query_component(raw: &str) -> Result<String, ()> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(());
                }
                let hi = (bytes[i + 1] as char).to_digit(16).ok_or(())?;
                let lo = (bytes[i + 2] as char).to_digit(16).ok_or(())?;
                out.push(((hi << 4) | lo) as u8);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

fn parse_query_params(query: &str) -> Result<BTreeMap<String, String>, ()> {
    let mut out = BTreeMap::new();
    if query.is_empty() {
        return Ok(out);
    }
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = part.split_once('=').unwrap_or((part, ""));
        let k = decode_query_component(raw_k)?;
        let v = decode_query_component(raw_v)?;
        out.insert(k, v);
    }
    Ok(out)
}

fn has_forbidden_query_token(params: &BTreeMap<String, String>) -> bool {
    params.keys().any(|k| {
        let lower = k.trim().to_ascii_lowercase();
        FORBIDDEN_QUERY_TOKEN_KEYS.contains(&lower.as_str())
    })
}

/// Every value that this browser sent for the cookie `name`. A page on another computer of the
/// same network can add cookies of that name, so each one is checked and none takes the place of
/// the own one. JeoBts gives out 64 hex digits; nothing else is worth a look.
fn cookie_values<'a>(
    headers: &'a BTreeMap<String, String>,
    name: &'a str,
) -> impl Iterator<Item = &'a str> {
    let raw = headers.get("cookie").map_or("", String::as_str);
    raw.split(';')
        .filter_map(|part| part.split_once('='))
        .filter(move |(k, _)| k.trim() == name)
        .map(|(_, v)| v.trim())
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_json_content_type(headers: &BTreeMap<String, String>) -> bool {
    let Some(ct) = headers.get("content-type") else {
        return false;
    };
    let media = ct.split(';').next().unwrap_or("").trim();
    media.eq_ignore_ascii_case("application/json")
}

fn parse_ui_execution_mode(raw: &str) -> Result<ExecutionMode, String> {
    if raw.trim().eq_ignore_ascii_case("auto") {
        Ok(ExecutionMode::Auto)
    } else {
        parse_execution_mode(raw)
    }
}

/// Mode for one dispatch in `session`: the request's `mode` when given, else the session's own.
fn resolve_session_mode(
    parsed: &Value,
    session: &BotSessionRecord,
) -> Result<Option<ExecutionMode>, String> {
    [
        parsed.get("mode").and_then(Value::as_str),
        session.mode.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|m| !m.is_empty())
    .map(parse_ui_execution_mode)
    .transpose()
}

/// Room and channel turns take `AskOptions`, not an `ExecutionMode`, so set the same fields the
/// task executor sets for a direct turn.
fn apply_execution_mode(ask: &mut AskOptions, mode: &ExecutionMode) -> Result<(), String> {
    match mode {
        ExecutionMode::Auto => {}
        ExecutionMode::Router { profile } => {
            ask.provider = Some(ProviderKind::Router);
            ask.router_profile = Some(*profile);
        }
        ExecutionMode::Pinned { provider, model } => {
            let kind = ProviderKind::from_str(provider)?;
            if kind == ProviderKind::Router {
                return Err("router mode cannot pin a model; use router:<profile>".to_string());
            }
            ask.provider = Some(kind);
            ask.model = model.clone();
        }
        ExecutionMode::Agent { agent, model } => {
            ask.agent = Some(*agent);
            ask.provider = Some(ProviderKind::from_cli_agent(*agent));
            ask.model = model.clone();
            ask.require_agent_login_even_in_dry_run = true;
        }
    }
    Ok(())
}

/// Options for a room or channel turn dispatched from `session`.
fn session_ask_options(
    parsed: &Value,
    session: &BotSessionRecord,
    dry_run: bool,
    thinking: Option<ThinkingLevel>,
    origin: RequestOrigin,
) -> Result<AskOptions, String> {
    let mut ask = AskOptions {
        dry_run,
        thinking,
        confirm_owner: false,
        http_origin: true,
        origin,
        ..Default::default()
    };
    if let Some(mode) = resolve_session_mode(parsed, session)? {
        apply_execution_mode(&mut ask, &mode)?;
    }
    Ok(ask)
}

fn skip_csi_seq<I: Iterator<Item = char>>(chars: &mut std::iter::Peekable<I>, out: &mut String) {
    const MAX_ESC_SCAN: usize = 256;
    for _ in 0..MAX_ESC_SCAN {
        match chars.peek().copied() {
            Some('\n') => {
                out.push('\n');
                let _ = chars.next();
                break;
            }
            Some(c) => {
                let _ = chars.next();
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
            None => break,
        }
    }
}

fn skip_string_seq<I: Iterator<Item = char>>(chars: &mut std::iter::Peekable<I>, out: &mut String) {
    const MAX_ESC_SCAN: usize = 256;
    for _ in 0..MAX_ESC_SCAN {
        match chars.peek().copied() {
            Some('\n') => {
                out.push('\n');
                let _ = chars.next();
                break;
            }
            Some('\x07') | Some('\u{009c}') => {
                let _ = chars.next();
                break;
            }
            Some('\x1b') => {
                let _ = chars.next();
                if chars.peek() == Some(&'\\') {
                    let _ = chars.next();
                    break;
                }
            }
            Some(_) => {
                let _ = chars.next();
            }
            None => break,
        }
    }
}

fn strip_ansi_and_controls(s: &str) -> Cow<'_, str> {
    let mut all_clean_ascii = true;
    for &b in s.as_bytes() {
        if !((0x20..=0x7e).contains(&b) || b == b'\n' || b == b'\t') {
            all_clean_ascii = false;
            break;
        }
    }
    if all_clean_ascii {
        return Cow::Borrowed(s);
    }
    if s.chars().all(|ch| {
        ch == '\n'
            || ch == '\t'
            || (ch != '\r' && ch != '\x1b' && !ch.is_control() && !is_invisible_or_bidi_char(ch))
    }) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    skip_csi_seq(&mut chars, &mut out);
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    let _ = chars.next();
                    skip_string_seq(&mut chars, &mut out);
                }
                Some(_) => {
                    let _ = chars.next();
                }
                None => {}
            }
            continue;
        }
        if ch == '\u{009b}' {
            skip_csi_seq(&mut chars, &mut out);
            continue;
        }
        if matches!(
            ch,
            '\u{009d}' | '\u{0090}' | '\u{0098}' | '\u{009e}' | '\u{009f}'
        ) {
            skip_string_seq(&mut chars, &mut out);
            continue;
        }
        if ch == '\n' || ch == '\t' {
            out.push(ch);
            continue;
        }
        // Persian and many emoji need the joiners. Elsewhere one could only split a secret or
        // hide a text.
        let joins =
            matches!(ch, '\u{200c}' | '\u{200d}') && joiner_may_follow(ch, out.chars().next_back());
        if !joins && (ch == '\r' || ch.is_control() || is_invisible_or_bidi_char(ch)) {
            continue;
        }
        out.push(ch);
    }
    Cow::Owned(out)
}

const MAX_JWT_LEN: usize = 8192;

struct CompactView {
    compact: String,
    orig_starts: Vec<usize>,
    orig_ends: Vec<usize>,
}

fn is_split_separator(ch: char) -> bool {
    matches!(ch, '\n' | '\r' | '\t' | ' ' | '\u{2028}' | '\u{2029}')
        || is_invisible_or_bidi_char(ch)
}

fn gap_has_line_break(gap: &str) -> bool {
    gap.chars().any(|c| matches!(c, '\n' | '\r'))
}

fn gap_has_line_or_tab(gap: &str) -> bool {
    gap.chars()
        .any(|c| matches!(c, '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}'))
}

fn gap_has_unicode_sep(gap: &str) -> bool {
    gap.chars().any(|c| matches!(c, '\u{2028}' | '\u{2029}'))
}

fn gap_has_blank_line(gap: &str) -> bool {
    gap.bytes().filter(|&b| b == b'\n').count() >= 2
}

fn gap_has_whitespace(gap: &str) -> bool {
    gap.chars()
        .any(|c| matches!(c, '\n' | '\r' | '\t' | ' ' | '\u{2028}' | '\u{2029}'))
}

fn starts_with_list_marker(text: &str, orig_pos: usize) -> bool {
    let rest = &text[orig_pos..];
    rest.starts_with("- ") || rest.starts_with("-\t")
}

fn chunk_followed_by_assignment(text: &str, orig_after: usize) -> bool {
    let rest = text[orig_after..].trim_start_matches([' ', '\t']);
    rest.starts_with('=') || rest.starts_with(':')
}

fn is_iso_locale_tag(chunk: &[u8]) -> bool {
    if chunk.len() == 5 {
        return chunk[0].is_ascii_lowercase()
            && chunk[1].is_ascii_lowercase()
            && matches!(chunk[2], b'-' | b'_')
            && chunk[3].is_ascii_uppercase()
            && chunk[4].is_ascii_uppercase();
    }
    if chunk.len() == 10 {
        return chunk[0].is_ascii_lowercase()
            && chunk[1].is_ascii_lowercase()
            && matches!(chunk[2], b'-' | b'_')
            && chunk[3].is_ascii_uppercase()
            && chunk[4].is_ascii_lowercase()
            && chunk[5].is_ascii_lowercase()
            && chunk[6].is_ascii_lowercase()
            && matches!(chunk[7], b'-' | b'_')
            && chunk[8].is_ascii_uppercase()
            && chunk[9].is_ascii_uppercase();
    }
    false
}

fn multiline_tail_looks_like_secret(prefix: &[u8], tail: &[u8]) -> bool {
    let mut digits = 0usize;
    let mut upper = 0usize;
    let mut lower = 0usize;
    let mut underscores = 0usize;
    let mut hyphens = 0usize;
    let mut lower_to_upper = 0usize;
    let mut upper_to_upper = 0usize;
    let mut case_transitions = 0usize;
    let mut prev_letter: Option<bool> = None;

    for &b in tail {
        if b.is_ascii_digit() {
            digits += 1;
            prev_letter = None;
        } else if b.is_ascii_uppercase() {
            upper += 1;
            match prev_letter {
                Some(false) => {
                    lower_to_upper += 1;
                    case_transitions += 1;
                }
                Some(true) => {
                    upper_to_upper += 1;
                }
                None => {}
            }
            prev_letter = Some(true);
        } else if b.is_ascii_lowercase() {
            lower += 1;
            if prev_letter == Some(true) {
                case_transitions += 1;
            }
            prev_letter = Some(false);
        } else {
            if b == b'_' {
                underscores += 1;
            } else if b == b'-' {
                hyphens += 1;
            }
            prev_letter = None;
        }
    }

    let letters = upper + lower;
    if digits >= 1 && letters >= 1 {
        return !(underscores >= 2 && upper == 0 && digits < 2);
    }
    if prefix.starts_with(b"xox") && digits >= 6 {
        return true;
    }
    digits == 0
        && underscores == 0
        && hyphens <= 1
        && upper >= 4
        && lower >= 4
        && upper * 10 >= letters * 3
        && lower * 10 >= letters * 3
        && lower_to_upper >= 3
        && (upper_to_upper >= 2 || case_transitions * 2 >= letters)
}

fn is_ascii_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_token_tail_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
}

fn is_jwt_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
}

fn is_jwt_sig_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn continuation_chunk_looks_like_secret(prefix: &[u8], chunk: &[u8]) -> bool {
    if chunk.is_empty() {
        return false;
    }
    if multiline_tail_looks_like_secret(prefix, chunk) {
        return true;
    }
    let mut digits = 0usize;
    let mut upper = 0usize;
    let mut lower = 0usize;
    let mut underscores = 0usize;
    let mut hyphens = 0usize;
    let mut lower_to_upper = 0usize;
    let mut upper_to_upper = 0usize;
    let mut prev_letter: Option<bool> = None;

    for &b in chunk {
        if b.is_ascii_digit() {
            digits += 1;
            prev_letter = None;
        } else if b.is_ascii_uppercase() {
            upper += 1;
            match prev_letter {
                Some(false) => lower_to_upper += 1,
                Some(true) => upper_to_upper += 1,
                None => {}
            }
            prev_letter = Some(true);
        } else if b.is_ascii_lowercase() {
            lower += 1;
            prev_letter = Some(false);
        } else {
            if b == b'_' {
                underscores += 1;
            } else if b == b'-' {
                hyphens += 1;
            }
            prev_letter = None;
        }
    }

    if digits >= 4 && upper == 0 && lower == 0 && underscores <= 1 {
        return true;
    }
    let letters = upper + lower;
    if digits == 0
        && underscores + hyphens <= 3
        && upper >= 2
        && lower >= 2
        && upper * 10 >= letters * 3
        && lower * 10 >= letters * 3
        && (lower_to_upper >= 2 || (upper_to_upper >= 1 && lower_to_upper >= 1))
    {
        return true;
    }
    if digits == 0 && lower == 0 && underscores == 0 && hyphens <= 1 && upper >= 8 {
        return true;
    }
    false
}

fn jwt_sig_continuation_looks_like_secret(
    chunk: &[u8],
    jwt_wrapped: bool,
    cur_sig_len: usize,
) -> bool {
    if chunk.is_empty() {
        return false;
    }
    if continuation_chunk_looks_like_secret(b"jwt", chunk) {
        return true;
    }
    if jwt_wrapped && matches!(cur_sig_len + chunk.len(), 43 | 64 | 86 | 342) {
        return true;
    }
    let mut digits = 0usize;
    let mut upper = 0usize;
    let mut lower = 0usize;
    let mut delims = 0usize;
    let mut lower_to_upper = 0usize;
    let mut upper_to_upper = 0usize;
    let mut prev_letter: Option<bool> = None;

    for &b in chunk {
        if b.is_ascii_digit() {
            digits += 1;
            prev_letter = None;
        } else if b.is_ascii_uppercase() {
            upper += 1;
            match prev_letter {
                Some(false) => lower_to_upper += 1,
                Some(true) => upper_to_upper += 1,
                None => {}
            }
            prev_letter = Some(true);
        } else if b.is_ascii_lowercase() {
            lower += 1;
            prev_letter = Some(false);
        } else {
            if b == b'_' || b == b'-' {
                delims += 1;
            }
            prev_letter = None;
        }
    }

    if digits >= 1 {
        return true;
    }
    if delims >= 1 && (chunk.len() <= 12 || upper >= 1) {
        return true;
    }
    if upper >= 1 && lower >= 1 && chunk.len() <= 8 && (lower_to_upper >= 1 || upper_to_upper >= 1)
    {
        return true;
    }
    if jwt_wrapped && cur_sig_len < 64 && lower == 0 && upper >= 2 && chunk.len() <= 8 {
        return true;
    }
    false
}

fn is_upper_alnum_byte(b: u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit()
}

fn orig_start_boundary_ok(text: &str, orig_start: usize) -> bool {
    orig_start == 0 || !is_ascii_ident_byte(text.as_bytes()[orig_start - 1])
}

fn build_compact_view(text: &str) -> CompactView {
    let mut compact = String::with_capacity(text.len());
    let mut orig_starts = Vec::with_capacity(text.len());
    let mut orig_ends = Vec::with_capacity(text.len());
    for (byte_idx, ch) in text.char_indices() {
        if is_split_separator(ch) {
            continue;
        }
        let end = byte_idx + ch.len_utf8();
        compact.push(ch);
        for _ in 0..ch.len_utf8() {
            orig_starts.push(byte_idx);
            orig_ends.push(end);
        }
    }
    CompactView {
        compact,
        orig_starts,
        orig_ends,
    }
}

fn prefix_gaps_ok(
    view: &CompactView,
    text: &str,
    pos: usize,
    prefix_len: usize,
    allow_plain_space_in_prefix: bool,
) -> Option<bool> {
    let mut crossed_ws = false;
    for idx in (pos + 1)..(pos + prefix_len) {
        let gap = &text[view.orig_ends[idx - 1]..view.orig_starts[idx]];
        if !gap.is_empty() {
            if gap_has_whitespace(gap) {
                crossed_ws = true;
            }
            if gap_has_line_break(gap) && starts_with_list_marker(text, view.orig_starts[idx]) {
                return None;
            }
            if !allow_plain_space_in_prefix && !gap_has_line_or_tab(gap) {
                return None;
            }
        }
    }
    Some(crossed_ws)
}

fn next_contiguous_chunk<'a>(
    view: &'a CompactView,
    text: &str,
    start: usize,
    allow_byte: fn(u8) -> bool,
) -> &'a [u8] {
    let bytes = view.compact.as_bytes();
    if start >= bytes.len() || !allow_byte(bytes[start]) {
        return &[];
    }
    let mut end = start + 1;
    while end < bytes.len() && allow_byte(bytes[end]) {
        let gap = &text[view.orig_ends[end - 1]..view.orig_starts[end]];
        if !gap.is_empty() {
            break;
        }
        end += 1;
    }
    &bytes[start..end]
}

fn chunk_looks_like_space_secret_part(chunk: &[u8]) -> bool {
    if chunk.is_empty() {
        return false;
    }
    if chunk.starts_with(b"ant-") || chunk.starts_with(b"api03-") {
        return true;
    }
    chunk
        .iter()
        .any(|&b| b.is_ascii_digit() || b == b'_' || b == b'-')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenTailLimit {
    Variable,
    FixedTarget(usize),
    Exact(usize),
}

#[allow(clippy::too_many_arguments)]
fn match_prefixed_token(
    view: &CompactView,
    text: &str,
    pos: usize,
    prefix: &[u8],
    min_tail: usize,
    allow_plain_space_in_prefix: bool,
    allow_tail_byte: fn(u8) -> bool,
    tail_limit: TokenTailLimit,
) -> Option<usize> {
    let bytes = view.compact.as_bytes();
    if !bytes[pos..].starts_with(prefix) {
        return None;
    }
    if !orig_start_boundary_ok(text, view.orig_starts[pos]) {
        return None;
    }
    let mut crossed_ws_before_min =
        prefix_gaps_ok(view, text, pos, prefix.len(), allow_plain_space_in_prefix)?;

    let max_end = match tail_limit {
        TokenTailLimit::Variable => (pos + 256).min(bytes.len()),
        TokenTailLimit::FixedTarget(full) | TokenTailLimit::Exact(full) => {
            (pos + prefix.len() + full).min(bytes.len())
        }
    };
    let mut k = pos + prefix.len();
    let mut tail_len = 0usize;

    while k < max_end {
        if !allow_tail_byte(bytes[k]) {
            break;
        }
        let gap = &text[view.orig_ends[k - 1]..view.orig_starts[k]];
        if !gap.is_empty() && gap_has_whitespace(gap) {
            let has_lb = gap_has_line_break(gap);
            let has_unicode_sep = gap_has_unicode_sep(gap);
            if has_lb && starts_with_list_marker(text, view.orig_starts[k]) {
                break;
            }
            if prefix == b"sk-" && tail_len == 2 && &bytes[pos + 3..pos + 5] == b"SK" {
                break;
            }
            let next_chunk = next_contiguous_chunk(view, text, k, allow_tail_byte);
            if next_chunk.is_empty()
                || is_iso_locale_tag(next_chunk)
                || chunk_followed_by_assignment(text, view.orig_ends[k + next_chunk.len() - 1])
            {
                break;
            }
            let still_seeking_min =
                matches!(tail_limit, TokenTailLimit::Exact(_)) || tail_len < min_tail;
            if still_seeking_min {
                if !gap_has_line_or_tab(gap) && !chunk_looks_like_space_secret_part(next_chunk) {
                    break;
                }
                crossed_ws_before_min = true;
            } else if has_unicode_sep && !has_lb {
                // Same-line U+2028/U+2029 continuation bounded by max_end.
            } else if !gap_has_line_or_tab(gap) {
                if !(chunk_looks_like_space_secret_part(next_chunk)
                    && continuation_chunk_looks_like_secret(prefix, next_chunk))
                {
                    break;
                }
            } else {
                if gap_has_blank_line(gap) || (has_lb && bytes[k - 1] == b'.') {
                    break;
                }
                let completes_fixed_target = match tail_limit {
                    TokenTailLimit::FixedTarget(full) => {
                        let rem = full.saturating_sub(tail_len);
                        rem >= 4
                            && next_chunk.len() == rem
                            && (!next_chunk.contains(&b'_')
                                || next_chunk
                                    .iter()
                                    .any(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
                    }
                    _ => false,
                };
                if !completes_fixed_target
                    && !continuation_chunk_looks_like_secret(prefix, next_chunk)
                {
                    break;
                }
            }
        }
        k += 1;
        tail_len += 1;
    }

    let len_ok = match tail_limit {
        TokenTailLimit::Exact(exact) => tail_len == exact,
        _ => tail_len >= min_tail,
    };
    if !len_ok {
        return None;
    }
    if crossed_ws_before_min
        && !multiline_tail_looks_like_secret(prefix, &bytes[pos + prefix.len()..k])
    {
        return None;
    }
    Some(k)
}

enum JwtMatchOutcome {
    Matched(usize),
    FailedSkipTo(usize),
}

fn match_jwt(view: &CompactView, text: &str, pos: usize, d1: usize) -> JwtMatchOutcome {
    let bytes = view.compact.as_bytes();
    let max_end = (pos + MAX_JWT_LEN).min(bytes.len());
    let mut k = pos + 3;
    let mut seg_lens = [3usize, 0usize, 0usize];
    let mut dot_idx = 0usize;
    let mut jwt_wrapped = false;

    while k < max_end {
        let b = bytes[k];
        if !is_jwt_byte(b) {
            break;
        }
        let gap = &text[view.orig_ends[k - 1]..view.orig_starts[k]];
        if !gap.is_empty() && gap_has_whitespace(gap) {
            let has_lb = gap_has_line_break(gap);
            let has_unicode_sep = gap_has_unicode_sep(gap);
            if dot_idx == 2 && seg_lens[2] >= 3 {
                if b == b'.' {
                    break;
                }
                if has_lb && starts_with_list_marker(text, view.orig_starts[k]) {
                    break;
                }
                let next_chunk = next_contiguous_chunk(view, text, k, is_jwt_sig_byte);
                if next_chunk.is_empty()
                    || is_iso_locale_tag(next_chunk)
                    || chunk_followed_by_assignment(text, view.orig_ends[k + next_chunk.len() - 1])
                {
                    break;
                }
                if has_unicode_sep && !has_lb {
                    // Same-line U+2028/U+2029 continuation bounded by MAX_JWT_LEN.
                } else if !gap_has_line_or_tab(gap)
                    || gap_has_blank_line(gap)
                    || !jwt_sig_continuation_looks_like_secret(next_chunk, jwt_wrapped, seg_lens[2])
                {
                    break;
                }
            } else {
                if has_lb {
                    jwt_wrapped = true;
                }
                if has_lb && starts_with_list_marker(text, view.orig_starts[k]) {
                    break;
                }
                let next_chunk = next_contiguous_chunk(view, text, k, is_jwt_byte);
                if next_chunk.is_empty()
                    || chunk_followed_by_assignment(text, view.orig_ends[k + next_chunk.len() - 1])
                {
                    break;
                }
                if !gap_has_line_or_tab(gap)
                    && !next_chunk.starts_with(b".")
                    && !chunk_looks_like_space_secret_part(next_chunk)
                {
                    break;
                }
            }
        }

        if b == b'.' {
            if dot_idx == 0 {
                if seg_lens[0] < 8 {
                    return JwtMatchOutcome::FailedSkipTo(k + 1);
                }
                dot_idx = 1;
            } else if dot_idx == 1 {
                if seg_lens[1] < 4 {
                    return JwtMatchOutcome::FailedSkipTo(d1 + 1);
                }
                dot_idx = 2;
            } else {
                break;
            }
        } else {
            seg_lens[dot_idx] += 1;
        }
        k += 1;
    }

    if dot_idx == 2 && seg_lens[0] >= 8 && seg_lens[1] >= 4 && seg_lens[2] >= 3 {
        JwtMatchOutcome::Matched(k)
    } else if k >= d1 {
        JwtMatchOutcome::FailedSkipTo(d1 + 1)
    } else {
        JwtMatchOutcome::FailedSkipTo(k)
    }
}

fn find_ascii_ci(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle))
}

fn match_pem_block(view: &CompactView, pos: usize) -> Option<usize> {
    let bytes = view.compact.as_bytes();
    if bytes.len().saturating_sub(pos) < 10
        || !bytes[pos..pos + 10].eq_ignore_ascii_case(b"-----BEGIN")
    {
        return None;
    }
    let header_limit = (pos + 74).min(bytes.len());
    let rel_header_end = find_ascii_ci(&bytes[pos + 10..header_limit], b"-----")?;
    let label_slice = &bytes[pos + 10..pos + 10 + rel_header_end];
    find_ascii_ci(label_slice, b"PRIVATEKEY")?;
    let body_start = pos + 10 + rel_header_end + 5;
    let mut search = body_start;
    while let Some(rel_end) = find_ascii_ci(&bytes[search..], b"-----END") {
        let end_tag_start = search + rel_end;
        let footer_limit = (end_tag_start + 72).min(bytes.len());
        if let Some(rel_close) = find_ascii_ci(&bytes[end_tag_start + 8..footer_limit], b"-----") {
            return Some(end_tag_start + 8 + rel_close + 5);
        }
        search = end_tag_start + 8;
    }
    // Fail closed for truncated PEM private key blocks.
    Some(bytes.len())
}

fn find_split_secret_and_token_ranges(
    text: &str,
    active_token: Option<&str>,
) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return Vec::new();
    }
    let view = build_compact_view(text);
    let bytes = view.compact.as_bytes();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut jwt_dots: Option<Vec<usize>> = None;
    let mut jwt_dot_cursor = 0usize;
    let mut jwt_skip_until = 0usize;

    if let Some(tok) = active_token.filter(|t| !t.is_empty()) {
        let tok_compact: String = tok.chars().filter(|c| !is_split_separator(*c)).collect();
        if !tok_compact.is_empty() {
            let mut tpos = 0usize;
            while tpos <= view.compact.len() {
                let Some(rel) = view.compact[tpos..].find(&tok_compact) else {
                    break;
                };
                let m_start = tpos + rel;
                let m_end = m_start + tok_compact.len();
                ranges.push((view.orig_starts[m_start], view.orig_ends[m_end - 1]));
                tpos = m_end;
            }
        }
    }

    let mut pos = 0usize;
    while pos < bytes.len() {
        let matched_end = match bytes[pos] {
            b's' => match_prefixed_token(
                &view,
                text,
                pos,
                b"sk-ant-",
                8,
                true,
                is_token_tail_byte,
                TokenTailLimit::Variable,
            )
            .or_else(|| {
                match_prefixed_token(
                    &view,
                    text,
                    pos,
                    b"sk-",
                    16,
                    false,
                    is_token_tail_byte,
                    TokenTailLimit::Variable,
                )
            }),
            b'g' => match_prefixed_token(
                &view,
                text,
                pos,
                b"github_pat_",
                16,
                false,
                is_token_tail_byte,
                TokenTailLimit::Variable,
            )
            .or_else(|| {
                [b"ghp_", b"gho_", b"ghu_", b"ghs_", b"ghr_"]
                    .iter()
                    .find_map(|p| {
                        match_prefixed_token(
                            &view,
                            text,
                            pos,
                            *p,
                            16,
                            false,
                            is_token_tail_byte,
                            TokenTailLimit::FixedTarget(36),
                        )
                    })
            }),
            b'x' => [b"xoxb-", b"xoxp-", b"xoxa-", b"xoxr-", b"xoxs-", b"xoxe-"]
                .iter()
                .find_map(|p| {
                    match_prefixed_token(
                        &view,
                        text,
                        pos,
                        *p,
                        8,
                        false,
                        is_token_tail_byte,
                        TokenTailLimit::Variable,
                    )
                }),
            b'A' => match_prefixed_token(
                &view,
                text,
                pos,
                b"AIza",
                20,
                false,
                is_token_tail_byte,
                TokenTailLimit::FixedTarget(35),
            )
            .or_else(|| {
                match_prefixed_token(
                    &view,
                    text,
                    pos,
                    b"AKIA",
                    16,
                    false,
                    is_upper_alnum_byte,
                    TokenTailLimit::Exact(16),
                )
            })
            .or_else(|| {
                match_prefixed_token(
                    &view,
                    text,
                    pos,
                    b"ASIA",
                    16,
                    false,
                    is_upper_alnum_byte,
                    TokenTailLimit::Exact(16),
                )
            }),
            b'e' => {
                if pos >= jwt_skip_until
                    && bytes[pos..].starts_with(b"eyJ")
                    && orig_start_boundary_ok(text, view.orig_starts[pos])
                    && prefix_gaps_ok(&view, text, pos, 3, false).is_some()
                {
                    let dots = jwt_dots.get_or_insert_with(|| {
                        bytes
                            .iter()
                            .enumerate()
                            .filter_map(|(idx, &b)| (b == b'.').then_some(idx))
                            .collect()
                    });
                    while jwt_dot_cursor < dots.len() && dots[jwt_dot_cursor] < pos + 3 {
                        jwt_dot_cursor += 1;
                    }
                    if jwt_dot_cursor + 1 < dots.len() {
                        let d1 = dots[jwt_dot_cursor];
                        let d2 = dots[jwt_dot_cursor + 1];
                        if d1 >= pos + 8
                            && d2 >= d1 + 5
                            && d2 + 4 <= bytes.len()
                            && (d2 + 4) - pos <= MAX_JWT_LEN
                        {
                            match match_jwt(&view, text, pos, d1) {
                                JwtMatchOutcome::Matched(end) => Some(end),
                                JwtMatchOutcome::FailedSkipTo(skip) => {
                                    jwt_skip_until = jwt_skip_until.max(skip);
                                    None
                                }
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            b'-' => match_pem_block(&view, pos),
            _ => None,
        };
        if let Some(end) = matched_end.filter(|&e| e > pos) {
            ranges.push((view.orig_starts[pos], view.orig_ends[end - 1]));
            pos = end;
        } else {
            pos += 1;
        }
    }

    ranges
}

fn merge_ranges(ranges: &mut Vec<(usize, usize)>) {
    ranges.sort_unstable_by_key(|&(start, end)| (start, end));
    let mut write = 0usize;
    for read in 0..ranges.len() {
        let (start, end) = ranges[read];
        if write > 0 && start <= ranges[write - 1].1 {
            ranges[write - 1].1 = ranges[write - 1].1.max(end);
        } else {
            ranges[write] = (start, end);
            write += 1;
        }
    }
    ranges.truncate(write);
}

fn apply_merged_redaction_ranges(text: &str, merged: &[(usize, usize)]) -> String {
    if merged.is_empty() {
        return text.to_string();
    }
    let mut rebuilt = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for &(start, end) in merged {
        rebuilt.push_str(&text[cursor..start]);
        rebuilt.push_str("[redacted]");
        cursor = end;
    }
    rebuilt.push_str(&text[cursor..]);
    rebuilt
}

fn contains_active_token(s: &str, active_token: &str) -> bool {
    if active_token.is_empty() {
        return false;
    }
    let cleaned = strip_ansi_and_controls(s);
    if cleaned.contains(active_token) {
        return true;
    }
    let view = build_compact_view(&cleaned);
    view.compact.contains(active_token)
}

/// Zero-allocation prefilter for `find_split_secret_and_token_ranges` on already-stripped text
/// (where `\r` and invisible/BiDi chars are already gone, so only `' '`, `'\n'`, `'\t'`,
/// `\u{2028}`, and `\u{2029}` are split separators). Returns `true` whenever a split-secret or
/// active-token match is even theoretically possible.
fn may_contain_split_secret(cleaned: &str, active_token: Option<&str>) -> bool {
    if cleaned.is_empty() {
        return false;
    }
    let tok_owned: Option<String>;
    let tok_prefix: &[u8] = match active_token.filter(|t| !t.is_empty()) {
        None => &[],
        Some(tok) => {
            if !tok.chars().any(is_split_separator) {
                let b = tok.as_bytes();
                &b[..b.len().min(5)]
            } else {
                let compact: String = tok.chars().filter(|c| !is_split_separator(*c)).collect();
                if compact.is_empty() {
                    &[]
                } else {
                    tok_owned = Some(compact);
                    let b = tok_owned.as_deref().unwrap_or("").as_bytes();
                    &b[..b.len().min(5)]
                }
            }
        }
    };
    let tok_plen = tok_prefix.len();

    let bytes = cleaned.as_bytes();
    let mut win = [0u8; 5];
    let mut count = 0usize;
    let mut saw_eyj = false;
    let mut dot_count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if matches!(b, b' ' | b'\n' | b'\t') {
            i += 1;
            continue;
        }
        if b == 0xe2
            && bytes.get(i + 1) == Some(&0x80)
            && matches!(bytes.get(i + 2), Some(0xa8 | 0xa9))
        {
            i += 3;
            continue;
        }
        if b == b'.' {
            dot_count += 1;
            if saw_eyj && dot_count >= 2 {
                return true;
            }
        }
        win.copy_within(1.., 0);
        win[4] = b;
        count += 1;
        if tok_plen > 0 && count >= tok_plen && &win[5 - tok_plen..] == tok_prefix {
            return true;
        }
        if count >= 3 {
            let s3 = &win[2..];
            if s3 == b"sk-" {
                return true;
            }
            if s3 == b"eyJ" {
                saw_eyj = true;
                if dot_count >= 2 {
                    return true;
                }
            }
        }
        if count >= 4 {
            let s4 = &win[1..];
            if matches!(
                s4,
                b"ghp_"
                    | b"gho_"
                    | b"ghu_"
                    | b"ghs_"
                    | b"ghr_"
                    | b"gith"
                    | b"AIza"
                    | b"AKIA"
                    | b"ASIA"
            ) {
                return true;
            }
        }
        if count >= 5
            && matches!(
                &win,
                b"xoxb-" | b"xoxp-" | b"xoxa-" | b"xoxr-" | b"xoxs-" | b"xoxe-" | b"-----"
            )
        {
            return true;
        }
        i += 1;
    }
    saw_eyj && dot_count >= 2
}

/// Zero-allocation prefilter for `redact_secrets` on already-stripped text (no `\r`).
/// Returns `true` whenever `redact_secrets(cleaned)` could possibly alter `cleaned`.
fn may_trigger_redact_secrets(cleaned: &str) -> bool {
    let bytes = cleaned.as_bytes();
    for &b in bytes {
        if b >= 0x80 || matches!(b, b'=' | b':' | b'-' | b'_' | b'.') {
            return true;
        }
    }
    if bytes
        .windows(4)
        .any(|w| matches!(w, b"AKIA" | b"ASIA" | b"AIza"))
    {
        return true;
    }
    bytes.windows(7).any(|w| w.eq_ignore_ascii_case(b"bearer "))
}

/// Strip ANSI/C1/invisible/BiDi/control chars FIRST so escape sequences cannot split secret tokens,
/// run the single linear O(N) prefix/PEM/JWT/active-token scanner across split separators, union
/// any originally-dropped `redact_secrets` assignment/cross-line drops so the split scanner can
/// only add redactions, and then run single-line `redact_secrets` without joining keyword lines.
fn sanitize_and_redact_text(s: &str, active_token: Option<&str>) -> String {
    let cleaned = strip_ansi_and_controls(s);
    if !may_contain_split_secret(&cleaned, active_token) {
        if !may_trigger_redact_secrets(&cleaned) {
            return cleaned.into_owned();
        }
        return redact_secrets(&cleaned).text;
    }
    let mut ranges = find_split_secret_and_token_ranges(&cleaned, active_token);
    if ranges.is_empty() {
        if !may_trigger_redact_secrets(&cleaned) {
            return cleaned.into_owned();
        }
        return redact_secrets(&cleaned).text;
    }
    merge_ranges(&mut ranges);

    let orig_redacted = redact_secrets(&cleaned);
    if orig_redacted.redacted_lines > 0 {
        let mut extra_ranges: Vec<(usize, usize)> = Vec::new();
        let mut range_idx = 0usize;
        let mut line_start = 0usize;
        let mut redacted_lines_iter = orig_redacted.text.split('\n');
        for raw_line in cleaned.split('\n') {
            let line_end = line_start + raw_line.len();
            let orig_line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            while range_idx < ranges.len() && ranges[range_idx].1 <= line_start {
                range_idx += 1;
            }
            let mut has_overlap = false;
            let mut needs_full_line = false;
            let mut j = range_idx;
            while j < ranges.len() && ranges[j].0 < line_end {
                let (rs, _) = ranges[j];
                has_overlap = true;
                if rs < line_start || orig_line.contains('=') || orig_line.contains(':') {
                    needs_full_line = true;
                    break;
                }
                j += 1;
            }
            if orig_redacted.dropped_key_blocks == 0 {
                if let Some(red_line) = redacted_lines_iter.next() {
                    if needs_full_line
                        && line_end > line_start
                        && orig_line != red_line
                        && red_line == REDACTED_LINE_MARKER
                    {
                        extra_ranges.push((line_start, line_end));
                    }
                }
            } else if needs_full_line
                && has_overlap
                && line_end > line_start
                && !orig_line.contains("-----BEGIN ")
                && redact_secrets(orig_line).redacted_lines > 0
            {
                extra_ranges.push((line_start, line_end));
            }
            line_start = line_end + 1;
        }
        if !extra_ranges.is_empty() {
            ranges.extend(extra_ranges);
            merge_ranges(&mut ranges);
        }
    }

    let after_split = apply_merged_redaction_ranges(&cleaned, &ranges);
    redact_secrets(&after_split).text
}

pub(crate) fn sanitize_and_redact_evolve_text(s: &str, active_token: Option<&str>) -> String {
    let base = sanitize_and_redact_text(s, active_token);
    redact_secrets_and_pii(&base).text
}

/// Text that a person has to read before they say yes to it: every word that the agent gets,
/// with `~` for the owner's home folder. Secrets were taken out when the task was stored.
fn card_text(raw: &str) -> String {
    home_as_tilde(&clean_written_text(raw))
}

/// Whether this field of a waiting task, or of the event that asks about it, went through
/// `card_text`. The scrubbers below would hide words that the agent gets. A part of a team run
/// has a title and may wait too, but it is not a card.
fn is_card_field(object: &Map<String, Value>, key: &str) -> bool {
    let is = |field: &str| object.get(field).and_then(Value::as_str) == Some("needs_confirm");
    match key {
        "title" | "prompt" | "confirm_question" | "confirm_card" => {
            is("state") && object.contains_key("confirm_question")
        }
        "message" | "payload_json" => is("event_kind"),
        _ => false,
    }
}

fn without_active_token(v: &Value, active_token: Option<&str>) -> Value {
    let Some(token) = active_token.filter(|t| !t.is_empty()) else {
        return v.clone();
    };
    match v {
        Value::String(s) => Value::String(s.replace(token, "[redacted]")),
        Value::Array(items) => items
            .iter()
            .map(|item| without_active_token(item, active_token))
            .collect(),
        Value::Object(map) => map
            .iter()
            .map(|(k, val)| (k.clone(), without_active_token(val, active_token)))
            .collect(),
        other => other.clone(),
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn sanitize_and_redact_evolve_json(v: &Value, active_token: Option<&str>) -> Value {
    sanitize_and_redact_evolve_json_inner(v, None, active_token)
}

fn sanitize_and_redact_evolve_json_inner(
    v: &Value,
    field_key: Option<&str>,
    active_token: Option<&str>,
) -> Value {
    match v {
        Value::String(s) => {
            let preserve_hash = field_key.is_some_and(|k| EVOLVE_HASH_FIELDS.contains(&k))
                && is_hex64(s)
                && !active_token.is_some_and(|tok| contains_active_token(s, tok));
            if preserve_hash {
                Value::String(s.clone())
            } else {
                Value::String(sanitize_and_redact_evolve_text(s, active_token))
            }
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| sanitize_and_redact_evolve_json_inner(item, field_key, active_token))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, val) in map {
                let clean_key = sanitize_and_redact_evolve_text(k, active_token);
                let clean_val = if is_card_field(map, k) {
                    without_active_token(val, active_token)
                } else {
                    sanitize_and_redact_evolve_json_inner(val, Some(k.as_str()), active_token)
                };
                out.insert(clean_key, clean_val);
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub(crate) fn sanitize_and_redact_json(v: &Value, active_token: Option<&str>) -> Value {
    match v {
        Value::String(s) => Value::String(sanitize_and_redact_text(s, active_token)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| sanitize_and_redact_json(item, active_token))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, val) in map {
                let clean_val = if is_card_field(map, k) {
                    without_active_token(val, active_token)
                } else {
                    sanitize_and_redact_json(val, active_token)
                };
                out.insert(sanitize_and_redact_text(k, active_token), clean_val);
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn security_headers_block() -> String {
    format!(
        "Content-Security-Policy: {UI_CSP_HEADER}\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\
         Cache-Control: no-store\r\n"
    )
}

fn write_ui_bytes(
    mut stream: &TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
) -> Result<(), std::io::Error> {
    let mut buf = Vec::with_capacity(512 + body.len());
    let _ = write!(
        buf,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n{}",
        body.len(),
        security_headers_block()
    );
    for (k, v) in extra_headers {
        let _ = write!(buf, "{k}: {v}\r\n");
    }
    buf.extend_from_slice(b"\r\n");
    if !body.is_empty() {
        buf.extend_from_slice(body);
    }
    stream.write_all(&buf)?;
    stream.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

fn write_ui_json(
    stream: &UiStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_headers: &[(&str, &str)],
) -> Result<(), std::io::Error> {
    write_ui_json_scrub(stream, status, reason, payload, extra_headers, None)
}

fn write_ui_json_scrub(
    stream: &UiStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_headers: &[(&str, &str)],
    active_token: Option<&str>,
) -> Result<(), std::io::Error> {
    let sanitized = stream.readable(sanitize_and_redact_json(payload, active_token));
    let body = serde_json::to_vec(&sanitized).unwrap_or_else(|_| b"{}".to_vec());
    stream.answered(status, reason, &body);
    write_ui_bytes(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        &body,
        extra_headers,
    )
}

fn write_ui_json_evolve_scrub(
    stream: &UiStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_headers: &[(&str, &str)],
    active_token: Option<&str>,
) -> Result<(), std::io::Error> {
    let sanitized = stream.readable(sanitize_and_redact_evolve_json(payload, active_token));
    let body = serde_json::to_vec(&sanitized).unwrap_or_else(|_| b"{}".to_vec());
    write_ui_bytes(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        &body,
        extra_headers,
    )
}

fn extract_and_verify_csrf(headers: &BTreeMap<String, String>, expected_csrf: &str) -> bool {
    if expected_csrf.is_empty() {
        return false;
    }
    let primary = headers.get(UI_CSRF_HEADER_NAME).map(|s| s.trim());
    let alt = headers.get("x-csrf-token").map(|s| s.trim());
    if primary.is_none() && alt.is_none() {
        return false;
    }
    let exp = expected_csrf.as_bytes();
    if let Some(p) = primary {
        if p.is_empty() || !constant_time_eq(p.as_bytes(), exp) {
            return false;
        }
    }
    if let Some(a) = alt {
        if a.is_empty() || !constant_time_eq(a.as_bytes(), exp) {
            return false;
        }
    }
    true
}

fn is_csrf_protected_mutation(method: &str, path: &str) -> bool {
    if method != "POST" {
        return false;
    }
    if team::is_post_route(path)
        || agent_api::is_csrf_post_route(path)
        || superagent_api::is_csrf_post_route(path)
        || stage3_api::is_csrf_post_route(path)
        || s4a_api::is_csrf_post_route(path)
        || s4b_api::is_csrf_post_route(path)
        || pc_link_api::is_csrf_post_route(path)
        || trust_api::is_csrf_post_route(path)
    {
        return true;
    }
    matches!(
        path,
        "/api/ui/logout"
            | "/api/ui/tasks"
            | "/api/ui/bots"
            | "/api/ui/sessions"
            | "/api/ui/channels"
            | "/api/ui/rooms"
            | "/api/ui/agents/refresh"
            | "/api/ui/agents/select"
            | "/api/ui/agents/sync-router"
            | "/api/ui/accounts/select"
            | "/api/ui/providers/configure"
            | "/api/ui/providers/remove"
            | "/api/ui/providers/select"
            | "/api/ui/providers/test"
            | "/api/ui/code"
            | "/api/ui/evolve/jev/mode"
            | "/api/ui/evolve/ontology/rollback"
            | "/api/ui/evolve/skills/decision"
            | "/api/ui/evolve/skills/restore"
            | "/api/ui/hosting/config"
            | "/api/ui/hosting/pair-code"
            | phone::START
            | phone::STOP
    ) || (path.starts_with("/api/ui/hosting/devices/") && path.ends_with("/revoke"))
        || (path.starts_with("/api/ui/tasks/")
            && (path.ends_with("/confirm") || path.ends_with("/cancel")))
        || (path.starts_with("/api/ui/bots/")
            && (path.ends_with("/config")
                || path.ends_with("/reset-chat")
                || path.ends_with("/pause")
                || path.ends_with("/remove")))
        || (path.starts_with("/api/ui/sessions/")
            && (path.ends_with("/update")
                || path.ends_with("/delete")
                || path.ends_with("/dispatch")))
        || (path.starts_with("/api/ui/channels/")
            && (path.ends_with("/update")
                || path.ends_with("/remove")
                || path.ends_with("/test")
                || path.ends_with("/send")
                || path.ends_with("/listen/start")
                || path.ends_with("/listen/stop")
                || path.ends_with("/reset-cursor")))
        || (path.starts_with("/api/ui/rooms/")
            && (path.ends_with("/post") || path.ends_with("/stop") || path.ends_with("/remove")))
}

fn is_post_only_route(path: &str) -> bool {
    if team::is_post_route(path)
        || agent_api::is_post_only_route(path)
        || superagent_api::is_post_only_route(path)
        || stage3_api::is_post_only_route(path)
        || s4a_api::is_post_only_route(path)
        || s4b_api::is_post_only_route(path)
        || pc_link_api::is_post_only_route(path)
        || trust_api::is_post_only_route(path)
    {
        return true;
    }
    matches!(
        path,
        "/api/ui/logout"
            | "/api/ui/bots"
            | "/api/ui/agents/refresh"
            | "/api/ui/agents/select"
            | "/api/ui/agents/sync-router"
            | "/api/ui/accounts/select"
            | "/api/ui/providers/configure"
            | "/api/ui/providers/remove"
            | "/api/ui/providers/select"
            | "/api/ui/providers/test"
            | "/api/ui/code"
            | "/api/ui/evolve/jev/mode"
            | "/api/ui/evolve/ontology/rollback"
            | "/api/ui/evolve/skills/decision"
            | "/api/ui/evolve/skills/restore"
            | "/api/ui/hosting/config"
            | "/api/ui/hosting/pair-code"
            | phone::START
            | phone::STOP
    ) || (path.starts_with("/api/ui/hosting/devices/") && path.ends_with("/revoke"))
        || (path.starts_with("/api/ui/bots/")
            && (path.ends_with("/config")
                || path.ends_with("/reset-chat")
                || path.ends_with("/pause")
                || path.ends_with("/remove")))
        || (path.starts_with("/api/ui/sessions/")
            && (path.ends_with("/update")
                || path.ends_with("/delete")
                || path.ends_with("/dispatch")))
        || (path.starts_with("/api/ui/channels/")
            && (path.ends_with("/update")
                || path.ends_with("/remove")
                || path.ends_with("/test")
                || path.ends_with("/send")
                || path.ends_with("/listen/start")
                || path.ends_with("/listen/stop")
                || path.ends_with("/reset-cursor")))
        || (path.starts_with("/api/ui/rooms/")
            && (path.ends_with("/post") || path.ends_with("/stop") || path.ends_with("/remove")))
}

fn is_get_only_evolve_route(path: &str) -> bool {
    if team::is_get_route(path)
        || workspace_view::is_route(path)
        || agent_api::is_get_only_route(path)
        || superagent_api::is_get_only_route(path)
        || stage3_api::is_get_only_route(path)
        || s4a_api::is_get_only_route(path)
        || s4b_api::is_get_only_route(path)
        || pc_link_api::is_get_only_route(path)
        || trust_api::is_get_only_route(path)
    {
        return true;
    }
    matches!(
        path,
        "/api/ui/agents"
            | "/api/ui/accounts"
            | "/api/ui/providers"
            | "/api/ui/orch"
            | "/api/ui/evolve/overview"
            | "/api/ui/evolve/jev"
            | "/api/ui/evolve/ontology"
            | "/api/ui/evolve/skills"
            | skill_text::ROUTE
            | "/api/ui/evolve/cua"
            | "/api/ui/hosting"
            | phone::STATUS
    ) || path
        .strip_prefix("/api/ui/rooms/")
        .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
}

fn is_get_or_post_collection_route(path: &str) -> bool {
    matches!(
        path,
        "/api/ui/sessions" | "/api/ui/channels" | "/api/ui/rooms" | "/api/ui/todos"
    ) || superagent_api::is_get_or_post_collection_route(path)
        || s4a_api::is_get_or_post_collection_route(path)
        || trust_api::is_get_or_post_collection_route(path)
}

fn is_safe_path_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 96
        && !raw.contains("..")
        && !raw
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\'))
}

fn write_ui_reject_and_drain(
    stream: &TcpStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_header: Option<(&str, &str)>,
    drain_deadline: Duration,
) -> Result<(), std::io::Error> {
    // Keep the caller's `ActiveConnGuard` held during this short bounded drain so
    // pre-auth 413/415 floods can never bypass MAX_CONNS and spawn unbounded OS threads.
    let sanitized = sanitize_and_redact_json(payload, None);
    let body = serde_json::to_vec(&sanitized).unwrap_or_else(|_| b"{}".to_vec());
    let mut header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n{}",
        body.len(),
        security_headers_block()
    );
    if let Some((k, v)) = extra_header {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    let mut s = stream;
    s.write_all(header.as_bytes())?;
    s.write_all(b"\r\n")?;
    s.write_all(&body)?;
    s.flush()?;
    let _ = stream.shutdown(Shutdown::Write);
    drain(stream, drain_deadline);
    Ok(())
}

/// Reads for a moment what the caller still sends, so that the answer gets through.
fn drain(stream: &TcpStream, drain_deadline: Duration) {
    let deadline = Instant::now() + drain_deadline.min(Duration::from_millis(150));
    let mut drained = 0usize;
    let mut buf = [0u8; 4096];
    let mut reader = stream;
    while drained < 64 * 1024 {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(50));
        let _ = stream.set_read_timeout(Some(rem));
        use std::io::Read;
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => drained += n,
            Err(_) => break,
        }
    }
}

fn respond_ui_unauth_rate_limited(
    stream: &UiStream,
    limiters: &RateLimiters,
    peer_ip: &str,
    error_code: &str,
) -> Result<(), std::io::Error> {
    if !limiters.allow_unauth(peer_ip) {
        return write_ui_json(
            stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            &[("Retry-After", "60")],
        );
    }
    write_ui_json(
        stream,
        401,
        "Unauthorized",
        &json!({ "error": error_code }),
        &[],
    )
}

fn verify_ui_auth(
    home: &BotHome,
    headers: &BTreeMap<String, String>,
    server_token: &str,
    ui_state: &UiServerState,
) -> Option<UiAuthKind> {
    // Fail closed if an Authorization header is present and invalid; never fall through to cookie.
    if let Some(raw_auth) = headers.get("authorization") {
        let bearer = raw_auth
            .strip_prefix("Bearer ")
            .or_else(|| raw_auth.strip_prefix("bearer "))?;
        return constant_time_eq(bearer.as_bytes(), server_token.as_bytes())
            .then_some(UiAuthKind::Bearer);
    }
    for sid in cookie_values(headers, UI_SESSION_COOKIE_NAME) {
        let mut store = ui_state.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if store.verify_constant_time(sid) {
            return Some(UiAuthKind::Cookie(sid.to_string()));
        }
    }
    ui_state
        .hosting
        .device_of(home, headers)
        .map(UiAuthKind::Device)
}

fn parse_strict_task_id(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>().ok()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_ui_connection<R: BufRead>(
    home: &BotHome,
    tcp: &TcpStream,
    reader: &mut R,
    deadline: Instant,
    method: &str,
    path: &str,
    query: &str,
    headers: &BTreeMap<String, String>,
    peer_ip: &str,
    server_token: &str,
    limiters: &RateLimiters,
    pool: &Arc<ChannelWorkerPool>,
    runtime: &RuntimeIngressConfig,
    active_sse: &Arc<Mutex<usize>>,
    conn_guard: &mut ActiveConnGuard,
    ui_state: &Arc<UiServerState>,
) -> Result<(), std::io::Error> {
    let is_api = path == "/api/ui" || path.starts_with("/api/ui/");
    let public = ui_state.hosting.public.is_public_request(headers);
    let public_address = ui_state.hosting.public.current();
    let stream = &UiStream::new(tcp, home, public);
    if public && public_address.is_none() {
        return hosting::refuse_without_address(stream);
    }

    // 1. Host header DNS-rebinding guard (required on all UI/API/SSE routes)
    let Some(host) = headers.get("host") else {
        return write_ui_json(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "invalid_host" }),
            &[],
        );
    };
    let is_public_host = ui_state.hosting.public.is_host(host);
    if !is_public_host && !is_allowed_host(host, ui_state.bound_addr) {
        return write_ui_json(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "invalid_host" }),
            &[],
        );
    }

    // 2. Exact loopback/bound Origin CSRF guard (zero wildcard CORS). Behind the public host only
    // the public origin counts.
    if let Some(origin) = headers.get("origin") {
        if !(ui_state.hosting.public.is_origin(origin)
            || !is_public_host && is_allowed_origin(origin, ui_state.bound_addr))
        {
            return write_ui_json(
                stream,
                403,
                "Forbidden",
                &json!({ "error": "invalid_origin" }),
                &[],
            );
        }
    }

    // 3. Sec-Fetch-Site guard. Opening the start page from a link elsewhere is allowed (pairing
    // links are sent by mail or chat): the page is static and cannot be framed.
    if let Some(sfs) = headers.get("sec-fetch-site") {
        let opens_start_page = method == "GET"
            && path == "/"
            && headers
                .get("sec-fetch-mode")
                .is_some_and(|v| v == "navigate")
            && headers
                .get("sec-fetch-dest")
                .is_some_and(|v| v == "document");
        if !opens_start_page && !is_allowed_sec_fetch_site(sfs, is_api) {
            return write_ui_json(
                stream,
                403,
                "Forbidden",
                &json!({ "error": "cross_site_forbidden" }),
                &[],
            );
        }
    }

    // 4. Static assets (unauthenticated; still protected by Host/Origin/CSP headers)
    if !is_api {
        if let Some((content_type, asset)) = static_assets::lookup(path).filter(|_| method == "GET")
        {
            return write_ui_bytes(stream, 200, "OK", content_type, asset, &[]);
        }
        return match (method, path) {
            ("GET", "/") | ("GET", "/index.html") => write_ui_bytes(
                stream,
                200,
                "OK",
                "text/html; charset=utf-8",
                UI_INDEX_HTML.as_bytes(),
                &[],
            ),
            ("GET", "/assets/app.css") => write_ui_bytes(
                stream,
                200,
                "OK",
                "text/css; charset=utf-8",
                UI_APP_CSS.as_bytes(),
                &[],
            ),
            ("GET", "/assets/app.js") => write_ui_bytes(
                stream,
                200,
                "OK",
                "application/javascript; charset=utf-8",
                UI_APP_JS.as_bytes(),
                &[],
            ),
            ("GET", "/assets/icon.png") | ("GET", "/favicon.ico") => {
                write_ui_bytes(stream, 200, "OK", "image/png", UI_ICON_PNG, &[])
            }
            _ => write_ui_json(
                stream,
                405,
                "Method Not Allowed",
                &json!({ "error": "method_not_allowed" }),
                &[],
            ),
        };
    }

    // 5. Query-string parsing & token rejection on ALL /api/ui/* routes
    let query_params = match parse_query_params(query) {
        Ok(q) => q,
        Err(()) => {
            return write_ui_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_query_string" }),
                &[],
            );
        }
    };
    if has_forbidden_query_token(&query_params) {
        return write_ui_json(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "query_token_forbidden" }),
            &[],
        );
    }

    let mut caller = hosting::Caller {
        public,
        ..Default::default()
    };
    let rate_key = caller.rate_key(peer_ip);
    let peer_ip = rate_key.as_str();

    // 6. Auth cookie exchange endpoints (`POST /api/ui/auth`, `POST /api/ui/pair`)
    if path == "/api/ui/pair" && method != "POST" {
        return write_ui_json(
            stream,
            405,
            "Method Not Allowed",
            &json!({ "error": "method_not_allowed" }),
            &[("Allow", "POST")],
        );
    }
    let signs_in = method == "POST" && matches!(path, "/api/ui/pair" | "/api/ui/auth");
    let place = (signs_in && public)
        .then(|| try_acquire_slot(&limiters.sign_ins, crate::MAX_PUBLIC_SIGN_INS));
    if let Some(None) = place {
        return write_ui_reject_and_drain(
            stream,
            503,
            "Service Unavailable",
            &json!({ "error": "too_many_connections" }),
            Some(("Retry-After", "5")),
            runtime.drain_deadline,
        );
    }
    if path == "/api/ui/pair" {
        return hosting::handle_pair(
            home, stream, reader, deadline, headers, peer_ip, limiters, runtime, ui_state, public,
        );
    }
    if method == "POST" && path == "/api/ui/auth" {
        return handle_ui_auth(
            home,
            stream,
            reader,
            deadline,
            headers,
            peer_ip,
            server_token,
            limiters,
            runtime,
            ui_state,
            public,
        );
    }

    // 7. Constant-time Bearer, HttpOnly cookie session or paired device verification
    let Some(auth_kind) = verify_ui_auth(home, headers, server_token, ui_state) else {
        return respond_ui_unauth_rate_limited(stream, limiters, peer_ip, "unauthorized");
    };
    caller.token_session = matches!(auth_kind, UiAuthKind::Cookie(_));
    if let UiAuthKind::Device(device) = &auth_kind {
        caller.device_id = Some(device.id.clone());
    }
    // Rooms are read by many, so their texts are scrubbed for the owner too, like task answers.
    let is_room = path.starts_with("/api/ui/rooms");
    let stream = &UiStream::new(tcp, home, is_room || !caller.is_owner());

    if !limiters.allow_verified(&caller.rate_key(peer_ip)) {
        return write_ui_json_scrub(
            stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            &[("Retry-After", "60")],
            Some(server_token),
        );
    }

    let Some(expected_csrf) = ui_state.resolve_expected_csrf(&auth_kind) else {
        return respond_ui_unauth_rate_limited(stream, limiters, peer_ip, "unauthorized");
    };

    // 7b. Enforce exact HTTP methods on mutating/read-only routes (never GET-triggered mutations)
    if is_post_only_route(path) && method != "POST" {
        return write_ui_json_scrub(
            stream,
            405,
            "Method Not Allowed",
            &json!({ "error": "method_not_allowed" }),
            &[("Allow", "POST")],
            Some(server_token),
        );
    }
    if is_get_only_evolve_route(path) && method != "GET" {
        return write_ui_json_scrub(
            stream,
            405,
            "Method Not Allowed",
            &json!({ "error": "method_not_allowed" }),
            &[("Allow", "GET")],
            Some(server_token),
        );
    }
    if is_get_or_post_collection_route(path) && !matches!(method, "GET" | "POST") {
        return write_ui_json_scrub(
            stream,
            405,
            "Method Not Allowed",
            &json!({ "error": "method_not_allowed" }),
            &[("Allow", "GET, POST")],
            Some(server_token),
        );
    }

    // 7c. Per-session constant-time CSRF check on EVERY mutating POST route (except /api/ui/auth)
    if is_csrf_protected_mutation(method, path) && !extract_and_verify_csrf(headers, &expected_csrf)
    {
        return write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "invalid_or_missing_csrf_token" }),
            &[],
            Some(server_token),
        );
    }

    // 7d. Paired devices and the public origin may only make the listed changes (deny by default)
    if !matches!(method, "GET" | "HEAD")
        && !caller.is_owner()
        && (!hosting::remote_may_post(path, caller.device_id.as_deref())
            || hosting::dispatches_to_channel(home, path))
    {
        return write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({
                "error": "owner_session_required",
                "message": "This change needs the computer that runs JeoBts: open the local address there and sign in with the token.",
            }),
            &[],
            Some(server_token),
        );
    }

    // 8. Logout endpoint (`POST /api/ui/logout`)
    if method == "POST" && path == "/api/ui/logout" {
        for sid in cookie_values(headers, UI_SESSION_COOKIE_NAME) {
            let mut store = ui_state.sessions.lock().unwrap_or_else(|e| e.into_inner());
            store.revoke(sid);
        }
        ui_state.hosting.revoke_previous(home, headers);
        ui_state.broadcast.notify_all();
        let clear_cookie = hosting::cookie_header(UI_SESSION_COOKIE_NAME, "", Some(0), public);
        let clear_device =
            hosting::cookie_header(hosting::UI_DEVICE_COOKIE_NAME, "", Some(0), public);
        return write_ui_json_scrub(
            stream,
            200,
            "OK",
            &json!({ "ok": true }),
            &[
                ("Set-Cookie", clear_cookie.as_str()),
                ("Set-Cookie", clear_device.as_str()),
            ],
            Some(server_token),
        );
    }

    // 9. SSE stream endpoint (`GET /api/ui/events`) with dedicated MAX_SSE_CONNS budget
    // and optional validated `?bot=<slug>` scoping for `snapshot.evolve` / `evolve_update`.
    if method == "GET" && path == "/api/ui/events" {
        let sse_bot = match parse_evolve_bot_query(home, &query_params) {
            Ok(b) => b,
            Err((status, reason, err)) => {
                return write_ui_json_evolve_scrub(
                    stream,
                    status,
                    reason,
                    &json!({ "error": err }),
                    &[],
                    Some(server_token),
                );
            }
        };
        let auth = StreamAuth {
            who: auth_kind,
            address: public_address.filter(|_| public),
            visitor: hosting::Visitor::of(headers),
        };
        return handle_ui_sse(
            home, stream, runtime, active_sse, conn_guard, ui_state, auth, sse_bot,
        );
    }

    // 10. Read bounded JSON body for POST endpoints
    let content_len = match parse_content_length(headers) {
        Ok(n) => n,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_content_length" }),
                &[],
                Some(server_token),
            );
        }
    };
    if content_len > MAX_UI_BODY_BYTES {
        return write_ui_reject_and_drain(
            stream,
            413,
            "Payload Too Large",
            &json!({ "error": "body_too_large" }),
            None,
            runtime.drain_deadline,
        );
    }
    if method == "POST" && content_len > 0 && !is_json_content_type(headers) {
        return write_ui_reject_and_drain(
            stream,
            415,
            "Unsupported Media Type",
            &json!({ "error": "content_type_must_be_json" }),
            None,
            runtime.drain_deadline,
        );
    }
    let body = match read_exact_body_with_deadline(reader, content_len, deadline) {
        Ok(b) => b,
        Err(e) => {
            if crate::is_timeout_error(&e) {
                return write_ui_json(
                    stream,
                    408,
                    "Request Timeout",
                    &json!({ "error": "request_timeout" }),
                    &[],
                );
            }
            return Err(e);
        }
    };

    if !caller.is_owner() && method == "POST" && hosting::re_aims_channel(path, &body) {
        return write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({
                "error": "owner_session_required",
                "message": "Choosing another channel or thread needs the computer that runs JeoBts.",
            }),
            &[],
            Some(server_token),
        );
    }
    if !caller.is_owner()
        && method == "POST"
        && !hosting::remote_workspace_allowed(home, ui_state.active_bot.as_deref(), path, &body)
    {
        return write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({
                "error": "owner_session_required",
                "message": "Choosing another folder needs the computer that runs JeoBts.",
            }),
            &[],
            Some(server_token),
        );
    }
    let peer_is_loopback = stream.peer_addr().is_ok_and(|a| a.ip().is_loopback());

    let turn =
        once::key(method, path, headers, &auth_kind).map(|key| ui_state.once.turn(key, stream));
    match &turn {
        Some(once::Turn::Again(first)) => {
            return write_ui_bytes(
                stream,
                first.status,
                &first.reason,
                "application/json; charset=utf-8",
                &first.body,
                &[],
            );
        }
        // Without an answer the page tells its owner to look before sending again.
        Some(once::Turn::Unknown) => return Ok(()),
        Some(once::Turn::First(_)) | None => {}
    }

    // 11. REST route dispatch
    match (method, path) {
        ("GET", "/api/ui/hosting") => hosting::handle_get(
            home,
            stream,
            ui_state,
            &caller,
            peer_is_loopback,
            server_token,
        ),
        ("POST", "/api/ui/hosting/config") => hosting::handle_config(
            home,
            stream,
            ui_state,
            &body,
            &caller,
            peer_is_loopback,
            server_token,
        ),
        ("POST", "/api/ui/hosting/pair-code") => {
            hosting::handle_pair_code(home, stream, ui_state, &body, server_token)
        }
        (_, phone::STATUS | phone::START | phone::STOP) => {
            let answer = if caller.is_owner() && peer_is_loopback {
                // For a program with the bearer token, as in `/api/ui/state`.
                let csrf = matches!(auth_kind, UiAuthKind::Bearer).then_some(expected_csrf);
                phone::answer(home, ui_state, path, &body, csrf)
            } else {
                Err(phone::Refusal::not_here())
            };
            phone::write(stream, answer, server_token)
        }
        ("POST", p) if p.starts_with("/api/ui/hosting/devices/") => {
            let id = p["/api/ui/hosting/devices/".len()..]
                .strip_suffix("/revoke")
                .unwrap_or_default();
            hosting::handle_revoke(home, stream, ui_state, id, server_token)
        }
        ("GET", "/api/ui/state") => {
            let payload = read_ui_state_payload(home, ui_state, false, None);
            match payload {
                Ok(mut v) => {
                    if let Some(obj) = v.as_object_mut() {
                        // A cookie alone must not be enough to learn the CSRF token: cookies are
                        // shared by every port of a host. Browsers got it when they signed in.
                        if matches!(auth_kind, UiAuthKind::Bearer) {
                            obj.insert("csrf_token".to_string(), json!(expected_csrf));
                        }
                        obj.insert("csrf_header".to_string(), json!("X-Jeo-Csrf-Token"));
                        // A paired device hides what only the computer with JeoBts may change.
                        obj.insert("is_owner".to_string(), json!(caller.is_owner()));
                        if caller.is_owner() && peer_is_loopback {
                            let needs_look = ui_state.phone.needs_look();
                            obj.insert("phone_needs_look".to_string(), json!(needs_look));
                        }
                    }
                    write_ui_json_scrub(stream, 200, "OK", &v, &[], Some(server_token))
                }
                Err(e) => write_ui_json_scrub(
                    stream,
                    500,
                    "Internal Server Error",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                ),
            }
        }
        ("GET", "/api/ui/agents") => {
            handle_ui_agents_list(home, stream, ui_state, &query_params, server_token)
        }
        ("GET", "/api/ui/providers") => {
            handle_ui_providers_list(home, stream, ui_state, &query_params, server_token)
        }
        ("POST", "/api/ui/providers/configure") => {
            handle_ui_providers_configure(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/providers/remove") => {
            handle_ui_providers_remove(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/providers/select") => {
            handle_ui_providers_select(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/providers/test") => {
            handle_ui_providers_test(home, stream, ui_state, &body, server_token)
        }
        ("GET", "/api/ui/accounts") => {
            handle_ui_accounts_list(home, stream, ui_state, &query_params, server_token)
        }
        ("POST", "/api/ui/accounts/select") => {
            handle_ui_accounts_select(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/agents/refresh") => {
            handle_ui_agents_refresh(home, stream, ui_state, server_token)
        }
        ("POST", "/api/ui/agents/select") => {
            handle_ui_agents_select(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/agents/sync-router") => {
            handle_ui_agents_sync_router(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/agents/login") => {
            agent_api::handle_agents_login(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/agent/dispatch") => {
            agent_api::handle_agent_dispatch(home, stream, ui_state, &body, server_token)
        }
        ("GET", p) if p.starts_with("/api/ui/agent/runs/") => {
            let id = &p["/api/ui/agent/runs/".len()..];
            agent_api::handle_agent_run_get(home, stream, ui_state, id, server_token)
        }
        ("POST", p) if p.starts_with("/api/ui/agent/runs/") && p.ends_with("/steer") => {
            let id = &p["/api/ui/agent/runs/".len()..p.len() - "/steer".len()];
            agent_api::handle_agent_run_steer(home, stream, ui_state, id, &body, server_token)
        }
        ("GET", "/api/ui/todos") => {
            agent_api::handle_todos_list(home, stream, &query_params, server_token)
        }
        ("POST", "/api/ui/todos") => {
            agent_api::handle_todos_create(home, stream, ui_state, &body, server_token)
        }
        ("POST", p) if p.starts_with("/api/ui/todos/") && p.ends_with("/toggle") => {
            let id = &p["/api/ui/todos/".len()..p.len() - "/toggle".len()];
            agent_api::handle_todo_toggle(home, stream, ui_state, id, server_token)
        }
        ("POST", p) if p.starts_with("/api/ui/todos/") && p.ends_with("/rm") => {
            let id = &p["/api/ui/todos/".len()..p.len() - "/rm".len()];
            agent_api::handle_todo_rm(home, stream, ui_state, id, server_token)
        }
        ("GET", p)
            if superagent_api::is_get_only_route(p)
                || superagent_api::is_get_or_post_collection_route(p) =>
        {
            superagent_api::handle_get(
                home,
                stream,
                ui_state,
                &caller,
                p,
                &query_params,
                server_token,
            )
            .expect("matched GET superagent route")
        }
        ("POST", p) if superagent_api::is_csrf_post_route(p) => {
            superagent_api::handle_post(home, stream, ui_state, p, &body, server_token)
                .expect("matched POST superagent route")
        }
        ("GET", p) if stage3_api::is_get_only_route(p) => {
            stage3_api::handle_get(home, stream, &caller, p, server_token)
                .expect("matched GET stage3 route")
        }
        ("POST", p) if stage3_api::is_csrf_post_route(p) => {
            stage3_api::handle_post(home, stream, &caller, p, &body, server_token)
                .expect("matched POST stage3 route")
        }
        (m, p)
            if s4a_api::is_get_only_route(p)
                || s4a_api::is_post_only_route(p)
                || s4a_api::is_get_or_post_collection_route(p) =>
        {
            s4a_api::handle_ui(
                home,
                stream,
                ui_state,
                &caller,
                m,
                p,
                &query_params,
                &body,
                server_token,
            )
            .expect("matched S4-A route")
        }
        (m, p) if s4b_api::is_get_only_route(p) || s4b_api::is_post_only_route(p) => {
            s4b_api::handle_ui(home, stream, ui_state, &caller, m, p, &body, server_token)
                .expect("matched S4-B route")
        }
        (m, p) if pc_link_api::is_get_only_route(p) || pc_link_api::is_post_only_route(p) => {
            pc_link_api::handle_ui(home, stream, ui_state, &caller, m, p, &body, server_token)
                .expect("matched PC-link route")
        }
        (m, p)
            if trust_api::is_get_only_route(p)
                || trust_api::is_post_only_route(p)
                || trust_api::is_get_or_post_collection_route(p) =>
        {
            trust_api::handle_ui(
                home,
                stream,
                ui_state,
                &caller,
                m,
                p,
                &query_params,
                &body,
                server_token,
            )
            .expect("matched trust/companion route")
        }
        ("POST", "/api/ui/code") => handle_ui_code(home, stream, ui_state, &body, server_token),
        ("GET", "/api/ui/evolve/overview") => {
            handle_ui_evolve_overview(home, stream, &query_params, server_token)
        }
        ("GET", "/api/ui/evolve/jev") => {
            handle_ui_evolve_slice(home, stream, &query_params, server_token, "jev")
        }
        ("GET", "/api/ui/evolve/ontology") => {
            handle_ui_evolve_slice(home, stream, &query_params, server_token, "ontology")
        }
        ("GET", "/api/ui/evolve/skills") => {
            handle_ui_evolve_slice(home, stream, &query_params, server_token, "skills")
        }
        ("GET", skill_text::ROUTE) => {
            skill_text::handle(home, stream, &query_params, &caller, server_token)
        }
        ("GET", p) if workspace_view::is_route(p) => {
            workspace_view::handle(home, stream, p, &query_params, &caller, server_token)
        }
        ("GET", "/api/ui/evolve/cua") => {
            handle_ui_evolve_cua(home, stream, &query_params, server_token)
        }
        ("POST", "/api/ui/evolve/jev/mode") => {
            handle_ui_evolve_jev_mode(home, stream, ui_state, &body, &caller, server_token)
        }
        ("POST", "/api/ui/evolve/ontology/rollback") => {
            handle_ui_evolve_ontology_rollback(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/evolve/skills/decision") => {
            handle_ui_evolve_skill_decision(home, stream, ui_state, &body, server_token)
        }
        ("POST", "/api/ui/evolve/skills/restore") => {
            handle_ui_evolve_skill_restore(home, stream, ui_state, &body, server_token)
        }
        ("GET", "/api/ui/orch") => handle_ui_orch(home, stream, ui_state, server_token),
        ("GET" | "POST", p) if team::is_team_path(p) => {
            team::handle(home, stream, ui_state, p, &body, server_token)
        }
        ("POST", "/api/ui/bots") => {
            handle_ui_bot_create(home, stream, ui_state, &body, server_token)
        }
        ("GET", "/api/ui/sessions") => {
            handle_ui_sessions_list(home, stream, ui_state, &query_params, server_token)
        }
        ("POST", "/api/ui/sessions") => {
            handle_ui_sessions_create(home, stream, ui_state, &body, server_token)
        }
        ("POST", p) if p.starts_with("/api/ui/sessions/") => {
            let rest = &p["/api/ui/sessions/".len()..];
            if let Some(id) = rest.strip_suffix("/update") {
                handle_ui_sessions_update(home, stream, ui_state, id, &body, server_token)
            } else if let Some(id) = rest.strip_suffix("/delete") {
                handle_ui_sessions_delete(home, stream, ui_state, id, server_token)
            } else if let Some(id) = rest.strip_suffix("/dispatch") {
                handle_ui_sessions_dispatch(home, stream, ui_state, pool, id, &body, server_token)
            } else {
                write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "not_found" }),
                    &[],
                    Some(server_token),
                )
            }
        }
        ("GET", "/api/ui/channels") => {
            handle_ui_channels_list(home, stream, ui_state, server_token)
        }
        ("POST", "/api/ui/channels") => {
            handle_ui_channels_create(home, stream, ui_state, &body, server_token)
        }
        ("POST", p) if p.starts_with("/api/ui/channels/") => {
            let rest = &p["/api/ui/channels/".len()..];
            if let Some(name) = rest.strip_suffix("/update") {
                handle_ui_channels_update(home, stream, ui_state, name, &body, server_token)
            } else if let Some(name) = rest.strip_suffix("/remove") {
                handle_ui_channels_remove(home, stream, ui_state, name, server_token)
            } else if let Some(name) = rest.strip_suffix("/test") {
                handle_ui_channels_test(home, stream, ui_state, name, &body, server_token)
            } else if let Some(name) = rest.strip_suffix("/send") {
                handle_ui_channels_send(home, stream, ui_state, name, &body, server_token)
            } else if let Some(name) = rest.strip_suffix("/listen/start") {
                handle_ui_channels_listen_start(home, stream, ui_state, name, &body, server_token)
            } else if let Some(name) = rest.strip_suffix("/listen/stop") {
                handle_ui_channels_listen_stop(home, stream, ui_state, name, server_token)
            } else if let Some(name) = rest.strip_suffix("/reset-cursor") {
                handle_ui_channels_reset_cursor(home, stream, ui_state, name, server_token)
            } else {
                write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "not_found" }),
                    &[],
                    Some(server_token),
                )
            }
        }
        ("GET", "/api/ui/rooms") => handle_ui_rooms_list(home, stream, server_token),
        ("POST", "/api/ui/rooms") => {
            handle_ui_rooms_create(home, stream, ui_state, &body, server_token)
        }
        ("GET", p) if p.starts_with("/api/ui/rooms/") => {
            let id = &p["/api/ui/rooms/".len()..];
            if !is_safe_path_id(id) || id.contains('/') {
                write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_room_id" }),
                    &[],
                    Some(server_token),
                )
            } else {
                handle_ui_rooms_get(home, stream, id, server_token)
            }
        }
        ("POST", p) if p.starts_with("/api/ui/rooms/") => {
            let rest = &p["/api/ui/rooms/".len()..];
            if let Some(id) = rest.strip_suffix("/post") {
                handle_ui_rooms_post(home, stream, ui_state, pool, id, &body, server_token)
            } else if let Some(id) = rest.strip_suffix("/stop") {
                handle_ui_rooms_stop(home, stream, ui_state, id, server_token)
            } else if let Some(id) = rest.strip_suffix("/remove") {
                handle_ui_rooms_remove(home, stream, ui_state, id, server_token)
            } else {
                write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "not_found" }),
                    &[],
                    Some(server_token),
                )
            }
        }
        ("GET", "/api/ui/tasks") => handle_ui_list_tasks(home, stream, &query_params, server_token),
        ("POST", "/api/ui/tasks") => {
            handle_ui_submit_task(home, stream, ui_state, &body, server_token)
        }
        ("GET", p) if p.starts_with("/api/ui/tasks/") => {
            let rest = &p["/api/ui/tasks/".len()..];
            match parse_strict_task_id(rest) {
                Some(id) => handle_ui_show_task(home, stream, id, server_token),
                None => write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "not_found" }),
                    &[],
                    Some(server_token),
                ),
            }
        }
        ("POST", p) if p.starts_with("/api/ui/tasks/") => {
            let rest = &p["/api/ui/tasks/".len()..];
            if let Some(id_s) = rest.strip_suffix("/confirm") {
                match parse_strict_task_id(id_s) {
                    Some(id) => {
                        handle_ui_confirm_task(home, stream, ui_state, id, &body, server_token)
                    }
                    None => write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_task_id" }),
                        &[],
                        Some(server_token),
                    ),
                }
            } else if let Some(id_s) = rest.strip_suffix("/steer") {
                match parse_strict_task_id(id_s) {
                    Some(id) => agent_api::handle_task_steer(
                        home,
                        stream,
                        ui_state,
                        id,
                        &body,
                        server_token,
                    ),
                    None => write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_task_id" }),
                        &[],
                        Some(server_token),
                    ),
                }
            } else if let Some(id_s) = rest.strip_suffix("/cancel") {
                match parse_strict_task_id(id_s) {
                    Some(id) => {
                        handle_ui_cancel_task(home, stream, ui_state, id, &body, server_token)
                    }
                    None => write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "invalid_task_id" }),
                        &[],
                        Some(server_token),
                    ),
                }
            } else {
                write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "not_found" }),
                    &[],
                    Some(server_token),
                )
            }
        }
        ("GET", p) if p.starts_with("/api/ui/bots/") => {
            let slug = &p["/api/ui/bots/".len()..];
            team::handle_bot_detail(
                home,
                stream,
                ui_state,
                slug,
                caller.is_owner(),
                server_token,
            )
        }
        ("POST", p) if p.starts_with("/api/ui/bots/") => {
            let rest = &p["/api/ui/bots/".len()..];
            if let Some(slug) = rest.strip_suffix("/config") {
                handle_ui_bot_config(home, stream, ui_state, slug, &body, server_token)
            } else if let Some(slug) = rest.strip_suffix("/reset-chat") {
                handle_ui_bot_reset_chat(home, stream, ui_state, slug, server_token)
            } else if let Some(slug) = rest.strip_suffix("/pause") {
                handle_ui_bot_pause(home, stream, ui_state, slug, &body, server_token)
            } else if let Some(slug) = rest.strip_suffix("/remove") {
                handle_ui_bot_remove(home, stream, ui_state, slug, server_token)
            } else {
                write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "not_found" }),
                    &[],
                    Some(server_token),
                )
            }
        }
        _ => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": "not_found" }),
            &[],
            Some(server_token),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_ui_auth<R: BufRead>(
    home: &BotHome,
    stream: &UiStream,
    reader: &mut R,
    deadline: Instant,
    headers: &BTreeMap<String, String>,
    peer_ip: &str,
    server_token: &str,
    limiters: &RateLimiters,
    runtime: &RuntimeIngressConfig,
    ui_state: &UiServerState,
    public: bool,
) -> Result<(), std::io::Error> {
    let content_len = match parse_content_length(headers) {
        Ok(n) => n,
        Err(()) => {
            return write_ui_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_content_length" }),
                &[],
            );
        }
    };
    if content_len > MAX_UI_AUTH_BODY_BYTES {
        if !limiters.allow_unauth(peer_ip) {
            return write_ui_reject_and_drain(
                stream,
                429,
                "Too Many Requests",
                &json!({ "error": "rate_limited" }),
                Some(("Retry-After", "60")),
                runtime.drain_deadline,
            );
        }
        return write_ui_reject_and_drain(
            stream,
            413,
            "Payload Too Large",
            &json!({ "error": "body_too_large" }),
            None,
            runtime.drain_deadline,
        );
    }
    if content_len > 0 && !is_json_content_type(headers) {
        if !limiters.allow_unauth(peer_ip) {
            return write_ui_reject_and_drain(
                stream,
                429,
                "Too Many Requests",
                &json!({ "error": "rate_limited" }),
                Some(("Retry-After", "60")),
                runtime.drain_deadline,
            );
        }
        return write_ui_reject_and_drain(
            stream,
            415,
            "Unsupported Media Type",
            &json!({ "error": "content_type_must_be_json" }),
            None,
            runtime.drain_deadline,
        );
    }
    let body = match read_exact_body_with_deadline(reader, content_len, deadline) {
        Ok(b) => b,
        Err(e) => {
            if crate::is_timeout_error(&e) {
                return write_ui_json(
                    stream,
                    408,
                    "Request Timeout",
                    &json!({ "error": "request_timeout" }),
                    &[],
                );
            }
            return Err(e);
        }
    };

    let candidate = if content_len > 0 {
        let Ok(parsed) = serde_json::from_slice::<Value>(&body) else {
            if !limiters.allow_unauth(peer_ip) {
                return write_ui_json(
                    stream,
                    429,
                    "Too Many Requests",
                    &json!({ "error": "rate_limited" }),
                    &[("Retry-After", "60")],
                );
            }
            return write_ui_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
            );
        };
        parsed
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    } else {
        headers
            .get("authorization")
            .and_then(|v| {
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            })
            .unwrap_or("")
            .trim()
            .to_string()
    };

    if candidate.is_empty() || !constant_time_eq(candidate.as_bytes(), server_token.as_bytes()) {
        return respond_ui_unauth_rate_limited(stream, limiters, peer_ip, "unauthorized");
    }
    if !limiters.allow_verified(peer_ip) {
        return write_ui_json(
            stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            &[("Retry-After", "60")],
        );
    }

    let sid = match random_hex(32) {
        Ok(s) => s,
        Err(_) => {
            return write_ui_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": "session_generation_failed" }),
                &[],
            );
        }
    };
    let csrf_token = match random_hex(32) {
        Ok(s) => s,
        Err(_) => {
            return write_ui_json(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": "session_generation_failed" }),
                &[],
            );
        }
    };
    {
        let mut store = ui_state.sessions.lock().unwrap_or_else(|e| e.into_inner());
        store.insert(sid.clone(), csrf_token.clone());
    }
    ui_state.hosting.revoke_previous(home, headers);
    let set_cookie = hosting::cookie_header(UI_SESSION_COOKIE_NAME, &sid, None, public);
    let clear_device = hosting::cookie_header(hosting::UI_DEVICE_COOKIE_NAME, "", Some(0), public);
    write_ui_json(
        stream,
        200,
        "OK",
        &json!({
            "ok": true,
            "authenticated": true,
            "csrf_token": csrf_token,
            "csrf_header": "X-Jeo-Csrf-Token",
        }),
        &[
            ("Set-Cookie", set_cookie.as_str()),
            ("Set-Cookie", clear_device.as_str()),
        ],
    )
}

fn make_orch(home: &BotHome, ui_state: &UiServerState) -> BotOrchestrator {
    BotOrchestrator::new(home.clone())
        .with_binary_overrides(ui_state.agent_bins.clone())
        .with_stop(ui_state.work.clone())
}

fn scrub_tmp_and_var_paths(raw: &str) -> String {
    let mut out = raw.to_string();
    for marker in ["/private/tmp/", "/var/folders/", "/tmp/"] {
        let mut cursor = 0usize;
        while let Some(rel) = out[cursor..].find(marker) {
            let start = cursor + rel;
            let after_marker = start + marker.len();
            let boundary_ok = start == 0
                || out[..start].chars().next_back().is_none_or(|c| {
                    c.is_whitespace()
                        || matches!(c, '\'' | '"' | '`' | '(' | '[' | '{' | '=' | ',' | ';')
                });
            if !boundary_ok {
                cursor = after_marker;
                continue;
            }
            let mut seg_end = out[after_marker..]
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '\'' | '"' | '`' | ')' | ']' | '}' | ',' | ';' | ':')
                })
                .map(|r| after_marker + r)
                .unwrap_or(out.len());
            while seg_end > after_marker && out[..seg_end].ends_with('.') {
                seg_end -= 1;
            }
            if seg_end > after_marker {
                let path_slice = &out[start..seg_end];
                let replacement = redact_workspace_display(path_slice);
                out.replace_range(start..seg_end, &replacement);
                cursor = start + replacement.len();
            } else {
                cursor = after_marker;
            }
        }
    }
    out
}

fn replace_folders(raw: &str, workspaces: &[String]) -> String {
    let mut out = reader::replace_home(raw, reader::account_homes());
    let mut sorted: Vec<String> = workspaces
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() >= 2)
        .collect();
    // Replace longer paths before shorter prefixes so nested paths redact cleanly.
    sorted.sort_by_key(|b| std::cmp::Reverse(b.len()));
    sorted.dedup();
    for ws in &sorted {
        let redacted = redact_workspace_display(ws);
        out = out.replace(ws.as_str(), &redacted);
        if let Some(rest) = ws.strip_prefix("/private/tmp/") {
            let alias = format!("/tmp/{rest}");
            out = out.replace(&alias, &redacted);
        } else if let Some(rest) = ws.strip_prefix("/tmp/") {
            let alias = format!("/private/tmp/{rest}");
            out = out.replace(&alias, &redacted);
        }
    }
    out
}

fn scrub_ui_text_with_workspaces(raw: &str, workspaces: &[String]) -> String {
    let email_and_home = sanitize_agent_text(&replace_folders(raw, workspaces));
    scrub_tmp_and_var_paths(&email_and_home)
}

fn collect_task_workspaces_from_bots(
    bots_by_slug: &HashMap<&str, &BotConfig>,
    task: &TaskRecord,
) -> Vec<String> {
    let mut workspaces = Vec::new();
    if let Some(ref ws) = task.execution_options.workspace_override {
        workspaces.push(ws.clone());
    }
    for dir in &task.execution_options.skills_dirs {
        workspaces.push(dir.clone());
    }
    if let Some(bot) = bots_by_slug.get(task.bot_slug.as_str()) {
        if !bot.workspace.trim().is_empty() {
            workspaces.push(bot.workspace.clone());
        }
        if let Some(ref cw) = bot.coding_workspace {
            if !cw.trim().is_empty() {
                workspaces.push(cw.clone());
            }
        }
    }
    workspaces
}

fn collect_task_workspaces(home: &BotHome, task: &TaskRecord) -> Vec<String> {
    let mut workspaces = Vec::new();
    if let Some(ref ws) = task.execution_options.workspace_override {
        workspaces.push(ws.clone());
    }
    for dir in &task.execution_options.skills_dirs {
        workspaces.push(dir.clone());
    }
    if let Ok(bot) = home.load_bot(&task.bot_slug) {
        if !bot.workspace.trim().is_empty() {
            workspaces.push(bot.workspace);
        }
        if let Some(cw) = bot.coding_workspace {
            if !cw.trim().is_empty() {
                workspaces.push(cw);
            }
        }
    }
    workspaces
}

fn change_json_strings(val: &mut Value, change: &dyn Fn(&str) -> String) {
    match val {
        Value::String(s) => *s = change(s),
        Value::Array(arr) => {
            for item in arr {
                change_json_strings(item, change);
            }
        }
        Value::Object(map) => {
            for (_, v) in map.iter_mut() {
                change_json_strings(v, change);
            }
        }
        _ => {}
    }
}

fn sanitize_task_event_for_ui(ev: &TaskEventRecord, workspaces: &[String]) -> Value {
    let clean = |s: &str| match ev.event_kind.as_str() {
        "needs_confirm" => card_text(s),
        _ => scrub_ui_text_with_workspaces(s, workspaces),
    };
    let mut scrubbed = ev.clone();
    scrubbed.message = clean(&scrubbed.message);
    if let Some(ref mut payload) = scrubbed.payload_json {
        change_json_strings(payload, &clean);
    }
    json!(scrubbed)
}

fn sanitize_task_for_ui_with_home(home: &BotHome, task: &TaskRecord) -> Value {
    let workspaces = collect_task_workspaces(home, task);
    sanitize_task_for_ui_with_workspaces(task, &workspaces)
}

fn sanitize_task_for_ui_with_workspaces(task: &TaskRecord, extra_workspaces: &[String]) -> Value {
    let mut workspaces = extra_workspaces.to_vec();
    if let Some(ref ws) = task.execution_options.workspace_override {
        workspaces.push(ws.clone());
    }
    for dir in &task.execution_options.skills_dirs {
        workspaces.push(dir.clone());
    }
    let mut scrubbed = task.clone();
    scrubbed.execution_options.workspace_override = scrubbed
        .execution_options
        .workspace_override
        .as_deref()
        .map(redact_workspace_display);
    if scrubbed.execution_options.claude_config_dir.is_some() {
        scrubbed.execution_options.claude_config_dir = Some("[redacted]".to_string());
    }
    scrubbed.execution_options.skills_dirs = scrubbed
        .execution_options
        .skills_dirs
        .iter()
        .map(|d| redact_workspace_display(d))
        .collect();
    // Only settings of the bot, with the folders in full.
    scrubbed.execution_options.confirmed_bot = None;
    let waits = task.state == TaskState::NeedsConfirm;
    let clean = |s: &str| match waits {
        true => card_text(s),
        false => scrub_ui_text_with_workspaces(s, &workspaces),
    };
    scrubbed.confirm_question = scrubbed.confirm_question.as_deref().map(clean);
    if waits {
        scrubbed.title = card_text(&task.title);
        scrubbed.prompt = card_text(&task.prompt);
    }
    scrubbed.result_text = scrubbed
        .result_text
        .as_deref()
        .map(|s| scrub_ui_text_with_workspaces(s, &workspaces));
    scrubbed.error_text = scrubbed
        .error_text
        .as_deref()
        .map(|s| scrub_ui_text_with_workspaces(s, &workspaces));
    let card = scrubbed.execution_options.card.take();
    let mut out = json!(scrubbed);
    if let Some(card) = card {
        // The facts of `confirm_question`, so that the page can ask in its own language. A
        // card of an older version may lack the text although its title is only the start.
        let mut facts = json!(card);
        if card.shows_prompt || card.title != task.prompt {
            facts["text"] = json!(task.prompt);
        }
        change_json_strings(&mut facts, &clean);
        out["confirm_card"] = facts;
    }
    out
}

fn build_sanitized_agents_payload(home: &BotHome, snap: &LoginRouterSnapshot) -> Value {
    let logged_in_set: BTreeSet<CliAgentKind> = snap.logged_in_agents.iter().copied().collect();
    let (_, router_summary) = build_router_summary(home);
    let mut ready_profiles: BTreeSet<String> = BTreeSet::new();
    if let Ok(Some(cfg)) = home.load_router_config() {
        for r in &cfg.routes {
            if !r.enabled {
                continue;
            }
            let ready = match CliAgentKind::from_provider_name(&r.provider) {
                Some(kind) => logged_in_set.contains(&kind),
                None => true,
            };
            if ready {
                for p in &r.profiles {
                    ready_profiles.insert(p.as_str().to_string());
                }
            }
        }
    }
    if !logged_in_set.is_empty() {
        ready_profiles.insert("default".to_string());
        ready_profiles.insert("coding".to_string());
    }

    let agents_json: Vec<Value> = snap
        .agents
        .iter()
        .map(|st| {
            let models: Vec<Value> = st
                .models
                .iter()
                .map(|m| {
                    json!({
                        "agent": m.agent.as_str(),
                        "id": m.id,
                        "display_name": sanitize_agent_text(&m.display_name),
                        "source": m.source.as_str(),
                        "available": m.available,
                        "is_default": m.is_default,
                        "roles": m.roles.iter().map(|r| r.as_str()).collect::<Vec<_>>(),
                        "supports_thinking": m.supports_thinking,
                        "locked_reason": m.locked_reason.as_deref().map(sanitize_agent_text),
                    })
                })
                .collect();
            let orca_accounts: Vec<Value> = st
                .orca_accounts
                .iter()
                .enumerate()
                .map(|(idx, acct)| {
                    let safe_id = if acct.id.contains('@') {
                        mask_email_in_text(&acct.id)
                    } else {
                        sanitize_agent_text(&acct.id)
                    };
                    let selector = if acct.id.eq_ignore_ascii_case("system") {
                        "system".to_string()
                    } else {
                        format!("orca-idx:{idx}")
                    };
                    let masked_label = match (acct.label.as_deref(), acct.email.as_deref()) {
                        (Some(lbl), Some(em)) if !lbl.trim().is_empty() => {
                            let ml = sanitize_agent_text(lbl.trim());
                            let me = mask_email_in_text(em.trim());
                            if ml.contains(&me) {
                                ml
                            } else {
                                format!("{ml} ({me})")
                            }
                        }
                        (Some(lbl), _) if !lbl.trim().is_empty() => sanitize_agent_text(lbl.trim()),
                        (_, Some(em)) if !em.trim().is_empty() => mask_email_in_text(em.trim()),
                        _ => safe_id.clone(),
                    };
                    json!({
                        "id": safe_id,
                        "selector": selector,
                        "masked_label": masked_label,
                        "auth_method": acct.auth_method.as_deref().map(sanitize_agent_text),
                        "active": acct.active,
                        "selected": acct.selected,
                    })
                })
                .collect();
            let orca_add_hint = if st.agent.supports_orca_add() {
                st.agent
                    .orca_agent_id()
                    .map(|id| format!("orca account add --agent {id}"))
            } else {
                None
            };
            let account_add_hint = if st.agent == CliAgentKind::Jeo {
                "jbs account add --agent jeo --provider anthropic --label work".to_string()
            } else {
                format!("jbs account add --agent {} --label work", st.agent.as_str())
            };
            let managed_accounts_json: Vec<Value> = st
                .managed_accounts
                .iter()
                .map(|ma| {
                    let clean = ma.sanitized();
                    json!({
                        "id": clean.id,
                        "agent": clean.agent.as_str(),
                        "label": clean.label,
                        "jeo_provider": clean.jeo_provider,
                        "active": clean.active,
                        "logged_in": clean.logged_in,
                        "model_count": clean.model_count,
                        "applies_to_direct_cli": true,
                        "is_system": clean.is_system,
                    })
                })
                .collect();
            json!({
                "agent": st.agent.as_str(),
                "provider": st.agent.provider_name(),
                "display_name": st.display_name,
                "installed": st.installed,
                "version": st.version.as_deref().map(sanitize_agent_text),
                "logged_in": st.logged_in,
                "cli_session_logged_in": st.cli_session_logged_in,
                "auth_source": st.auth_source.as_str(),
                "auth_method": st.auth_method.as_deref().map(sanitize_agent_text),
                "account_label": st.account_label.as_deref().map(sanitize_agent_text),
                "default_model": st.default_model,
                "models": models,
                "managed_accounts": managed_accounts_json,
                "active_managed_account": st.active_managed_account.as_deref().unwrap_or("system"),
                "account_add_hint": account_add_hint,
                "orca_accounts": orca_accounts,
                "orca_active_account": st.orca_active_account.as_deref().map(sanitize_agent_text),
                "orca_selection_applies_to_direct_cli": false,
                "auth_note": st.auth_note.as_deref().map(sanitize_agent_text),
                "remediation": st.remediation.as_deref().map(sanitize_agent_text),
                "supports_chat": st.supports_chat,
                "supports_coding": st.supports_coding,
                "supports_model_discovery": st.supports_model_discovery,
                "login_hint": format!("jbs auth login {}", st.agent.as_str()),
                "native_login_hint": st.agent.login_hint(),
                "orca_add_hint": orca_add_hint,
            })
        })
        .collect();

    json!({
        "checked_at": snap.checked_at,
        "orca_available": snap.orca_available,
        "orca_error": snap.orca_error.as_deref().map(sanitize_agent_text),
        "logged_in_agents": snap.logged_in_agents.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
        "total_available_models": snap.total_available_models,
        "ready_router_profiles": ready_profiles.into_iter().collect::<Vec<_>>(),
        "agents": agents_json,
        "router": router_summary,
    })
}

fn handle_ui_agents_list(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let refresh = query
        .get("refresh")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
    let orch = make_orch(home, ui_state);
    let snap = orch.auth_status(refresh, None);
    let payload = build_sanitized_agents_payload(home, &snap);
    write_ui_json_scrub(stream, 200, "OK", &payload, &[], Some(server_token))
}

fn try_build_sanitized_providers_payload(
    home: &BotHome,
    ui_state: &UiServerState,
    refresh: bool,
    probe_ollama: bool,
) -> Result<Value, BotsError> {
    let orch = make_orch(home, ui_state);
    let snap = orch.auth_status(refresh, None);
    let agents_payload = build_sanitized_agents_payload(home, &snap);
    let api_providers = orch.try_list_api_providers(probe_ollama)?;
    let ready_oauth_count = snap.logged_in_agents.len();
    let ready_api_count = api_providers.iter().filter(|p| p.available).count();
    let (_, router_summary) = build_router_summary(home);
    let ready_profiles = agents_payload
        .get("ready_router_profiles")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let mut profile_set: BTreeSet<String> = ready_profiles
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if ready_api_count > 0 {
        profile_set.insert("default".to_string());
    }
    Ok(json!({
        "oauth_providers": agents_payload,
        "api_providers": api_providers,
        "ready_oauth_count": ready_oauth_count,
        "ready_api_count": ready_api_count,
        "ready_router_profiles": profile_set.into_iter().collect::<Vec<_>>(),
        "router": router_summary,
    }))
}

fn scrub_submitted_secret(msg: &str, secret: Option<&str>) -> String {
    let mut out = sanitize_agent_text(msg);
    if let Some(s) = secret.map(str::trim).filter(|s| !s.is_empty()) {
        out = out.replace(s, "[REDACTED]");
    }
    redact_secrets(&out).text
}

fn parse_optional_bool_field(obj: &Value, field: &str, default_val: bool) -> Result<bool, String> {
    match obj.get(field) {
        None | Some(Value::Null) => Ok(default_val),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("invalid_{field}_field_type")),
    }
}

fn handle_ui_providers_list(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let refresh = query
        .get("refresh")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
    let probe_ollama = query
        .get("probe_ollama")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        || refresh;
    match try_build_sanitized_providers_payload(home, ui_state, refresh, probe_ollama) {
        Ok(payload) => write_ui_json_scrub(stream, 200, "OK", &payload, &[], Some(server_token)),
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            let safe_msg = scrub_submitted_secret(&msg, None);
            let orch = make_orch(home, ui_state);
            let snap = orch.auth_status(refresh, None);
            let oauth_payload = build_sanitized_agents_payload(home, &snap);
            let (_, router_summary) = build_router_summary(home);
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({
                    "error": safe_msg,
                    "vault_error": safe_msg,
                    "oauth_providers": oauth_payload,
                    "oauth_agents": oauth_payload.get("agents").cloned().unwrap_or_else(|| json!([])),
                    "api_providers": [],
                    "ready_oauth_count": snap.logged_in_agents.len(),
                    "ready_api_count": 0,
                    "router": router_summary,
                }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_providers_configure(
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
    let raw_provider = match parsed.get("provider") {
        Some(Value::String(s)) => s.trim(),
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_provider_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_model = match parsed.get("model") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_model_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_auth_source = match parsed.get("auth_source") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_auth_source_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_api_key = match parsed.get("api_key") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_api_key_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_api_key_env = match parsed.get("api_key_env") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_api_key_env_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_base_url = match parsed.get("base_url") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_base_url_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let sync_router = match parse_optional_bool_field(&parsed, "sync_router", false) {
        Ok(v) => v,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };

    if [
        Some(raw_provider),
        raw_model.as_deref(),
        raw_auth_source,
        raw_api_key.as_deref(),
        raw_api_key_env.as_deref(),
        raw_base_url.as_deref(),
    ]
    .into_iter()
    .flatten()
    .any(|v| contains_active_token(v, server_token))
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }

    let auth_source = match raw_auth_source
        .map(jeo_bot_types::ApiAuthSource::from_str)
        .transpose()
    {
        Ok(s) => s,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };

    let submitted_key_copy = raw_api_key.clone();
    let orch = make_orch(home, ui_state);
    match orch.provider_set(jeo_bot_bots::ProviderSetParams {
        provider: raw_provider.to_string(),
        model: raw_model,
        auth_source,
        api_key: raw_api_key,
        api_key_env: raw_api_key_env,
        base_url: raw_base_url,
        enabled: Some(true),
        sync_router,
    }) {
        Ok(res) => {
            ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
            let providers = try_build_sanitized_providers_payload(home, ui_state, false, false)
                .unwrap_or_else(
                    |e| json!({ "error": scrub_submitted_secret(&e.to_string(), None) }),
                );
            let (_, router_summary) = build_router_summary(home);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "provider": res.provider,
                    "synced_router": res.synced_router,
                    "total_routes": res.total_routes,
                    "providers": providers,
                    "router": router_summary,
                }),
                &[],
                Some(server_token),
            )
        }
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            let safe_msg = scrub_submitted_secret(&msg, submitted_key_copy.as_deref());
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": safe_msg }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_providers_test(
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
    let raw_provider = match parsed.get("provider") {
        Some(Value::String(s)) => s.trim(),
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_provider_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    if contains_active_token(raw_provider, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }
    let timeout_ms = match parsed.get("timeout_ms") {
        None | Some(Value::Null) => 3000,
        Some(Value::Number(n)) => match n.as_u64() {
            Some(ms) => ms.clamp(100, 10_000),
            None => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_timeout_ms_field_type" }),
                    &[],
                    Some(server_token),
                );
            }
        },
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_timeout_ms_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };

    let orch = make_orch(home, ui_state);
    match orch.provider_test(raw_provider, Some(timeout_ms)) {
        Ok(res) => {
            let probe_ollama = jeo_bot_types::is_local_api_provider(&res.provider);
            let providers =
                try_build_sanitized_providers_payload(home, ui_state, false, probe_ollama)
                    .unwrap_or_else(
                        |e| json!({ "error": scrub_submitted_secret(&e.to_string(), None) }),
                    );
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": res.ok,
                    "result": res,
                    "providers": providers,
                }),
                &[],
                Some(server_token),
            )
        }
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            let safe_msg = scrub_submitted_secret(&msg, None);
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": safe_msg }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_providers_remove(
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
    let raw_provider = match parsed.get("provider") {
        Some(Value::String(s)) => s.trim(),
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_provider_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let sync_router = match parse_optional_bool_field(&parsed, "sync_router", true) {
        Ok(v) => v,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = make_orch(home, ui_state);
    match orch.provider_unset(raw_provider, sync_router) {
        Ok(res) => {
            ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
            let providers = try_build_sanitized_providers_payload(home, ui_state, false, false)
                .unwrap_or_else(
                    |e| json!({ "error": scrub_submitted_secret(&e.to_string(), None) }),
                );
            let (_, router_summary) = build_router_summary(home);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "removed": res,
                    "providers": providers,
                    "router": router_summary,
                }),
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
                &json!({ "error": sanitize_agent_text(&msg) }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_providers_select(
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
    let raw_provider = match parsed.get("provider") {
        Some(Value::String(s)) => s.trim(),
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_provider_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_model = match parsed.get("model") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_model_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_bot = match parsed.get("bot") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_bot_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let sync_router = match parse_optional_bool_field(&parsed, "sync_router", raw_bot.is_none()) {
        Ok(v) => v,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };

    if [Some(raw_provider), raw_model.as_deref(), raw_bot.as_deref()]
        .into_iter()
        .flatten()
        .any(|v| contains_active_token(v, server_token))
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }

    let orch = make_orch(home, ui_state);
    match orch.provider_select(jeo_bot_bots::ProviderSelectParams {
        provider: raw_provider.to_string(),
        model: raw_model,
        bot_slug: raw_bot,
        sync_router,
        claude_config_dir: None,
    }) {
        Ok(sel) => {
            ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
            let providers = try_build_sanitized_providers_payload(home, ui_state, false, false)
                .unwrap_or_else(
                    |e| json!({ "error": scrub_submitted_secret(&e.to_string(), None) }),
                );
            let state_payload = read_ui_state_payload(home, ui_state, false, None).ok();
            let (_, router_summary) = build_router_summary(home);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "selection": {
                        "provider": sel.provider,
                        "kind": sel.kind,
                        "model": sel.model,
                        "bot": sel.bot_slug,
                        "updated_router": sel.updated_router,
                    },
                    "providers": providers,
                    "router": router_summary,
                    "bots": state_payload.and_then(|v| v.get("bots").cloned()),
                }),
                &[],
                Some(server_token),
            )
        }
        Err(BotsError::Store(StoreError::BotNotFound(slug))) => write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": format!("unknown bot: {}", sanitize_agent_text(&slug)) }),
            &[],
            Some(server_token),
        ),
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": sanitize_agent_text(&msg) }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_accounts_list(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let refresh = query
        .get("refresh")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
    let agent_filter = match query
        .get("agent")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match validate_cli_agent_name(raw) {
            Ok(a) => Some(a),
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e.to_string() }),
                    &[],
                    Some(server_token),
                );
            }
        },
        None => None,
    };
    let orch = make_orch(home, ui_state);
    match orch.account_list(agent_filter, refresh) {
        Ok(res) => {
            let payload = json!({
                "managed_accounts": res.managed_accounts,
                "orca_available": res.orca_available,
                "orca_host_accounts": res.orca_host_accounts,
            });
            write_ui_json_scrub(stream, 200, "OK", &payload, &[], Some(server_token))
        }
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": sanitize_agent_text(&msg) }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_accounts_select(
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
    let raw_agent = parsed
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let raw_account = parsed
        .get("account")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let raw_model = parsed
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_role = parsed
        .get("role")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if [Some(raw_agent), Some(raw_account), raw_model, raw_role]
        .into_iter()
        .flatten()
        .any(|val| contains_active_token(val, server_token))
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }
    let agent = match validate_cli_agent_name(raw_agent) {
        Ok(a) => a,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    if raw_account.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "missing_account_field" }),
            &[],
            Some(server_token),
        );
    }
    let model = match raw_model.map(validate_agent_model_id).transpose() {
        Ok(m) => m,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    let role = match raw_role.map(AuthSelectRole::from_str).transpose() {
        Ok(r) => r,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = make_orch(home, ui_state);
    match orch.account_select(jeo_bot_bots::AccountSelectParams {
        agent,
        account: raw_account.to_string(),
        model,
        role,
        claude_config_dir: None,
    }) {
        Ok(sel) => {
            ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
            let snap = orch.auth_status(true, None);
            let payload = json!({
                "ok": true,
                "selected": {
                    "agent": sel.agent.as_str(),
                    "selected_account": sel.selected_account,
                    "label": sel.label,
                    "applies_to_direct_cli": true,
                    "updated_routes": sel.updated_routes,
                },
                "warnings": sel.warnings,
                "agents": build_sanitized_agents_payload(home, &snap),
            });
            write_ui_json_scrub(stream, 200, "OK", &payload, &[], Some(server_token))
        }
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": sanitize_agent_text(&msg) }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_agents_refresh(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let orch = make_orch(home, ui_state);
    let snap = orch.auth_status(true, None);
    ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
    let payload = build_sanitized_agents_payload(home, &snap);
    write_ui_json_scrub(stream, 200, "OK", &payload, &[], Some(server_token))
}

fn handle_ui_agents_select(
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
    let raw_agent = parsed
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let raw_account = match parsed.get("account") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_account_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_model = match parsed.get("model") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_model_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_role = match parsed.get("role") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_role_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    if [Some(raw_agent), raw_account, raw_model, raw_role]
        .into_iter()
        .flatten()
        .any(|val| contains_active_token(val, server_token))
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }

    let agent = match validate_cli_agent_name(raw_agent) {
        Ok(a) => a,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    let model = match raw_model.map(validate_agent_model_id).transpose() {
        Ok(m) => m,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    let account = match raw_account.map(validate_orca_account_selector).transpose() {
        Ok(a) => a,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    let role = match raw_role.map(AuthSelectRole::from_str).transpose() {
        Ok(Some(r)) => r,
        Ok(None) => AuthSelectRole::Both,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };

    let as_default = match parse_optional_bool_field(&parsed, "default", false) {
        Ok(v) => v,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };

    let orch = make_orch(home, ui_state);
    match orch.auth_select(AuthSelectParams {
        agent,
        account,
        model,
        role,
        claude_config_dir: None,
        as_default,
    }) {
        Ok(sel) => {
            ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
            let snap = orch.auth_status(true, None);
            let agents_payload = build_sanitized_agents_payload(home, &snap);
            let (_, router_summary) = build_router_summary(home);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "selection": {
                        "agent": sel.agent.as_str(),
                        "role": sel.role.as_str(),
                        "selected_model": sel.selected_model,
                        "orca_account_selected": sel.orca_account_selected.as_deref().map(sanitize_agent_text),
                        "orca_applies_to_direct_cli": false,
                        "orca_note": sel.orca_note.as_deref().map(sanitize_agent_text),
                        "updated_routes": sel.updated_routes,
                        "router_file": "router.json",
                        "warnings": sel.warnings.iter().map(|w| sanitize_agent_text(w)).collect::<Vec<_>>(),
                    },
                    "agents": agents_payload,
                    "router": router_summary,
                }),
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
                &json!({ "error": sanitize_agent_text(&msg) }),
                &[],
                Some(server_token),
            )
        }
    }
}

/// `forget_default` in the body: no AI is asked before the others any more, JeoBts chooses.
fn handle_ui_agents_sync_router(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = serde_json::from_slice::<Value>(body).unwrap_or(Value::Null);
    let forget_default = match parse_optional_bool_field(&parsed, "forget_default", false) {
        Ok(v) => v,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = make_orch(home, ui_state);
    let synced = orch.auth_sync_router(None).and_then(|sync| {
        if forget_default {
            orch.router_forget_default()?;
        }
        Ok(sync)
    });
    match synced {
        Ok(sync) => {
            ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
            let snap = orch.auth_status(false, None);
            let agents_payload = build_sanitized_agents_payload(home, &snap);
            let (_, router_summary) = build_router_summary(home);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "sync": {
                        "added_routes": sync.added_routes,
                        "kept_existing_routes": sync.kept_existing_routes,
                        "skipped_logged_out": sync.skipped_logged_out.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
                        "total_routes": sync.total_routes,
                        "router_file": "router.json",
                    },
                    "warnings": sync.warnings,
                    "agents": agents_payload,
                    "router": router_summary,
                }),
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
                &json!({ "error": sanitize_agent_text(&msg) }),
                &[],
                Some(server_token),
            )
        }
    }
}

/// The newest task when the owner reset the chat with this bot; 0 without a reset.
fn reset_after(ui_state: &UiServerState, bot: &str) -> u64 {
    let resets = ui_state.bot_reset_after.lock();
    let resets = resets.unwrap_or_else(|e| e.into_inner());
    resets.get(bot).copied().unwrap_or(0)
}

fn handle_ui_code(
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

    let bot_slug = match resolve_evolve_mutation_bot(home, ui_state, &parsed) {
        Ok(slug) => slug,
        Err((status, reason, msg)) => {
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let bot_cfg = match orch.show_bot(&bot_slug) {
        Ok(b) => b,
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };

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

    let raw_agent = match parsed.get("agent") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_agent_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_model = match parsed.get("model") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_model_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_workspace = match parsed.get("workspace") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_workspace_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    if [raw_agent, raw_model, raw_workspace]
        .into_iter()
        .flatten()
        .any(|val| contains_active_token(val, server_token))
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }

    let agent = match raw_agent.map(validate_cli_agent_name).transpose() {
        Ok(a) => a,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    let model = match raw_model.map(validate_agent_model_id).transpose() {
        Ok(m) => m,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    let thinking = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(Some(lvl)) => lvl,
        Ok(None) => None,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
                Some(server_token),
            );
        }
    };
    let parent_task_id = match parsed.get("parent_task_id") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64() {
            Some(id) if id > 0 => Some(id),
            _ => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_parent_task_id" }),
                    &[],
                    Some(server_token),
                );
            }
        },
    };
    let session_id = match parsed.get("session_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else if !is_safe_path_id(t) || contains_active_token(t, server_token) {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_session_id" }),
                    &[],
                    Some(server_token),
                );
            } else {
                Some(t.to_string())
            }
        }
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_session_id" }),
                &[],
                Some(server_token),
            );
        }
    };
    let mut session: Option<BotSessionRecord> = None;
    if let Some(ref sid) = session_id {
        let valid_sess = home
            .open_db()
            .ok()
            .and_then(|db| db.get_session(sid).ok().flatten());
        match valid_sess {
            Some(s) if s.bot_slug == bot_slug && !can_dispatch_in_session(s.status) => {
                return write_session_not_active(stream, s.status, server_token);
            }
            Some(s) if s.bot_slug == bot_slug => session = Some(s),
            Some(_) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "session_bot_mismatch" }),
                    &[],
                    Some(server_token),
                );
            }
            None => {
                return write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "session_not_found" }),
                    &[],
                    Some(server_token),
                );
            }
        }
    }

    // `~/app` may be typed here as in the bot editor.
    let typed_workspace = raw_workspace.map(bot_folders::typed_folder);
    // The browser only ever sees a redacted session workspace, so the stored path is the default here.
    let ws_raw = typed_workspace
        .as_deref()
        .or(session
            .as_ref()
            .and_then(|s| s.workspace.as_deref())
            .filter(|w| !w.trim().is_empty()))
        .or(bot_cfg.coding_workspace.as_deref())
        .or(Some(bot_cfg.workspace.as_str()).filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let forbidden = home.forbidden_roots();
    let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
    let canonical_ws = match validate_coding_workspace_path(Path::new(ws_raw), &forbidden_refs) {
        Ok(p) => p,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": sanitize_agent_text(&e.to_string()) }),
                &[],
                Some(server_token),
            );
        }
    };
    let thinking = thinking.or(session.as_ref().and_then(|s| s.thinking));
    // Only an `agent:` mode names a coding agent; other modes leave the choice to the bot.
    let session_mode = match session.as_ref() {
        Some(s) if agent.is_none() && model.is_none() => match resolve_session_mode(&parsed, s) {
            Ok(m) => m,
            Err(msg) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": msg }),
                    &[],
                    Some(server_token),
                );
            }
        },
        _ => None,
    };
    let (agent, model) = match session_mode {
        Some(ExecutionMode::Agent { agent, model }) => (Some(agent), model),
        _ => (agent, model),
    };

    let req_dry_run = parsed
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective_dry_run = ui_state.dry_run || req_dry_run;

    // Never allow HTTP requests to bypass HITL owner confirmation; users confirm via
    // `POST /api/ui/tasks/{id}/confirm` with 0-based `choice_index` (displayed in the UI as [1]/[2]/[3]).
    let after_run = match &session_id {
        Some(_) => None,
        // This page does not say who chose the parent.
        None => {
            let reset = reset_after(ui_state, &bot_slug);
            chat_links::last_run(home, &bot_slug, parent_task_id, true, reset)
        }
    };
    let res = match orch.run_coding_agent_task_after(
        after_run,
        &prompt,
        &CodingTaskOptions {
            agent,
            model,
            managed_account: None,
            workspace: canonical_ws,
            bot_slug: Some(bot_slug.clone()),
            thinking,
            profile: Some(RouterProfile::Coding),
            timeout_secs: None,
            parent_task_id,
            dry_run: effective_dry_run,
            confirm_owner: false,
            http_origin: true,
            claude_config_dir: None,
        },
    ) {
        Ok(r) => r,
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": sanitize_agent_text(&msg) }),
                &[],
                Some(server_token),
            );
        }
    };

    let task_val = if let Some(tid) = res.task_id {
        if let Some(ref sid) = session_id {
            if let Ok(db) = home.open_db() {
                let _ = db.set_task_session(tid, sid);
            }
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
        }
        home.open_db()
            .ok()
            .and_then(|db| db.get_task(tid).ok().flatten())
            .map(|t| sanitize_task_for_ui_with_home(home, &t))
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let scrubbed_ws = redact_workspace_display(&res.plan.workspace);
    let plan_workspaces = vec![
        res.plan.workspace.clone(),
        bot_cfg.workspace.clone(),
        bot_cfg.coding_workspace.clone().unwrap_or_default(),
    ];
    let sanitized_plan = json!({
        "agent": res.plan.agent.as_str(),
        "provider": res.plan.provider,
        "model": res.plan.model,
        "workspace": scrubbed_ws,
        "role": res.plan.role.as_str(),
        "thinking": res.plan.thinking.as_str(),
        "command_preview": res.plan.command_preview.iter().map(|s| {
            scrub_ui_text_with_workspaces(s, &plan_workspaces)
        }).collect::<Vec<_>>(),
        "requires_confirmation": res.plan.requires_confirmation,
    });
    let safe_output = scrub_ui_text_with_workspaces(&res.output, &plan_workspaces);
    let result_json = json!({
        "ok": res.ok,
        "dry_run": res.dry_run,
        "needs_confirm": res.needs_confirm,
        "task_id": res.task_id,
        "plan": sanitized_plan,
        "output": safe_output,
        "exit_code": res.exit_code,
        "fallback_used": res.fallback_used,
        "receipt_sha256": res.receipt_sha256,
        "latency_ms": res.latency_ms,
        "error": res.error.as_deref().map(sanitize_agent_text),
    });

    let (status, reason) = if res.task_id.is_some() {
        (201, "Created")
    } else {
        (200, "OK")
    };
    write_ui_json_scrub(
        stream,
        status,
        reason,
        &json!({
            "ok": res.task_id.is_some() || res.ok,
            "dry_run": res.dry_run,
            "needs_confirm": res.needs_confirm,
            "task_id": res.task_id,
            "task": task_val,
            "result": result_json,
        }),
        &[],
        Some(server_token),
    )
}

fn compute_bot_execution_mode(
    bot: &BotConfig,
    has_router: bool,
    profiles: &BTreeMap<String, RouterProfile>,
) -> String {
    if let Some(kind) = bot.agent.or_else(|| {
        bot.provider
            .as_deref()
            .and_then(CliAgentKind::from_provider_name)
    }) {
        return match bot
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            Some(m) => format!("agent:{}/{m}", kind.as_str()),
            None => format!("agent:{}", kind.as_str()),
        };
    }
    match bot.provider.as_deref() {
        Some("router") => {
            let prof = profiles.get(&bot.slug).copied().unwrap_or_default();
            format!("router:{prof}")
        }
        Some(p) => match bot
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            Some(m) => format!("pinned:{p}/{m}"),
            None => format!("pinned:{p}"),
        },
        None => {
            if has_router {
                let prof = profiles.get(&bot.slug).copied().unwrap_or_default();
                format!("router:{prof}")
            } else {
                "auto".to_string()
            }
        }
    }
}

fn build_bot_summary(
    home: &BotHome,
    bot: &BotConfig,
    router_cfg: Option<&RouterConfig>,
    memory_recall: usize,
    profiles: &BTreeMap<String, RouterProfile>,
    resets: &BTreeMap<String, u64>,
) -> Value {
    let has_router = router_cfg.is_some();
    let (effective_thinking, thinking_source) = match bot.thinking {
        Some(level) => (level, "bot"),
        None => (
            router_cfg
                .map(|c| c.default_thinking)
                .unwrap_or(ThinkingLevel::Auto),
            "global",
        ),
    };
    let mem_lines = home.read_memory_md_lines(&bot.slug).map_or(0, |l| l.len());
    let execution_mode = compute_bot_execution_mode(bot, has_router, profiles);
    let reset_after_task_id = resets.get(&bot.slug).copied().unwrap_or(0);
    json!({
        "slug": bot.slug,
        "name": bot.name,
        "avatar": bot.avatar,
        "description": bot.description,
        // It holds English and Korean, and the page shows one half. Other texts stay whole.
        "is_starter_text": jeo_bot_types::team_template(&bot.slug)
            .is_some_and(|starter| starter.description == bot.description),
        "access_mode": bot.access_mode.as_str(),
        "provider": bot.provider,
        "model": bot.model,
        "agent": bot.agent.map(|a| a.as_str()),
        "role": bot.role.map(|r| r.as_str()),
        "workspace": redact_workspace_display(&bot.workspace),
        "coding_workspace": bot.coding_workspace.as_deref().map(redact_workspace_display),
        "thinking": bot.thinking.map(|t| t.as_str()),
        "effective_thinking": effective_thinking.as_str(),
        "thinking_source": thinking_source,
        "execution_mode": execution_mode,
        "paused": bot.paused,
        "updated_at": bot.updated_at,
        "reset_after_task_id": reset_after_task_id,
        "memory_core_lines": mem_lines,
        "memory_recall_entries": memory_recall,
    })
}

fn summarize_router_config(cfg: Option<&RouterConfig>) -> (bool, Value) {
    match cfg {
        Some(cfg) => {
            let routes: Vec<Value> = cfg
                .routes
                .iter()
                .map(|r| {
                    json!({
                        "provider": r.provider,
                        "model": r.model,
                        "agent": r.agent.map(|a| a.as_str()),
                        "role": r.role.map(|rl| rl.as_str()),
                        "cost_tier": r.cost_tier.as_str(),
                        "priority": r.priority,
                        "enabled": r.enabled,
                    })
                })
                .collect();
            (
                true,
                json!({
                    "configured": true,
                    "strategy": cfg.strategy.as_str(),
                    "default_profile": cfg.default_profile.as_str(),
                    "default_thinking": cfg.default_thinking.as_str(),
                    "route_count": cfg.routes.len(),
                    "routes": routes,
                }),
            )
        }
        None => (
            false,
            json!({
                "configured": false,
                "strategy": Value::Null,
                "default_profile": Value::Null,
                "default_thinking": ThinkingLevel::Auto.as_str(),
                "route_count": 0,
                "routes": [],
            }),
        ),
    }
}

fn build_router_summary(home: &BotHome) -> (bool, Value) {
    let cfg = home.load_router_config().ok().flatten();
    summarize_router_config(cfg.as_ref())
}

fn read_ui_state_payload(
    home: &BotHome,
    ui_state: &UiServerState,
    include_tasks: bool,
    evolve_bot: Option<&str>,
) -> Result<Value, String> {
    let orch = BotOrchestrator::new(home.clone());
    let bots = orch.list_bots().unwrap_or_default();
    let bots_by_slug: HashMap<&str, &BotConfig> =
        bots.iter().map(|b| (b.slug.as_str(), b)).collect();
    let router_cfg = home.load_router_config().ok().flatten();
    let (_has_router, router_json) = summarize_router_config(router_cfg.as_ref());
    let profiles = ui_state
        .bot_profiles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let resets = ui_state
        .bot_reset_after
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    // The bot a new page starts with.
    let active_bot = ui_state.active_bot.clone().or_else(|| orch.default_bot());

    let tmux_available = probe_tmux();

    // Short WAL read block: `db` drops immediately after reading.
    // Query `latest_event_id` FIRST so any task inserted concurrently with `list_tasks`
    // is still delivered on the subsequent `list_all_task_events_since(cursor_id)` poll.
    let (
        counts,
        latest_event_id,
        tasks_opt,
        sessions_count,
        channels_count,
        rooms_count,
        memory_counts,
        orch_status_val,
        backends_val,
        orch_payload_opt,
    ) = {
        let db = home.open_db().map_err(|e| e.to_string())?;
        let latest_id = db.latest_task_event_id().map_err(|e| e.to_string())?;
        let memory_counts = db.count_memories_by_bot().unwrap_or_default();
        let tasks = if include_tasks {
            let mut list = db.list_tasks(None, None, 150).map_err(|e| e.to_string())?;
            let pending_confirms = db
                .list_tasks(None, Some(TaskState::NeedsConfirm), 64)
                .map_err(|e| e.to_string())?;
            for pc in pending_confirms {
                if !list.iter().any(|t| t.id == pc.id) {
                    list.push(pc);
                }
            }
            Some(list)
        } else {
            None
        };
        let counts = db.task_counts().map_err(|e| e.to_string())?;
        let sc = db.count_sessions().unwrap_or(0);
        let cc = db.count_channels().unwrap_or(0);
        let rc = db.count_rooms().unwrap_or(0);
        let orch_status_val = ui_orch_status(home, tmux_available, bots.len(), rc as usize);
        let backends_val = list_backends_for_tmux(tmux_available);
        let orch_payload_opt = if include_tasks {
            Some(build_orch_payload_with_db(
                home,
                &db,
                ui_state,
                &orch_status_val,
                &backends_val,
            ))
        } else {
            None
        };
        (
            counts,
            latest_id,
            tasks,
            sc,
            cc,
            rc,
            memory_counts,
            orch_status_val,
            backends_val,
            orch_payload_opt,
        )
    };

    let bot_summaries: Vec<Value> = bots
        .iter()
        .map(|b| {
            let mem_recall = memory_counts.get(&b.slug).copied().unwrap_or(0);
            build_bot_summary(home, b, router_cfg.as_ref(), mem_recall, &profiles, &resets)
        })
        .collect();

    let executor_json = json!({
        "enabled": ui_state.executor.is_some(),
        "dry_run": ui_state.dry_run,
        "in_flight": ui_state.executor.as_ref().map_or(0, |e| e.in_flight_count()),
    });
    let thinking_levels: Vec<&str> = ThinkingLevel::ALL.iter().map(|t| t.as_str()).collect();
    let profile_names: Vec<&str> = RouterProfile::ALL.iter().map(|p| p.as_str()).collect();
    let ingress_paths_val = ui_ingress_paths();

    let mut obj = Map::new();
    obj.insert("bots".to_string(), json!(bot_summaries));
    obj.insert("active_bot".to_string(), json!(active_bot));
    obj.insert("counts".to_string(), json!(counts));
    obj.insert("router".to_string(), router_json);
    obj.insert("executor".to_string(), executor_json);
    obj.insert("thinking_levels".to_string(), json!(thinking_levels));
    obj.insert("profiles".to_string(), json!(profile_names));
    obj.insert("schema_version".to_string(), json!(SCHEMA_VERSION));
    obj.insert("latest_event_id".to_string(), json!(latest_event_id));
    obj.insert("orch".to_string(), json!(orch_status_val));
    obj.insert("backends".to_string(), json!(backends_val));
    obj.insert("ingress_paths".to_string(), ingress_paths_val.clone());
    obj.insert("sessions_count".to_string(), json!(sessions_count));
    obj.insert("channels_count".to_string(), json!(channels_count));
    obj.insert("rooms_count".to_string(), json!(rooms_count));
    if let Some(tasks) = tasks_opt {
        let safe_tasks: Vec<Value> = tasks
            .iter()
            .map(|t| {
                let workspaces = collect_task_workspaces_from_bots(&bots_by_slug, t);
                sanitize_task_for_ui_with_workspaces(t, &workspaces)
            })
            .collect();
        obj.insert("tasks".to_string(), json!(safe_tasks));
    }
    if include_tasks {
        let effective_evolve_bot = evolve_bot.or(ui_state.active_bot.as_deref());
        let evolve_val = match orch.evolve_overview(effective_evolve_bot) {
            Ok(ov) => json!(ov),
            Err(e) => json!({ "bot": effective_evolve_bot, "error": e.to_string() }),
        };
        obj.insert("evolve".to_string(), evolve_val);
        if let Some(orch_payload) = orch_payload_opt {
            if let Some(om) = orch_payload.as_object() {
                for k in ["sessions", "channels", "rooms", "team"] {
                    if let Some(v) = om.get(k) {
                        obj.insert(k.to_string(), v.clone());
                    }
                }
            }
        }
    }
    Ok(Value::Object(obj))
}

fn handle_ui_list_tasks(
    home: &BotHome,
    stream: &UiStream,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if let Some(key) = query.get("conversation") {
        let (status, reason, payload) = match read_ui_conversation(home, query, key, server_token) {
            Ok(payload) => (200, "OK", payload),
            Err((status, reason, error)) => (status, reason, json!({ "error": error })),
        };
        return write_ui_json_scrub(stream, status, reason, &payload, &[], Some(server_token));
    }
    let bot = query
        .get("bot")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty());
    if let Some(slug) = bot {
        if validate_bot_slug(slug).is_err() {
            return write_ui_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_bot_slug" }),
                &[],
            );
        }
    }
    let state = match query.get("state").filter(|s| !s.trim().is_empty()) {
        None => None,
        Some(raw) => match TaskState::from_str(raw) {
            Ok(st) => Some(st),
            Err(msg) => {
                return write_ui_json(stream, 400, "Bad Request", &json!({ "error": msg }), &[]);
            }
        },
    };
    let Some(limit) = parse_tasks_limit(query) else {
        return write_ui_json(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_limit" }),
            &[],
        );
    };

    let res = {
        let db = home.open_db();
        db.and_then(|d| Ok((d.list_tasks(bot, state, limit)?, d.task_counts()?)))
    };
    match res {
        Ok((tasks, counts)) => {
            let safe_tasks: Vec<Value> = tasks
                .iter()
                .map(|t| sanitize_task_for_ui_with_home(home, t))
                .collect();
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "tasks": safe_tasks, "counts": counts }),
                &[],
                Some(server_token),
            )
        }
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

/// `None` if the limit is not a number.
fn parse_tasks_limit(query: &BTreeMap<String, String>) -> Option<usize> {
    match query.get("limit").filter(|s| !s.trim().is_empty()) {
        None => Some(50),
        Some(raw) => raw.parse::<usize>().ok().map(|n| n.clamp(1, 200)),
    }
}

/// `sess-...` is everything with this session, `bot:<slug>` the first conversation with a bot.
fn parse_conversation<'k>(key: &'k str, server_token: &str) -> Option<Conversation<'k>> {
    if contains_active_token(key, server_token) {
        return None;
    }
    if let Some(slug) = key.strip_prefix("bot:") {
        let known_form = validate_bot_slug(slug).is_ok();
        return known_form.then_some(Conversation::First(slug));
    }
    let id = key.strip_prefix("sess-").filter(|id| !id.is_empty());
    (id.is_some() && is_safe_path_id(key)).then_some(Conversation::Session(key))
}

/// The answer to `GET /api/ui/tasks?conversation=<key>`: one page of a conversation, the newest or
/// the one older than `before`. `next` is the `before` of the page after it.
fn read_ui_conversation(
    home: &BotHome,
    query: &BTreeMap<String, String>,
    key: &str,
    server_token: &str,
) -> Result<Value, (u16, &'static str, String)> {
    let bad = |error: &str| (400, "Bad Request", error.to_string());
    let of = parse_conversation(key, server_token).ok_or_else(|| bad("invalid_conversation"))?;
    let given = |name: &str| query.get(name).is_some_and(|v| !v.trim().is_empty());
    if given("bot") || given("state") {
        return Err(bad("conversation_filter_alone"));
    }
    let before = query.get("before").map(|raw| raw.parse());
    let before: Option<ConversationMark> = before.transpose().map_err(|_| bad("invalid_before"))?;
    let limit = parse_tasks_limit(query).ok_or_else(|| bad("invalid_limit"))?;

    let read = || {
        let db = home.open_db()?;
        let page = db.conversation_page(of, before.as_ref(), limit)?;
        Ok((page, db.task_counts()?))
    };
    let (page, counts) =
        read().map_err(|e: StoreError| (500, "Internal Server Error", e.to_string()))?;
    let tasks: Vec<Value> = page
        .tasks
        .iter()
        .map(|t| sanitize_task_for_ui_with_home(home, t))
        .collect();
    let mut answer = json!({
        "tasks": tasks,
        "runs": team::runs_of_conversation(home, &page.runs),
        "more": page.next.is_some(),
        "counts": counts,
    });
    if let Some(next) = page.next {
        answer["next"] = json!(next.to_string());
    }
    Ok(answer)
}

fn handle_ui_show_task(
    home: &BotHome,
    stream: &UiStream,
    task_id: u64,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let res = {
        let db = home.open_db();
        db.and_then(|d| match d.get_task(task_id)? {
            Some(task) => {
                let events = d.list_task_events(task_id, 0, 200)?;
                Ok(Some((task, events)))
            }
            None => Ok(None),
        })
    };
    match res {
        Ok(Some((task, events))) => {
            let workspaces = collect_task_workspaces(home, &task);
            let safe_events: Vec<Value> = events
                .iter()
                .map(|ev| sanitize_task_event_for_ui(ev, &workspaces))
                .collect();
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "task": sanitize_task_for_ui_with_workspaces(&task, &workspaces),
                    "events": safe_events
                }),
                &[],
                Some(server_token),
            )
        }
        Ok(None) => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": "task_not_found" }),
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

fn parse_optional_thinking_json(val: Option<&Value>) -> Result<Option<Option<ThinkingLevel>>, ()> {
    match val {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(None)),
        Some(Value::String(s)) => {
            let normalized = Value::String(s.trim().to_ascii_lowercase());
            serde_json::from_value::<ThinkingLevel>(normalized)
                .map(|lvl| Some(Some(lvl)))
                .map_err(|_| ())
        }
        Some(_) => Err(()),
    }
}

fn map_bots_error(err: BotsError) -> (u16, &'static str, String) {
    match err {
        BotsError::Store(StoreError::BotNotFound(s)) => {
            (404, "Not Found", format!("bot not found: {s}"))
        }
        BotsError::Store(StoreError::TaskNotFound(id)) => {
            (404, "Not Found", format!("task not found: {id}"))
        }
        BotsError::Store(StoreError::DelegationNotFound(s)) => {
            (404, "Not Found", format!("team run not found: {s}"))
        }
        BotsError::Store(StoreError::ChannelNotFound(s)) => {
            (404, "Not Found", format!("channel not found: {s}"))
        }
        BotsError::Store(StoreError::ChannelExists(s)) => {
            (409, "Conflict", format!("channel already exists: {s}"))
        }
        BotsError::Store(StoreError::RoomNotFound(s)) => {
            (404, "Not Found", format!("room not found: {s}"))
        }
        BotsError::Store(StoreError::BotExists(s)) => {
            (409, "Conflict", format!("bot already exists: {s}"))
        }
        BotsError::Store(StoreError::BotReferencedByChannels { slug, channels }) => (
            409,
            "Conflict",
            format!(
                "cannot remove bot '{slug}': still referenced by channel(s): {}",
                channels.join(", ")
            ),
        ),
        BotsError::Store(StoreError::Conflict(msg)) => (409, "Conflict", msg),
        BotsError::Store(StoreError::InvalidArg(msg)) => (400, "Bad Request", msg),
        BotsError::Store(StoreError::Policy(e)) => (400, "Bad Request", e.to_string()),
        BotsError::Store(StoreError::ChannelPolicy(e)) => (400, "Bad Request", e.to_string()),
        BotsError::Store(StoreError::RouterPolicy(e)) => (400, "Bad Request", e.to_string()),
        BotsError::Store(StoreError::TeamPolicy(e)) => (400, "Bad Request", e.to_string()),
        BotsError::Store(StoreError::CorruptVault(msg)) => (
            500,
            "Internal Server Error",
            format!("corrupt credentials vault: {msg}"),
        ),
        BotsError::ChannelPolicy(e) => (400, "Bad Request", e.to_string()),
        BotsError::Channel(msg) => (400, "Bad Request", redact_secrets(&msg).text),
        e @ BotsError::RoomHandoff { .. } => {
            (400, "Bad Request", redact_secrets(&e.to_string()).text)
        }
        BotsError::InvalidArg(msg) => (400, "Bad Request", msg),
        BotsError::BotPaused(s) => (400, "Bad Request", format!("bot '{s}' is paused")),
        other => (500, "Internal Server Error", other.to_string()),
    }
}

fn map_evolve_error(err: BotsError) -> (u16, &'static str, String) {
    match err {
        BotsError::Kg(KgError::Integrity(msg)) | BotsError::Kg(KgError::DriftHalted(msg)) => {
            (409, "Conflict", msg)
        }
        BotsError::Kg(KgError::PolicyRejected(msg)) => {
            if msg.contains("owner_confirmed") || msg.contains("protected") {
                (403, "Forbidden", msg)
            } else {
                (409, "Conflict", msg)
            }
        }
        BotsError::Kg(KgError::NotFound(msg)) => (404, "Not Found", msg),
        BotsError::Kg(KgError::InvalidArg(msg)) => (400, "Bad Request", msg),
        BotsError::Kg(KgError::Sqlite(e)) => {
            let msg = e.to_string();
            let lower = msg.to_ascii_lowercase();
            if lower.contains("locked") || lower.contains("busy") {
                (503, "Service Unavailable", msg)
            } else {
                (500, "Internal Server Error", msg)
            }
        }
        BotsError::Kg(other) => (500, "Internal Server Error", other.to_string()),
        other => map_bots_error(other),
    }
}

fn parse_evolve_bot_query(
    home: &BotHome,
    query: &BTreeMap<String, String>,
) -> Result<Option<String>, (u16, &'static str, &'static str)> {
    let Some(raw) = query
        .get("bot")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
    else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if validate_bot_slug(trimmed).is_err() {
        return Err((400, "Bad Request", "invalid_bot_slug"));
    }
    if home.load_bot(trimmed).is_err() {
        return Err((404, "Not Found", "bot_not_found"));
    }
    Ok(Some(trimmed.to_string()))
}

fn resolve_evolve_mutation_bot(
    home: &BotHome,
    ui_state: &UiServerState,
    parsed: &Value,
) -> Result<String, (u16, &'static str, String)> {
    let explicit_bot = match parsed.get("bot") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                return Err((400, "Bad Request", "invalid_or_missing_bot".to_string()));
            }
            Some(t.to_string())
        }
        Some(_) => {
            return Err((400, "Bad Request", "invalid_bot_field_type".to_string()));
        }
    };
    let bot_slug = explicit_bot
        .or_else(|| ui_state.active_bot.clone())
        .or_else(|| {
            home.list_bots()
                .ok()
                .and_then(|l| l.into_iter().next().map(|b| b.slug))
        })
        .unwrap_or_default();
    if bot_slug.is_empty() || validate_bot_slug(&bot_slug).is_err() {
        return Err((400, "Bad Request", "invalid_or_missing_bot".to_string()));
    }
    if home.load_bot(&bot_slug).is_err() {
        return Err((404, "Not Found", format!("bot not found: {bot_slug}")));
    }
    Ok(bot_slug)
}

fn handle_ui_evolve_overview(
    home: &BotHome,
    stream: &UiStream,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let bot = match parse_evolve_bot_query(home, query) {
        Ok(b) => b,
        Err((status, reason, err)) => {
            return write_ui_json_evolve_scrub(
                stream,
                status,
                reason,
                &json!({ "error": err }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = BotOrchestrator::new(home.clone());
    match orch.evolve_overview(bot.as_deref()) {
        Ok(ov) => {
            write_ui_json_evolve_scrub(stream, 200, "OK", &json!(ov), &[], Some(server_token))
        }
        Err(err) => {
            let (status, reason, msg) = map_evolve_error(err);
            write_ui_json_evolve_scrub(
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

fn handle_ui_evolve_slice(
    home: &BotHome,
    stream: &UiStream,
    query: &BTreeMap<String, String>,
    server_token: &str,
    slice: &str,
) -> Result<(), std::io::Error> {
    let bot = match parse_evolve_bot_query(home, query) {
        Ok(b) => b,
        Err((status, reason, err)) => {
            return write_ui_json_evolve_scrub(
                stream,
                status,
                reason,
                &json!({ "error": err }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = BotOrchestrator::new(home.clone());
    match orch.evolve_overview(bot.as_deref()) {
        Ok(ov) => {
            let body = match slice {
                "jev" => json!({
                    "bot": ov.bot,
                    "jev": ov.jev,
                    "rattle_compiler_executed": ov.rattle_compiler_executed,
                }),
                "ontology" => json!({
                    "bot": ov.bot,
                    "ontology": ov.ontology,
                }),
                _ => json!({
                    "bot": ov.bot,
                    "skills": ov.skills,
                }),
            };
            write_ui_json_evolve_scrub(stream, 200, "OK", &body, &[], Some(server_token))
        }
        Err(err) => {
            let (status, reason, msg) = map_evolve_error(err);
            write_ui_json_evolve_scrub(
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

fn handle_ui_evolve_cua(
    home: &BotHome,
    stream: &UiStream,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let bot = match parse_evolve_bot_query(home, query) {
        Ok(b) => b,
        Err((status, reason, err)) => {
            return write_ui_json_evolve_scrub(
                stream,
                status,
                reason,
                &json!({ "error": err }),
                &[],
                Some(server_token),
            );
        }
    };
    let limit = match query.get("limit").filter(|s| !s.trim().is_empty()) {
        None => 40usize,
        Some(raw) => match raw.parse::<usize>() {
            Ok(n) => n.clamp(1, 200),
            Err(_) => {
                return write_ui_json_evolve_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_limit" }),
                    &[],
                    Some(server_token),
                );
            }
        },
    };
    let orch = BotOrchestrator::new(home.clone());
    match orch.evolve_cua_status(bot.as_deref(), limit) {
        Ok(cua) => write_ui_json_evolve_scrub(
            stream,
            200,
            "OK",
            &json!({ "bot": bot, "cua": cua }),
            &[],
            Some(server_token),
        ),
        Err(err) => {
            let (status, reason, msg) = map_evolve_error(err);
            write_ui_json_evolve_scrub(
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

fn handle_ui_evolve_ontology_rollback(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_ui_json_evolve_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
                Some(server_token),
            );
        }
    };
    let bot_slug = match resolve_evolve_mutation_bot(home, ui_state, &parsed) {
        Ok(b) => b,
        Err((status, reason, msg)) => {
            return write_ui_json_evolve_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let version = parsed
        .get("version")
        .or_else(|| parsed.get("snapshot_version"))
        .and_then(Value::as_i64);
    let Some(target_version) = version.filter(|&v| v > 0) else {
        return write_ui_json_evolve_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "snapshot version must be a positive integer" }),
            &[],
            Some(server_token),
        );
    };
    let orch = BotOrchestrator::new(home.clone());
    match orch.evolve_rollback_ontology(&bot_slug, target_version) {
        Ok(rolled) => {
            ui_state.evolve_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_evolve_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "bot": bot_slug,
                    "target_version": target_version,
                    "rolled_back": rolled,
                }),
                &[],
                Some(server_token),
            )
        }
        Err(err) => {
            let (status, reason, msg) = map_evolve_error(err);
            write_ui_json_evolve_scrub(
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

fn handle_ui_evolve_skill_decision(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_ui_json_evolve_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
                Some(server_token),
            );
        }
    };
    if parsed.get("owner_confirmed").and_then(Value::as_bool) != Some(true) {
        return write_ui_json_evolve_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "owner_confirmed: true is required for skill HITL decisions" }),
            &[],
            Some(server_token),
        );
    }
    let bot_slug = match resolve_evolve_mutation_bot(home, ui_state, &parsed) {
        Ok(b) => b,
        Err((status, reason, msg)) => {
            return write_ui_json_evolve_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let skill_name = parsed
        .get("skill")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if skill_name.is_empty()
        || skill_name.contains('/')
        || skill_name.contains('\\')
        || skill_name.contains("..")
    {
        return write_ui_json_evolve_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_or_missing_skill" }),
            &[],
            Some(server_token),
        );
    }
    let action_raw = parsed.get("action").and_then(Value::as_str).unwrap_or("");
    let action = match SkillHitlAction::from_str(action_raw) {
        Ok(a) => a,
        Err(msg) => {
            return write_ui_json_evolve_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let expected_sha = parsed
        .get("expected_content_sha256")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !is_hex64(expected_sha) {
        return write_ui_json_evolve_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "expected_content_sha256 must be a 64-character hex SHA-256" }),
            &[],
            Some(server_token),
        );
    }
    let reason = parsed
        .get("reason")
        .and_then(Value::as_str)
        .map(|s| sanitize_and_redact_evolve_text(s, Some(server_token)))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let orch = BotOrchestrator::new(home.clone());
    match orch.evolve_skill_hitl_decision(
        &bot_slug,
        skill_name,
        action,
        true,
        expected_sha,
        reason.as_deref(),
    ) {
        Ok(rec) => {
            ui_state.evolve_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_evolve_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "bot": bot_slug, "skill": rec }),
                &[],
                Some(server_token),
            )
        }
        Err(err) => {
            let (status, reason_text, msg) = map_evolve_error(err);
            write_ui_json_evolve_scrub(
                stream,
                status,
                reason_text,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_evolve_skill_restore(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_ui_json_evolve_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
                Some(server_token),
            );
        }
    };
    if parsed.get("owner_confirmed").and_then(Value::as_bool) != Some(true) {
        return write_ui_json_evolve_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "owner_confirmed: true is required for quarantine restore" }),
            &[],
            Some(server_token),
        );
    }
    let bot_slug = match resolve_evolve_mutation_bot(home, ui_state, &parsed) {
        Ok(b) => b,
        Err((status, reason, msg)) => {
            return write_ui_json_evolve_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let batch_id = parsed
        .get("batch_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if batch_id.is_empty()
        || batch_id.contains('/')
        || batch_id.contains('\\')
        || batch_id.contains("..")
    {
        return write_ui_json_evolve_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_or_missing_batch_id" }),
            &[],
            Some(server_token),
        );
    }
    let expected_sha = parsed
        .get("expected_content_sha256")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !is_hex64(expected_sha) {
        return write_ui_json_evolve_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "expected_content_sha256 must be a 64-character hex SHA-256" }),
            &[],
            Some(server_token),
        );
    }

    let orch = BotOrchestrator::new(home.clone());
    match orch.evolve_restore_quarantined_skill(&bot_slug, batch_id, true, expected_sha) {
        Ok(manifest) => {
            ui_state.evolve_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_evolve_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "bot": bot_slug, "manifest": manifest }),
                &[],
                Some(server_token),
            )
        }
        Err(err) => {
            let (status, reason_text, msg) = map_evolve_error(err);
            write_ui_json_evolve_scrub(
                stream,
                status,
                reason_text,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_submit_task(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_ui_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
            );
        }
    };
    let orch = BotOrchestrator::new(home.clone());
    let bot_slug = parsed
        .get("bot")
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
        return write_ui_json(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_or_missing_bot" }),
            &[],
        );
    }

    // Strip ANSI/C1/BiDi/controls and scrub active token BEFORE task_fsm/store runs redact_secrets
    // so escape sequences can never split and reassemble a secret inside SQLite or SSE.
    let prompt_raw = parsed.get("prompt").and_then(Value::as_str).unwrap_or("");
    let prompt = sanitize_and_redact_text(prompt_raw, Some(server_token))
        .trim()
        .to_string();
    if prompt.is_empty() {
        return write_ui_json(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "prompt_cannot_be_empty" }),
            &[],
        );
    }

    let thinking = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(Some(lvl)) => lvl,
        Ok(None) => None,
        Err(()) => {
            return write_ui_json(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
            );
        }
    };

    let session_id = match parsed.get("session_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else if !is_safe_path_id(t) || contains_active_token(t, server_token) {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_session_id" }),
                    &[],
                    Some(server_token),
                );
            } else {
                Some(t.to_string())
            }
        }
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_session_id" }),
                &[],
                Some(server_token),
            );
        }
    };
    let mut session: Option<BotSessionRecord> = None;
    if let Some(ref sid) = session_id {
        let valid_sess = home
            .open_db()
            .ok()
            .and_then(|db| db.get_session(sid).ok().flatten());
        match valid_sess {
            Some(s) if s.bot_slug == bot_slug && !can_dispatch_in_session(s.status) => {
                return write_session_not_active(stream, s.status, server_token);
            }
            Some(s) if s.bot_slug == bot_slug => session = Some(s),
            Some(_) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "session_bot_mismatch" }),
                    &[],
                    Some(server_token),
                );
            }
            None => {
                return write_ui_json_scrub(
                    stream,
                    404,
                    "Not Found",
                    &json!({ "error": "session_not_found" }),
                    &[],
                    Some(server_token),
                );
            }
        }
    }

    let thinking = thinking.or(session.as_ref().and_then(|s| s.thinking));

    let req_dry_run = parsed
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective_dry_run = ui_state.dry_run || req_dry_run;
    let require_confirm = parsed
        .get("require_confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let title = parsed
        .get("title")
        .and_then(Value::as_str)
        .map(|s| {
            sanitize_and_redact_text(s, Some(server_token))
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty());
    let parent_task_id = match parsed.get("parent_task_id") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64() {
            Some(id) if id > 0 => Some(id),
            _ => {
                return write_ui_json(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_parent_task_id" }),
                    &[],
                );
            }
        },
    };

    let raw_mode = parsed
        .get("mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_provider = parsed
        .get("provider")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_profile = parsed
        .get("profile")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_model = parsed
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_agent = parsed
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_role = parsed
        .get("role")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if [
        raw_mode,
        raw_provider,
        raw_profile,
        raw_model,
        raw_agent,
        raw_role,
    ]
    .into_iter()
    .flatten()
    .any(|val| contains_active_token(val, server_token))
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }

    let parsed_agent = match raw_agent.map(validate_cli_agent_name).transpose() {
        Ok(a) => a,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    let parsed_role = match raw_role.map(AgentRole::from_str).transpose() {
        Ok(r) => r,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };

    let timeout_secs = parsed
        .get("timeout_secs")
        .and_then(Value::as_u64)
        .filter(|&s| s > 0)
        .map(|s| s.clamp(1, jeo_bot_ai::MAX_CLI_TIMEOUT_SECS));

    let mut ask = AskOptions {
        dry_run: effective_dry_run,
        thinking,
        agent: parsed_agent,
        role: parsed_role,
        origin: RequestOrigin::OwnerWebUi,
        timeout_secs,
        ask_timeout_secs: timeout_secs,
        ..Default::default()
    };
    // A request that names no target of its own runs on the session's configured mode.
    let names_target = [raw_provider, raw_profile, raw_model, raw_agent]
        .iter()
        .any(Option::is_some);
    let session_mode = session
        .as_ref()
        .filter(|_| !names_target)
        .and_then(|s| s.mode.as_deref())
        .map(str::trim)
        .filter(|m| !m.is_empty());
    let explicit_mode: Option<ExecutionMode> = if let Some(m_str) = raw_mode.or(session_mode) {
        let mode = match parse_ui_execution_mode(m_str) {
            Ok(m) => m,
            Err(msg) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": msg }),
                    &[],
                    Some(server_token),
                );
            }
        };
        if matches!(mode, ExecutionMode::Router { .. }) && raw_model.is_some() {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "router mode cannot pin a model; use router:<profile>" }),
                &[],
                Some(server_token),
            );
        }
        Some(mode)
    } else if raw_provider.is_some() || raw_profile.is_some() || raw_model.is_some() {
        let prov = match raw_provider {
            Some(p_str) => match ProviderKind::from_str(p_str) {
                Ok(p) => Some(p),
                Err(msg) => {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": msg }),
                        &[],
                        Some(server_token),
                    );
                }
            },
            None => None,
        };
        let prof = match raw_profile {
            Some(pf) => match RouterProfile::from_str(pf) {
                Ok(p) => Some(p),
                Err(msg) => {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": msg }),
                        &[],
                        Some(server_token),
                    );
                }
            },
            None => None,
        };
        if prov == Some(ProviderKind::Router) && raw_model.is_some() {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "router mode cannot pin a model; use profile" }),
                &[],
                Some(server_token),
            );
        }
        ask.provider = prov;
        ask.router_profile = prof;
        ask.model = raw_model.map(str::to_string);
        None
    } else {
        // Inherit bot's configured router profile if set via `/api/ui/bots/<slug>/config`,
        // matching `compute_bot_execution_mode`.
        let (has_router, _) = build_router_summary(home);
        let saved_prof = ui_state
            .bot_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&bot_slug)
            .copied();
        if let Ok(bot_cfg) = orch.show_bot(&bot_slug) {
            if bot_cfg.provider.as_deref() == Some("router")
                || (bot_cfg.provider.is_none() && has_router)
            {
                saved_prof
                    .filter(|profile| *profile != RouterProfile::Default)
                    .map(|profile| ExecutionMode::Router { profile })
            } else {
                None
            }
        } else {
            None
        }
    };

    // The page continues the latest turn by itself; only a parent the owner picked counts.
    let auto_parent = parsed
        .get("auto_parent")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if session_id.is_none() {
        let reset = reset_after(ui_state, &bot_slug);
        ask.after_run = chat_links::last_run(home, &bot_slug, parent_task_id, !auto_parent, reset);
    }
    let submit_opts = SubmitTaskOptions {
        ask,
        mode: explicit_mode,
        title,
        parent_task_id,
        session_id: session_id.clone(),
        require_confirm,
        http_origin: true,
    };
    let chat = ChatSubmission {
        bot_slug,
        prompt,
        opts: submit_opts,
        origin: DelegationOrigin::Web,
        auto_parent,
    };
    match orch.submit_chat_or_team(ui_state.executor.as_deref(), chat) {
        Ok(outcome) => {
            if session_id.is_some() || matches!(outcome, ChatOutcome::Run(_)) {
                ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            }
            let (status, reason, payload) = team::chat_outcome_json(home, &outcome);
            write_ui_json_scrub(
                stream,
                status,
                reason,
                &Value::Object(payload),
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

fn handle_ui_confirm_task(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    task_id: u64,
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
    let Some(choice_u64) = parsed.get("choice_index").and_then(Value::as_u64) else {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "missing_choice_index" }),
            &[],
            Some(server_token),
        );
    };
    let Ok(choice_index) = usize::try_from(choice_u64) else {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_choice_index" }),
            &[],
            Some(server_token),
        );
    };

    let result = match ui_state.executor {
        Some(ref exec) => exec.confirm_task(task_id, choice_index),
        None => BotOrchestrator::new(home.clone()).confirm_task_headless(task_id, choice_index),
    };
    match result {
        Ok(task) => write_ui_json_scrub(
            stream,
            200,
            "OK",
            &json!({ "task": sanitize_task_for_ui_with_home(home, &task) }),
            &[],
            Some(server_token),
        ),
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

fn handle_ui_cancel_task(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    task_id: u64,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let reason = if body.is_empty() {
        Some("cancelled from Web UI".to_string())
    } else {
        match serde_json::from_slice::<Value>(body) {
            Ok(v) if v.is_object() => v
                .get("reason")
                .and_then(Value::as_str)
                .map(|s| {
                    sanitize_and_redact_text(s, Some(server_token))
                        .trim()
                        .to_string()
                })
                .filter(|s| !s.is_empty())
                .or_else(|| Some("cancelled from Web UI".to_string())),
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
        }
    };
    let result = match ui_state.executor {
        Some(ref exec) => exec.cancel_task(task_id, reason.as_deref()),
        None => BotOrchestrator::new(home.clone()).cancel_task(task_id, reason.as_deref()),
    };
    match result {
        Ok(task) => write_ui_json_scrub(
            stream,
            200,
            "OK",
            &json!({ "task": sanitize_task_for_ui_with_home(home, &task) }),
            &[],
            Some(server_token),
        ),
        Err(err) => {
            let (status, reason_text, msg) = map_bots_error(err);
            write_ui_json_scrub(
                stream,
                status,
                reason_text,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            )
        }
    }
}

fn handle_ui_bot_config(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    slug: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if validate_bot_slug(slug).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_bot_slug" }),
            &[],
            Some(server_token),
        );
    }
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
    let orch = BotOrchestrator::new(home.clone());
    let existing = match orch.show_bot(slug) {
        Ok(b) => b,
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };

    let thinking_patch = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(p) => p,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
                Some(server_token),
            );
        }
    };

    let raw_mode = parsed
        .get("mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_provider = parsed
        .get("provider")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_profile = parsed
        .get("profile")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let model_present = parsed.get("model").is_some();
    let raw_model_str = parsed
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let agent_present = parsed.get("agent").is_some();
    let raw_agent_opt = match parsed.get("agent") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_agent_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let role_present = parsed.get("role").is_some();
    let raw_role_opt = match parsed.get("role") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_role_field_type" }),
                &[],
                Some(server_token),
            );
        }
    };
    let folders = match bot_folders::parse(home, &parsed, &existing, server_token) {
        Ok(edit) => edit,
        Err(refused) => {
            let (status, reason) = refused.status();
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &refused.payload(),
                &[],
                Some(server_token),
            );
        }
    };

    if [
        raw_mode,
        raw_provider,
        raw_profile,
        raw_agent_opt,
        raw_role_opt,
    ]
    .into_iter()
    .flatten()
    .any(|val| contains_active_token(val, server_token))
        || (model_present && contains_active_token(raw_model_str, server_token))
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "active_ui_token_not_allowed" }),
            &[],
            Some(server_token),
        );
    }

    let mut new_provider: Option<String> = None;
    let mut new_model: Option<String> = None;
    let mut new_agent: Option<CliAgentKind> = match raw_agent_opt {
        Some(a) => match validate_cli_agent_name(a) {
            Ok(kind) => Some(kind),
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e.to_string() }),
                    &[],
                    Some(server_token),
                );
            }
        },
        None => None,
    };
    let mut clear_agent = agent_present && raw_agent_opt.is_none();
    let new_role: Option<AgentRole> = match raw_role_opt {
        Some(r) => match AgentRole::from_str(r) {
            Ok(rl) => Some(rl),
            Err(msg) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": msg }),
                    &[],
                    Some(server_token),
                );
            }
        },
        None => None,
    };
    let clear_role = role_present && raw_role_opt.is_none();
    if new_role == Some(AgentRole::Coding) && existing.access_mode == AccessMode::Full {
        return write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "setting role=coding on a full-access bot over HTTP is forbidden; configure via CLI" }),
            &[],
            Some(server_token),
        );
    }
    let profile_edit = match team::parse_bot_profile(&parsed, &existing, server_token) {
        Ok(edit) => edit,
        Err((status, reason, msg)) => {
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let mut new_profile: Option<RouterProfile> = None;
    let mut clear_provider_to_auto = false;
    let mut clear_profile = false;

    if let Some(m_str) = raw_mode {
        let mode = match parse_ui_execution_mode(m_str) {
            Ok(m) => m,
            Err(msg) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": msg }),
                    &[],
                    Some(server_token),
                );
            }
        };
        if matches!(mode, ExecutionMode::Router { .. })
            && model_present
            && !raw_model_str.is_empty()
        {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "router mode cannot pin a model; use router:<profile>" }),
                &[],
                Some(server_token),
            );
        }
        match mode {
            ExecutionMode::Auto => {
                clear_provider_to_auto = true;
                clear_agent = true;
                new_agent = None;
                new_profile = Some(RouterProfile::Default);
                new_model = Some(String::new());
            }
            ExecutionMode::Router { profile } => {
                new_provider = Some("router".to_string());
                new_model = Some(String::new());
                new_agent = None;
                clear_agent = true;
                new_profile = Some(profile);
            }
            ExecutionMode::Pinned { provider, model } => {
                let kind = match ProviderKind::from_str(&provider) {
                    Ok(k) => k,
                    Err(msg) => {
                        return write_ui_json_scrub(
                            stream,
                            400,
                            "Bad Request",
                            &json!({ "error": msg }),
                            &[],
                            Some(server_token),
                        );
                    }
                };
                if kind == ProviderKind::Router {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": "router mode cannot pin a model; use router:<profile>" }),
                        &[],
                        Some(server_token),
                    );
                }
                new_provider = Some(kind.as_str().to_string());
                new_model = Some(model.unwrap_or_default());
                new_agent = CliAgentKind::from_provider_name(kind.as_str());
                clear_agent = new_agent.is_none();
                clear_profile = true;
            }
            ExecutionMode::Agent { agent, model } => {
                new_agent = Some(agent);
                clear_agent = false;
                new_provider = Some(agent.provider_name().to_string());
                new_model = Some(model.unwrap_or_default());
                clear_profile = true;
            }
        }
    } else {
        if let Some(p_str) = raw_provider {
            let kind = match ProviderKind::from_str(p_str) {
                Ok(k) => k,
                Err(msg) => {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": msg }),
                        &[],
                        Some(server_token),
                    );
                }
            };
            let norm = kind.as_str().to_string();
            if norm == "router" && raw_profile.is_none() {
                new_profile = Some(RouterProfile::Default);
            } else if norm != "router" {
                clear_profile = true;
            }
            new_provider = Some(norm);
        }
        if let Some(pf_str) = raw_profile {
            let prof = match RouterProfile::from_str(pf_str) {
                Ok(p) => p,
                Err(msg) => {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": msg }),
                        &[],
                        Some(server_token),
                    );
                }
            };
            new_profile = Some(prof);
            clear_profile = false;
        }
        if model_present {
            new_model = Some(raw_model_str.to_string());
        }
        let eff_provider = new_provider.as_deref().or(existing.provider.as_deref());
        if eff_provider == Some("router") && model_present && !raw_model_str.is_empty() {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "router mode cannot pin a model; use router:<profile>" }),
                &[],
                Some(server_token),
            );
        }
    }

    let mut clear_provider = false;
    if clear_provider_to_auto {
        let has_enabled_routes = home
            .load_router_config()
            .ok()
            .flatten()
            .is_some_and(|c| c.routes.iter().any(|r| r.enabled));
        if has_enabled_routes {
            new_provider = Some("router".to_string());
        } else {
            clear_provider = true;
            new_provider = None;
        }
        new_model = None;
    }

    let updated = match orch.edit_bot(
        slug,
        EditBotParams {
            model: new_model,
            provider: new_provider,
            agent: new_agent,
            role: new_role,
            workspace: folders.workspace,
            coding_workspace: folders.coding_workspace,
            thinking: thinking_patch,
            clear_provider,
            clear_agent,
            clear_role,
            ..profile_edit
        },
    ) {
        Ok(b) => b,
        Err(err) => {
            let folder = bot_folders::stored_folder_error(home, slug, &err);
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &folder.unwrap_or_else(|| json!({ "error": msg })),
                &[],
                Some(server_token),
            );
        }
    };

    {
        let mut profs = ui_state
            .bot_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if clear_profile || new_profile == Some(RouterProfile::Default) {
            profs.remove(slug);
        } else if let Some(prof) = new_profile {
            profs.insert(slug.to_string(), prof);
        }
    }
    ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);

    let router_cfg = home.load_router_config().ok().flatten();
    let has_router = router_cfg.is_some();
    let memory_recall = home
        .open_db()
        .ok()
        .and_then(|db| db.count_memories_by_bot().ok())
        .and_then(|m| m.get(&updated.slug).copied())
        .unwrap_or(0);
    let profiles = ui_state
        .bot_profiles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let resets = ui_state
        .bot_reset_after
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let bot_summary = build_bot_summary(
        home,
        &updated,
        router_cfg.as_ref(),
        memory_recall,
        &profiles,
        &resets,
    );
    let execution_mode = compute_bot_execution_mode(&updated, has_router, &profiles);
    let (eff_thinking, think_src) = orch
        .resolve_thinking_level(None, &updated)
        .unwrap_or((ThinkingLevel::Auto, "global"));

    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({
            "bot": bot_summary,
            "execution_mode": execution_mode,
            "effective_thinking": eff_thinking.as_str(),
            "thinking_source": think_src,
        }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_bot_reset_chat(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    slug: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if validate_bot_slug(slug).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_bot_slug" }),
            &[],
            Some(server_token),
        );
    }
    if home.load_bot(slug).is_err() {
        return write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": "bot_not_found" }),
            &[],
            Some(server_token),
        );
    }

    let max_id = {
        let db = match home.open_db() {
            Ok(d) => d,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    500,
                    "Internal Server Error",
                    &json!({ "error": e.to_string() }),
                    &[],
                    Some(server_token),
                );
            }
        };
        match db.list_tasks(Some(slug), None, 1) {
            Ok(list) => list.first().map_or(0, |t| t.id),
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    500,
                    "Internal Server Error",
                    &json!({ "error": e.to_string() }),
                    &[],
                    Some(server_token),
                );
            }
        }
    };
    {
        let mut resets = ui_state
            .bot_reset_after
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        resets.insert(slug.to_string(), max_id);
    }
    ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);

    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({
            "ok": true,
            "bot": slug,
            "reset_after_task_id": max_id,
        }),
        &[],
        Some(server_token),
    )
}

fn ui_ingress_paths() -> Value {
    json!({
        "slack": "/v1/channels/slack/events",
        "discord": "/v1/channels/discord/interactions",
    })
}

fn parse_json_object(body: &[u8]) -> Result<Value, ()> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err(()),
    }
}

fn parse_optional_opt_string_field(
    obj: &Value,
    field: &str,
    server_token: &str,
) -> Result<Option<Option<String>>, String> {
    let Some(raw) = obj.get(field) else {
        return Ok(None);
    };
    match raw {
        Value::Null => Ok(Some(None)),
        Value::String(s) => {
            let trimmed = s.trim();
            if contains_active_token(trimmed, server_token) {
                return Err("active_ui_token_not_allowed".to_string());
            }
            if trimmed.is_empty() {
                Ok(Some(None))
            } else {
                Ok(Some(Some(trimmed.to_string())))
            }
        }
        _ => Err(format!("invalid_{field}_field_type")),
    }
}

fn parse_optional_string_list_field(
    obj: &Value,
    field: &str,
    server_token: &str,
) -> Result<Option<Vec<String>>, String> {
    let Some(raw) = obj.get(field) else {
        return Ok(None);
    };
    match raw {
        Value::Null => Ok(Some(Vec::new())),
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(s) = item.as_str() else {
                    return Err(format!("invalid_{field}_entry"));
                };
                let trimmed = s.trim();
                if contains_active_token(trimmed, server_token) {
                    return Err("active_ui_token_not_allowed".to_string());
                }
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
            Ok(Some(out))
        }
        _ => Err(format!("invalid_{field}_field_type")),
    }
}

fn parse_non_echo_jev_mode(raw: &str) -> Result<JevRuntimeMode, &'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" => Ok(JevRuntimeMode::Off),
        "shadow" => Ok(JevRuntimeMode::Shadow),
        "advisory" => Ok(JevRuntimeMode::Advisory),
        "enforce" => Ok(JevRuntimeMode::Enforce),
        _ => Err("invalid JEV mode (expected: off, shadow, advisory, enforce)"),
    }
}

fn build_bots_list_json_with_context(
    home: &BotHome,
    ui_state: &UiServerState,
    bots: &[BotConfig],
    router_cfg: Option<&RouterConfig>,
    memory_counts: &BTreeMap<String, usize>,
) -> Vec<Value> {
    let profiles = ui_state
        .bot_profiles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let resets = ui_state
        .bot_reset_after
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    bots.iter()
        .map(|b| {
            let mem_recall = memory_counts.get(&b.slug).copied().unwrap_or(0);
            build_bot_summary(home, b, router_cfg, mem_recall, &profiles, &resets)
        })
        .collect()
}

fn build_bots_list_json(home: &BotHome, ui_state: &UiServerState) -> Vec<Value> {
    let orch = make_orch(home, ui_state);
    let bots = orch.list_bots().unwrap_or_default();
    let router_cfg = home.load_router_config().ok().flatten();
    let memory_counts = home
        .open_db()
        .ok()
        .and_then(|db| db.count_memories_by_bot().ok())
        .unwrap_or_default();
    build_bots_list_json_with_context(home, ui_state, &bots, router_cfg.as_ref(), &memory_counts)
}

/// `clean` in one line of at most `ROOM_LINE_CHARS` characters.
fn room_line(clean: &str) -> String {
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = line.chars().take(ROOM_LINE_CHARS + 1).collect();
    if chars.len() <= ROOM_LINE_CHARS {
        return line;
    }
    let last = ROOM_LINE_CHARS - 1;
    let end = (last - 20..=last)
        .rev()
        .find(|&end| !continues_sign(chars[end - 1], chars[end]))
        .unwrap_or(last);
    chars[..end].iter().collect::<String>() + "…"
}

/// Whether `next` is a part of the sign that `before` belongs to. A Korean syllable from a file
/// name on a Mac has up to three parts, and a flag, a family or a skin colour has several, too.
/// Cut in between, another syllable or another picture would be left.
fn continues_sign(before: char, next: char) -> bool {
    let half_flag = |c| matches!(c, '\u{1F1E6}'..='\u{1F1FF}');
    before == '\u{200D}'
        || (half_flag(before) && half_flag(next))
        || matches!(
            next,
            '\u{0300}'..='\u{036F}'
                | '\u{1160}'..='\u{11FF}'
                | '\u{200C}'
                | '\u{200D}'
                | '\u{20D0}'..='\u{20FF}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{1F3FB}'..='\u{1F3FF}'
        )
}

/// The newest message of each of `newest` for the list of chats, by room: one line, cleaned like
/// the messages of `GET /api/ui/rooms/<id>`. Cleaned first: in the line or behind its cut, half a
/// secret, half a folder or a folder with other spaces could be left, which nobody recognizes.
fn build_last_messages_json(
    home: &BotHome,
    newest: Vec<RoomMessage>,
    active_token: Option<&str>,
) -> BTreeMap<String, Value> {
    if newest.is_empty() {
        return BTreeMap::new();
    }
    let without_folders = reader::folder_scrubber(home);
    newest
        .into_iter()
        .map(|m| {
            let clean = without_folders(&sanitize_and_redact_text(&m.text, active_token));
            let text = room_line(&clean);
            let last = json!({ "sender": m.sender, "text": text, "created_at": m.created_at });
            (m.room_id, last)
        })
        .collect()
}

/// `last_message` is `null` for a room without messages.
fn build_room_summary_json(
    room: &RoomState,
    counts: (u64, u64, u64),
    last_message: Option<Value>,
) -> Value {
    json!({
        "id": room.id,
        "name": room.name,
        "members": room.members,
        "max_hops": room.max_hops,
        "max_turns": room.max_turns,
        "stopped_through_seq": room.stopped_through_seq,
        "created_at": room.created_at,
        "message_count": counts.0,
        "handoff_count": counts.1,
        "active_handoff_count": counts.2,
        "last_message": last_message,
    })
}

fn load_room_summary_json(
    home: &BotHome,
    db: &StateDb,
    room: &RoomState,
    active_token: Option<&str>,
) -> Value {
    let counts = db.room_summary_counts(&room.id).unwrap_or((0, 0, 0));
    let newest = db.recent_room_messages(&room.id, 1).unwrap_or_default();
    let last = build_last_messages_json(home, newest, active_token).remove(&room.id);
    build_room_summary_json(room, counts, last)
}

fn build_session_enriched_json(
    session: &BotSessionRecord,
    stats: (u64, u64),
    listeners: &BTreeMap<String, ChannelListenerSnapshot>,
    rooms_by_id: &BTreeMap<String, Value>,
) -> Value {
    let listener = session
        .channel_name
        .as_deref()
        .and_then(|n| listeners.get(n))
        .cloned();
    let room = session
        .room_id
        .as_deref()
        .and_then(|id| rooms_by_id.get(id))
        .cloned();
    let scrubbed_ws = session.workspace.as_deref().map(redact_workspace_display);
    json!({
        "id": session.id,
        "title": session.title,
        "kind": session.kind.as_str(),
        "status": session.status.as_str(),
        "bot_slug": session.bot_slug,
        "room_id": session.room_id,
        "channel_name": session.channel_name,
        "external_thread_id": session.external_thread_id,
        "mode": session.mode,
        "thinking": session.thinking.map(|t| t.as_str()),
        "workspace": scrubbed_ws,
        "last_task_id": session.last_task_id,
        "created_at": session.created_at,
        "updated_at": session.updated_at,
        "task_count": stats.0,
        "pending_confirm_count": stats.1,
        "listener": listener,
        "room": room,
    })
}

/// The short forms of all rooms with their ids, newest room first.
fn load_room_summaries(
    home: &BotHome,
    db: &StateDb,
    active_token: Option<&str>,
) -> Vec<(String, Value)> {
    let rooms = db.list_rooms().unwrap_or_default();
    let counts_map = db.room_summary_counts_all().unwrap_or_default();
    let newest = db.newest_room_messages().unwrap_or_default();
    let mut last_messages = build_last_messages_json(home, newest, active_token);
    rooms
        .iter()
        .map(|r| {
            let counts = counts_map.get(&r.id).copied().unwrap_or((0, 0, 0));
            let last = last_messages.remove(&r.id);
            (r.id.clone(), build_room_summary_json(r, counts, last))
        })
        .collect()
}

/// The bots of a channel that cannot answer strangers, with the reasons. The page shows them,
/// blocks nothing.
fn channel_problems_json(
    home: &BotHome,
    ui_state: &UiServerState,
    ch: &crate::ChannelConfig,
) -> Value {
    json!(make_orch(home, ui_state).channel_problems(ch))
}

fn build_channels_list_json_with_db(
    home: &BotHome,
    db: &StateDb,
    ui_state: &UiServerState,
) -> Vec<Value> {
    let orch = make_orch(home, ui_state);
    let listeners = ui_state.all_listener_snapshots();
    let channels = db.list_channels(None).unwrap_or_default();
    let cursors = db.list_channel_cursors().unwrap_or_default();
    let events_by_channel = db.list_recent_channel_events_all(10).unwrap_or_default();
    let audits = db
        .list_audit_events_by_category("channel", None, 40)
        .unwrap_or_default();
    channels
        .into_iter()
        .map(|ch| {
            let env_status = channel_env_status(&ch);
            let cursor = cursors.get(&ch.name).cloned();
            let recent_events: Vec<Value> = events_by_channel
                .get(&ch.name)
                .map(|evs| {
                    evs.iter()
                        .map(|(event_id, created_at)| {
                            json!({ "event_id": event_id, "created_at": created_at })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let recent_audit: Vec<Value> = audits
                .iter()
                .filter(|ev| {
                    ev.detail.get("channel").and_then(Value::as_str) == Some(ch.name.as_str())
                })
                .take(10)
                .cloned()
                .map(|ev| json!(ev))
                .collect();
            let listener = listeners.get(&ch.name).cloned();
            json!({
                "problems": orch.channel_problems(&ch),
                "channel": ch,
                "env_status": env_status,
                "cursor": cursor,
                "recent_events": recent_events,
                "recent_audit": recent_audit,
                "listener": listener,
            })
        })
        .collect()
}

fn build_channels_list_json(home: &BotHome, ui_state: &UiServerState) -> Vec<Value> {
    let Ok(db) = home.open_db() else {
        return Vec::new();
    };
    build_channels_list_json_with_db(home, &db, ui_state)
}

fn build_sessions_list_json_with_db(
    db: &StateDb,
    ui_state: &UiServerState,
    bot_slug: Option<&str>,
    kind: Option<SessionKind>,
    include_archived: bool,
    rooms_by_id: &BTreeMap<String, Value>,
) -> Vec<Value> {
    let listeners = ui_state.all_listener_snapshots();
    let sessions = db
        .list_sessions(bot_slug, kind, include_archived)
        .unwrap_or_default();
    let stats_map = db.session_task_stats_all().unwrap_or_default();
    sessions
        .iter()
        .map(|s| {
            let stats = stats_map.get(&s.id).copied().unwrap_or((0, 0));
            build_session_enriched_json(s, stats, &listeners, rooms_by_id)
        })
        .collect()
}

fn build_sessions_list_json(
    home: &BotHome,
    ui_state: &UiServerState,
    bot_slug: Option<&str>,
    kind: Option<SessionKind>,
    include_archived: bool,
) -> Vec<Value> {
    let Ok(db) = home.open_db() else {
        return Vec::new();
    };
    let rooms_by_id = load_room_summaries(home, &db, ui_state.active_token_scrub.as_deref())
        .into_iter()
        .collect();
    build_sessions_list_json_with_db(
        &db,
        ui_state,
        bot_slug,
        kind,
        include_archived,
        &rooms_by_id,
    )
}

fn build_orch_payload_with_db(
    home: &BotHome,
    db: &StateDb,
    ui_state: &UiServerState,
    orch: &OrchStatus,
    backends: &[BackendDescriptor],
) -> Value {
    let summaries = load_room_summaries(home, db, ui_state.active_token_scrub.as_deref());
    let rooms: Vec<Value> = summaries.iter().map(|(_, room)| room.clone()).collect();
    let rooms_by_id = summaries.into_iter().collect();
    let sessions = build_sessions_list_json_with_db(db, ui_state, None, None, false, &rooms_by_id);
    let channels = build_channels_list_json_with_db(home, db, ui_state);
    json!({
        "orch": orch,
        "backends": backends,
        "sessions": sessions,
        "channels": channels,
        "rooms": rooms,
        "team": team::live_block(home, db),
        "ingress_paths": ui_ingress_paths(),
    })
}

/// The status for the page. Paired devices read it too, and a full path names the account of
/// the owner on this computer.
fn ui_orch_status(home: &BotHome, tmux: bool, bots: usize, rooms: usize) -> OrchStatus {
    let status = orch_status_with_counts(home, None, tmux, bots, rooms);
    OrchStatus {
        home: redact_workspace_display(&status.home),
        ..status
    }
}

fn build_orch_payload(home: &BotHome, ui_state: &UiServerState) -> Value {
    let bot_count = home.list_bots().map_or(0, |b| b.len());
    let tmux_available = probe_tmux();
    let backends = list_backends_for_tmux(tmux_available);
    let Ok(db) = home.open_db() else {
        let orch = ui_orch_status(home, tmux_available, bot_count, 0);
        return json!({
            "orch": orch,
            "backends": backends,
            "sessions": Vec::<Value>::new(),
            "channels": Vec::<Value>::new(),
            "rooms": Vec::<Value>::new(),
            "ingress_paths": ui_ingress_paths(),
        });
    };
    let room_count = db.count_rooms().unwrap_or(0) as usize;
    let orch = ui_orch_status(home, tmux_available, bot_count, room_count);
    build_orch_payload_with_db(home, &db, ui_state, &orch, &backends)
}

fn handle_ui_orch(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let payload = build_orch_payload(home, ui_state);
    write_ui_json_scrub(stream, 200, "OK", &payload, &[], Some(server_token))
}

/// Where a new bot works when nobody chose a folder: where the other bots work, or else in a
/// folder of its own next to the JeoBts folder.
fn default_bot_workspace(
    home: &BotHome,
    ui_state: &UiServerState,
    slug: &str,
) -> std::io::Result<PathBuf> {
    let existing_ws = ui_state
        .active_bot
        .as_deref()
        .and_then(|s| home.load_bot(s).ok())
        .or_else(|| home.list_bots().ok().and_then(|l| l.into_iter().next()))
        .map(|b| PathBuf::from(b.workspace))
        .filter(|p| p.exists() && !p.starts_with(&home.root));
    if let Some(ws) = existing_ws {
        return Ok(ws);
    }
    let sibling_name = format!(
        "{}-workspaces",
        home.root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("jeo-bot")
    );
    let default_ws = home
        .root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(sibling_name)
        .join(slug);
    std::fs::create_dir_all(&default_ws)?;
    Ok(default_ws)
}

fn handle_ui_bot_create(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let name_raw = parsed.get("name").and_then(Value::as_str).unwrap_or("");
    let name = sanitize_and_redact_text(name_raw, Some(server_token))
        .trim()
        .to_string();
    if name.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "bot_name_cannot_be_empty" }),
            &[],
            Some(server_token),
        );
    }
    let slug = match parsed.get("slug") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else if contains_active_token(t, server_token) || validate_bot_slug(t).is_err() {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_bot_slug", "field": "slug", "reason": "invalid" }),
                    &[],
                    Some(server_token),
                );
            } else {
                Some(t.to_string())
            }
        }
        Some(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_bot_slug", "field": "slug", "reason": "invalid" }),
                &[],
                Some(server_token),
            );
        }
    };
    let access_mode = match parsed.get("access_mode").and_then(Value::as_str) {
        None => AccessMode::Readonly,
        Some(raw) => match AccessMode::from_str(raw) {
            Ok(AccessMode::Full) => {
                return write_ui_json_scrub(
                    stream,
                    403,
                    "Forbidden",
                    &json!({ "error": "creating a full-access bot over HTTP is forbidden; use CLI (jbs create --access full)" }),
                    &[],
                    Some(server_token),
                );
            }
            Ok(m) => m,
            Err(_) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid access_mode (expected: readonly, worktree-write)" }),
                    &[],
                    Some(server_token),
                );
            }
        },
    };
    let description = parsed
        .get("description")
        .and_then(Value::as_str)
        .map(|s| {
            sanitize_and_redact_text(s, Some(server_token))
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty());
    let provider = match parse_optional_opt_string_field(&parsed, "provider", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let model = match parse_optional_opt_string_field(&parsed, "model", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let thinking = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(Some(lvl)) => lvl,
        Ok(None) => None,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
                Some(server_token),
            );
        }
    };
    let raw_workspace = match parse_optional_opt_string_field(&parsed, "workspace", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let typed_workspace = match raw_workspace {
        Some(ref ws_str) => {
            let forbidden = home.forbidden_roots();
            let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
            let folder = bot_folders::typed_folder(ws_str);
            match validate_coding_workspace_path(Path::new(&folder), &forbidden_refs) {
                Ok(p) => Some(p),
                Err(e) => {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": sanitize_agent_text(&e.to_string()) }),
                        &[],
                        Some(server_token),
                    );
                }
            }
        }
        None => None,
    };

    // Says the same as the first character text of `starter_soul`.
    let soul = (parsed.get("lang").and_then(Value::as_str) == Some("ko")).then(|| {
        format!("# {name}\n당신은 친절하고 꼼꼼한 비서입니다. 짧고 정확하게 답하고, 비밀 정보를 지키세요.\n")
    });
    let orch = make_orch(home, ui_state);
    let result = orch.with_free_slug(&name, slug.as_deref(), |slug| {
        let workspace = match &typed_workspace {
            Some(path) => path.clone(),
            None => default_bot_workspace(home, ui_state, slug)?,
        };
        orch.create_bot(CreateBotParams {
            name: name.clone(),
            slug: Some(slug.to_string()),
            description: description.clone(),
            access_mode,
            workspace,
            model: model.clone(),
            provider: provider.clone(),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking,
            template_id: None,
            soul: soul.clone(),
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
    });
    let created = match result {
        Ok(b) => b,
        Err(err) => {
            let taken = matches!(err, BotsError::Store(StoreError::BotExists(_)));
            let (status, reason, msg) = map_bots_error(err);
            let payload = match taken {
                true => json!({ "error": msg, "field": "slug", "reason": "taken" }),
                false => json!({ "error": msg }),
            };
            return write_ui_json_scrub(stream, status, reason, &payload, &[], Some(server_token));
        }
    };
    ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
    let profiles = ui_state
        .bot_profiles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let resets = ui_state
        .bot_reset_after
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let router_cfg = home.load_router_config().ok().flatten();
    let memory_counts = home
        .open_db()
        .ok()
        .and_then(|db| db.count_memories_by_bot().ok())
        .unwrap_or_default();
    let mem_recall = memory_counts.get(&created.slug).copied().unwrap_or(0);
    let bot_summary = build_bot_summary(
        home,
        &created,
        router_cfg.as_ref(),
        mem_recall,
        &profiles,
        &resets,
    );
    let all_bots = orch.list_bots().unwrap_or_default();
    let bots = build_bots_list_json_with_context(
        home,
        ui_state,
        &all_bots,
        router_cfg.as_ref(),
        &memory_counts,
    );
    write_ui_json_scrub(
        stream,
        201,
        "Created",
        &json!({ "bot": bot_summary, "bots": bots }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_bot_pause(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    slug: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if validate_bot_slug(slug).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_bot_slug" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let Some(paused) = parsed.get("paused").and_then(Value::as_bool) else {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "missing_paused_boolean" }),
            &[],
            Some(server_token),
        );
    };
    let orch = make_orch(home, ui_state);
    let updated = match orch.edit_bot(
        slug,
        EditBotParams {
            paused: Some(paused),
            ..Default::default()
        },
    ) {
        Ok(b) => b,
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
    let profiles = ui_state
        .bot_profiles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let resets = ui_state
        .bot_reset_after
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let router_cfg = home.load_router_config().ok().flatten();
    let memory_counts = home
        .open_db()
        .ok()
        .and_then(|db| db.count_memories_by_bot().ok())
        .unwrap_or_default();
    let mem_recall = memory_counts.get(&updated.slug).copied().unwrap_or(0);
    let bot_summary = build_bot_summary(
        home,
        &updated,
        router_cfg.as_ref(),
        mem_recall,
        &profiles,
        &resets,
    );
    let all_bots = orch.list_bots().unwrap_or_default();
    let bots = build_bots_list_json_with_context(
        home,
        ui_state,
        &all_bots,
        router_cfg.as_ref(),
        &memory_counts,
    );
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({ "bot": bot_summary, "bots": bots }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_bot_remove(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    slug: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if validate_bot_slug(slug).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_bot_slug" }),
            &[],
            Some(server_token),
        );
    }
    if home.load_bot(slug).is_err() {
        return write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": format!("bot not found: {slug}") }),
            &[],
            Some(server_token),
        );
    }
    let (ch_refs, sess_count) = match home.open_db() {
        Ok(db) => (
            db.list_channels_for_bot(slug).unwrap_or_default(),
            db.count_sessions_for_bot(slug).unwrap_or(0),
        ),
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                500,
                "Internal Server Error",
                &json!({ "error": e.to_string() }),
                &[],
                Some(server_token),
            );
        }
    };
    if !ch_refs.is_empty() {
        return write_ui_json_scrub(
            stream,
            409,
            "Conflict",
            &json!({
                "error": format!(
                    "cannot remove bot '{slug}': still referenced by channel(s): {}",
                    ch_refs.join(", ")
                )
            }),
            &[],
            Some(server_token),
        );
    }
    if sess_count > 0 {
        return write_ui_json_scrub(
            stream,
            409,
            "Conflict",
            &json!({
                "error": format!(
                    "cannot remove bot '{slug}': still referenced by {sess_count} session(s)"
                )
            }),
            &[],
            Some(server_token),
        );
    }
    let orch = make_orch(home, ui_state);
    if let Err(err) = orch.remove_bot(slug) {
        let (status, reason, msg) = map_bots_error(err);
        return write_ui_json_scrub(
            stream,
            status,
            reason,
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        );
    }
    ui_state.bot_state_version.fetch_add(1, Ordering::SeqCst);
    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
    let bots = build_bots_list_json(home, ui_state);
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({ "ok": true, "removed": slug, "bots": bots }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_sessions_list(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let bot = query
        .get("bot")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty());
    if let Some(slug) = bot {
        if validate_bot_slug(slug).is_err() {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_bot_slug" }),
                &[],
                Some(server_token),
            );
        }
    }
    let kind = match query.get("kind").filter(|s| !s.trim().is_empty()) {
        None => None,
        Some(raw) => match SessionKind::from_str(raw) {
            Ok(k) => Some(k),
            Err(msg) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": msg }),
                    &[],
                    Some(server_token),
                );
            }
        },
    };
    let include_archived = query
        .get("include_archived")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
    let sessions = build_sessions_list_json(home, ui_state, bot, kind, include_archived);
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({ "sessions": sessions }),
        &[],
        Some(server_token),
    )
}

fn load_enriched_session_json(
    home: &BotHome,
    ui_state: &UiServerState,
    session: &BotSessionRecord,
) -> Value {
    let listeners = ui_state.all_listener_snapshots();
    let (stats, rooms_by_id) = match home.open_db() {
        Ok(db) => {
            let stats = db.session_task_stats(&session.id).unwrap_or((0, 0));
            let mut map = BTreeMap::new();
            if let Some(ref rid) = session.room_id {
                if let Ok(room) = db.get_room(rid) {
                    let token = ui_state.active_token_scrub.as_deref();
                    map.insert(rid.clone(), load_room_summary_json(home, &db, &room, token));
                }
            }
            (stats, map)
        }
        Err(_) => ((0, 0), BTreeMap::new()),
    };
    build_session_enriched_json(session, stats, &listeners, &rooms_by_id)
}

fn handle_ui_sessions_create(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let title_raw = parsed.get("title").and_then(Value::as_str).unwrap_or("");
    let title = sanitize_and_redact_text(title_raw, Some(server_token))
        .trim()
        .to_string();
    let kind_raw = parsed
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("direct");
    let kind = match SessionKind::from_str(kind_raw) {
        Ok(k) => k,
        Err(msg) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let bot_slug = parsed
        .get("bot_slug")
        .or_else(|| parsed.get("bot"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            if kind == SessionKind::Room {
                let rid = parsed
                    .get("room_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())?;
                let db = home.open_db().ok()?;
                let room = db.get_room(rid).ok()?;
                room.members.into_iter().next()
            } else {
                None
            }
        })
        .or_else(|| ui_state.active_bot.clone())
        .unwrap_or_default();
    if bot_slug.is_empty()
        || contains_active_token(&bot_slug, server_token)
        || validate_bot_slug(&bot_slug).is_err()
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_or_missing_bot_slug" }),
            &[],
            Some(server_token),
        );
    }
    let bot_cfg = match home.load_bot(&bot_slug) {
        Ok(b) => b,
        Err(_) => {
            return write_ui_json_scrub(
                stream,
                404,
                "Not Found",
                &json!({ "error": format!("bot not found: {bot_slug}") }),
                &[],
                Some(server_token),
            );
        }
    };
    let workspace = match parse_optional_opt_string_field(&parsed, "workspace", server_token) {
        Ok(v) => v.flatten().as_deref().map(bot_folders::typed_folder),
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let req_full = parsed
        .get("access_mode")
        .and_then(Value::as_str)
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("full"));
    if workspace.is_some() && (req_full || bot_cfg.access_mode == AccessMode::Full) {
        return write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "setting workspace on a full-access bot session over HTTP is forbidden" }),
            &[],
            Some(server_token),
        );
    }
    let mut room_id = match parse_optional_opt_string_field(&parsed, "room_id", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let channel_name = match parse_optional_opt_string_field(&parsed, "channel_name", server_token)
    {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let external_thread_id =
        match parse_optional_opt_string_field(&parsed, "external_thread_id", server_token) {
            Ok(Some(v)) => v,
            Ok(None) => None,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let mode = match parse_optional_opt_string_field(&parsed, "mode", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let thinking = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(Some(lvl)) => lvl,
        Ok(None) => None,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = make_orch(home, ui_state);
    if kind == SessionKind::Room && room_id.is_none() {
        let members = match parse_optional_string_list_field(&parsed, "members", server_token) {
            Ok(Some(m)) => m,
            Ok(None) => Vec::new(),
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
        if !members.is_empty() {
            let room_name = parsed
                .get("room_name")
                .and_then(Value::as_str)
                .map(|s| {
                    sanitize_and_redact_text(s, Some(server_token))
                        .trim()
                        .to_string()
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| title.clone());
            let max_hops = parsed
                .get("max_hops")
                .and_then(Value::as_u64)
                .map_or(4, |v| v as u32);
            let max_turns = parsed
                .get("max_turns")
                .and_then(Value::as_u64)
                .map_or(12, |v| v as u32);
            match orch.room_create(&room_name, &members, max_hops, max_turns) {
                Ok(room) => room_id = Some(room.id),
                Err(err) => {
                    let (status, reason, msg) = map_bots_error(err);
                    return write_ui_json_scrub(
                        stream,
                        status,
                        reason,
                        &json!({ "error": msg }),
                        &[],
                        Some(server_token),
                    );
                }
            }
        }
    }
    let created = match orch.session_create(CreateSessionParams {
        title,
        kind,
        bot_slug,
        room_id,
        channel_name,
        external_thread_id,
        mode,
        thinking,
        workspace,
    }) {
        Ok(s) => s,
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
    let sess_json = load_enriched_session_json(home, ui_state, &created);
    write_ui_json_scrub(
        stream,
        201,
        "Created",
        &json!({ "session": sess_json }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_sessions_update(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    id: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(id) || contains_active_token(id, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_session_id" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let existing = match orch.session_get(id) {
        Ok(Some(s)) => s,
        Ok(None) => {
            return write_ui_json_scrub(
                stream,
                404,
                "Not Found",
                &json!({ "error": "session_not_found" }),
                &[],
                Some(server_token),
            );
        }
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let title = parsed.get("title").and_then(Value::as_str).map(|s| {
        sanitize_and_redact_text(s, Some(server_token))
            .trim()
            .to_string()
    });
    let status = match parsed.get("status").and_then(Value::as_str) {
        None => None,
        Some(raw) => match SessionStatus::from_str(raw) {
            Ok(st) => Some(st),
            Err(msg) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": msg }),
                    &[],
                    Some(server_token),
                );
            }
        },
    };
    let bot_slug = match parse_optional_opt_string_field(&parsed, "bot_slug", server_token) {
        Ok(Some(Some(s))) => Some(s),
        Ok(_) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let room_id = match parse_optional_opt_string_field(&parsed, "room_id", server_token) {
        Ok(v) => v,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let channel_name = match parse_optional_opt_string_field(&parsed, "channel_name", server_token)
    {
        Ok(v) => v,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let external_thread_id =
        match parse_optional_opt_string_field(&parsed, "external_thread_id", server_token) {
            Ok(v) => v,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let mode = match parse_optional_opt_string_field(&parsed, "mode", server_token) {
        Ok(v) => v,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let thinking = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(v) => v,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
                Some(server_token),
            );
        }
    };
    let workspace = match parse_optional_opt_string_field(&parsed, "workspace", server_token) {
        Ok(v) => v.map(|ws| ws.as_deref().map(bot_folders::typed_folder)),
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    // Coding runs default to the stored workspace, so moving a session must not carry one onto a
    // full-access bot either.
    let target_bot = bot_slug.as_deref().unwrap_or(&existing.bot_slug);
    let brings_workspace = match &workspace {
        Some(ws) => ws.is_some(),
        None => existing.workspace.is_some() && target_bot != existing.bot_slug,
    };
    if brings_workspace
        && home
            .load_bot(target_bot)
            .is_ok_and(|b| b.access_mode == AccessMode::Full)
    {
        return write_ui_json_scrub(
            stream,
            403,
            "Forbidden",
            &json!({ "error": "setting workspace on a full-access bot session over HTTP is forbidden" }),
            &[],
            Some(server_token),
        );
    }
    let updated = match orch.session_update(
        id,
        UpdateSessionParams {
            title,
            status,
            bot_slug,
            room_id,
            channel_name,
            external_thread_id,
            mode,
            thinking,
            workspace,
        },
    ) {
        Ok(s) => s,
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
    let sess_json = load_enriched_session_json(home, ui_state, &updated);
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({ "session": sess_json }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_sessions_delete(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(id) || contains_active_token(id, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_session_id" }),
            &[],
            Some(server_token),
        );
    }
    let orch = make_orch(home, ui_state);
    match orch.session_delete(id) {
        Ok(true) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "id": id }),
                &[],
                Some(server_token),
            )
        }
        Ok(false) => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": "session_not_found" }),
            &[],
            Some(server_token),
        ),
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

#[allow(clippy::too_many_arguments)]
/// The same answer from every route that would start work in a session.
fn write_session_not_active(
    stream: &UiStream,
    status: SessionStatus,
    server_token: &str,
) -> Result<(), std::io::Error> {
    write_ui_json_scrub(
        stream,
        409,
        "Conflict",
        &json!({
            "error": format!("session is {status}; restore to 'active' before dispatching")
        }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_sessions_dispatch(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    pool: &Arc<ChannelWorkerPool>,
    id: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(id) || contains_active_token(id, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_session_id" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let session = match orch.session_get(id) {
        Ok(Some(s)) => s,
        Ok(None) => {
            return write_ui_json_scrub(
                stream,
                404,
                "Not Found",
                &json!({ "error": "session_not_found" }),
                &[],
                Some(server_token),
            );
        }
        Err(err) => {
            let (status, reason, msg) = map_bots_error(err);
            return write_ui_json_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    if !can_dispatch_in_session(session.status) {
        return write_session_not_active(stream, session.status, server_token);
    }
    let req_dry_run = parsed
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective_dry_run = ui_state.dry_run || req_dry_run;
    let prompt_raw = parsed
        .get("prompt")
        .or_else(|| parsed.get("message"))
        .or_else(|| parsed.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let prompt = sanitize_and_redact_text(prompt_raw, Some(server_token))
        .trim()
        .to_string();
    let thinking = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(Some(lvl)) => lvl.or(session.thinking),
        Ok(None) => session.thinking,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
                Some(server_token),
            );
        }
    };
    match session.kind {
        SessionKind::Direct => {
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
            let require_confirm = parsed
                .get("require_confirm")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let title = parsed
                .get("title")
                .and_then(Value::as_str)
                .map(|s| {
                    sanitize_and_redact_text(s, Some(server_token))
                        .trim()
                        .to_string()
                })
                .filter(|s| !s.is_empty());
            let explicit_mode = match resolve_session_mode(&parsed, &session) {
                Ok(m) => m,
                Err(msg) => {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": msg }),
                        &[],
                        Some(server_token),
                    );
                }
            };
            let parent_task_id = session.last_task_id.filter(|pid| {
                home.open_db()
                    .ok()
                    .and_then(|db| db.get_task(*pid).ok().flatten())
                    .is_some_and(|t| t.bot_slug == session.bot_slug)
            });
            let ask = AskOptions {
                dry_run: effective_dry_run,
                thinking,
                confirm_owner: false,
                http_origin: true,
                origin: RequestOrigin::OwnerWebUi,
                ..Default::default()
            };
            let submit_opts = SubmitTaskOptions {
                ask,
                mode: explicit_mode,
                title,
                parent_task_id,
                session_id: Some(session.id.clone()),
                require_confirm,
                http_origin: true,
            };
            let chat = ChatSubmission {
                bot_slug: session.bot_slug.clone(),
                prompt,
                opts: submit_opts,
                origin: DelegationOrigin::Web,
                auto_parent: true,
            };
            match orch.submit_chat_or_team(ui_state.executor.as_deref(), chat) {
                Ok(outcome) => {
                    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
                    let updated_sess = orch
                        .session_get(&session.id)
                        .ok()
                        .flatten()
                        .unwrap_or(session);
                    let sess_json = load_enriched_session_json(home, ui_state, &updated_sess);
                    let (status, reason, mut payload) = team::chat_outcome_json(home, &outcome);
                    payload.insert("kind".to_string(), json!("direct"));
                    payload.insert("session".to_string(), sess_json);
                    write_ui_json_scrub(
                        stream,
                        status,
                        reason,
                        &Value::Object(payload),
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
        SessionKind::Room => {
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
            let Some(room_id) = session.room_id.clone() else {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "room session has no bound room_id" }),
                    &[],
                    Some(server_token),
                );
            };
            let sender = parsed
                .get("sender")
                .and_then(Value::as_str)
                .map(|s| {
                    sanitize_and_redact_text(s, Some(server_token))
                        .trim()
                        .to_string()
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "human".to_string());
            if let Err(e) = home.open_db().and_then(|db| db.get_room(&room_id)) {
                let (status, reason, msg) = map_bots_error(BotsError::Store(e));
                return write_ui_json_scrub(
                    stream,
                    status,
                    reason,
                    &json!({ "error": msg }),
                    &[],
                    Some(server_token),
                );
            }
            let calls = called_in_room(home, &room_id, &sender, &prompt);
            let bg_orch = make_orch(home, ui_state);
            let room_bg = room_id.clone();
            let orch_ver = Arc::clone(&ui_state.orch_state_version);
            let ask_opts = match session_ask_options(
                &parsed,
                &session,
                effective_dry_run,
                thinking,
                RequestOrigin::OwnerWebUi,
            ) {
                Ok(o) => o,
                Err(msg) => {
                    return write_ui_json_scrub(
                        stream,
                        400,
                        "Bad Request",
                        &json!({ "error": msg }),
                        &[],
                        Some(server_token),
                    );
                }
            };
            if pool
                .try_submit(
                    Some(crate::room_pool_key(&room_id)),
                    Box::new(move || {
                        if let Err(e) = bg_orch.room_post(&room_bg, &sender, &prompt, &ask_opts) {
                            bg_orch.record_room_post_failure(&room_bg, &e);
                        }
                        orch_ver.fetch_add(1, Ordering::SeqCst);
                    }),
                )
                .is_err()
            {
                return write_ui_json_scrub(
                    stream,
                    503,
                    "Service Unavailable",
                    &json!({ "error": "room_worker_queue_full" }),
                    &[],
                    Some(server_token),
                );
            }
            let sess_json = load_enriched_session_json(home, ui_state, &session);
            write_ui_json_scrub(
                stream,
                202,
                "Accepted",
                &json!({
                    "kind": "room",
                    "session": sess_json,
                    "room_id": room_id,
                    "queued": true,
                    "called": calls.called,
                    "shared": calls.shared,
                }),
                &[],
                Some(server_token),
            )
        }
        SessionKind::Discord | SessionKind::Slack => {
            let Some(ch_name) = session.channel_name.clone() else {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "channel session has no bound channel_name" }),
                    &[],
                    Some(server_token),
                );
            };
            let action = parsed
                .get("action")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "send".to_string());
            let sess_json = load_enriched_session_json(home, ui_state, &session);
            match action.as_str() {
                "send" => {
                    if prompt.is_empty() {
                        return write_ui_json_scrub(
                            stream,
                            400,
                            "Bad Request",
                            &json!({ "error": "message_cannot_be_empty" }),
                            &[],
                            Some(server_token),
                        );
                    }
                    match orch.channel_send(
                        &ch_name,
                        &prompt,
                        session.external_thread_id.as_deref(),
                        effective_dry_run,
                    ) {
                        Ok(result) => {
                            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
                            write_ui_json_scrub(
                                stream,
                                200,
                                "OK",
                                &json!({
                                    "ok": true,
                                    "kind": session.kind.as_str(),
                                    "session": sess_json,
                                    "result": result,
                                }),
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
                "ask_and_send" => {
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
                    let ch_cfg = match home.open_db().and_then(|db| db.get_channel(&ch_name)) {
                        Ok(c) => c,
                        Err(e) => {
                            let (status, reason, msg) = map_bots_error(BotsError::Store(e));
                            return write_ui_json_scrub(
                                stream,
                                status,
                                reason,
                                &json!({ "error": msg }),
                                &[],
                                Some(server_token),
                            );
                        }
                    };
                    let ask_opts = match session_ask_options(
                        &parsed,
                        &session,
                        effective_dry_run,
                        thinking,
                        RequestOrigin::OwnerWebUi,
                    ) {
                        Ok(o) => o,
                        Err(msg) => {
                            return write_ui_json_scrub(
                                stream,
                                400,
                                "Bad Request",
                                &json!({ "error": msg }),
                                &[],
                                Some(server_token),
                            );
                        }
                    };
                    let reply = match dispatch_owner_channel_prompt(
                        &orch, &ch_cfg, "ui", &prompt, &ask_opts,
                    ) {
                        Ok(r) => r,
                        Err(err) => {
                            let (status, reason, msg) = map_bots_error(err);
                            return write_ui_json_scrub(
                                stream,
                                status,
                                reason,
                                &json!({ "error": msg }),
                                &[],
                                Some(server_token),
                            );
                        }
                    };
                    let send_result = if !reply.trim().is_empty() {
                        match orch.channel_send(
                            &ch_name,
                            &reply,
                            session.external_thread_id.as_deref(),
                            effective_dry_run,
                        ) {
                            Ok(res) => Some(res),
                            Err(err) => {
                                let (status, reason, msg) = map_bots_error(err);
                                return write_ui_json_scrub(
                                    stream,
                                    status,
                                    reason,
                                    &json!({ "error": msg }),
                                    &[],
                                    Some(server_token),
                                );
                            }
                        }
                    } else {
                        None
                    };
                    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
                    write_ui_json_scrub(
                        stream,
                        200,
                        "OK",
                        &json!({
                            "ok": true,
                            "kind": session.kind.as_str(),
                            "session": sess_json,
                            "reply": reply,
                            "send_result": send_result,
                        }),
                        &[],
                        Some(server_token),
                    )
                }
                "poll_once" => {
                    let ask_opts = match session_ask_options(
                        &parsed,
                        &session,
                        effective_dry_run,
                        thinking,
                        RequestOrigin::Channel,
                    ) {
                        Ok(o) => o,
                        Err(msg) => {
                            return write_ui_json_scrub(
                                stream,
                                400,
                                "Bad Request",
                                &json!({ "error": msg }),
                                &[],
                                Some(server_token),
                            );
                        }
                    };
                    let opts = ChannelListenOptions {
                        once: true,
                        interval_secs: CHANNEL_POLL_MIN_INTERVAL_SECS,
                        max_polls: Some(1),
                        dry_run: effective_dry_run,
                        ask_opts,
                    };
                    match orch.channel_listen_with_stop(
                        &ch_name,
                        opts,
                        Arc::new(AtomicBool::new(false)),
                        |_, _| {},
                    ) {
                        Ok(report) => {
                            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
                            write_ui_json_scrub(
                                stream,
                                200,
                                "OK",
                                &json!({
                                    "ok": true,
                                    "kind": session.kind.as_str(),
                                    "session": sess_json,
                                    "report": report,
                                }),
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
                _ => write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid action (expected: send, ask_and_send, poll_once)" }),
                    &[],
                    Some(server_token),
                ),
            }
        }
    }
}

fn handle_ui_channels_list(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let channels = build_channels_list_json(home, ui_state);
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({ "channels": channels, "ingress_paths": ui_ingress_paths() }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_channels_create(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let name = match parsed.get("name").and_then(Value::as_str).map(str::trim) {
        Some(s) if !s.is_empty() => {
            if contains_active_token(s, server_token) {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "active_ui_token_not_allowed" }),
                    &[],
                    Some(server_token),
                );
            }
            s.to_string()
        }
        _ => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "missing_channel_name" }),
                &[],
                Some(server_token),
            );
        }
    };
    if let Err(e) = validate_channel_name(&name) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": e.to_string() }),
            &[],
            Some(server_token),
        );
    }
    let kind_raw = parsed.get("kind").and_then(Value::as_str).unwrap_or("");
    let kind = match ChannelKind::from_str(kind_raw) {
        Ok(k) => k,
        Err(_) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid channel kind (expected: discord, slack)" }),
                &[],
                Some(server_token),
            );
        }
    };
    let bot_slug = parsed
        .get("bot_slug")
        .or_else(|| parsed.get("bot"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if bot_slug.is_empty()
        || contains_active_token(&bot_slug, server_token)
        || validate_bot_slug(&bot_slug).is_err()
    {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_or_missing_bot_slug" }),
            &[],
            Some(server_token),
        );
    }
    let room_id = match parse_optional_opt_string_field(&parsed, "room_id", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let webhook_env = match parse_optional_opt_string_field(&parsed, "webhook_env", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let token_env = match parse_optional_opt_string_field(&parsed, "token_env", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let signing_secret_env =
        match parse_optional_opt_string_field(&parsed, "signing_secret_env", server_token) {
            Ok(Some(v)) => v,
            Ok(None) => None,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let public_key_env =
        match parse_optional_opt_string_field(&parsed, "public_key_env", server_token) {
            Ok(Some(v)) => v,
            Ok(None) => None,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    // Validate env-var names up front; `validate_env_var_name` never echoes raw rejected secrets.
    for (field, val) in [
        ("webhook_env", webhook_env.as_deref()),
        ("token_env", token_env.as_deref()),
        ("signing_secret_env", signing_secret_env.as_deref()),
        ("public_key_env", public_key_env.as_deref()),
    ] {
        if let Some(v) = val {
            if let Err(e) = validate_env_var_name(field, v) {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e.to_string() }),
                    &[],
                    Some(server_token),
                );
            }
        }
    }
    let channel_id = match parse_optional_opt_string_field(&parsed, "channel_id", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let allowed_channels =
        match parse_optional_string_list_field(&parsed, "allowed_channels", server_token) {
            Ok(Some(v)) => v,
            Ok(None) => Vec::new(),
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let allowed_users =
        match parse_optional_string_list_field(&parsed, "allowed_users", server_token) {
            Ok(Some(v)) => v,
            Ok(None) => Vec::new(),
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let require_mention = parsed
        .get("require_mention")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let orch = make_orch(home, ui_state);
    match orch.channel_add(AddChannelParams {
        name,
        kind,
        bot_slug,
        room_id,
        webhook_env,
        token_env,
        signing_secret_env,
        public_key_env,
        channel_id,
        allowed_channels,
        allowed_users,
        require_mention,
    }) {
        Ok(summary) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                201,
                "Created",
                &json!({
                    "problems": channel_problems_json(home, ui_state, &summary.channel),
                    "channel": summary,
                }),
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

fn handle_ui_channels_update(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    name: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if contains_active_token(name, server_token) || validate_channel_name(name).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_channel_name" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let bot_slug = match parse_optional_opt_string_field(&parsed, "bot_slug", server_token) {
        Ok(Some(Some(s))) => Some(s),
        Ok(_) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let room_id = match parse_optional_opt_string_field(&parsed, "room_id", server_token) {
        Ok(v) => v,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let webhook_env = match parse_optional_opt_string_field(&parsed, "webhook_env", server_token) {
        Ok(v) => v,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let token_env = match parse_optional_opt_string_field(&parsed, "token_env", server_token) {
        Ok(v) => v,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let signing_secret_env =
        match parse_optional_opt_string_field(&parsed, "signing_secret_env", server_token) {
            Ok(v) => v,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let public_key_env =
        match parse_optional_opt_string_field(&parsed, "public_key_env", server_token) {
            Ok(v) => v,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    for (field, val) in [
        (
            "webhook_env",
            webhook_env.as_ref().and_then(|o| o.as_deref()),
        ),
        ("token_env", token_env.as_ref().and_then(|o| o.as_deref())),
        (
            "signing_secret_env",
            signing_secret_env.as_ref().and_then(|o| o.as_deref()),
        ),
        (
            "public_key_env",
            public_key_env.as_ref().and_then(|o| o.as_deref()),
        ),
    ] {
        if let Some(v) = val {
            if let Err(e) = validate_env_var_name(field, v) {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e.to_string() }),
                    &[],
                    Some(server_token),
                );
            }
        }
    }
    let channel_id = match parse_optional_opt_string_field(&parsed, "channel_id", server_token) {
        Ok(v) => v,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let allowed_channels =
        match parse_optional_string_list_field(&parsed, "allowed_channels", server_token) {
            Ok(v) => v,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let allowed_users =
        match parse_optional_string_list_field(&parsed, "allowed_users", server_token) {
            Ok(v) => v,
            Err(e) => {
                return write_ui_json_scrub(
                    stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e }),
                    &[],
                    Some(server_token),
                );
            }
        };
    let require_mention = parsed.get("require_mention").and_then(Value::as_bool);
    let orch = make_orch(home, ui_state);
    match orch.channel_update(
        name,
        UpdateChannelParams {
            bot_slug,
            room_id,
            webhook_env,
            token_env,
            signing_secret_env,
            public_key_env,
            channel_id,
            allowed_channels,
            allowed_users,
            require_mention,
        },
    ) {
        Ok(ch) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            let cursor = home
                .open_db()
                .ok()
                .and_then(|db| db.get_channel_cursor(&ch.name).ok().flatten());
            let env_status = channel_env_status(&ch);
            let listener = ui_state.listener_snapshot(&ch.name);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "problems": channel_problems_json(home, ui_state, &ch),
                    "channel": {
                        "channel": ch,
                        "env_status": env_status,
                        "cursor": cursor,
                        "listener": listener,
                    }
                }),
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

fn handle_ui_channels_remove(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    name: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if contains_active_token(name, server_token) || validate_channel_name(name).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_channel_name" }),
            &[],
            Some(server_token),
        );
    }
    let _ = ui_state.stop_channel_listener(name);
    // A later channel of the same name must not start listening by itself.
    host_loops::remember_listener(home, name, None);
    let orch = make_orch(home, ui_state);
    match orch.channel_remove(name) {
        Ok(true) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "name": name }),
                &[],
                Some(server_token),
            )
        }
        Ok(false) => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": format!("channel not found: {name}") }),
            &[],
            Some(server_token),
        ),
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

fn handle_ui_channels_test(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    name: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if contains_active_token(name, server_token) || validate_channel_name(name).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_channel_name" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let message = parsed
        .get("message")
        .or_else(|| parsed.get("text"))
        .and_then(Value::as_str)
        .map(|s| {
            sanitize_and_redact_text(s, Some(server_token))
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty());
    let req_dry_run = parsed
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective_dry_run = ui_state.dry_run || req_dry_run;
    let orch = make_orch(home, ui_state);
    match orch.channel_test(name, message.as_deref(), effective_dry_run) {
        Ok(result) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "result": result }),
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

fn handle_ui_channels_send(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    name: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if contains_active_token(name, server_token) || validate_channel_name(name).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_channel_name" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let msg_raw = parsed
        .get("message")
        .or_else(|| parsed.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let message = sanitize_and_redact_text(msg_raw, Some(server_token))
        .trim()
        .to_string();
    if message.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "message_cannot_be_empty" }),
            &[],
            Some(server_token),
        );
    }
    let thread_ts = match parse_optional_opt_string_field(&parsed, "thread_ts", server_token) {
        Ok(Some(v)) => v,
        Ok(None) => None,
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    let req_dry_run = parsed
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective_dry_run = ui_state.dry_run || req_dry_run;
    let orch = make_orch(home, ui_state);
    match orch.channel_send(name, &message, thread_ts.as_deref(), effective_dry_run) {
        Ok(result) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "result": result }),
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

fn handle_ui_channels_listen_start(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    name: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if contains_active_token(name, server_token) || validate_channel_name(name).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_channel_name" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let interval_secs = parsed
        .get("interval_secs")
        .and_then(Value::as_u64)
        .unwrap_or(CHANNEL_POLL_MIN_INTERVAL_SECS);
    if !is_valid_channel_poll_interval(interval_secs) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({
                "error": format!(
                    "interval_secs must be in {CHANNEL_POLL_MIN_INTERVAL_SECS}..={CHANNEL_POLL_MAX_INTERVAL_SECS}"
                )
            }),
            &[],
            Some(server_token),
        );
    }
    let req_dry_run = parsed
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective_dry_run = ui_state.dry_run || req_dry_run;
    match start_channel_listener(home, ui_state, name, interval_secs, effective_dry_run) {
        Ok(snap) => {
            if !effective_dry_run {
                host_loops::remember_listener(home, name, Some(interval_secs));
            }
            let channel = home.open_db().and_then(|db| db.get_channel(name));
            // A dry run asks no AI.
            let problems = channel
                .ok()
                .filter(|_| !effective_dry_run)
                .map_or_else(Vec::new, |ch| {
                    make_orch(home, ui_state).channel_polling_problems(&ch)
                });
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "problems": problems, "listener": snap }),
                &[],
                Some(server_token),
            )
        }
        Err((status, reason, msg)) => write_ui_json_scrub(
            stream,
            status,
            reason,
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        ),
    }
}

/// Start polling a channel in the background. The error is an HTTP status with its message.
fn start_channel_listener(
    home: &BotHome,
    ui_state: &UiServerState,
    name: &str,
    interval_secs: u64,
    effective_dry_run: bool,
) -> Result<ChannelListenerSnapshot, (u16, &'static str, String)> {
    let ch = match home.open_db().and_then(|db| db.get_channel(name)) {
        Ok(c) => c,
        Err(e) => {
            let (status, reason, msg) = map_bots_error(BotsError::Store(e));
            return Err((status, reason, msg));
        }
    };
    let Some(ref token_env) = ch.token_env else {
        return Err((
            400,
            "Bad Request",
            format!("channel '{}' requires token_env for local polling", ch.name),
        ));
    };
    let Some(ref channel_id) = ch.channel_id else {
        return Err((
            400,
            "Bad Request",
            format!(
                "channel '{}' requires channel_id for local polling",
                ch.name
            ),
        ));
    };
    if let Err(e) = validate_channel_id(ch.kind, channel_id) {
        return Err((400, "Bad Request", e.to_string()));
    }
    let token_present = std::env::var(token_env)
        .ok()
        .is_some_and(|v| !v.trim().is_empty());
    if !token_present {
        return Err((
            400,
            "Bad Request",
            format!("environment variable '{token_env}' (for token_env) is not set or empty"),
        ));
    }
    let snap = ChannelListenerSnapshot {
        channel_name: ch.name.clone(),
        running: true,
        interval_secs,
        dry_run: effective_dry_run,
        polls: 0,
        fetched: 0,
        dispatched: 0,
        replied: 0,
        poll_errors: 0,
        started_at: Some(now_iso()),
        last_poll_at: None,
        last_error: None,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let turn = CancelToken::new();
    let status = Arc::new(Mutex::new(snap.clone()));
    let state = Arc::new((Mutex::new(ListenerLifecycle::Running), Condvar::new()));
    let old_handle = {
        let mut guard = ui_state
            .channel_listeners
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.get(&ch.name) {
            let life = *existing.state.0.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(
                life,
                ListenerLifecycle::Running | ListenerLifecycle::Stopping
            ) {
                return Err((
                    409,
                    "Conflict",
                    format!(
                        "listener for channel '{}' is already running or stopping",
                        ch.name
                    ),
                ));
            }
        }
        let running_count = guard
            .values()
            .filter(|entry| {
                matches!(
                    *entry.state.0.lock().unwrap_or_else(|e| e.into_inner()),
                    ListenerLifecycle::Running | ListenerLifecycle::Stopping
                )
            })
            .count();
        if running_count >= MAX_CHANNEL_LISTENERS as usize {
            return Err((
                429,
                "Too Many Requests",
                format!("maximum concurrent channel listeners ({MAX_CHANNEL_LISTENERS}) reached"),
            ));
        }
        let old_h = guard.remove(&ch.name).and_then(|mut e| e.handle.take());
        let generation = ui_state
            .listener_generation
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1);
        let bg_orch = make_orch(home, ui_state);
        let ch_name_bg = ch.name.clone();
        let stop_bg = Arc::clone(&stop);
        let status_bg = Arc::clone(&status);
        let state_bg = Arc::clone(&state);
        let orch_ver_bg = Arc::clone(&ui_state.orch_state_version);
        let opts = ChannelListenOptions {
            once: false,
            interval_secs,
            max_polls: None,
            dry_run: effective_dry_run,
            ask_opts: AskOptions {
                dry_run: effective_dry_run,
                confirm_owner: false,
                http_origin: true,
                origin: RequestOrigin::Channel,
                cancel: turn.clone(),
                ..Default::default()
            },
        };
        let handle = match thread::Builder::new()
            .name(format!("jbs-listen-{}", ch.name))
            .spawn(move || {
                struct ListenerExitGuard {
                    state: Arc<(Mutex<ListenerLifecycle>, Condvar)>,
                    status: Arc<Mutex<ChannelListenerSnapshot>>,
                    orch_ver: Arc<AtomicU64>,
                }
                impl Drop for ListenerExitGuard {
                    fn drop(&mut self) {
                        {
                            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
                            st.running = false;
                        }
                        {
                            let (lock, cvar) = &*self.state;
                            let mut life = lock.lock().unwrap_or_else(|e| e.into_inner());
                            *life = ListenerLifecycle::Stopped;
                            cvar.notify_all();
                        }
                        self.orch_ver.fetch_add(1, Ordering::SeqCst);
                    }
                }
                let _exit_guard = ListenerExitGuard {
                    state: state_bg,
                    status: Arc::clone(&status_bg),
                    orch_ver: Arc::clone(&orch_ver_bg),
                };
                let res = bg_orch.channel_listen_with_stop(
                    &ch_name_bg,
                    opts,
                    stop_bg,
                    |report, last_err| {
                        {
                            let mut st = status_bg.lock().unwrap_or_else(|e| e.into_inner());
                            st.polls = report.polls;
                            st.fetched = report.messages_seen;
                            st.dispatched = report.messages_processed;
                            st.replied = report.replies_sent;
                            st.poll_errors = report.poll_errors;
                            st.last_poll_at = Some(now_iso());
                            st.last_error = last_err.map(|e| redact_secrets(e).text);
                        }
                        orch_ver_bg.fetch_add(1, Ordering::SeqCst);
                    },
                );
                if let Err(err) = res {
                    let mut st = status_bg.lock().unwrap_or_else(|e| e.into_inner());
                    st.last_error = Some(redact_secrets(&err.to_string()).text);
                }
            }) {
            Ok(h) => h,
            Err(e) => {
                return Err((500, "Internal Server Error", e.to_string()));
            }
        };
        guard.insert(
            ch.name.clone(),
            ManagedChannelListener {
                generation,
                state,
                stop,
                turn,
                status,
                handle: Some(handle),
            },
        );
        old_h
    };
    if let Some(h) = old_handle {
        let _ = h.join();
    }
    ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
    Ok(snap)
}

fn handle_ui_channels_listen_stop(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    name: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if contains_active_token(name, server_token) || validate_channel_name(name).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_channel_name" }),
            &[],
            Some(server_token),
        );
    }
    host_loops::remember_listener(home, name, None);
    if let Some(listener) = ui_state.stop_channel_listener(name) {
        return write_ui_json_scrub(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "listener": listener }),
            &[],
            Some(server_token),
        );
    }
    let exists = home.open_db().is_ok_and(|db| db.get_channel(name).is_ok());
    if !exists {
        return write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": format!("channel not found: {name}") }),
            &[],
            Some(server_token),
        );
    }
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({
            "ok": true,
            "listener": ChannelListenerSnapshot {
                channel_name: name.to_string(),
                running: false,
                ..Default::default()
            }
        }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_channels_reset_cursor(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    name: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if contains_active_token(name, server_token) || validate_channel_name(name).is_err() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_channel_name" }),
            &[],
            Some(server_token),
        );
    }
    let orch = make_orch(home, ui_state);
    match orch.channel_reset_cursor(name) {
        Ok(()) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "name": name }),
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

fn handle_ui_rooms_list(
    home: &BotHome,
    stream: &UiStream,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let rooms: Vec<Value> = home.open_db().map_or_else(
        |_| Vec::new(),
        |db| {
            let rooms = load_room_summaries(home, &db, Some(server_token));
            rooms.into_iter().map(|(_, room)| room).collect()
        },
    );
    write_ui_json_scrub(
        stream,
        200,
        "OK",
        &json!({ "rooms": rooms }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_rooms_create(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let name_raw = parsed.get("name").and_then(Value::as_str).unwrap_or("");
    let name = sanitize_and_redact_text(name_raw, Some(server_token))
        .trim()
        .to_string();
    if name.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "room_name_cannot_be_empty" }),
            &[],
            Some(server_token),
        );
    }
    let members = match parse_optional_string_list_field(&parsed, "members", server_token) {
        Ok(Some(m)) => m,
        Ok(None) => Vec::new(),
        Err(e) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": e }),
                &[],
                Some(server_token),
            );
        }
    };
    if members.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "room must have at least one bot member" }),
            &[],
            Some(server_token),
        );
    }
    for m in &members {
        if validate_bot_slug(m).is_err() {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_bot_slug" }),
                &[],
                Some(server_token),
            );
        }
        if home.load_bot(m).is_err() {
            return write_ui_json_scrub(
                stream,
                404,
                "Not Found",
                &json!({ "error": format!("bot not found: {m}") }),
                &[],
                Some(server_token),
            );
        }
    }
    let max_hops = parsed
        .get("max_hops")
        .and_then(Value::as_u64)
        .map_or(4, |v| v as u32);
    let max_turns = parsed
        .get("max_turns")
        .and_then(Value::as_u64)
        .map_or(12, |v| v as u32);
    let orch = make_orch(home, ui_state);
    match orch.room_create(&name, &members, max_hops, max_turns) {
        Ok(room) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                201,
                "Created",
                &json!({ "room": build_room_summary_json(&room, (0, 0, 0), None) }),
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

fn handle_ui_rooms_get(
    home: &BotHome,
    stream: &UiStream,
    room_id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(room_id) || contains_active_token(room_id, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_room_id" }),
            &[],
            Some(server_token),
        );
    }
    let orch = BotOrchestrator::new(home.clone());
    match orch.room_history(room_id, 200) {
        Ok((room, messages, handoffs)) => {
            let counts = home
                .open_db()
                .ok()
                .and_then(|db| db.room_summary_counts(room_id).ok())
                .unwrap_or((messages.len() as u64, handoffs.len() as u64, 0));
            let newest = messages.last().cloned().into_iter().collect();
            let last = build_last_messages_json(home, newest, Some(server_token)).remove(room_id);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "room": build_room_summary_json(&room, counts, last),
                    "messages": messages,
                    "handoffs": handoffs,
                }),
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

#[allow(clippy::too_many_arguments)]
/// Whom a room message calls. Without a bot nobody answers, and the page says so.
fn called_in_room(home: &BotHome, room_id: &str, sender: &str, text: &str) -> RoomCalls {
    let room = home.open_db().and_then(|db| db.get_room(room_id));
    let orch = BotOrchestrator::new(home.clone());
    room.map_or_else(
        |_| RoomCalls::default(),
        |r| orch.room_calls(&r.members, text, sender),
    )
}

fn handle_ui_rooms_post(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    pool: &Arc<ChannelWorkerPool>,
    room_id: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(room_id) || contains_active_token(room_id, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_room_id" }),
            &[],
            Some(server_token),
        );
    }
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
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
    let text_raw = parsed
        .get("text")
        .or_else(|| parsed.get("prompt"))
        .or_else(|| parsed.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let text = sanitize_and_redact_text(text_raw, Some(server_token))
        .trim()
        .to_string();
    if text.is_empty() {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "message_cannot_be_empty" }),
            &[],
            Some(server_token),
        );
    }
    let sender = parsed
        .get("sender")
        .and_then(Value::as_str)
        .map(|s| {
            sanitize_and_redact_text(s, Some(server_token))
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "human".to_string());
    let req_dry_run = parsed
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effective_dry_run = ui_state.dry_run || req_dry_run;
    let thinking = match parse_optional_thinking_json(parsed.get("thinking")) {
        Ok(Some(lvl)) => lvl,
        Ok(None) => None,
        Err(()) => {
            return write_ui_json_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid thinking level (expected: auto, off, low, medium, high, max)" }),
                &[],
                Some(server_token),
            );
        }
    };
    if let Err(e) = home.open_db().and_then(|db| db.get_room(room_id)) {
        let (status, reason, msg) = map_bots_error(BotsError::Store(e));
        return write_ui_json_scrub(
            stream,
            status,
            reason,
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        );
    }
    let calls = called_in_room(home, room_id, &sender, &text);
    let bg_orch = make_orch(home, ui_state);
    let room_bg = room_id.to_string();
    let orch_ver = Arc::clone(&ui_state.orch_state_version);
    let mut ask_opts = AskOptions {
        dry_run: effective_dry_run,
        thinking,
        confirm_owner: false,
        http_origin: true,
        origin: RequestOrigin::OwnerWebUi,
        ..Default::default()
    };
    let mode_result = parse_optional_opt_string_field(&parsed, "mode", server_token)
        .and_then(|m| {
            m.flatten()
                .as_deref()
                .map(parse_ui_execution_mode)
                .transpose()
        })
        .and_then(|m| m.map_or(Ok(()), |m| apply_execution_mode(&mut ask_opts, &m)));
    if let Err(msg) = mode_result {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        );
    }
    if pool
        .try_submit(
            Some(crate::room_pool_key(room_id)),
            Box::new(move || {
                if let Err(e) = bg_orch.room_post(&room_bg, &sender, &text, &ask_opts) {
                    bg_orch.record_room_post_failure(&room_bg, &e);
                }
                orch_ver.fetch_add(1, Ordering::SeqCst);
            }),
        )
        .is_err()
    {
        return write_ui_json_scrub(
            stream,
            503,
            "Service Unavailable",
            &json!({ "error": "room_worker_queue_full" }),
            &[],
            Some(server_token),
        );
    }
    write_ui_json_scrub(
        stream,
        202,
        "Accepted",
        &json!({
            "ok": true,
            "room_id": room_id,
            "queued": true,
            "called": calls.called,
            "shared": calls.shared,
        }),
        &[],
        Some(server_token),
    )
}

fn handle_ui_rooms_stop(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    room_id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(room_id) || contains_active_token(room_id, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_room_id" }),
            &[],
            Some(server_token),
        );
    }
    let orch = make_orch(home, ui_state);
    match orch.room_stop(room_id) {
        Ok(res) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            let room_val = home
                .open_db()
                .ok()
                .and_then(|db| {
                    let room = db.get_room(room_id).ok()?;
                    Some(load_room_summary_json(home, &db, &room, Some(server_token)))
                })
                .unwrap_or_else(
                    || json!({ "id": res.room_id, "stopped_through_seq": res.stopped_through_seq }),
                );
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "room": room_val,
                    "stopped_through_seq": res.stopped_through_seq,
                    "cancelled_handoffs": res.cancelled_handoffs,
                }),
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

fn handle_ui_rooms_remove(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    room_id: &str,
    server_token: &str,
) -> Result<(), std::io::Error> {
    if !is_safe_path_id(room_id) || contains_active_token(room_id, server_token) {
        return write_ui_json_scrub(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_room_id" }),
            &[],
            Some(server_token),
        );
    }
    let orch = make_orch(home, ui_state);
    match orch.room_remove(room_id) {
        Ok(true) => {
            ui_state.orch_state_version.fetch_add(1, Ordering::SeqCst);
            write_ui_json_scrub(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "id": room_id }),
                &[],
                Some(server_token),
            )
        }
        Ok(false) => write_ui_json_scrub(
            stream,
            404,
            "Not Found",
            &json!({ "error": format!("room not found: {room_id}") }),
            &[],
            Some(server_token),
        ),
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

fn handle_ui_evolve_jev_mode(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    body: &[u8],
    caller: &hosting::Caller,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let parsed = match parse_json_object(body) {
        Ok(v) => v,
        Err(()) => {
            return write_ui_json_evolve_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                &[],
                Some(server_token),
            );
        }
    };
    let mode_raw = parsed.get("mode").and_then(Value::as_str).unwrap_or("");
    let mode = match parse_non_echo_jev_mode(mode_raw) {
        Ok(m) => m,
        Err(msg) => {
            return write_ui_json_evolve_scrub(
                stream,
                400,
                "Bad Request",
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    let orch = BotOrchestrator::new(home.clone());
    let mut cfg = match orch.load_jev_config() {
        Ok(c) => c,
        Err(err) => {
            let (status, reason, msg) = map_evolve_error(err);
            return write_ui_json_evolve_scrub(
                stream,
                status,
                reason,
                &json!({ "error": msg }),
                &[],
                Some(server_token),
            );
        }
    };
    // A program with the bearer token must not switch off the gate that checks it.
    if cfg.mode == JevRuntimeMode::Enforce
        && mode != JevRuntimeMode::Enforce
        && !caller.is_owner_session()
    {
        return write_ui_json_evolve_scrub(
            stream,
            403,
            "Forbidden",
            &json!({
                "error": "owner_session_required",
                "message": "Leaving enforce mode needs the owner: open the local web UI, sign in with the token and change it there.",
            }),
            &[],
            Some(server_token),
        );
    }
    cfg.mode = mode;
    if let Err(err) = orch.save_jev_config(&cfg) {
        let (status, reason, msg) = map_evolve_error(err);
        return write_ui_json_evolve_scrub(
            stream,
            status,
            reason,
            &json!({ "error": msg }),
            &[],
            Some(server_token),
        );
    }
    ui_state.evolve_state_version.fetch_add(1, Ordering::SeqCst);
    let jev_val = orch
        .evolve_overview(ui_state.active_bot.as_deref())
        .map(|ov| json!(ov.jev))
        .unwrap_or_else(|_| json!({ "mode": mode.as_str() }));
    write_ui_json_evolve_scrub(
        stream,
        200,
        "OK",
        &json!({ "ok": true, "mode": mode.as_str(), "jev": jev_val }),
        &[],
        Some(server_token),
    )
}

fn is_stream_disconnected(stream: &TcpStream) -> bool {
    let _ = stream.set_nonblocking(true);
    let mut probe = [0u8; 1];
    let disconnected = match stream.peek(&mut probe) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => false,
        Err(_) => true,
    };
    let _ = stream.set_nonblocking(false);
    disconnected
}

fn encode_ui_sse_data(payload: &Value, active_token: Option<&str>) -> Arc<String> {
    let sanitized = sanitize_and_redact_json(payload, active_token);
    Arc::new(serde_json::to_string(&sanitized).unwrap_or_else(|_| "{}".to_string()))
}

fn write_ui_sse_raw_data(
    stream: &UiStream,
    event_name: &str,
    event_id: Option<u64>,
    data: &str,
) -> Result<(), std::io::Error> {
    let data = stream.readable_json(data);
    let mut frame = Vec::with_capacity(64 + event_name.len() + data.len());
    let _ = writeln!(frame, "event: {event_name}");
    if let Some(id) = event_id {
        let _ = writeln!(frame, "id: {id}");
    }
    let _ = write!(frame, "data: {data}\n\n");
    let mut tcp: &TcpStream = stream;
    tcp.write_all(&frame)?;
    tcp.flush()
}

fn write_ui_sse_frame(
    stream: &UiStream,
    event_name: &str,
    event_id: Option<u64>,
    payload: &Value,
    active_token: Option<&str>,
) -> Result<(), std::io::Error> {
    let data = encode_ui_sse_data(payload, active_token);
    write_ui_sse_raw_data(stream, event_name, event_id, &data)
}

fn write_ui_sse_frame_evolve(
    stream: &UiStream,
    event_name: &str,
    event_id: Option<u64>,
    payload: &Value,
    active_token: Option<&str>,
) -> Result<(), std::io::Error> {
    let sanitized = sanitize_and_redact_evolve_json(payload, active_token);
    write_ui_sse_raw_data(stream, event_name, event_id, &sanitized.to_string())
}

fn compute_bots_fingerprint(
    home: &BotHome,
    ui_state: &UiServerState,
) -> (u64, Vec<(String, String)>) {
    let version = ui_state.bot_state_version.load(Ordering::SeqCst);
    let bots = home
        .list_bots()
        .unwrap_or_default()
        .into_iter()
        .map(|b| (b.slug, b.updated_at))
        .collect();
    (version, bots)
}

#[allow(clippy::too_many_arguments)]
fn handle_ui_sse(
    home: &BotHome,
    stream: &UiStream,
    runtime: &RuntimeIngressConfig,
    active_sse: &Arc<Mutex<usize>>,
    conn_guard: &mut ActiveConnGuard,
    ui_state: &UiServerState,
    auth: StreamAuth,
    sse_bot: Option<String>,
) -> Result<(), std::io::Error> {
    // Dedicated SSE slot budget completely separate from MAX_CONNS and MAX_PROXY_CONNS.
    let Some(sse_guard) = try_acquire_slot(active_sse, runtime.max_sse_conns) else {
        return write_ui_json(
            stream,
            503,
            "Service Unavailable",
            &json!({ "error": "sse_busy" }),
            &[("Retry-After", "5")],
        );
    };
    // Release the shared MAX_CONNS slot immediately so open dashboard tabs never starve
    // proxy, Discord, Slack, or REST API traffic.
    conn_guard.release();

    if !ui_state.is_sse_auth_still_valid(&auth) {
        drop(sse_guard);
        let _ = stream.shutdown(Shutdown::Both);
        return Ok(());
    }

    let header = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/event-stream; charset=utf-8\r\n\
         X-Accel-Buffering: no\r\n\
         Connection: close\r\n{}\r\n",
        security_headers_block()
    );
    let mut s: &TcpStream = stream;
    s.write_all(header.as_bytes())?;
    s.flush()?;

    let scrub = ui_state.active_token_scrub.as_deref();
    let effective_evolve_bot = sse_bot.as_deref().or(ui_state.active_bot.as_deref());
    let snapshot = match read_ui_state_payload(home, ui_state, true, effective_evolve_bot) {
        Ok(v) => v,
        Err(e) => {
            if ui_state.is_sse_auth_still_valid(&auth) {
                let _ = write_ui_sse_frame(stream, "ping", None, &json!({ "error": e }), scrub);
            }
            drop(sse_guard);
            let _ = stream.shutdown(Shutdown::Both);
            return Ok(());
        }
    };
    let mut cursor_id = snapshot
        .get("latest_event_id")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let mut last_bots_fp = compute_bots_fingerprint(home, ui_state);
    let mut last_bot_scan = Instant::now();
    let mut last_evolve_ver = ui_state.evolve_state_version.load(Ordering::SeqCst);
    let mut last_evolve_wm = BotOrchestrator::new(home.clone()).evolve_poll_watermark();
    let mut last_evolve_scan = Instant::now();
    let mut last_orch_ver = ui_state.orch_state_version.load(Ordering::SeqCst);
    // Single reused read-only WAL connection for snapshot & reconnect replay (no 200ms open_db churn).
    let ro_db = home.open_db_readonly().ok();
    let (mut last_room_seq, mut last_team_mark) = ro_db.as_ref().map_or_else(
        || (0, String::new()),
        |db| {
            (
                db.latest_room_sequence().unwrap_or(0),
                db.latest_delegation_watermark().unwrap_or_default(),
            )
        },
    );
    let mut last_orch_scan = Instant::now();
    let mut bcast_seq = ui_state.broadcast.current_seq();
    if !ui_state.is_sse_auth_still_valid(&auth) {
        drop(sse_guard);
        let _ = stream.shutdown(Shutdown::Both);
        return Ok(());
    }
    write_ui_sse_frame_evolve(stream, "snapshot", Some(cursor_id), &snapshot, scrub)?;

    let mut last_ping = Instant::now();
    let mut last_db_replay = Instant::now();
    loop {
        ui_state.hosting.public.keep_up(home);
        if ui_state.shutdown.load(Ordering::Relaxed)
            || !ui_state.is_sse_auth_still_valid(&auth)
            || is_stream_disconnected(stream)
        {
            break;
        }

        // Immediate wakeup via in-process BroadcastHub (Condvar); periodic 1s wake only for
        // cross-process CLI updates and keepalive checks.
        let wait_for = runtime.sse_ping_interval.min(Duration::from_secs(1));
        let (bcast_events, bcast_closed) = ui_state.broadcast.wait_since(bcast_seq, wait_for);
        if bcast_closed
            || ui_state.shutdown.load(Ordering::Relaxed)
            || !ui_state.is_sse_auth_still_valid(&auth)
            || is_stream_disconnected(stream)
        {
            break;
        }
        let mut saw_bcast_task = false;
        for env in bcast_events {
            bcast_seq = bcast_seq.max(env.seq);
            if env.event == "task_update" || env.event == "needs_confirm" {
                saw_bcast_task = true;
            }
            if !ui_state.is_sse_auth_still_valid(&auth) {
                break;
            }
            if write_ui_sse_raw_data(stream, &env.event, Some(env.seq), &env.data).is_err() {
                break;
            }
        }
        if saw_bcast_task {
            if let Some(ref db) = ro_db {
                cursor_id = cursor_id.max(db.latest_task_event_id().unwrap_or(cursor_id));
            }
        }

        // Reconnect / cross-process fallback check at most once per second using reused read-only WAL handle.
        if last_db_replay.elapsed() >= Duration::from_secs(1) {
            last_db_replay = Instant::now();
            if let Some(ref db) = ro_db {
                if let Ok(evs) = db.list_all_task_events_since(cursor_id, 100) {
                    if !evs.is_empty() {
                        let mut tasks_by_id: BTreeMap<u64, Option<TaskRecord>> = BTreeMap::new();
                        for ev in &evs {
                            tasks_by_id
                                .entry(ev.task_id)
                                .or_insert_with(|| db.get_task(ev.task_id).ok().flatten());
                        }
                        let counts = db.task_counts().ok().unwrap_or_default();
                        let loaded_bots = home.list_bots().unwrap_or_default();
                        let bots_by_slug: HashMap<&str, &BotConfig> =
                            loaded_bots.iter().map(|b| (b.slug.as_str(), b)).collect();
                        for ev in evs {
                            if !ui_state.is_sse_auth_still_valid(&auth) {
                                drop(sse_guard);
                                let _ = stream.shutdown(Shutdown::Both);
                                return Ok(());
                            }
                            cursor_id = cursor_id.max(ev.id);
                            let task_opt = tasks_by_id.get(&ev.task_id).and_then(|t| t.as_ref());
                            let workspaces = task_opt
                                .map(|t| collect_task_workspaces_from_bots(&bots_by_slug, t))
                                .unwrap_or_default();
                            let safe_task = task_opt
                                .map(|t| sanitize_task_for_ui_with_workspaces(t, &workspaces));
                            let safe_ev = sanitize_task_event_for_ui(&ev, &workspaces);
                            let payload = json!({
                                "task": safe_task,
                                "event": safe_ev,
                                "counts": counts,
                            });
                            let is_confirm = ev.event_kind == "needs_confirm"
                                && task_opt.is_some_and(|t| t.state == TaskState::NeedsConfirm);
                            if is_confirm
                                && write_ui_sse_frame(
                                    stream,
                                    "needs_confirm",
                                    Some(ev.id),
                                    &payload,
                                    scrub,
                                )
                                .is_err()
                            {
                                return Ok(());
                            }
                            if write_ui_sse_frame(
                                stream,
                                "task_update",
                                Some(ev.id),
                                &payload,
                                scrub,
                            )
                            .is_err()
                            {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }

        let bot_ver = ui_state.bot_state_version.load(Ordering::SeqCst);
        if bot_ver != last_bots_fp.0 || last_bot_scan.elapsed() >= Duration::from_secs(1) {
            last_bot_scan = Instant::now();
            let cur_bots_fp = compute_bots_fingerprint(home, ui_state);
            if cur_bots_fp != last_bots_fp {
                last_bots_fp = cur_bots_fp;
                if !ui_state.is_sse_auth_still_valid(&auth) {
                    break;
                }
                let latest_ev_id = ro_db
                    .as_ref()
                    .and_then(|db| db.latest_task_event_id().ok())
                    .unwrap_or(0);
                let cached = ui_state
                    .sse_cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_bot_update(last_bots_fp.0, &last_bots_fp.1, latest_ev_id, scrub);
                let data = if let Some(d) = cached {
                    Some(d)
                } else if let Ok(state_val) =
                    read_ui_state_payload(home, ui_state, false, effective_evolve_bot)
                {
                    let bot_payload = json!({
                        "bots": state_val.get("bots"),
                        "active_bot": state_val.get("active_bot"),
                        "router": state_val.get("router"),
                        "counts": state_val.get("counts"),
                    });
                    let encoded = encode_ui_sse_data(&bot_payload, scrub);
                    let stored_ev_id = state_val
                        .get("latest_event_id")
                        .and_then(Value::as_u64)
                        .unwrap_or(latest_ev_id);
                    ui_state
                        .sse_cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .set_bot_update(
                            last_bots_fp.0,
                            last_bots_fp.1.clone(),
                            stored_ev_id,
                            scrub,
                            Arc::clone(&encoded),
                        );
                    Some(encoded)
                } else {
                    None
                };
                if let Some(data) = data {
                    if write_ui_sse_raw_data(stream, "bot_update", None, &data).is_err() {
                        return Ok(());
                    }
                }
            }
        }

        let evolve_ver = ui_state.evolve_state_version.load(Ordering::SeqCst);
        if evolve_ver != last_evolve_ver || last_evolve_scan.elapsed() >= Duration::from_secs(1) {
            last_evolve_scan = Instant::now();
            let cur_wm = BotOrchestrator::new(home.clone()).evolve_poll_watermark();
            if evolve_ver != last_evolve_ver || cur_wm != last_evolve_wm {
                last_evolve_ver = evolve_ver;
                last_evolve_wm = cur_wm;
                if !ui_state.is_sse_auth_still_valid(&auth) {
                    break;
                }
                let evolve_payload = match BotOrchestrator::new(home.clone())
                    .evolve_overview(effective_evolve_bot)
                {
                    Ok(ov) => json!(ov),
                    Err(e) => json!({ "bot": effective_evolve_bot, "error": e.to_string() }),
                };
                if !ui_state.is_sse_auth_still_valid(&auth) {
                    break;
                }
                if write_ui_sse_frame_evolve(stream, "evolve_update", None, &evolve_payload, scrub)
                    .is_err()
                {
                    return Ok(());
                }
            }
        }

        let orch_ver = ui_state.orch_state_version.load(Ordering::SeqCst);
        if orch_ver != last_orch_ver || last_orch_scan.elapsed() >= Duration::from_secs(1) {
            last_orch_scan = Instant::now();
            let (cur_room_seq, cur_team_mark) = ro_db.as_ref().map_or_else(
                || (last_room_seq, last_team_mark.clone()),
                |db| {
                    let room = db.latest_room_sequence().unwrap_or(last_room_seq);
                    let team = db.latest_delegation_watermark();
                    (room, team.unwrap_or_else(|_| last_team_mark.clone()))
                },
            );
            if orch_ver != last_orch_ver
                || cur_room_seq != last_room_seq
                || cur_team_mark != last_team_mark
            {
                last_orch_ver = orch_ver;
                last_room_seq = cur_room_seq;
                last_team_mark = cur_team_mark;
                if !ui_state.is_sse_auth_still_valid(&auth) {
                    break;
                }
                let cached = ui_state
                    .sse_cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_orch_update(orch_ver, cur_room_seq, &last_team_mark, scrub);
                let data = if let Some(d) = cached {
                    d
                } else {
                    let orch_payload = build_orch_payload(home, ui_state);
                    let encoded = encode_ui_sse_data(&orch_payload, scrub);
                    ui_state
                        .sse_cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .set_orch_update(
                            orch_ver,
                            cur_room_seq,
                            &last_team_mark,
                            scrub,
                            Arc::clone(&encoded),
                        );
                    encoded
                };
                if write_ui_sse_raw_data(stream, "orch_update", None, &data).is_err() {
                    return Ok(());
                }
            }
        }

        if last_ping.elapsed() >= runtime.sse_ping_interval {
            if !ui_state.is_sse_auth_still_valid(&auth) {
                break;
            }
            last_ping = Instant::now();
            if write_ui_sse_frame(
                stream,
                "ping",
                None,
                &json!({ "ts": unix_now_secs() }),
                scrub,
            )
            .is_err()
            {
                break;
            }
        }
    }
    drop(sse_guard);
    let _ = stream.shutdown(Shutdown::Both);
    Ok(())
}

#[cfg(test)]
mod tests {
    mod channels_http;
    mod chat_links;
    mod chat_to_team;
    mod confirm_text;
    mod conversation;
    mod hosting_http;
    mod message_names;
    mod page_pins_chat;
    mod page_pins_composer;
    mod page_pins_list;
    mod page_pins_live;
    mod page_pins_pages;
    mod page_static;
    mod phone_http;
    mod team_demo;
    mod team_http;
    mod team_page;

    use super::*;
    use jeo_bot_bots::CreateBotParams;
    use jeo_bot_types::AccessMode;
    use std::fs;
    use std::io::Read;
    use std::path::PathBuf;

    fn setup_ui_home(
        tag: &str,
    ) -> (
        PathBuf,
        BotHome,
        SocketAddr,
        String,
        Arc<AtomicBool>,
        thread::JoinHandle<()>,
        Arc<TaskExecutor>,
    ) {
        let base =
            std::env::temp_dir().join(format!("jeo-bot-ui-{tag}-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Secretary".into(),
            slug: Some("sec".into()),
            description: Some("Test secretary".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::Medium),
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let token = "test-ui-token-0123456789abcdef0123456789abcdef".to_string();
        let cfg = UiServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            bot: Some("sec".into()),
            token: Some(token.clone()),
            dry_run: true,
            no_executor: false,
            allow_non_loopback: false,
            rate_limit_per_min: 300,
            token_env_name: None,
        };
        let (listener, addr, resolved_tok, generated) = bind_ui_server(home.clone(), &cfg).unwrap();
        assert!(!generated);
        assert_eq!(resolved_tok, token);

        let exec = Arc::new(
            TaskExecutor::start_with_options(BotOrchestrator::new(home.clone()), None, true)
                .unwrap(),
        );
        let shutdown = Arc::new(AtomicBool::new(false));
        let home_c = home.clone();
        let tok_c = token.clone();
        let exec_c = Arc::clone(&exec);
        let shut_c = Arc::clone(&shutdown);
        // Whoever runs the tests may have agents, and pages ask those for their login.
        let missing = base.join("no-agent").display().to_string();
        let no_agents = CliAgentKind::ALL.into_iter().fold(
            AgentBinaryOverrides::default().with_orca_bin(missing.clone()),
            |bins, agent| bins.with_bin(agent, missing.clone()),
        );
        let handle = thread::spawn(move || {
            let ui_state = Arc::new(UiServerState::with_token_scrub_and_bins(
                addr,
                Some("sec".into()),
                true,
                Some(exec_c),
                Arc::clone(&shut_c),
                Some(tok_c.clone()),
                no_agents,
            ));
            let runtime = RuntimeIngressConfig {
                sse_poll_interval: Duration::from_millis(40),
                sse_ping_interval: Duration::from_millis(500),
                ui: Some(ui_state),
                shutdown: Some(shut_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(home_c, listener, tok_c, 300, None, runtime);
        });
        wait_for_ui_ready(addr);
        (base, home, addr, token, shutdown, handle, exec)
    }

    fn connect_loopback_with_retry(addr: SocketAddr) -> TcpStream {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match TcpStream::connect(addr) {
                Ok(s) => return s,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::ConnectionRefused
                            | ErrorKind::Interrupted
                            | ErrorKind::WouldBlock
                    ) && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(e) => panic!("connect_loopback_with_retry({addr}) failed: {e:?}"),
            }
        }
    }

    fn http_response_complete(buf: &[u8]) -> bool {
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            return false;
        };
        let header_end = pos + 4;
        let headers = String::from_utf8_lossy(&buf[..pos]);
        for line in headers.lines().skip(1) {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    if let Ok(content_len) = v.trim().parse::<usize>() {
                        return buf.len() >= header_end + content_len;
                    }
                }
            }
        }
        false
    }

    fn send_http(addr: SocketAddr, req: &str) -> String {
        let req_line = req.lines().next().unwrap_or("");
        let mut s = connect_loopback_with_retry(addr);
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        s.set_write_timeout(Some(Duration::from_secs(60))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        s.flush().unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match s.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if http_response_complete(&buf) {
                        break;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => panic!(
                    "send_http failed for {req_line:?} on {addr} (bytes_read={}): {e:?}; partial={:?}",
                    buf.len(),
                    String::from_utf8_lossy(&buf)
                ),
            }
        }
        if buf.is_empty() {
            panic!("send_http received empty EOF (0 bytes) for {req_line:?} on {addr}");
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    fn wait_for_ui_ready(addr: SocketAddr) {
        let host = format!("127.0.0.1:{}", addr.port());
        let req = format!("GET /healthz HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
                let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
                if s.write_all(req.as_bytes()).is_ok() && s.flush().is_ok() {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    loop {
                        match s.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                if http_response_complete(&buf) {
                                    break;
                                }
                            }
                            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                    let resp = String::from_utf8_lossy(&buf);
                    if http_status(&resp) == 200 {
                        return;
                    }
                }
            }
            thread::sleep(Duration::from_millis(15));
        }
        panic!("wait_for_ui_ready({addr}) timed out after 5s");
    }

    fn http_status(resp: &str) -> u16 {
        resp.lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    fn http_header<'a>(resp: &'a str, name: &str) -> Option<&'a str> {
        let head = resp.split("\r\n\r\n").next().unwrap_or(resp);
        head.lines().skip(1).find_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.trim().eq_ignore_ascii_case(name) {
                Some(v.trim())
            } else {
                None
            }
        })
    }

    fn http_body(resp: &str) -> &str {
        resp.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("")
    }

    fn fetch_csrf_bearer(addr: SocketAddr, token: &str) -> String {
        let host = format!("127.0.0.1:{}", addr.port());
        let resp = send_http(
            addr,
            &format!(
                "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&resp), 200, "fetch_csrf_bearer failed: {resp}");
        let v: Value = serde_json::from_str(http_body(&resp)).unwrap();
        v["csrf_token"].as_str().unwrap().to_string()
    }

    fn assert_security_headers(resp: &str) {
        assert_eq!(
            http_header(resp, "content-security-policy"),
            Some(UI_CSP_HEADER)
        );
        assert_eq!(http_header(resp, "x-content-type-options"), Some("nosniff"));
        assert_eq!(http_header(resp, "referrer-policy"), Some("no-referrer"));
        assert_eq!(http_header(resp, "cache-control"), Some("no-store"));
        assert!(
            http_header(resp, "access-control-allow-origin").is_none(),
            "must never emit Access-Control-Allow-Origin: {resp}"
        );
    }

    fn read_sse_until(stream: &mut TcpStream, needle: &str, timeout: Duration) -> String {
        let deadline = Instant::now() + timeout;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        while Instant::now() < deadline {
            let rem = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(150))
                .max(Duration::from_millis(1));
            let _ = stream.set_read_timeout(Some(rem));
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    let s = String::from_utf8_lossy(&buf);
                    // Wait for the whole SSE frame: its data may arrive in a later read.
                    if s.find(needle).is_some_and(|at| s[at..].contains("\n\n")) {
                        return s.into_owned();
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) => {}
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    #[test]
    fn non_loopback_bind_and_unknown_bot_fail_closed() {
        let base = std::env::temp_dir().join(format!("jeo-bot-ui-bind-{}", random_hex(6).unwrap()));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();

        for host in ["0.0.0.0", "192.168.1.5"] {
            let err = bind_ui_server(
                home.clone(),
                &UiServeConfig {
                    host: host.into(),
                    port: 0,
                    allow_non_loopback: false,
                    token: None,
                    ..Default::default()
                },
            )
            .expect_err("unauthenticated non-loopback must fail");
            assert!(matches!(err, OrchError::UnsafeBind(_)));

            let err2 = bind_ui_server(
                home.clone(),
                &UiServeConfig {
                    host: host.into(),
                    port: 0,
                    allow_non_loopback: true,
                    token: Some("short-token-12345678".into()),
                    ..Default::default()
                },
            )
            .expect_err("short token non-loopback must fail");
            assert!(matches!(err2, OrchError::UnsafeBind(_)));
        }

        let err_bot = bind_ui_server(
            home,
            &UiServeConfig {
                host: "127.0.0.1".into(),
                port: 0,
                bot: Some("missing-bot".into()),
                ..Default::default()
            },
        )
        .expect_err("unknown explicit --bot must fail");
        assert!(matches!(err_bot, OrchError::InvalidArg(ref m) if m.contains("not found")));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn origin_host_csrf_auth_cookie_and_headers_matrix() {
        let (base, _home, addr, token, shutdown, handle, exec) = setup_ui_home("sec");
        let port = addr.port();
        let host = format!("127.0.0.1:{port}");

        // Static assets return 200 with strict security headers and no wildcard CORS
        for asset in ["/", "/assets/app.css", "/assets/app.js"] {
            let resp = send_http(
                addr,
                &format!("GET {asset} HTTP/1.1\r\nHost: {host}\r\n\r\n"),
            );
            assert_eq!(http_status(&resp), 200, "asset {asset}: {resp}");
            assert_security_headers(&resp);
        }

        // Evil Origin -> 403 across ALL /api/ui/* routes + SSE
        let routes = [
            ("POST", "/api/ui/auth", r#"{"token":"x"}"#),
            ("GET", "/api/ui/state", ""),
            ("GET", "/api/ui/tasks", ""),
            ("POST", "/api/ui/tasks", r#"{"bot":"sec","prompt":"hi"}"#),
            ("POST", "/api/ui/tasks/1/confirm", r#"{"choice_index":0}"#),
            ("POST", "/api/ui/tasks/1/cancel", "{}"),
            ("POST", "/api/ui/bots/sec/config", r#"{"thinking":"high"}"#),
            ("POST", "/api/ui/bots/sec/reset-chat", "{}"),
            ("POST", "/api/ui/logout", "{}"),
            ("GET", "/api/ui/events", ""),
        ];
        for (method, path, body) in routes {
            let req = format!(
                "{method} {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let resp = send_http(addr, &req);
            assert_eq!(
                http_status(&resp),
                403,
                "{method} {path} must reject evil Origin: {resp}"
            );
            assert_security_headers(&resp);
        }

        // Origin spoof variants, bad Host, and Sec-Fetch-Site: cross-site -> 403
        for bad_origin in [
            "null",
            "http://127.0.0.1:9999",
            &format!("http://127.0.0.1.evil.example:{port}"),
            &format!("https://127.0.0.1:{port}"),
        ] {
            let resp = send_http(
                addr,
                &format!(
                    "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nOrigin: {bad_origin}\r\nAuthorization: Bearer {token}\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&resp), 403, "origin {bad_origin}: {resp}");
            assert_security_headers(&resp);
        }
        let bad_host = send_http(
            addr,
            &format!(
                "GET /api/ui/state HTTP/1.1\r\nHost: evil.example:{port}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&bad_host), 403, "bad_host: {bad_host}");
        assert_security_headers(&bad_host);

        let bad_sfs = send_http(
            addr,
            &format!(
                "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nSec-Fetch-Site: cross-site\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&bad_sfs), 403, "bad_sfs: {bad_sfs}");
        assert_security_headers(&bad_sfs);

        // Query-string tokens rejected with 400
        for p in ["/api/ui/events?token=abc", "/api/ui/state?api_key=abc"] {
            let resp = send_http(addr, &format!("GET {p} HTTP/1.1\r\nHost: {host}\r\n\r\n"));
            assert_eq!(http_status(&resp), 400, "{p}: {resp}");
            assert_security_headers(&resp);
        }

        // Unauthenticated requests -> 401
        for (method, path) in [
            ("GET", "/api/ui/state"),
            ("GET", "/api/ui/tasks"),
            ("GET", "/api/ui/events"),
        ] {
            let resp = send_http(
                addr,
                &format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n\r\n"),
            );
            assert_eq!(http_status(&resp), 401, "unauth {path}: {resp}");
            assert_security_headers(&resp);
        }

        // Exact loopback Origins accepted (127.0.0.1, localhost, [::1])
        for valid_origin in [
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
            format!("http://[::1]:{port}"),
        ] {
            let resp = send_http(
                addr,
                &format!(
                    "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nOrigin: {valid_origin}\r\nAuthorization: Bearer {token}\r\n\r\n"
                ),
            );
            assert_eq!(
                http_status(&resp),
                200,
                "valid origin {valid_origin}: {resp}"
            );
            assert_security_headers(&resp);
        }

        // Auth cookie flow (HttpOnly; SameSite=Strict; Path=/) + CSRF + SSE + logout
        let auth_body = format!(r#"{{"token":"{token}"}}"#);
        let auth_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/auth HTTP/1.1\r\nHost: {host}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{auth_body}",
                auth_body.len()
            ),
        );
        assert_eq!(http_status(&auth_resp), 200, "auth_resp: {auth_resp}");
        assert_security_headers(&auth_resp);
        let auth_json: Value = serde_json::from_str(http_body(&auth_resp)).unwrap();
        let csrf = auth_json["csrf_token"]
            .as_str()
            .expect("csrf_token")
            .to_string();
        let set_cookie = http_header(&auth_resp, "set-cookie").expect("set-cookie header");
        assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
        assert!(set_cookie.contains("SameSite=Strict"), "{set_cookie}");
        assert!(set_cookie.contains("Path=/"), "{set_cookie}");
        let cookie_pair = set_cookie.split(';').next().unwrap().trim();

        let state_cookie = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie_pair}\r\n\r\n"),
        );
        assert_eq!(
            http_status(&state_cookie),
            200,
            "state_cookie: {state_cookie}"
        );
        assert_security_headers(&state_cookie);

        // SSE authenticates via cookie without URL query token
        let mut sse = connect_loopback_with_retry(addr);
        sse.write_all(
            format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie_pair}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        sse.flush().unwrap();
        let first = read_sse_until(&mut sse, "event: snapshot", Duration::from_secs(30));
        assert!(
            first.starts_with("HTTP/1.1 200 OK"),
            "SSE cookie handshake failed (len={}): {first:?}",
            first.len()
        );
        assert_security_headers(&first);
        drop(sse);

        // Logout without CSRF fails closed with 403
        let logout_no_csrf = send_http(
            addr,
            &format!(
                "POST /api/ui/logout HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie_pair}\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(
            http_status(&logout_no_csrf),
            403,
            "logout_no_csrf: {logout_no_csrf}"
        );

        // Logout with CSRF revokes cookie session
        let logout = send_http(
            addr,
            &format!(
                "POST /api/ui/logout HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie_pair}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&logout), 200, "logout: {logout}");
        let after_logout = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie_pair}\r\n\r\n"),
        );
        assert_eq!(
            http_status(&after_logout),
            401,
            "after_logout: {after_logout}"
        );

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn dedicated_sse_budget_isolates_healthz_api_and_proxy_and_releases_on_disconnect() {
        let base = std::env::temp_dir().join(format!("jeo-bot-ui-sse-{}", random_hex(6).unwrap()));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let token = "sse-budget-token-0123456789abcdef0123456789abcdef".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let shutdown = Arc::new(AtomicBool::new(false));
        let home_c = home.clone();
        let tok_c = token.clone();
        let shut_c = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            let ui_state = Arc::new(UiServerState::with_token_scrub(
                addr,
                None,
                true,
                None,
                Arc::clone(&shut_c),
                Some(tok_c.clone()),
            ));
            let runtime = RuntimeIngressConfig {
                max_conns: 2,
                max_proxy_conns: 1,
                max_sse_conns: 2,
                sse_poll_interval: Duration::from_millis(30),
                sse_ping_interval: Duration::from_millis(200),
                ui: Some(ui_state),
                shutdown: Some(shut_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(home_c, listener, tok_c, 300, None, runtime);
        });
        wait_for_ui_ready(addr);

        let ask_for_sse = || {
            let mut s = connect_loopback_with_retry(addr);
            s.write_all(
                format!(
                    "GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
            s.flush().unwrap();
            let got = read_sse_until(&mut s, "data: {", Duration::from_secs(30));
            (s, got)
        };
        let open_sse = || {
            let (s, got) = ask_for_sse();
            assert!(got.starts_with("HTTP/1.1 200 OK"), "{got}");
            assert!(got.contains("event: snapshot"), "{got}");
            s
        };

        let s1 = open_sse();
        let s2 = open_sse();

        // 3rd SSE tab rejected with 503 sse_busy
        let s3 = send_http(
            addr,
            &format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&s3), 503, "{s3}");
        assert!(http_body(&s3).contains("sse_busy"));

        // While SSE is at 100% capacity, /healthz, /api/ui/state, /api/ui/evolve/overview, and /v1/models all succeed!
        let h = send_http(
            addr,
            &format!("GET /healthz HTTP/1.1\r\nHost: {host}\r\n\r\n"),
        );
        assert_eq!(http_status(&h), 200);
        let st = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&st), 200);
        let ev = send_http(
            addr,
            &format!("GET /api/ui/evolve/overview HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&ev), 200);
        let models = send_http(
            addr,
            &format!(
                "GET /v1/models HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&models), 200);

        // Drop 1 SSE client and verify RAII slot release lets a new tab connect, as soon as the
        // server has noticed that the client is gone.
        drop(s1);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let (_s4, got) = ask_for_sse();
            if got.starts_with("HTTP/1.1 200 OK") {
                assert!(got.contains("event: snapshot"), "{got}");
                break;
            }
            assert!(got.contains("sse_busy"), "{got}");
            assert!(Instant::now() < deadline, "the slot was not released");
            thread::sleep(Duration::from_millis(50));
        }
        drop(s2);

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn bot_config_n1_xhigh_reset_chat_xss_secret_redaction_and_confirm() {
        let (base, _home, addr, token, shutdown, handle, exec) = setup_ui_home("api");
        let host = format!("127.0.0.1:{}", addr.port());
        let csrf = fetch_csrf_bearer(addr, &token);

        // Static DOM audit: zero unsafe DOM sinks or external CDNs (allow only W3C SVG namespace URI in app.js)
        for (name, src) in [
            ("index.html", UI_INDEX_HTML),
            ("app.js", UI_APP_JS),
            ("app.css", UI_APP_CSS),
            ("sw.js", static_assets::SERVICE_WORKER),
            ("manifest.webmanifest", static_assets::MANIFEST),
        ] {
            let checked = if name == "app.js" {
                src.replace("http://www.w3.org/2000/svg", "")
            } else {
                src.to_string()
            };
            assert!(
                !checked.contains("http://"),
                "{name} must not reference http://"
            );
            assert!(
                !src.contains("https://"),
                "{name} must not reference https://"
            );
        }
        for forbidden in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "eval(",
            "new Function",
            "javascript:",
        ] {
            assert!(
                !UI_APP_JS.contains(forbidden),
                "app.js contains {forbidden}"
            );
            assert!(
                !UI_INDEX_HTML.contains(forbidden),
                "index.html contains {forbidden}"
            );
            assert!(
                !static_assets::SERVICE_WORKER.contains(forbidden),
                "sw.js contains {forbidden}"
            );
        }
        for inline_evt in ["onerror=", "onclick=", "onload=", "onsubmit=", "onchange="] {
            assert!(!UI_INDEX_HTML.to_ascii_lowercase().contains(inline_evt));
        }

        // Open SSE stream before mutating state
        let mut sse = connect_loopback_with_retry(addr);
        sse.write_all(
            format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        sse.flush().unwrap();
        let snap = read_sse_until(&mut sse, "event: snapshot", Duration::from_secs(30));
        assert!(snap.contains("event: snapshot"));

        // N1 rejection on bot config
        let bad_cfg = r#"{"provider":"router","model":"gpt-4o"}"#;
        let bad_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_cfg}",
                bad_cfg.len()
            ),
        );
        assert_eq!(http_status(&bad_resp), 400);

        // xhigh alias -> Max on bot config + bot_update SSE
        let ok_cfg = r#"{"thinking":"xhigh"}"#;
        let cfg_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok_cfg}",
                ok_cfg.len()
            ),
        );
        assert_eq!(http_status(&cfg_resp), 200);
        let cfg_json: Value = serde_json::from_str(http_body(&cfg_resp)).unwrap();
        assert_eq!(cfg_json["bot"]["thinking"], "max");

        // Submit XSS + OSC 52 + fake secret task requiring confirm
        let evil_prompt = "check <img src=x onerror=alert(1)> <script>alert(1)</script> \u{1b}]52;c;cHduZWQ=\u{07} sk-ant-api03-TESTSECRET1234567890 ghp_TESTSECRET1234567890123456";
        let sub_body = serde_json::to_string(&json!({
            "bot": "sec",
            "prompt": evil_prompt,
            "dry_run": true,
            "require_confirm": true,
        }))
        .unwrap();
        let sub_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sub_body}",
                sub_body.len()
            ),
        );
        assert_eq!(http_status(&sub_resp), 201, "{sub_resp}");
        assert!(!sub_resp.contains("TESTSECRET1234567890"));
        assert!(!sub_resp.contains("\\u001b"));
        assert!(!sub_resp.contains('\x1b'));
        let sub_json: Value = serde_json::from_str(http_body(&sub_resp)).unwrap();
        let tid = sub_json["task"]["id"].as_u64().unwrap();
        assert_eq!(sub_json["task"]["state"], "needs_confirm");

        // SSE receives needs_confirm and bot_update without secrets or OSC 52
        let sse_tail = read_sse_until(&mut sse, "event: needs_confirm", Duration::from_secs(30));
        assert!(sse_tail.contains("event: needs_confirm"), "{sse_tail}");
        assert!(!sse_tail.contains("TESTSECRET1234567890"));
        assert!(!sse_tail.contains("\\u001b"));
        assert!(!sse_tail.contains('\x1b'));

        // First confirm succeeds, second confirm conflicts (409)
        let conf_body = r#"{"choice_index":0}"#;
        let conf1 = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks/{tid}/confirm HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{conf_body}",
                conf_body.len()
            ),
        );
        assert_eq!(http_status(&conf1), 200);
        let conf2 = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks/{tid}/confirm HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{conf_body}",
                conf_body.len()
            ),
        );
        assert_eq!(http_status(&conf2), 409);

        // Reset chat advances reset_after_task_id
        let reset = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/reset-chat HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&reset), 200);
        let reset_json: Value = serde_json::from_str(http_body(&reset)).unwrap();
        assert!(reset_json["reset_after_task_id"].as_u64().unwrap() >= tid);

        drop(sse);
        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn concurrent_tui_and_web_ui_executors_share_v4_queue_and_isolate_dry_run() {
        let (base, home, addr, token, shutdown, handle, ui_exec) = setup_ui_home("dual");
        let host = format!("127.0.0.1:{}", addr.port());
        let csrf = fetch_csrf_bearer(addr, &token);
        let tui_exec =
            TaskExecutor::start_with_options(BotOrchestrator::new(home.clone()), None, true)
                .unwrap();

        let mut submitted_ids = Vec::new();
        for i in 0..4 {
            let mut mock = BTreeMap::new();
            mock.insert("sec".to_string(), format!("tui-reply-{i}"));
            let t = tui_exec
                .submit_task(
                    "sec",
                    &format!("tui task {i}"),
                    SubmitTaskOptions {
                        ask: AskOptions {
                            dry_run: true,
                            mock_replies: mock,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )
                .unwrap();
            submitted_ids.push(t.id);

            let body = serde_json::to_string(&json!({
                "bot": "sec",
                "prompt": format!("web task {i}"),
                "dry_run": true,
            }))
            .unwrap();
            let resp = send_http(
                addr,
                &format!(
                    "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            assert_eq!(http_status(&resp), 201, "{resp}");
            let v: Value = serde_json::from_str(http_body(&resp)).unwrap();
            submitted_ids.push(v["task"]["id"].as_u64().unwrap());
        }

        // Submit a confirm-gated task via Web UI and confirm it while both executors run.
        let c_body = serde_json::to_string(&json!({
            "bot": "sec",
            "prompt": "web confirm task",
            "dry_run": true,
            "require_confirm": true,
        }))
        .unwrap();
        let c_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{c_body}",
                c_body.len()
            ),
        );
        assert_eq!(http_status(&c_resp), 201);
        let cid = serde_json::from_str::<Value>(http_body(&c_resp)).unwrap()["task"]["id"]
            .as_u64()
            .unwrap();
        submitted_ids.push(cid);
        let conf_body = r#"{"choice_index":0}"#;
        let conf_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks/{cid}/confirm HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{conf_body}",
                conf_body.len()
            ),
        );
        assert_eq!(http_status(&conf_resp), 200);

        // Enqueue a LIVE task (dry_run=false); dry-run TUI and UI executors must NOT claim it.
        let live_task = BotOrchestrator::new(home.clone())
            .submit_task_headless(
                "sec",
                "live task must stay queued",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let db = home.open_db().unwrap();
            let all_done = submitted_ids.iter().all(|id| {
                db.get_task(*id)
                    .unwrap()
                    .is_some_and(|t| t.state == TaskState::Done)
            });
            if all_done {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for dual-executor tasks"
            );
            thread::sleep(Duration::from_millis(25));
        }

        // Verify zero duplicate started/completed events and zero false failures
        let db = home.open_db().unwrap();
        for id in &submitted_ids {
            let evs = db.list_task_events(*id, 0, 100).unwrap();
            let started = evs.iter().filter(|e| e.event_kind == "started").count();
            let completed = evs.iter().filter(|e| e.event_kind == "completed").count();
            assert_eq!(started, 1, "task {id} started {started} times");
            assert_eq!(completed, 1, "task {id} completed {completed} times");
        }
        // Verify N1 dry-run isolation: live task remained untouched in queued
        let live_after = db.get_task(live_task.id).unwrap().unwrap();
        assert_eq!(live_after.state, TaskState::Queued);
        drop(db);

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        tui_exec.shutdown_and_join();
        ui_exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn serve_without_enable_ui_keeps_ui_routes_disabled() {
        let base = std::env::temp_dir().join(format!("jeo-bot-ui-off-{}", random_hex(6).unwrap()));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let token = "serve-default-token-0123456789abcdef0123456789ab".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let h_c = home.clone();
        let t_c = token.clone();
        let handle = thread::spawn(move || {
            let _ = crate::serve_with_listener(h_c, listener, t_c, 60, Some(2));
        });

        let r1 = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r1), 404);
        let r2 = send_http(
            addr,
            &format!(
                "GET /v1/bots HTTP/1.1\r\nHost: {host}\r\nOrigin: http://127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\n\r\n",
                addr.port()
            ),
        );
        assert_eq!(http_status(&r2), 403);
        let _ = handle.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn adversarial_review_regressions_ansi_split_c1_bidi_headers_auth_and_mode_auto() {
        // 1. ANSI-split secret, C1 8-bit OSC/CSI, BiDi controls, unterminated ESC newline safety, active token scrub
        let active_tok = "CUSTOMACTIVEUISESSIONSECRET9876543210";
        let split_secret = "sk-ant-\x1b[0mapi03-REALSECRET1234567890";
        let scrubbed_split = sanitize_and_redact_text(split_secret, Some(active_tok));
        assert!(
            !scrubbed_split.contains("REALSECRET1234567890"),
            "{scrubbed_split}"
        );

        let c1_osc = "\u{009d}52;c;cHduZWQ=\u{009c}WARNING";
        assert_eq!(sanitize_and_redact_text(c1_osc, None), "WARNING");
        let c1_csi = "\u{009b}31mhi";
        assert_eq!(sanitize_and_redact_text(c1_csi, None), "hi");
        let esc_c1_st = "\x1b]52;c;abc\u{009c}WARNING";
        assert_eq!(sanitize_and_redact_text(esc_c1_st, None), "WARNING");
        let bidi = "safe\u{202e}spoof";
        assert_eq!(sanitize_and_redact_text(bidi, None), "safespoof");
        let unterminated = "\x1b]52;unterminated\nKEEP_LINE";
        assert_eq!(sanitize_and_redact_text(unterminated, None), "\nKEEP_LINE");
        let active_leak = format!("pasted {active_tok} here");
        let scrubbed_tok = sanitize_and_redact_text(&active_leak, Some(active_tok));
        assert!(!scrubbed_tok.contains(active_tok), "{scrubbed_tok}");

        // 2. HTTP-level regressions
        let (base, _home, addr, token, shutdown, handle, exec) = setup_ui_home("adv");
        let host = format!("127.0.0.1:{}", addr.port());
        let csrf = fetch_csrf_bearer(addr, &token);

        // Duplicate Sec-Fetch-Site / Content-Type -> 400
        let dup_sfs = send_http(
            addr,
            &format!(
                "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nSec-Fetch-Site: cross-site\r\nSec-Fetch-Site: same-origin\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&dup_sfs), 400);
        let dup_ct = send_http(
            addr,
            &format!(
                "POST /api/ui/auth HTTP/1.1\r\nHost: {host}\r\nContent-Type: text/plain\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
            ),
        );
        assert_eq!(http_status(&dup_ct), 400);

        // Whitespace-prefixed query token -> 400
        let q_space = send_http(
            addr,
            &format!("GET /api/ui/state?%20token=secret HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&q_space), 400);

        // Strict digit-only task ID rejects "+1"
        let plus_id = send_http(
            addr,
            &format!("GET /api/ui/tasks/+1 HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&plus_id), 404);

        // Invalid Bearer + valid cookie fails closed (401)
        let auth_body = format!(r#"{{"token":"{token}"}}"#);
        let auth_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/auth HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{auth_body}",
                auth_body.len()
            ),
        );
        let cookie_pair = http_header(&auth_resp, "set-cookie")
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim();
        let bad_bearer_with_cookie = send_http(
            addr,
            &format!(
                "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer wrong\r\nCookie: {cookie_pair}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&bad_bearer_with_cookie), 401);

        // Pasted active server token + ANSI-split secret scrubbed in POST /api/ui/tasks response
        let body_sec = serde_json::to_string(&json!({
            "bot": "sec",
            "prompt": format!("check {token} and sk-ant-\x1b[0mapi03-REALSECRET9999999999"),
            "dry_run": true,
        }))
        .unwrap();
        let sub_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_sec}",
                body_sec.len()
            ),
        );
        assert_eq!(http_status(&sub_resp), 201, "{sub_resp}");
        assert!(!sub_resp.contains(&token), "{sub_resp}");
        assert!(!sub_resp.contains("REALSECRET9999999999"), "{sub_resp}");

        // Mode transitions: router:coding -> pinned:openai/gpt-4o-mini -> auto (ExecutionMode::Auto, no router.json) -> router:coding -> provider=router (must reset to default!)
        for (payload, expected_mode) in [
            (r#"{"mode":"router:coding"}"#, "router:coding"),
            (
                r#"{"mode":"pinned:openai/gpt-4o-mini"}"#,
                "pinned:openai/gpt-4o-mini",
            ),
            (r#"{"mode":"auto"}"#, "auto"),
            (r#"{"mode":"router:coding"}"#, "router:coding"),
            (r#"{"provider":"router"}"#, "router:default"),
        ] {
            let r = send_http(
                addr,
                &format!(
                    "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
                    payload.len()
                ),
            );
            assert_eq!(http_status(&r), 200, "{payload} -> {r}");
            let v: Value = serde_json::from_str(http_body(&r)).unwrap();
            assert_eq!(v["execution_mode"], expected_mode, "for {payload}");
        }

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m1_auto_mode_works_without_provider_or_router_config() {
        let base = std::env::temp_dir().join(format!("jeo-bot-ui-m1-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "AutoBot".into(),
            slug: Some("auto".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let token = "test-m1-token-0123456789abcdef0123456789abcdef".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let exec = Arc::new(
            TaskExecutor::start_with_options(BotOrchestrator::new(home.clone()), None, true)
                .unwrap(),
        );
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let e_c = Arc::clone(&exec);
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let _ = serve_ui_with_listener(
                h_c,
                listener,
                addr,
                t_c,
                Some("auto".into()),
                true,
                Some(e_c),
                300,
                None,
                s_c,
            );
        });

        // 1. Omitted mode on submit
        wait_for_ui_ready(addr);
        let csrf = fetch_csrf_bearer(addr, &token);
        let b1 = r#"{"bot":"auto","prompt":"hello omitted","dry_run":true}"#;
        let r1 = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b1}",
                b1.len()
            ),
        );
        assert_eq!(http_status(&r1), 201, "{r1}");
        let v1: Value = serde_json::from_str(http_body(&r1)).unwrap();
        assert_eq!(v1["task"]["mode"], "auto");
        let id1 = v1["task"]["id"].as_u64().unwrap();

        // 2. Explicit mode: "auto" on submit
        let b2 = r#"{"bot":"auto","prompt":"hello explicit","mode":"auto","dry_run":true}"#;
        let r2 = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b2}",
                b2.len()
            ),
        );
        assert_eq!(http_status(&r2), 201, "{r2}");
        let v2: Value = serde_json::from_str(http_body(&r2)).unwrap();
        assert_eq!(v2["task"]["mode"], "auto");
        let id2 = v2["task"]["id"].as_u64().unwrap();

        // 3. Headless task with mode: "auto" (runtime == None) executes cleanly
        let headless_auto = BotOrchestrator::new(home.clone())
            .submit_task_headless(
                "auto",
                "headless auto",
                SubmitTaskOptions {
                    ask: AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    mode: Some(ExecutionMode::Auto),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(headless_auto.mode, "auto");

        // 4. POST /config {"mode":"auto"} keeps provider=null and execution_mode="auto"
        let cfg_body = r#"{"mode":"auto"}"#;
        let cfg_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/auto/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{cfg_body}",
                cfg_body.len()
            ),
        );
        assert_eq!(http_status(&cfg_resp), 200, "{cfg_resp}");
        let cfg_json: Value = serde_json::from_str(http_body(&cfg_resp)).unwrap();
        assert_eq!(cfg_json["execution_mode"], "auto");
        assert!(cfg_json["bot"]["provider"].is_null());

        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let db = home.open_db().unwrap();
            let done = [id1, id2, headless_auto.id].iter().all(|id| {
                db.get_task(*id)
                    .unwrap()
                    .is_some_and(|t| t.state == TaskState::Done)
            });
            if done {
                break;
            }
            assert!(Instant::now() < deadline, "auto-mode tasks did not finish");
            thread::sleep(Duration::from_millis(25));
        }

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m2_default_thinking_inherited_and_m3_assets_resilience_audit() {
        let base = std::env::temp_dir().join(format!("jeo-bot-ui-m2-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        home.save_router_config(&jeo_bot_types::RouterConfig {
            default_thinking: ThinkingLevel::High,
            ..Default::default()
        })
        .unwrap();
        orch.create_bot(CreateBotParams {
            name: "Inheriter".into(),
            slug: Some("inh".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let token = "test-m2-token-0123456789abcdef0123456789abcdef".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let exec = Arc::new(
            TaskExecutor::start_with_options(BotOrchestrator::new(home.clone()), None, true)
                .unwrap(),
        );
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let e_c = Arc::clone(&exec);
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let _ = serve_ui_with_listener(
                h_c,
                listener,
                addr,
                t_c,
                Some("inh".into()),
                true,
                Some(e_c),
                300,
                None,
                s_c,
            );
        });

        wait_for_ui_ready(addr);
        let st_resp = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&st_resp), 200);
        let st_json: Value = serde_json::from_str(http_body(&st_resp)).unwrap();
        let csrf = st_json["csrf_token"].as_str().unwrap().to_string();
        assert!(st_json["bots"][0]["thinking"].is_null());
        assert_eq!(st_json["bots"][0]["effective_thinking"], "high");
        assert_eq!(st_json["bots"][0]["thinking_source"], "global");

        // Omitting thinking honors router.json default_thinking=high
        let sub_body = r#"{"bot":"inh","prompt":"use default thinking","dry_run":true}"#;
        let sub_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sub_body}",
                sub_body.len()
            ),
        );
        assert_eq!(http_status(&sub_resp), 201, "{sub_resp}");
        let sub_json: Value = serde_json::from_str(http_body(&sub_resp)).unwrap();
        assert_eq!(sub_json["task"]["requested_thinking"], "high");

        // Clearing per-bot thinking override back to null restores global high
        for (payload, expected_eff, expected_bot_th) in [
            (r#"{"thinking":"low"}"#, "low", json!("low")),
            (r#"{"thinking":null}"#, "high", Value::Null),
        ] {
            let r = send_http(
                addr,
                &format!(
                    "POST /api/ui/bots/inh/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
                    payload.len()
                ),
            );
            assert_eq!(http_status(&r), 200, "{r}");
            let v: Value = serde_json::from_str(http_body(&r)).unwrap();
            assert_eq!(v["effective_thinking"], expected_eff);
            assert_eq!(v["bot"]["thinking"], expected_bot_th);
        }

        // Static JS audit for M1/M2/M3 invariants
        assert!(!UI_APP_JS.contains("dom.thinkingSelect.value || \"auto\""));
        assert!(UI_APP_JS.contains("modeVal !== \"auto\""));
        assert!(UI_APP_JS.contains("networkError"));
        assert!(UI_APP_JS.contains("finally {"));

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m4_sse_terminates_immediately_on_logout_and_ttl_expiry() {
        let base = std::env::temp_dir().join(format!("jeo-bot-ui-m4-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::Medium),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let token = "test-m4-token-0123456789abcdef0123456789abcdef".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let shutdown = Arc::new(AtomicBool::new(false));
        let ui_state = Arc::new(UiServerState::with_token_scrub(
            addr,
            Some("sec".into()),
            true,
            None,
            Arc::clone(&shutdown),
            Some(token.clone()),
        ));
        let ui_c = Arc::clone(&ui_state);
        let h_c = home.clone();
        let t_c = token.clone();
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let runtime = RuntimeIngressConfig {
                max_sse_conns: 1,
                sse_poll_interval: Duration::from_millis(40),
                sse_ping_interval: Duration::from_secs(10),
                ui: Some(ui_c),
                shutdown: Some(s_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(h_c, listener, t_c, 300, None, runtime);
        });

        let get_cookie = || {
            let body = format!(r#"{{"token":"{token}"}}"#);
            let resp = send_http(
                addr,
                &format!(
                    "POST /api/ui/auth HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            assert_eq!(http_status(&resp), 200);
            let csrf = serde_json::from_str::<Value>(http_body(&resp)).unwrap()["csrf_token"]
                .as_str()
                .unwrap()
                .to_string();
            let cookie = http_header(&resp, "set-cookie")
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .trim()
                .to_string();
            (cookie, csrf)
        };
        wait_for_ui_ready(addr);
        let bearer_csrf = fetch_csrf_bearer(addr, &token);

        // 1. Logout terminates open cookie SSE stream, blocks new events, and releases slot
        let (cookie1, csrf1) = get_cookie();
        let mut sse1 = connect_loopback_with_retry(addr);
        sse1.write_all(
            format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie1}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        sse1.flush().unwrap();
        let snap1 = read_sse_until(&mut sse1, "event: snapshot", Duration::from_secs(30));
        assert!(snap1.contains("event: snapshot"));

        let logout = send_http(
            addr,
            &format!(
                "POST /api/ui/logout HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie1}\r\nX-Jeo-Csrf-Token: {csrf1}\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&logout), 200);

        let sub_body = r#"{"bot":"sec","prompt":"secret-after-logout","dry_run":true}"#;
        let sub_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {bearer_csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sub_body}",
                sub_body.len()
            ),
        );
        assert_eq!(http_status(&sub_resp), 201);

        sse1.set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut rest1 = String::new();
        sse1.read_to_string(&mut rest1).unwrap();
        assert!(!rest1.contains("secret-after-logout"), "{rest1}");
        drop(sse1);

        // Slot released: a new SSE stream succeeds immediately (max_sse_conns = 1)
        ui_state
            .sessions
            .lock()
            .unwrap()
            .set_ttl(Duration::from_secs(3));
        let (cookie2, _csrf2) = get_cookie();
        let mut sse2 = connect_loopback_with_retry(addr);
        sse2.write_all(
            format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie2}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        sse2.flush().unwrap();
        let snap2 = read_sse_until(&mut sse2, "event: snapshot", Duration::from_secs(30));
        assert!(snap2.contains("event: snapshot"), "{snap2}");

        thread::sleep(Duration::from_millis(3_200));
        let sub_body2 = r#"{"bot":"sec","prompt":"secret-after-ttl","dry_run":true}"#;
        let sub_resp2 = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {bearer_csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sub_body2}",
                sub_body2.len()
            ),
        );
        assert_eq!(http_status(&sub_resp2), 201);

        sse2.set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut rest2 = String::new();
        sse2.read_to_string(&mut rest2).unwrap();
        assert!(!rest2.contains("secret-after-ttl"), "{rest2}");
        drop(sse2);

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn l1_l2_l4_invisible_newline_secrets_token_persistence_and_strict_csp() {
        // L4: strict script-src without 'unsafe-inline', zero inline scripts
        assert!(UI_CSP_HEADER.contains("script-src 'self';"));
        assert!(!UI_CSP_HEADER.contains("script-src 'self' 'unsafe-inline'"));
        let html_lower = UI_INDEX_HTML.to_ascii_lowercase();
        let mut search_from = 0usize;
        while let Some(rel) = html_lower[search_from..].find("<script") {
            let start = search_from + rel;
            let open_end = html_lower[start..].find('>').unwrap() + start;
            let open_tag = &html_lower[start..=open_end];
            assert!(open_tag.contains("src="), "inline script tag: {open_tag}");
            let close = html_lower[open_end + 1..].find("</script>").unwrap() + open_end + 1;
            assert!(
                html_lower[open_end + 1..close].trim().is_empty(),
                "script tag must have empty body"
            );
            search_from = close + "</script>".len();
        }

        // L1 unit checks: invisible/zero-width chars + newline-split secrets & active token
        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        for inv in [
            '\u{200B}', '\u{200D}', '\u{FEFF}', '\u{00AD}', '\u{2060}', '\u{180E}',
        ] {
            let split = format!("sk-ant-{inv}api03-INVISSECRET1234567890");
            let out = sanitize_and_redact_text(&split, Some(active_tok));
            assert!(!out.contains("INVISSECRET1234567890"), "{inv:?} -> {out}");

            let tok_split = format!("ACTIVEUISESSION{inv}TOKEN9876543210ABCDEF");
            let tok_out = sanitize_and_redact_text(&tok_split, Some(active_tok));
            assert!(!tok_out.contains(active_tok), "{inv:?} -> {tok_out}");
        }
        let nl_secret = "hello\nsk-ant-\napi03-NLSECRET1234567890\nworld";
        let nl_out = sanitize_and_redact_text(nl_secret, Some(active_tok));
        assert!(!nl_out.contains("NLSECRET1234567890"), "{nl_out}");
        assert!(
            nl_out.contains("hello") && nl_out.contains("world"),
            "{nl_out}"
        );

        let nl_tok = "prefix\nACTIVEUISESSION\nTOKEN9876543210ABCDEF\nsuffix";
        let nl_tok_out = sanitize_and_redact_text(nl_tok, Some(active_tok));
        assert!(
            !nl_tok_out.contains("TOKEN9876543210ABCDEF"),
            "{nl_tok_out}"
        );
        assert!(
            nl_tok_out.contains("prefix") && nl_tok_out.contains("suffix"),
            "{nl_tok_out}"
        );

        let nl_auth = "Authorization:\nBearer\neyJhbGciOiJIUzI1NiJ9.payload.sig";
        let nl_auth_out = sanitize_and_redact_text(nl_auth, Some(active_tok));
        assert!(
            !nl_auth_out.contains("eyJhbGciOiJIUzI1NiJ9"),
            "{nl_auth_out}"
        );

        let nl_auth_blank = "Authorization:\nBearer\n\neyJhbGciOiJIUzI1NiJ9.payload.sig";
        let nl_auth_blank_out = sanitize_and_redact_text(nl_auth_blank, Some(active_tok));
        assert!(
            !nl_auth_blank_out.contains("eyJhbGciOiJIUzI1NiJ9"),
            "{nl_auth_blank_out}"
        );

        let benign_nl = "line1\nline2\nline3";
        assert_eq!(
            sanitize_and_redact_text(benign_nl, Some(active_tok)),
            benign_nl
        );

        // L1 + L2 end-to-end HTTP + SSE + bot.json / state.db persistence checks
        let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home("l1l2");
        let host = format!("127.0.0.1:{}", addr.port());
        let csrf = fetch_csrf_bearer(addr, &token);

        // Pre-seed bot.json description with active token; /config must scrub it from response
        let mut bot_cfg = home.load_bot("sec").unwrap();
        bot_cfg.description = format!("owner pasted {token}");
        home.save_bot(&bot_cfg).unwrap();
        let scrub_cfg = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 17\r\n\r\n{{\"thinking\":\"hi\"}}"
            ),
        );
        assert_eq!(http_status(&scrub_cfg), 400);
        assert!(!scrub_cfg.contains(&token));
        let ok_cfg_body = r#"{"thinking":"high"}"#;
        let ok_cfg = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok_cfg_body}",
                ok_cfg_body.len()
            ),
        );
        assert_eq!(http_status(&ok_cfg), 200);
        assert!(!ok_cfg.contains(&token), "{ok_cfg}");

        // Reject active token in /config model and mode fields (never written to bot.json)
        let bad_model_cfg = serde_json::to_string(&json!({ "model": token })).unwrap();
        let bad_mode_cfg =
            serde_json::to_string(&json!({ "mode": format!("pinned:openai/{}", &token) })).unwrap();
        let split_tok = format!("{}\u{200B}{}", &token[..12], &token[12..]);
        let bad_split_cfg = serde_json::to_string(&json!({ "model": split_tok })).unwrap();
        for payload in [bad_model_cfg, bad_mode_cfg, bad_split_cfg] {
            let r = send_http(
                addr,
                &format!(
                    "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
                    payload.len()
                ),
            );
            assert_eq!(http_status(&r), 400, "{r}");
            assert!(!r.contains(&token), "{r}");
        }
        let disk_bot = home.load_bot("sec").unwrap();
        assert_ne!(disk_bot.model.as_deref(), Some(token.as_str()));

        // Reject active token in task submit model/mode fields (never written to state.db)
        let bad_task_model = serde_json::to_string(&json!({
            "bot": "sec",
            "prompt": "ok",
            "model": token,
            "dry_run": true,
        }))
        .unwrap();
        let r_tm = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_task_model}",
                bad_task_model.len()
            ),
        );
        assert_eq!(http_status(&r_tm), 400);
        assert!(!r_tm.contains(&token));
        let db = home.open_db().unwrap();
        assert!(db.list_tasks(None, None, 20).unwrap().is_empty());
        drop(db);

        // Open SSE and verify newline-split & invisible-char secret scrubbing in REST + SSE
        let mut sse = connect_loopback_with_retry(addr);
        sse.write_all(
            format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        sse.flush().unwrap();
        let _ = read_sse_until(&mut sse, "event: snapshot", Duration::from_secs(30));

        let nl_prompt = format!(
            "a\nsk-ant-\napi03-SSENLSECRET1234567890\n{}\u{FEFF}{}",
            &token[..10],
            &token[10..]
        );
        let sub_body = serde_json::to_string(&json!({
            "bot": "sec",
            "prompt": nl_prompt,
            "dry_run": true,
        }))
        .unwrap();
        let sub_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sub_body}",
                sub_body.len()
            ),
        );
        assert_eq!(http_status(&sub_resp), 201);
        assert!(!sub_resp.contains("SSENLSECRET1234567890"));
        assert!(!sub_resp.contains(&token));
        let sse_tail = read_sse_until(&mut sse, "event: task_update", Duration::from_secs(30));
        assert!(sse_tail.contains("event: task_update"));
        assert!(!sse_tail.contains("SSENLSECRET1234567890"));
        assert!(!sse_tail.contains(&token));

        drop(sse);
        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r2_benign_multiline_python_yaml_korean_and_headers_preserved_byte_for_byte() {
        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        let benign_cases = [
            "def f(token):\n    if not token:\n        return None\n    return token.strip()",
            "POSTGRES_PASSWORD:\n  next_key: value",
            "password:\n안내 문구입니다",
            "Authorization:\n다음 줄 일반 텍스트",
            "Use sk- format for keys in your app",
            "ASIA PACIFIC REGION 2026",
        ];
        for sample in benign_cases {
            let out = sanitize_and_redact_text(sample, Some(active_tok));
            assert_eq!(out, sample, "benign multiline text was corrupted");
        }

        // Ordinary single-line keyword secrets stay redacted via `redact_secrets`.
        let single_pw =
            sanitize_and_redact_text("password: my-real-secret-value", Some(active_tok));
        assert!(!single_pw.contains("my-real-secret-value"), "{single_pw}");
        let single_auth = sanitize_and_redact_text(
            "Authorization: Bearer realtoken1234567890",
            Some(active_tok),
        );
        assert!(
            !single_auth.contains("realtoken1234567890"),
            "{single_auth}"
        );
    }

    #[test]
    fn r2_split_tokens_prefixes_pem_jwt_and_utf8_redacted_cleanly() {
        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        let separators = [
            "\n",
            "\r\n",
            "\n\t",
            " \n ",
            "\u{2028}",
            "\u{2029}",
            "\u{200B}",
            "\u{200D}",
            "\u{FEFF}",
            "\u{00AD}",
            "\u{2060}",
            "\u{2064}",
            "\u{180E}",
            "\u{202E}",
            "\x1b[31m",
            "\x1b]52;c;abc\x07",
        ];

        for sep in separators {
            let samples: [(&str, &str); 18] = [
                ("sk-ant-", "api03-TESTSECRETR2A1B2C3"),
                ("sk-", "projTESTSECRETR2A1B2C3D4"),
                ("ghp_", "TESTSECRETR2A1B2C3D4E5F6"),
                ("gho_", "TESTSECRETR2A1B2C3D4E5F6"),
                ("ghu_", "TESTSECRETR2A1B2C3D4E5F6"),
                ("ghs_", "TESTSECRETR2A1B2C3D4E5F6"),
                ("ghr_", "TESTSECRETR2A1B2C3D4E5F6"),
                ("github_pat_", "TESTSECRETR2A1B2C3D4E5F6"),
                ("xoxb-", "12345678-TESTR2"),
                ("xoxp-", "12345678-TESTR2"),
                ("xoxa-", "12345678-TESTR2"),
                ("xoxr-", "12345678-TESTR2"),
                ("xoxs-", "12345678-TESTR2"),
                ("AIza", "TESTSECRETR2A1B2C3D4E5F6"),
                ("AKIA", "0123456789ABCDEF"),
                ("ASIA", "0123456789ABCDEF"),
                ("eyJhbGci", "OiJIUzI1NiJ9.payload12.sig34"),
                ("ACTIVEUISESSION", "TOKEN9876543210ABCDEF"),
            ];
            for (head, tail) in samples {
                let text = format!("한글{head}{sep}{tail}🔥🚀");
                let out = sanitize_and_redact_text(&text, Some(active_tok));
                assert!(
                    !out.contains(tail),
                    "sep={sep:?} head={head} leaked tail -> {out}"
                );
                assert!(out.contains("한글") && out.contains("🔥🚀"), "{out}");
            }

            let tok_split = format!("한글ACTIVEUISESSION{sep}TOKEN9876543210ABCDEF🔥");
            assert!(
                contains_active_token(&tok_split, active_tok),
                "contains_active_token missed sep={sep:?}"
            );
        }

        // Split PEM private key block (including adjacent Korean/emoji UTF-8)
        let pem = "한글-----BEGIN RSA\n\tPRIVATE KEY-----\nMIIEowIBAAKCAQEA\u{2028}TESTPEMBODY12345\n-----END RSA\u{200B}PRIVATE KEY-----🚀";
        let pem_out = sanitize_and_redact_text(pem, Some(active_tok));
        assert!(!pem_out.contains("TESTPEMBODY12345"), "{pem_out}");
        assert!(
            pem_out.contains("한글") && pem_out.contains("🚀"),
            "{pem_out}"
        );

        // Truncated PEM private key block fails closed
        let pem_trunc = "prefix\n-----BEGIN PRIVATE KEY-----\nMIIEowIBAAKCAQEATRUNCPEM12345";
        let pem_trunc_out = sanitize_and_redact_text(pem_trunc, Some(active_tok));
        assert!(!pem_trunc_out.contains("TRUNCPEM12345"), "{pem_trunc_out}");
        assert!(pem_trunc_out.contains("prefix"), "{pem_trunc_out}");
    }

    #[test]
    fn r2_linear_performance_60k_short_lines_and_30x400_sse_snapshots() {
        // What must not come back is work that grows with the square of the text. A limit in
        // seconds says more about the load of the machine than about that, so this compares
        // two sizes: four times the text takes about 4 times as long when it is linear, and 16
        // times when it is quadratic. Other programs only ever make a run slower, so the
        // fastest of several runs is the honest one, and one good comparison is enough.
        fn assert_linear(what: &str, small: &dyn Fn(), four_times: &dyn Fn()) {
            let fastest = |run: &dyn Fn()| {
                let runs = (0..3).map(|_| {
                    let start = Instant::now();
                    run();
                    start.elapsed()
                });
                runs.min().unwrap().as_secs_f64()
            };
            let mut seen = Vec::new();
            for _ in 0..5 {
                let growth = fastest(four_times) / fastest(small);
                if growth < 8.0 {
                    return;
                }
                seen.push(growth);
            }
            panic!("{what}: 4 times the text took {seen:.1?} times as long");
        }

        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        const SHORT_PATTERNS: [&str; 4] = ["k:\n", "v:\n", "t:\n", "p:\n"];
        let short_lines = |count: usize| {
            let lines = SHORT_PATTERNS.repeat(count / SHORT_PATTERNS.len()).concat();
            move || {
                let out = sanitize_and_redact_text(&lines, Some(active_tok));
                assert_eq!(out, lines, "benign lines must be untouched");
            }
        };
        assert_linear(
            "60k short lines",
            &short_lines(15_000),
            &short_lines(60_000),
        );

        let snapshots = |lines: usize| {
            let mut body = String::new();
            for idx in 0..lines {
                match idx % 4 {
                    0 => body.push_str("token:\n"),
                    1 => body.push_str("password:\n"),
                    2 => body.push_str("Authorization:\n"),
                    _ => body.push_str("안내 문구 일반 텍스트 line ok\n"),
                }
            }
            let snapshot = json!({
                "tasks": [{
                    "id": 1,
                    "prompt": body,
                    "result_text": "normal reply\nnext line",
                }]
            });
            move || {
                for _ in 0..30 {
                    let out = sanitize_and_redact_json(&snapshot, Some(active_tok));
                    assert_eq!(out["tasks"][0]["prompt"].as_str(), Some(body.as_str()));
                }
            }
        };
        assert_linear("30 SSE snapshots", &snapshots(400), &snapshots(1_600));
    }

    #[test]
    fn r3_m1_complete_keys_and_jwt_never_swallow_following_secret_assignments() {
        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        let ghp_tail = "Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0UvWxYz";
        let sk_tail = "proj-Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0UvWxYz";
        let jwt_head = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";
        let jwt_body = "eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IlRlc3RVc2VyIn0";
        let jwt_sig = "SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        let jwt = format!("{jwt_head}.{jwt_body}.{jwt_sig}");

        let cases = [
            (
                format!("ghp_{ghp_tail}\nDB_PASSWORD=hunter2hunter2"),
                ghp_tail,
            ),
            (
                format!("sk-{sk_tail}\nDB_PASSWORD: hunter2hunter2"),
                sk_tail,
            ),
            (format!("{jwt}\nCLIENT_SECRET=hunter2hunter2"), jwt_sig),
            (
                format!("ghp_{ghp_tail}\n\nDB_PASSWORD=hunter2hunter2"),
                ghp_tail,
            ),
            (
                format!("- ghp_{ghp_tail}\n- DB_PASSWORD=hunter2hunter2"),
                ghp_tail,
            ),
            (
                format!("Here is ghp_{ghp_tail}.\ndb_password=hunter2hunter2"),
                ghp_tail,
            ),
            (
                format!("Here is ghp_{ghp_tail}. db_password=hunter2hunter2"),
                ghp_tail,
            ),
        ];

        for (input, key_tail) in cases {
            let out = sanitize_and_redact_text(&input, Some(active_tok));
            assert!(
                !out.contains("hunter2hunter2"),
                "leaked DB/client secret for {input:?} -> {out:?}"
            );
            assert!(
                !out.contains(key_tail),
                "leaked key tail for {input:?} -> {out:?}"
            );
        }

        // Complete key followed by a benign next line must not swallow the benign line.
        let benign_after = format!("ghp_{ghp_tail}\nBenignNextLineValue123");
        let benign_after_out = sanitize_and_redact_text(&benign_after, Some(active_tok));
        assert!(!benign_after_out.contains(ghp_tail), "{benign_after_out:?}");
        assert!(
            benign_after_out.contains("BenignNextLineValue123"),
            "{benign_after_out:?}"
        );

        // Normal prose after variable-length key and JWT must survive while keys are redacted.
        let prose_after_sk = format!("sk-{sk_tail}\nNext line has normal prose.");
        let prose_after_sk_out = sanitize_and_redact_text(&prose_after_sk, Some(active_tok));
        assert!(
            !prose_after_sk_out.contains(sk_tail),
            "{prose_after_sk_out:?}"
        );
        assert!(
            prose_after_sk_out.contains("Next line has normal prose."),
            "{prose_after_sk_out:?}"
        );

        let prose_after_jwt = format!("{jwt}\nNext line has normal prose.");
        let prose_after_jwt_out = sanitize_and_redact_text(&prose_after_jwt, Some(active_tok));
        assert!(
            !prose_after_jwt_out.contains(jwt_sig),
            "{prose_after_jwt_out:?}"
        );
        assert!(
            prose_after_jwt_out.contains("Next line has normal prose."),
            "{prose_after_jwt_out:?}"
        );

        // Assignment whose value splits across a newline still redacts both lines.
        let split_assign = "api_key: sk-ant-\napi03-SPLITSECRET1234567890";
        let split_assign_out = sanitize_and_redact_text(split_assign, Some(active_tok));
        assert!(
            !split_assign_out.contains("SPLITSECRET1234567890"),
            "{split_assign_out:?}"
        );
    }

    #[test]
    fn r3_m2_locale_lists_and_bare_prefix_prose_preserved_byte_for_byte() {
        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        let benign_cases = [
            "cs-CZ\nsk-SK\nsl-SI\nes-ES\nde-DE\nfr-FR\nit-IT",
            "- en-US\n- sk-SK\n- sl-SI\n- sv-SE\n- tr-TR",
            "keys start with sk-\nAuthenticationMiddleware should validate",
            "tokens use ghp_\nclassic_personal_access_tokens only",
            "sk-SK sl-SI es-ES de-DE",
            "sk-SK\n1234567890123456",
            "tokens use ghp_ classic_personal_access_tokens only",
        ];
        for sample in benign_cases {
            let out = sanitize_and_redact_text(sample, Some(active_tok));
            assert_eq!(out, sample, "benign locale/prose case was corrupted");
        }

        // Genuine split secrets (including digitless high-entropy mixed-case) stay redacted.
        let real_split_ghp = "my token is ghp_\n1234567890abcdef1234";
        let ghp_out = sanitize_and_redact_text(real_split_ghp, Some(active_tok));
        assert!(!ghp_out.contains("1234567890abcdef1234"), "{ghp_out:?}");
        assert!(ghp_out.contains("my token is"), "{ghp_out:?}");

        let real_split_mixed = "sk-proj-\nAbCdEfGhIjKlMnOpQrStUvWx";
        let mixed_out = sanitize_and_redact_text(real_split_mixed, Some(active_tok));
        assert!(
            !mixed_out.contains("AbCdEfGhIjKlMnOpQrStUvWx"),
            "{mixed_out:?}"
        );
    }

    #[test]
    fn r3_l1_long_split_jwt_over_2048_chars_and_45k_eyj_linear_perf() {
        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        let header = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";
        let payload_unit = "AbCdEf0123456789_-"; // 18 bytes
        let payload = payload_unit.repeat(148); // 2,664 bytes (~2.7 KB total JWT)
        let sig = "ZyXwVuTsRqPoNmLkJiHgFeDcBa9876543210_-ABCDE"; // 43 bytes
        assert!(header.len() + 1 + payload.len() + 1 + sig.len() > 2600);

        for sep in ["\n", "\n\t", "\u{2028}"] {
            let single_split = format!(
                "PREFIX_OK {header}.{p1}{sep}{p2}.{sig} SUFFIX_OK",
                p1 = &payload[..1200],
                p2 = &payload[1200..],
            );
            let out_single = sanitize_and_redact_text(&single_split, Some(active_tok));
            assert!(!out_single.contains(&payload[..40]), "{sep:?}");
            assert!(!out_single.contains(&payload[1200..1240]), "{sep:?}");
            assert!(!out_single.contains(sig), "{sep:?}");
            assert!(
                out_single.contains("PREFIX_OK") && out_single.contains("SUFFIX_OK"),
                "{sep:?} -> {out_single:?}"
            );

            let mut wrapped_payload = String::new();
            for chunk in payload.as_bytes().chunks(64) {
                if !wrapped_payload.is_empty() {
                    wrapped_payload.push_str(sep);
                }
                wrapped_payload.push_str(std::str::from_utf8(chunk).unwrap());
            }
            let wrapped = format!("PREFIX_OK {header}.{wrapped_payload}.{sig} SUFFIX_OK");
            let out_wrapped = sanitize_and_redact_text(&wrapped, Some(active_tok));
            assert!(!out_wrapped.contains(&payload[..40]), "wrapped {sep:?}");
            assert!(
                !out_wrapped.contains(&payload[payload.len() - 40..]),
                "wrapped {sep:?}"
            );
            assert!(!out_wrapped.contains(sig), "wrapped {sep:?}");
            assert!(
                out_wrapped.contains("PREFIX_OK") && out_wrapped.contains("SUFFIX_OK"),
                "wrapped {sep:?} -> {out_wrapped:?}"
            );
        }

        // 45,000 lines of `eyJ` must complete in linear time.
        let eyj_45k = "eyJ\n".repeat(45_000);
        let t0 = Instant::now();
        let eyj_out = sanitize_and_redact_text(&eyj_45k, Some(active_tok));
        let eyj_elapsed = t0.elapsed();
        assert_eq!(eyj_out, eyj_45k, "45k eyJ lines must be untouched");
        eprintln!(
            "r3_perf 45k eyJ lines ({} bytes): {:.2} ms",
            eyj_45k.len(),
            eyj_elapsed.as_secs_f64() * 1000.0
        );
        assert!(
            eyj_elapsed < Duration::from_secs(10),
            "45k eyJ lines exceeded 10s budget: {eyj_elapsed:?}"
        );

        // Adversarial ~45 KB `eyJ` + periodic non-matching dots payload stays linear.
        let adv_eyj = "eyJ\n.abcd.xy ".repeat(3_500);
        let t1 = Instant::now();
        let adv_out = sanitize_and_redact_text(&adv_eyj, Some(active_tok));
        let adv_elapsed = t1.elapsed();
        assert_eq!(adv_out, adv_eyj, "adversarial eyJ+dots must be untouched");
        eprintln!(
            "r3_perf adversarial eyJ+dots ({} bytes): {:.2} ms",
            adv_eyj.len(),
            adv_elapsed.as_secs_f64() * 1000.0
        );
        assert!(
            adv_elapsed < Duration::from_secs(10),
            "adversarial eyJ+dots exceeded 10s budget: {adv_elapsed:?}"
        );
    }

    #[test]
    fn r4_m1_late_split_keys_and_jwt_signature_tails_zero_leaks() {
        let active_tok = "ACTIVEUISESSIONTOKEN9876543210ABCDEF";
        let assert_no_12char_window = |out: &str, tail: &str, ctx: &str| {
            assert!(!out.contains(tail), "{ctx}: leaked full tail -> {out:?}");
            for win in tail.as_bytes().windows(12) {
                let s = std::str::from_utf8(win).unwrap();
                assert!(!out.contains(s), "{ctx}: leaked window {s:?} -> {out:?}");
            }
        };

        // 1. Canonical R4-M1 repro: see ghp_<20>\n<16> end -> see [redacted] end
        let ghp_late = "see ghp_Ab1Cd2Ef3Gh4Ij5Kl6Mn\n7Op8Qr9St0UvWxYz end";
        let ghp_late_out = sanitize_and_redact_text(ghp_late, Some(active_tok));
        assert_eq!(ghp_late_out, "see [redacted] end");

        // 2. 108-char sk-ant- wrapped at 80 cols (standalone and followed by normal prose)
        let sk_ant_108 = format!(
            "sk-ant-api03-{}7Op8Qr9St0UvWxY",
            "Ab1Cd2Ef3Gh4Ij5Kl6Mn".repeat(4)
        );
        assert_eq!(sk_ant_108.len(), 108);
        let sk_ant_wrap = format!("{}\n{}", &sk_ant_108[..80], &sk_ant_108[80..]);
        let sk_ant_wrap_out = sanitize_and_redact_text(&sk_ant_wrap, Some(active_tok));
        assert_no_12char_window(&sk_ant_wrap_out, &sk_ant_108[80..], "sk-ant-108 wrap");

        let sk_ant_wrap_prose = format!("{sk_ant_wrap}\nNext line has normal prose.");
        let sk_ant_wrap_prose_out = sanitize_and_redact_text(&sk_ant_wrap_prose, Some(active_tok));
        assert_no_12char_window(
            &sk_ant_wrap_prose_out,
            &sk_ant_108[80..],
            "sk-ant-108 wrap+prose",
        );
        assert!(
            sk_ant_wrap_prose_out.contains("Next line has normal prose."),
            "{sk_ant_wrap_prose_out:?}"
        );

        // 3. Full late-split matrix across 8 kinds x 5 separators
        let late_cases: [(&str, &str, &str); 8] = [
            (
                "sk-ant-",
                "sk-ant-api03-Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op",
                "8Qr9St0UvWxYzAb1Cd2Ef3Gh4Ij5",
            ),
            (
                "sk-proj-",
                "sk-proj-Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9",
                "St0UvWxYzAb1Cd2Ef3Gh4Ij5Kl6M",
            ),
            (
                "sk-",
                "sk-Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0Uv",
                "WxYzAb1Cd2Ef3Gh4Ij5Kl6Mn7Op8",
            ),
            ("ghp_", "ghp_Ab1Cd2Ef3Gh4Ij5Kl6Mn", "7Op8Qr9St0UvWxYz"),
            ("gho_", "gho_Ab1Cd2Ef3Gh4Ij5Kl6Mn", "7Op8Qr9St0UvWxYz"),
            (
                "github_pat_",
                "github_pat_Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0UvWxYzAb1Cd2",
                "Ef3Gh4Ij5Kl6Mn7Op8Qr9St0UvWxYzAb1Cd2Ef3",
            ),
            (
                "xoxb-",
                "xoxb-123456789012-123456789012-Ab1Cd2Ef",
                "3Gh4Ij5Kl6Mn7Op8Qr9S",
            ),
            ("AIza", "AIzaAb1Cd2Ef3Gh4Ij5Kl6Mn7O", "p8Qr9St0UvWxY"),
        ];
        for sep in ["\n", "\r\n", "\n\t", "\u{2028}", "\u{2029}"] {
            for (label, head, tail) in late_cases {
                let text = format!("see {head}{sep}{tail} end");
                let out = sanitize_and_redact_text(&text, Some(active_tok));
                let ctx = format!("{label} sep={sep:?}");
                assert_no_12char_window(&out, tail, &ctx);
                assert!(
                    out.contains("see ") && out.contains(" end"),
                    "{ctx}: lost surrounding text -> {out:?}"
                );
            }
        }

        // 4. 2.7 KB JWT split inside signature and wrapped every 76 chars (incl. 4-char final line)
        let header = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";
        let payload = "AbCdEf0123456789_-".repeat(148);
        let sig = "ZyXwVuTsRqPoNmLkJiHgFeDcBa9876543210_-ABCDE";
        for sep in ["\n", "\t", "\u{2028}"] {
            let sig_split = format!(
                "PREFIX_OK {header}.{payload}.{s1}{sep}{s2} SUFFIX_OK",
                s1 = &sig[..20],
                s2 = &sig[20..],
            );
            let out = sanitize_and_redact_text(&sig_split, Some(active_tok));
            assert_no_12char_window(&out, &sig[..20], &format!("jwt sig1 sep={sep:?}"));
            assert_no_12char_window(&out, &sig[20..], &format!("jwt sig2 sep={sep:?}"));
            assert!(
                out.contains("PREFIX_OK") && out.contains("SUFFIX_OK"),
                "jwt sig sep={sep:?} -> {out:?}"
            );
        }

        let jwt_2745 = format!("{header}.{payload}.{sig}");
        let jwt_short_final = format!("{header}.{}.{sig}", &payload[..payload.len() - 5]);
        assert_eq!(jwt_short_final.len() % 76, 4);
        for (label, jwt_raw) in [("jwt76", jwt_2745), ("jwt76_tail4", jwt_short_final)] {
            let mut wrapped = String::new();
            for chunk in jwt_raw.as_bytes().chunks(76) {
                if !wrapped.is_empty() {
                    wrapped.push('\n');
                }
                wrapped.push_str(std::str::from_utf8(chunk).unwrap());
            }
            let input = format!("PREFIX_OK {wrapped} SUFFIX_OK");
            let out = sanitize_and_redact_text(&input, Some(active_tok));
            assert_no_12char_window(&out, &sig[..20], label);
            assert_no_12char_window(&out, &sig[20..], label);
            assert!(
                !out.contains(&sig[sig.len() - 4..]),
                "{label}: leaked final 4 signature chars -> {out:?}"
            );
            assert!(
                out.contains("PREFIX_OK") && out.contains("SUFFIX_OK"),
                "{label} -> {out:?}"
            );
        }

        // 5. Exact fixed-length boundary stops cleanly before BenignNextLineValue123
        let ghp_36 = "Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0UvWxYz";
        assert_eq!(ghp_36.len(), 36);
        let ghp_fixed_out = sanitize_and_redact_text(
            &format!("ghp_{ghp_36}\nBenignNextLineValue123"),
            Some(active_tok),
        );
        assert!(!ghp_fixed_out.contains(ghp_36), "{ghp_fixed_out:?}");
        assert!(
            ghp_fixed_out.contains("BenignNextLineValue123"),
            "{ghp_fixed_out:?}"
        );

        let aiza_35 = "Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0UvWxY";
        assert_eq!(aiza_35.len(), 35);
        let aiza_fixed_out = sanitize_and_redact_text(
            &format!("AIza{aiza_35}\nBenignNextLineValue123"),
            Some(active_tok),
        );
        assert!(!aiza_fixed_out.contains(aiza_35), "{aiza_fixed_out:?}");
        assert!(
            aiza_fixed_out.contains("BenignNextLineValue123"),
            "{aiza_fixed_out:?}"
        );
    }

    #[test]
    fn phase_c_redteam_origin_csrf_method_sse_budget_and_logout_evolve_close() {
        let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home("pc-sec");
        let port = addr.port();
        let host = format!("127.0.0.1:{port}");
        let csrf = fetch_csrf_bearer(addr, &token);

        // Seed ontology v1 -> v2 so rollback target exists
        let s1_ver = {
            let kg = BotOrchestrator::new(home.clone()).open_kg().unwrap();
            let _ = kg.ensure_bootstrap_ontology("sec").unwrap();
            let s1 = kg
                .record_ontology_snapshot("sec", "v1-phase-c-snap", None, "owner")
                .unwrap();
            let _ = kg
                .add_ontology_type("sec", "WidgetPhaseC", None, &[])
                .unwrap();
            let _ = kg
                .record_ontology_snapshot("sec", "v2-widget", Some(s1.version), "owner")
                .unwrap();
            s1.version
        };

        let rb_payload = format!(r#"{{"bot":"sec","version":{s1_ver}}}"#);
        let all_phase_c_routes = [
            ("GET", "/api/ui/evolve/overview", ""),
            ("GET", "/api/ui/evolve/jev", ""),
            ("GET", "/api/ui/evolve/ontology", ""),
            ("GET", "/api/ui/evolve/skills", ""),
            ("GET", "/api/ui/evolve/skills/text", ""),
            ("GET", "/api/ui/evolve/cua", ""),
            (
                "POST",
                "/api/ui/evolve/ontology/rollback",
                rb_payload.as_str(),
            ),
            (
                "POST",
                "/api/ui/evolve/skills/decision",
                r#"{"bot":"sec","skill":"s","action":"approve","owner_confirmed":true,"expected_content_sha256":"0000000000000000000000000000000000000000000000000000000000000000"}"#,
            ),
            (
                "POST",
                "/api/ui/evolve/skills/restore",
                r#"{"bot":"sec","batch_id":"b","owner_confirmed":true,"expected_content_sha256":"0000000000000000000000000000000000000000000000000000000000000000"}"#,
            ),
        ];

        let bad_origins = [
            "https://evil.example".to_string(),
            "http://127.0.0.1.evil.test".to_string(),
            format!("http://127.0.0.1.evil.test:{port}"),
            "http://localhost:9999".to_string(),
        ];
        for (method, path, body) in all_phase_c_routes {
            for origin in &bad_origins {
                let req = format!(
                    "{method} {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let resp = send_http(addr, &req);
                assert_eq!(
                    http_status(&resp),
                    403,
                    "{method} {path} origin={origin} -> {resp}"
                );
                assert_security_headers(&resp);
            }
            let sfs_req = format!(
                "{method} {path} HTTP/1.1\r\nHost: {host}\r\nSec-Fetch-Site: cross-site\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            assert_eq!(http_status(&send_http(addr, &sfs_req)), 403, "sfs {path}");
        }

        // Mutating routes reject GET with 405; read-only evolve routes reject POST with 405
        for p in [
            "/api/ui/logout",
            "/api/ui/evolve/ontology/rollback",
            "/api/ui/evolve/skills/decision",
            "/api/ui/evolve/skills/restore",
        ] {
            let resp = send_http(
                addr,
                &format!(
                    "GET {p} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&resp), 405, "GET {p} must be 405");
        }
        for p in [
            "/api/ui/evolve/overview",
            "/api/ui/evolve/jev",
            "/api/ui/evolve/ontology",
            "/api/ui/evolve/skills",
            "/api/ui/evolve/skills/text",
            "/api/ui/evolve/cua",
        ] {
            let resp = send_http(
                addr,
                &format!(
                    "POST {p} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Length: 0\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&resp), 405, "POST {p} must be 405");
        }

        // Missing/wrong/mismatched-dual CSRF headers -> 403 on ALL mutating POST routes
        for p in [
            "/api/ui/logout",
            "/api/ui/tasks",
            "/api/ui/tasks/1/confirm",
            "/api/ui/tasks/1/cancel",
            "/api/ui/bots/sec/config",
            "/api/ui/bots/sec/reset-chat",
            "/api/ui/evolve/ontology/rollback",
            "/api/ui/evolve/skills/decision",
            "/api/ui/evolve/skills/restore",
        ] {
            let no_csrf = send_http(
                addr,
                &format!(
                    "POST {p} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
                ),
            );
            assert_eq!(http_status(&no_csrf), 403, "missing CSRF on {p}");
            let bad_dual = send_http(
                addr,
                &format!(
                    "POST {p} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nX-CSRF-Token: wrong\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
                ),
            );
            assert_eq!(http_status(&bad_dual), 403, "mismatched dual CSRF on {p}");
        }

        // Cookie logout immediately terminates SSE so evolve_update is never delivered
        let auth_body = format!(r#"{{"token":"{token}"}}"#);
        let auth_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/auth HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{auth_body}",
                auth_body.len()
            ),
        );
        let cookie_csrf = serde_json::from_str::<Value>(http_body(&auth_resp)).unwrap()
            ["csrf_token"]
            .as_str()
            .unwrap()
            .to_string();
        let cookie_pair = http_header(&auth_resp, "set-cookie")
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim()
            .to_string();
        let mut sse = connect_loopback_with_retry(addr);
        sse.write_all(
            format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie_pair}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        sse.flush().unwrap();
        let snap = read_sse_until(&mut sse, "event: snapshot", Duration::from_secs(30));
        assert!(
            snap.contains("\"evolve\""),
            "snapshot must include evolve: {snap}"
        );
        let logout = send_http(
            addr,
            &format!(
                "POST /api/ui/logout HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie_pair}\r\nX-Jeo-Csrf-Token: {cookie_csrf}\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&logout), 200);
        let rb_body = format!(r#"{{"bot":"sec","version":{s1_ver}}}"#);
        let rb_resp = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/ontology/rollback HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{rb_body}",
                rb_body.len()
            ),
        );
        assert_eq!(http_status(&rb_resp), 200, "{rb_resp}");
        sse.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut after = String::new();
        let _ = sse.read_to_string(&mut after);
        assert!(
            !after.contains("evolve_update"),
            "logged-out SSE leaked evolve_update: {after}"
        );
        drop(sse);

        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn phase_c_redteam_skill_hitl_ontology_rollback_fail_closed_and_sse_updates() {
        let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home("pc-hitl");
        let host = format!("127.0.0.1:{}", addr.port());
        let csrf = fetch_csrf_bearer(addr, &token);
        let skills_root = home.bot_dir("sec").join("skills");
        let promo_dir = skills_root.join("promo-skill");
        fs::create_dir_all(&promo_dir).unwrap();
        let valid_md = "---\nname: promo-skill\ndescription: Safe declarative test skill\n---\nSummarize notes cleanly.\n";
        fs::write(promo_dir.join("SKILL.md"), valid_md).unwrap();

        let (promo_sha, q_retire_sha, qr_batch_id, qr_sha, dr_sha, prot_sha, live_sha, s1_ver) = {
            let kg = BotOrchestrator::new(home.clone()).open_kg().unwrap();
            let _ = kg.ensure_bootstrap_ontology("sec").unwrap();
            let s1 = kg
                .record_ontology_snapshot("sec", "v1-phase-c-snap", None, "owner")
                .unwrap();
            let _ = kg.add_ontology_type("sec", "AlphaType", None, &[]).unwrap();
            let _ = kg
                .record_ontology_snapshot("sec", "v2-alpha", Some(s1.version), "owner")
                .unwrap();
            let insp = kg.inspect_skill_dir_lint(
                &skills_root,
                "promo-skill",
                jeo_bot_policy::SkillOrigin::AutoLearned,
            );
            let promo_hash = insp.on_disk_sha256.expect("valid declarative skill hash");
            let rec = kg
                .register_skill(
                    "sec",
                    "promo-skill",
                    "Safe declarative test skill",
                    jeo_bot_policy::SkillState::NeedsConfirm,
                    jeo_bot_policy::ConfirmIntent::PromoteToActive,
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                    "standard",
                    false,
                    false,
                    &promo_hash,
                    None,
                )
                .unwrap();
            kg.record_skill_eval_run(
                &rec.id,
                &"c".repeat(64),
                0,
                9500,
                9200,
                400,
                Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
                true,
            )
            .unwrap();

            // Seed unmet 14d retire candidate (`q-skill`)
            let qdir = skills_root.join("q-skill");
            fs::create_dir_all(&qdir).unwrap();
            fs::write(
                qdir.join("SKILL.md"),
                "---\nname: q-skill\ndescription: Q skill\n---\nBody.\n",
            )
            .unwrap();
            let q_hash = kg
                .inspect_skill_dir_lint(
                    &skills_root,
                    "q-skill",
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                )
                .on_disk_sha256
                .expect("q-skill hash");
            let _ = kg
                .register_skill(
                    "sec",
                    "q-skill",
                    "Q skill",
                    jeo_bot_policy::SkillState::Active,
                    jeo_bot_policy::ConfirmIntent::NoConfirm,
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                    "standard",
                    false,
                    false,
                    &q_hash,
                    None,
                )
                .unwrap();
            let manifest = kg
                .quarantine_skill("sec", &skills_root, "q-skill", "drift")
                .unwrap();
            let _ = kg
                .register_skill(
                    "sec",
                    "q-skill",
                    "Q skill",
                    jeo_bot_policy::SkillState::NeedsConfirm,
                    jeo_bot_policy::ConfirmIntent::PermanentRetire,
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                    "standard",
                    false,
                    false,
                    &manifest.content_sha256,
                    None,
                )
                .unwrap();

            // Separate quarantined skill kept in `quarantined` state for restore endpoint tests
            let qrdir = skills_root.join("q-restore-skill");
            fs::create_dir_all(&qrdir).unwrap();
            fs::write(
                qrdir.join("SKILL.md"),
                "---\nname: q-restore-skill\ndescription: Restore target\n---\nBody.\n",
            )
            .unwrap();
            let qr_hash = kg
                .inspect_skill_dir_lint(
                    &skills_root,
                    "q-restore-skill",
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                )
                .on_disk_sha256
                .expect("q-restore-skill hash");
            let _ = kg
                .register_skill(
                    "sec",
                    "q-restore-skill",
                    "Restore target",
                    jeo_bot_policy::SkillState::Active,
                    jeo_bot_policy::ConfirmIntent::NoConfirm,
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                    "standard",
                    false,
                    false,
                    &qr_hash,
                    None,
                )
                .unwrap();
            let qr_manifest = kg
                .quarantine_skill("sec", &skills_root, "q-restore-skill", "check_restore")
                .unwrap();

            // Defer/reject candidate skill (`defer-reject-skill`)
            let drdir = skills_root.join("defer-reject-skill");
            fs::create_dir_all(&drdir).unwrap();
            fs::write(
                drdir.join("SKILL.md"),
                "---\nname: defer-reject-skill\ndescription: Defer and reject test\n---\nBody.\n",
            )
            .unwrap();
            let dr_hash = kg
                .inspect_skill_dir_lint(
                    &skills_root,
                    "defer-reject-skill",
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                )
                .on_disk_sha256
                .expect("defer-reject-skill hash");
            let _ = kg
                .register_skill(
                    "sec",
                    "defer-reject-skill",
                    "Defer and reject test",
                    jeo_bot_policy::SkillState::NeedsConfirm,
                    jeo_bot_policy::ConfirmIntent::PromoteToActive,
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                    "standard",
                    false,
                    false,
                    &dr_hash,
                    None,
                )
                .unwrap();

            // Protected skill & live-refs skill (must fail closed on permanent_retire)
            let p_hash = "d".repeat(64);
            let l_hash = "e".repeat(64);
            let _ = kg
                .register_skill(
                    "sec",
                    "prot-skill",
                    "Protected skill",
                    jeo_bot_policy::SkillState::NeedsConfirm,
                    jeo_bot_policy::ConfirmIntent::PermanentRetire,
                    jeo_bot_policy::SkillOrigin::HumanAuthored,
                    "protected",
                    true,
                    false,
                    &p_hash,
                    None,
                )
                .unwrap();
            let _ = kg
                .register_skill(
                    "sec",
                    "live-skill",
                    "Live-ref skill",
                    jeo_bot_policy::SkillState::NeedsConfirm,
                    jeo_bot_policy::ConfirmIntent::PermanentRetire,
                    jeo_bot_policy::SkillOrigin::AutoLearned,
                    "standard",
                    false,
                    true,
                    &l_hash,
                    None,
                )
                .unwrap();
            (
                rec.content_sha256,
                manifest.content_sha256,
                qr_manifest.batch_id,
                qr_manifest.content_sha256,
                dr_hash,
                p_hash,
                l_hash,
                s1.version,
            )
        };

        // Open SSE before HITL transitions
        let mut sse = connect_loopback_with_retry(addr);
        sse.write_all(
            format!("GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        sse.flush().unwrap();
        let _ = read_sse_until(&mut sse, "event: snapshot", Duration::from_secs(30));

        // 1. owner_confirmed=false rejected (403)
        let body_no_owner = serde_json::to_string(&json!({
            "bot": "sec",
            "skill": "promo-skill",
            "action": "approve",
            "owner_confirmed": false,
            "expected_content_sha256": promo_sha,
        }))
        .unwrap();
        let r_no_owner = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/decision HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_no_owner}",
                body_no_owner.len()
            ),
        );
        assert_eq!(http_status(&r_no_owner), 403, "{r_no_owner}");

        // 2. TOCTOU hash mismatch rejected (409)
        let wrong_sha = "b".repeat(64);
        let body_bad_sha = serde_json::to_string(&json!({
            "bot": "sec",
            "skill": "promo-skill",
            "action": "approve",
            "owner_confirmed": true,
            "expected_content_sha256": wrong_sha,
        }))
        .unwrap();
        let r_bad_sha = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/decision HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_bad_sha}",
                body_bad_sha.len()
            ),
        );
        assert_eq!(http_status(&r_bad_sha), 409, "{r_bad_sha}");

        // 3. Unmet 14d quarantine grace period, protected skill, and live-refs rejected on permanent_retire
        for (skill_name, sha) in [
            ("q-skill", q_retire_sha.as_str()),
            ("prot-skill", prot_sha.as_str()),
            ("live-skill", live_sha.as_str()),
        ] {
            let body_retire = serde_json::to_string(&json!({
                "bot": "sec",
                "skill": skill_name,
                "action": "approve",
                "owner_confirmed": true,
                "expected_content_sha256": sha,
            }))
            .unwrap();
            let r_retire = send_http(
                addr,
                &format!(
                    "POST /api/ui/evolve/skills/decision HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_retire}",
                    body_retire.len()
                ),
            );
            assert!(
                matches!(http_status(&r_retire), 403 | 409),
                "{skill_name} -> {r_retire}"
            );
        }

        // 4. Tampering with .sh script fails closed even with matching DB sha
        fs::write(promo_dir.join("run.sh"), "#!/bin/sh\necho nope\n").unwrap();
        let body_approve = serde_json::to_string(&json!({
            "bot": "sec",
            "skill": "promo-skill",
            "action": "approve",
            "owner_confirmed": true,
            "expected_content_sha256": promo_sha,
        }))
        .unwrap();
        let r_tamper = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/decision HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_approve}",
                body_approve.len()
            ),
        );
        assert_eq!(http_status(&r_tamper), 409, "{r_tamper}");
        fs::remove_file(promo_dir.join("run.sh")).unwrap();

        // 5. Valid owner-confirmed approve succeeds -> active + SSE evolve_update
        let r_ok = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/decision HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_approve}",
                body_approve.len()
            ),
        );
        assert_eq!(http_status(&r_ok), 200, "{r_ok}");
        let ok_json: Value = serde_json::from_str(http_body(&r_ok)).unwrap();
        assert_eq!(ok_json["skill"]["state"], "active");
        let sse_hit = read_sse_until(&mut sse, "event: evolve_update", Duration::from_secs(30));
        assert!(sse_hit.contains("event: evolve_update"), "{sse_hit}");

        // 6. Defer keeps needs_confirm; Reject transitions to rejected
        let defer_body = serde_json::to_string(&json!({
            "bot": "sec",
            "skill": "defer-reject-skill",
            "action": "defer",
            "owner_confirmed": true,
            "expected_content_sha256": dr_sha,
            "reason": "later review",
        }))
        .unwrap();
        let r_defer = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/decision HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{defer_body}",
                defer_body.len()
            ),
        );
        assert_eq!(http_status(&r_defer), 200, "{r_defer}");
        assert_eq!(
            serde_json::from_str::<Value>(http_body(&r_defer)).unwrap()["skill"]["state"],
            "needs_confirm"
        );
        let reject_body = serde_json::to_string(&json!({
            "bot": "sec",
            "skill": "defer-reject-skill",
            "action": "reject",
            "owner_confirmed": true,
            "expected_content_sha256": dr_sha,
            "reason": "owner declined",
        }))
        .unwrap();
        let r_reject = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/decision HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reject_body}",
                reject_body.len()
            ),
        );
        assert_eq!(http_status(&r_reject), 200, "{r_reject}");
        assert_eq!(
            serde_json::from_str::<Value>(http_body(&r_reject)).unwrap()["skill"]["state"],
            "rejected"
        );

        // 7. Quarantine restore rejects owner_confirmed=false (403) and bad hash (409), accepts valid hash (200)
        let bad_rest = serde_json::to_string(&json!({
            "bot": "sec",
            "batch_id": qr_batch_id,
            "owner_confirmed": false,
            "expected_content_sha256": qr_sha,
        }))
        .unwrap();
        let r_bad_rest = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/restore HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_rest}",
                bad_rest.len()
            ),
        );
        assert_eq!(http_status(&r_bad_rest), 403);
        let bad_hash_rest = serde_json::to_string(&json!({
            "bot": "sec",
            "batch_id": qr_batch_id,
            "owner_confirmed": true,
            "expected_content_sha256": "f".repeat(64),
        }))
        .unwrap();
        let r_bad_hash_rest = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/restore HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_hash_rest}",
                bad_hash_rest.len()
            ),
        );
        assert_eq!(http_status(&r_bad_hash_rest), 409, "{r_bad_hash_rest}");
        let ok_rest = serde_json::to_string(&json!({
            "bot": "sec",
            "batch_id": qr_batch_id,
            "owner_confirmed": true,
            "expected_content_sha256": qr_sha,
        }))
        .unwrap();
        let r_ok_rest = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/skills/restore HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok_rest}",
                ok_rest.len()
            ),
        );
        assert_eq!(http_status(&r_ok_rest), 200, "{r_ok_rest}");

        // 8. Ontology rollback validates version > 0 and restores atomically
        let bad_rb = r#"{"bot":"sec","version":0}"#;
        let r_bad_rb = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/ontology/rollback HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_rb}",
                bad_rb.len()
            ),
        );
        assert_eq!(http_status(&r_bad_rb), 400);
        let ok_rb = format!(r#"{{"bot":"sec","version":{s1_ver}}}"#);
        let r_ok_rb = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/ontology/rollback HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok_rb}",
                ok_rb.len()
            ),
        );
        assert_eq!(http_status(&r_ok_rb), 200, "{r_ok_rb}");

        drop(sse);
        shutdown.store(true, Ordering::Relaxed);
        let _ = handle.join();
        exec.shutdown_and_join();

        // 8. Corrupt kg.db fails closed on evolve_overview
        fs::write(home.kg_db_path(), b"not-a-valid-sqlite-database").unwrap();
        assert!(BotOrchestrator::new(home)
            .evolve_overview(Some("sec"))
            .is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn phase_c_redteam_dom_xss_and_evolve_secret_ansi_bidi_pii_scrub() {
        // Static DOM audit across updated Phase C assets (allow only W3C SVG namespace URI in app.js)
        for (name, src) in [
            ("index.html", UI_INDEX_HTML),
            ("app.js", UI_APP_JS),
            ("app.css", UI_APP_CSS),
            ("sw.js", static_assets::SERVICE_WORKER),
            ("manifest.webmanifest", static_assets::MANIFEST),
        ] {
            let checked = if name == "app.js" {
                src.replace("http://www.w3.org/2000/svg", "")
            } else {
                src.to_string()
            };
            assert!(!checked.contains("http://"), "{name} contains http://");
            assert!(!src.contains("https://"), "{name} contains https://");
        }
        for forbidden in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "eval(",
            "new Function",
            "javascript:",
        ] {
            assert!(
                !UI_APP_JS.contains(forbidden),
                "app.js contains {forbidden}"
            );
            assert!(
                !UI_INDEX_HTML.contains(forbidden),
                "index.html contains {forbidden}"
            );
            assert!(
                !static_assets::SERVICE_WORKER.contains(forbidden),
                "sw.js contains {forbidden}"
            );
        }
        for evt in ["onerror=", "onclick=", "onload=", "onsubmit=", "onchange="] {
            assert!(
                !UI_INDEX_HTML.to_ascii_lowercase().contains(evt),
                "index.html contains {evt}"
            );
            assert!(
                !UI_APP_JS.to_ascii_lowercase().contains(evt),
                "app.js contains {evt}"
            );
        }
        assert!(UI_APP_JS.contains("X-Jeo-Csrf-Token"));
        assert!(UI_APP_JS.contains("evolve_update"));
        assert!(UI_APP_JS.contains("d3_stage2_preserved_bps"));
        assert!(UI_APP_JS.contains("rubric_score_bps"));
        assert!(UI_APP_JS.contains("payload.bot !== state.selectedBot"));
        assert!(!UI_APP_JS.contains("d3_preserved_bps"));
        assert!(!UI_APP_JS.contains("rubric_bps"));
        assert!(!UI_APP_JS.contains("d.task_class"));
        assert!(UI_INDEX_HTML.contains("tab-evolve"));

        // Evolve JSON scrub preserves 64-hex hashes while redacting secrets, ANSI, C1, BiDi, PII, and active token
        let active_tok = "PHASECACTIVEUISESSIONTOKEN0123456789";
        let valid_sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let dirty = json!({
            "content_sha256": valid_sha,
            "jev_receipt_sha256": valid_sha,
            "csrf_token": valid_sha,
            "note": format!(
                "\x1b]52;c;abc\x07\u{009d}osc\u{009c}\u{202e}sk-ant-\x1b[0mapi03-PCSECRET1234567890 {active_tok} user@example.com 010-1234-5678"
            ),
            "reason": "ghp_Ab1Cd2Ef3Gh4Ij5Kl6Mn\n7Op8Qr9St0UvWxYz",
        });
        let clean = sanitize_and_redact_evolve_json(&dirty, Some(active_tok));
        assert_eq!(clean["content_sha256"], valid_sha);
        assert_eq!(clean["jev_receipt_sha256"], valid_sha);
        assert_eq!(clean["csrf_token"], valid_sha);
        let note = clean["note"].as_str().unwrap();
        assert!(!note.contains("PCSECRET1234567890"), "{note}");
        assert!(!note.contains(active_tok), "{note}");
        assert!(!note.contains('\x1b'), "{note}");
        assert!(!note.contains('\u{202e}'), "{note}");
        assert!(!note.contains("user@example.com"), "{note}");
        assert!(!note.contains("010-1234-5678"), "{note}");
        let reason = clean["reason"].as_str().unwrap();
        assert!(!reason.contains("7Op8Qr9St0UvWxYz"), "{reason}");
    }

    #[test]
    fn m3_l4_sse_bot_scoping_and_non_string_bot_rejection() {
        let base = std::env::temp_dir().join(format!("jeo-bot-m3l4-{}", random_hex(6).unwrap()));
        let ws_a = base.join("ws-a");
        let ws_b = base.join("ws-b");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        for (name, slug, ws) in [("Alpha", "alpha", ws_a), ("Beta", "beta", ws_b)] {
            orch.create_bot(CreateBotParams {
                name: name.into(),
                slug: Some(slug.into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws,
                model: None,
                provider: Some("mock".into()),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: None,
                template_id: Some("secretary".into()),
                soul: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap();
        }
        let kg = orch.open_kg().unwrap();
        let _ = kg.ensure_bootstrap_ontology("beta").unwrap();
        let snap_v1 = kg
            .record_ontology_snapshot("beta", "v1-m3-test", None, "owner")
            .unwrap();
        drop(kg);

        let token = "M3L4TESTTOKEN0123456789ABCDEF012345".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let _ = serve_ui_with_listener(
                h_c,
                listener,
                addr,
                t_c,
                Some("alpha".into()),
                true,
                None,
                300,
                None,
                s_c,
            );
        });
        wait_for_ui_ready(addr);

        // Invalid / unknown ?bot= on SSE returns 400 / 404.
        let r_bad = send_http(
            addr,
            &format!("GET /api/ui/events?bot=../x HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_bad), 400, "{r_bad}");
        let r_missing = send_http(
            addr,
            &format!("GET /api/ui/events?bot=ghost HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_missing), 404, "{r_missing}");

        // Fetch CSRF token.
        let r_state = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        let state_json: Value = serde_json::from_str(http_body(&r_state)).unwrap();
        let csrf = state_json["csrf_token"].as_str().unwrap().to_string();

        // L4: Non-string `bot` returns HTTP 400.
        for (path, body_val) in [
            (
                "/api/ui/evolve/ontology/rollback",
                json!({ "bot": 123, "version": snap_v1.version }),
            ),
            (
                "/api/ui/evolve/skills/decision",
                json!({ "bot": 123, "skill": "s", "action": "defer", "owner_confirmed": true, "expected_content_sha256": "a".repeat(64) }),
            ),
        ] {
            let body_s = serde_json::to_string(&body_val).unwrap();
            let r_num = send_http(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body_s}",
                    body_s.len()
                ),
            );
            assert_eq!(http_status(&r_num), 400, "{path}: {r_num}");
        }

        // M3: Connect SSE scoped to non-active bot `beta`, trigger rollback on `beta`, confirm evolve_update carries `bot: "beta"`.
        let mut sse = connect_loopback_with_retry(addr);
        sse.set_read_timeout(Some(Duration::from_millis(250)))
            .unwrap();
        sse.write_all(
            format!(
                "GET /api/ui/events?bot=beta HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
        let init = read_sse_until(&mut sse, "event: snapshot", Duration::from_secs(30));
        assert!(
            init.contains("\"bot\":\"beta\""),
            "snapshot not scoped to beta: {init}"
        );

        let rb_body =
            serde_json::to_string(&json!({ "bot": "beta", "version": snap_v1.version })).unwrap();
        let r_rb = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/ontology/rollback HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{rb_body}",
                rb_body.len()
            ),
        );
        assert_eq!(http_status(&r_rb), 200, "{r_rb}");
        let ev = read_sse_until(&mut sse, "event: evolve_update", Duration::from_secs(30));
        assert!(ev.contains("event: evolve_update"), "{ev}");
        assert!(
            ev.contains("\"bot\":\"beta\""),
            "evolve_update not scoped to beta: {ev}"
        );
        assert!(
            !ev.contains("\"bot\":\"alpha\""),
            "evolve_update leaked alpha: {ev}"
        );

        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m2_default_router_profile_preserves_jev_route_model() {
        let base = std::env::temp_dir().join(format!("jeo-bot-m2-jev-{}", random_hex(6).unwrap()));
        let ws_inh = base.join("ws-inh");
        let ws_rtr = base.join("ws-rtr");
        fs::create_dir_all(&ws_inh).unwrap();
        fs::create_dir_all(&ws_rtr).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        home.save_router_config(&jeo_bot_types::RouterConfig {
            version: 1,
            strategy: jeo_bot_types::RoutingStrategy::Priority,
            default_profile: RouterProfile::Default,
            default_thinking: ThinkingLevel::Auto,
            max_fallback_hops: 1,
            default_timeout_secs: None,
            routes: vec![jeo_bot_types::ProviderRouteEntry {
                provider: "mock".to_string(),
                model: "mock-v1".to_string(),
                api_key_env: None,
                base_url: None,
                cost_tier: jeo_bot_types::CostTier::Free,
                max_context_tokens: 32_768,
                priority: 1,
                enabled: true,
                cooldown_secs: 60,
                profiles: RouterProfile::ALL.to_vec(),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            }],
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        })
        .unwrap();
        // Hermetic unreachable loopback URL exercises JEV route-model offline fallback cleanly.
        orch.save_jev_config(&jeo_bot_types::JevConfigFile {
            mode: jeo_bot_types::JevRuntimeMode::Advisory,
            qev_gateway_url: "http://127.0.0.1:9/v1/systemone".to_string(),
            ..jeo_bot_types::JevConfigFile::default()
        })
        .unwrap();
        for (name, slug, ws, provider) in [
            ("Inherit Bot", "inherit-bot", ws_inh, None),
            (
                "Router Bot",
                "router-bot",
                ws_rtr,
                Some("router".to_string()),
            ),
        ] {
            orch.create_bot(CreateBotParams {
                name: name.into(),
                slug: Some(slug.into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws,
                model: None,
                provider,
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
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

        let token = "M2JEVTESTTOKEN0123456789ABCDEF01234".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let exec = Arc::new(
            TaskExecutor::start_with_options(BotOrchestrator::new(home.clone()), None, false)
                .unwrap(),
        );
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let e_c = Arc::clone(&exec);
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let _ = serve_ui_with_listener(
                h_c,
                listener,
                addr,
                t_c,
                Some("inherit-bot".into()),
                false,
                Some(e_c),
                300,
                None,
                s_c,
            );
        });
        wait_for_ui_ready(addr);

        let csrf = fetch_csrf_bearer(addr, &token);
        let count_route_model = |bot: &str| -> usize {
            let resp = send_http(
                addr,
                &format!(
                    "GET /api/ui/evolve/overview?bot={bot} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&resp), 200, "{resp}");
            let body: Value = serde_json::from_str(http_body(&resp)).unwrap();
            body["jev"]["recent_decisions"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter(|d| d["op"].as_str() == Some("route-model"))
                        .count()
                })
                .unwrap_or(0)
        };
        let submit_and_wait = |bot: &str, prompt: &str| -> Value {
            let body =
                serde_json::to_string(&json!({ "bot": bot, "prompt": prompt, "dry_run": false }))
                    .unwrap();
            let resp = send_http(
                addr,
                &format!(
                    "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            assert_eq!(http_status(&resp), 201, "{resp}");
            let created: Value = serde_json::from_str(http_body(&resp)).unwrap();
            let task_id = created["task"]["id"].as_u64().unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let get = send_http(
                    addr,
                    &format!(
                        "GET /api/ui/tasks/{task_id} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                    ),
                );
                assert_eq!(http_status(&get), 200, "{get}");
                let detail: Value = serde_json::from_str(http_body(&get)).unwrap();
                let state = detail["task"]["state"].as_str().unwrap_or("");
                if state == "done" || state == "failed" || state == "cancelled" {
                    assert_eq!(state, "done", "{detail}");
                    return detail["task"].clone();
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "task #{task_id} timed out: {detail}"
                );
                thread::sleep(Duration::from_millis(25));
            }
        };
        let set_mode = |bot: &str, mode: &str| {
            let body = serde_json::to_string(&json!({ "mode": mode })).unwrap();
            let resp = send_http(
                addr,
                &format!(
                    "POST /api/ui/bots/{bot}/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            assert_eq!(http_status(&resp), 200, "{resp}");
            let parsed: Value = serde_json::from_str(http_body(&resp)).unwrap();
            assert_eq!(parsed["execution_mode"].as_str(), Some(mode), "{parsed}");
        };

        // (a) Bot with provider=None inheriting router.json runs JEV route-model when mode is omitted.
        let before_a = count_route_model("inherit-bot");
        let task_a = submit_and_wait("inherit-bot", "Write a Rust parser for JSON lines");
        assert_eq!(task_a["mode"].as_str(), Some("router:default"), "{task_a}");
        let after_a = count_route_model("inherit-bot");
        assert!(
            after_a > before_a,
            "expected inherited router bot to invoke JEV route-model: before={before_a} after={after_a}"
        );

        // (b) Explicit router:coding pins profile (skips route-model), then switching back to
        // router:default clears/ignores the default override so JEV route-model resumes without restart.
        set_mode("router-bot", "router:coding");
        let before_coding = count_route_model("router-bot");
        let task_coding = submit_and_wait("router-bot", "Refactor this Rust module");
        assert_eq!(
            task_coding["mode"].as_str(),
            Some("router:coding"),
            "{task_coding}"
        );
        let after_coding = count_route_model("router-bot");
        assert_eq!(
            after_coding, before_coding,
            "expected explicit router:coding override to skip JEV route-model"
        );

        set_mode("router-bot", "router:default");
        let task_default = submit_and_wait("router-bot", "Summarize release changelog notes");
        assert_eq!(
            task_default["mode"].as_str(),
            Some("router:default"),
            "{task_default}"
        );
        let after_default = count_route_model("router-bot");
        assert!(
            after_default > after_coding,
            "expected router:coding -> router:default switch to resume JEV route-model: before={after_coding} after={after_default}"
        );

        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn phase2_agents_login_router_privacy_csrf_and_coding_hitl_e2e() {
        use std::os::unix::fs::PermissionsExt;

        let write_exec = |dir: &Path, name: &str, body: &str| -> String {
            let p = dir.join(name);
            fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            p.to_string_lossy().to_string()
        };

        let base = std::env::temp_dir().join(format!("jeo-bot-ui-p2-{}", random_hex(6).unwrap()));
        let ws_ro = base.join("ws-ro");
        let ws_code = base.join("ws-code");
        let bins_dir = base.join("bins");
        fs::create_dir_all(&ws_ro).unwrap();
        fs::create_dir_all(&ws_code).unwrap();
        fs::create_dir_all(&bins_dir).unwrap();

        let fake_agy = write_exec(
            &bins_dir,
            "agy",
            r#"if [ "${1:-}" = "-p" ] && [ "${2:-}" = "--output-format" ]; then
  echo 'error: -p took "--output-format" as its prompt' >&2
  exit 2
fi
case "${1:-}" in
  --version) echo "1.6.4";;
  login) echo "Signed in as alice@example.test (Google OAuth).";;
  models) printf 'gemini-4-neon-high  Gemini Neon (High)\ngemini-4-flash  Gemini Flash\n';;
  --output-format) printf '{"status":"SUCCESS","response":"CODED_BY_AGY","model":"gemini-4-neon-high"}\n';;
esac"#,
        );
        let fake_claude = write_exec(
            &bins_dir,
            "claude",
            r#"case "${1:-}" in
  --version) echo "2.1.354";;
  auth) echo '{"loggedIn":false}'; exit 1;;
esac"#,
        );
        let fake_codex = write_exec(
            &bins_dir,
            "codex",
            r#"case "${1:-}" in
  --version) echo "codex-cli 0.172.0";;
  login) echo "Logged in using ChatGPT";;
esac"#,
        );
        let fake_jeo = write_exec(
            &bins_dir,
            "jeo",
            r#"case "${1:-}" in
  --version) echo "1.0.30";;
  auth) echo "Logged in";;
  provider) printf 'openai  gpt-5-mini  ready\n';;
  status) echo "ok";;
esac"#,
        );
        let fake_orca = write_exec(
            &bins_dir,
            "orca",
            r#"case "${1:-} ${2:-}" in
  "account list")
    printf '{"ok":true,"claude":{"accounts":[{"id":"alice@example.test","email":"alice@example.test","label":"Work","authMethod":"oauth","active":true}],"activeAccountId":"alice@example.test"}}\n'
    ;;
  "account select")
    printf '{"ok":true,"agent":"claude","selected":"alice@example.test"}\n'
    ;;
  *) exit 1;;
esac"#,
        );
        let fake_missing = bins_dir.join("missing-bin").to_string_lossy().to_string();

        let bins = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Agy, fake_agy)
            .with_bin(CliAgentKind::Claude, fake_claude)
            .with_bin(CliAgentKind::Codex, fake_codex)
            .with_bin(CliAgentKind::Jeo, fake_jeo)
            .with_bin(CliAgentKind::Gemini, fake_missing.clone())
            .with_bin(CliAgentKind::OpenCode, fake_missing.clone())
            .with_bin(CliAgentKind::Pi, fake_missing)
            .with_orca_bin(fake_orca);

        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(bins.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Coder".into(),
            slug: Some("coder".into()),
            description: Some("Coding agent bot".into()),
            access_mode: AccessMode::WorktreeWrite,
            workspace: ws_code.clone(),
            model: None,
            provider: Some("router".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::High),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        orch.create_bot(CreateBotParams {
            name: "Reader".into(),
            slug: Some("reader".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws_ro,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let token = "PHASE2AGENTSTOKEN0123456789ABCDEF01234".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let exec = Arc::new(
            TaskExecutor::start_with_options(
                BotOrchestrator::new(home.clone()).with_binary_overrides(bins.clone()),
                None,
                false,
            )
            .unwrap(),
        );
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let e_c = Arc::clone(&exec);
        let s_c = Arc::clone(&shutdown);
        let b_c = bins.clone();
        let handle = thread::spawn(move || {
            let ui_state = Arc::new(UiServerState::with_token_scrub_and_bins(
                addr,
                Some("coder".into()),
                false,
                Some(e_c),
                Arc::clone(&s_c),
                Some(t_c.clone()),
                b_c,
            ));
            let runtime = RuntimeIngressConfig {
                sse_poll_interval: Duration::from_millis(40),
                sse_ping_interval: Duration::from_secs(10),
                ui: Some(ui_state),
                shutdown: Some(s_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(h_c, listener, t_c, 300, None, runtime);
        });

        wait_for_ui_ready(addr);
        let csrf = fetch_csrf_bearer(addr, &token);

        // 1. Auth 401 & evil Origin 403 & method 405 & CSRF 403 matrix
        for path in [
            "/api/ui/agents",
            "/api/ui/agents/refresh",
            "/api/ui/agents/select",
            "/api/ui/agents/sync-router",
            "/api/ui/code",
        ] {
            let method = if path == "/api/ui/agents" {
                "GET"
            } else {
                "POST"
            };
            let unauth = send_http(
                addr,
                &format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\n\r\n"),
            );
            assert_eq!(http_status(&unauth), 401, "unauth {method} {path}");
            let bad_origin = send_http(
                addr,
                &format!(
                    "{method} {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&bad_origin), 403, "origin {method} {path}");
            let wrong_method = if method == "GET" { "POST" } else { "GET" };
            let r_m = send_http(
                addr,
                &format!(
                    "{wrong_method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&r_m), 405, "method {wrong_method} {path}");
            if method == "POST" {
                let no_csrf = send_http(
                    addr,
                    &format!(
                        "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
                    ),
                );
                assert_eq!(http_status(&no_csrf), 403, "csrf {path}");
            }
        }

        // 2. GET /api/ui/agents masks emails, omits raw email field, reports Orca scope honestly
        let agents_resp = send_http(
            addr,
            &format!(
                "GET /api/ui/agents?refresh=1 HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&agents_resp), 200, "{agents_resp}");
        let agents_body = http_body(&agents_resp);
        assert!(
            !agents_body.contains("alice@example.test"),
            "raw email leaked: {agents_body}"
        );
        assert!(
            agents_body.contains("a***@example.test"),
            "masked email missing: {agents_body}"
        );
        let agents_json: Value = serde_json::from_str(agents_body).unwrap();
        assert_eq!(agents_json["orca_available"], true);
        let claude_entry = agents_json["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["agent"] == "claude")
            .unwrap();
        assert_eq!(claude_entry["logged_in"], false);
        assert_eq!(claude_entry["orca_selection_applies_to_direct_cli"], false);
        assert!(claude_entry["orca_accounts"][0].get("email").is_none());
        assert_eq!(
            claude_entry["orca_accounts"][0]["selector"],
            json!("orca-idx:0")
        );
        assert_eq!(claude_entry["login_hint"], json!("jbs auth login claude"));

        // L6: Selecting email-based Orca account by opaque selector succeeds without leaking raw email.
        let orca_sel_body = r#"{"agent":"claude","account":"orca-idx:0","role":"coding"}"#;
        let r_orca_sel = send_http(
            addr,
            &format!(
                "POST /api/ui/agents/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{orca_sel_body}",
                orca_sel_body.len()
            ),
        );
        assert_eq!(http_status(&r_orca_sel), 200, "{r_orca_sel}");
        assert!(!http_body(&r_orca_sel).contains("alice@example.test"));
        let r_cfg_disk = fs::read_to_string(home.router_config_path()).unwrap();
        assert!(
            !r_cfg_disk.contains("alice@example.test"),
            "raw email in router.json: {r_cfg_disk}"
        );

        // 3. POST /refresh, /select, /sync-router
        let r_ref = send_http(
            addr,
            &format!(
                "POST /api/ui/agents/refresh HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
            ),
        );
        assert_eq!(http_status(&r_ref), 200, "{r_ref}");
        assert!(!http_body(&r_ref).contains("alice@example.test"));

        let sel_body = r#"{"agent":"agy","model":"gemini-4-flash","role":"both"}"#;
        let r_sel = send_http(
            addr,
            &format!(
                "POST /api/ui/agents/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sel_body}",
                sel_body.len()
            ),
        );
        assert_eq!(http_status(&r_sel), 200, "{r_sel}");
        let sel_json: Value = serde_json::from_str(http_body(&r_sel)).unwrap();
        assert_eq!(sel_json["selection"]["selected_model"], "gemini-4-flash");
        assert_eq!(sel_json["selection"]["orca_applies_to_direct_cli"], false);

        // "Use as the default" puts this AI before the others, and "Use all" takes that back.
        let agents = |action: &str, body: &str| {
            let r = send_http(
                addr,
                &format!(
                    "POST /api/ui/agents/{action} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            let json: Value = serde_json::from_str(http_body(&r)).unwrap();
            (http_status(&r), json)
        };
        let chosen = |json: &Value| -> Vec<Value> {
            let routes = json["router"]["routes"].as_array().unwrap().iter();
            routes
                .filter(|r| r["priority"].as_u64().unwrap() <= 1)
                .map(|r| json!([r["provider"], r["model"]]))
                .collect()
        };
        assert!(chosen(&sel_json).is_empty(), "{sel_json}");
        let (status, json) = agents(
            "select",
            r#"{"agent":"agy","model":"gemini-4-flash","role":"both","default":true}"#,
        );
        assert_eq!(status, 200, "{json}");
        assert_eq!(chosen(&json), [json!(["agy-cli", "gemini-4-flash"])]);
        let (_, json) = agents("sync-router", "{}");
        assert_eq!(chosen(&json).len(), 1, "{json}");
        let (status, json) = agents("sync-router", r#"{"forget_default":true}"#);
        assert_eq!((status, chosen(&json).len()), (200, 0), "{json}");
        let routes = json["router"]["routes"].as_array().unwrap();
        let first = routes.iter().min_by_key(|r| r["priority"].as_u64());
        assert_eq!(first.unwrap()["provider"], "agy-cli", "the order stays");
        assert_eq!(agents("sync-router", r#"{"forget_default":1}"#).0, 400);
        assert_eq!(agents("select", r#"{"agent":"agy","default":"x"}"#).0, 400);

        let r_sync = send_http(
            addr,
            &format!(
                "POST /api/ui/agents/sync-router HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
            ),
        );
        assert_eq!(http_status(&r_sync), 200, "{r_sync}");
        let sync_json: Value = serde_json::from_str(http_body(&r_sync)).unwrap();
        assert_eq!(sync_json["ok"], true);
        assert!(sync_json["sync"]["total_routes"].as_u64().unwrap() >= 2);

        // 4. POST /api/ui/code rejects protected roots, previews dry-run, and creates NeedsConfirm
        //    even if client sends confirm_owner=true; confirming executes fake agy CLI to done.
        let bad_ws_body = serde_json::to_string(&json!({
            "bot": "coder",
            "prompt": "touch config",
            "workspace": home.root.to_string_lossy(),
            "dry_run": true,
        }))
        .unwrap();
        let r_bad_ws = send_http(
            addr,
            &format!(
                "POST /api/ui/code HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_ws_body}",
                bad_ws_body.len()
            ),
        );
        assert_eq!(http_status(&r_bad_ws), 400, "{r_bad_ws}");

        let dry_body = serde_json::to_string(&json!({
            "bot": "coder",
            "prompt": "add tests",
            "agent": "agy",
            "model": "gemini-4-neon-high",
            "workspace": ws_code.to_string_lossy(),
            "dry_run": true,
        }))
        .unwrap();
        let r_dry = send_http(
            addr,
            &format!(
                "POST /api/ui/code HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{dry_body}",
                dry_body.len()
            ),
        );
        assert_eq!(http_status(&r_dry), 200, "{r_dry}");
        let dry_json: Value = serde_json::from_str(http_body(&r_dry)).unwrap();
        assert_eq!(dry_json["dry_run"], true);
        assert_eq!(dry_json["result"]["plan"]["agent"], "agy");
        assert!(dry_json["result"]["receipt_sha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64));

        // Live coding request MUST ignore confirm_owner: true from HTTP body -> NeedsConfirm
        let live_body = serde_json::to_string(&json!({
            "bot": "coder",
            "prompt": "implement parser",
            "agent": "agy",
            "model": "gemini-4-neon-high",
            "workspace": ws_code.to_string_lossy(),
            "dry_run": false,
            "confirm_owner": true,
        }))
        .unwrap();
        let r_live = send_http(
            addr,
            &format!(
                "POST /api/ui/code HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{live_body}",
                live_body.len()
            ),
        );
        assert_eq!(http_status(&r_live), 201, "{r_live}");
        let live_raw = http_body(&r_live);
        // M2: Raw workspace path must NOT leak in /api/ui/code response.
        assert!(
            !live_raw.contains(&ws_code.to_string_lossy().to_string()),
            "raw workspace leaked in /api/ui/code: {live_raw}"
        );
        let live_json: Value = serde_json::from_str(live_raw).unwrap();
        assert_eq!(live_json["needs_confirm"], true);
        let task_id = live_json["task_id"].as_u64().unwrap();
        assert_eq!(live_json["task"]["state"], "needs_confirm");
        assert_eq!(live_json["task"]["title"], "implement parser");
        // M7: Confirm question must include agent, model, and scrubbed workspace.
        let cq = live_json["task"]["confirm_question"].as_str().unwrap_or("");
        assert!(
            cq.contains("agy") && cq.contains("gemini-4-neon-high") && cq.contains("ws-code"),
            "missing agent/model/workspace in confirm_question: {cq}"
        );

        // M2: /api/ui/tasks and /api/ui/tasks/{id} must also scrub workspace_override.
        let r_list = send_http(
            addr,
            &format!(
                "GET /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&r_list), 200);
        assert!(
            !http_body(&r_list).contains(&ws_code.to_string_lossy().to_string()),
            "raw workspace leaked in /api/ui/tasks: {}",
            http_body(&r_list)
        );
        let r_show = send_http(
            addr,
            &format!(
                "GET /api/ui/tasks/{task_id} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&r_show), 200);
        assert!(
            !http_body(&r_show).contains(&ws_code.to_string_lossy().to_string()),
            "raw workspace leaked in /api/ui/tasks/{{id}}: {}",
            http_body(&r_show)
        );

        // H2: Reproduce 3-step HTTP HITL bypass attack on AccessMode::Full bot.
        orch.create_bot(CreateBotParams {
            name: "FullBot".into(),
            slug: Some("fullbot".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws_code.clone(),
            model: None,
            provider: None,
            agent: Some(CliAgentKind::Agy),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::High),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let atk_cfg = r#"{"role":"coding"}"#;
        let r_atk_cfg = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/fullbot/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{atk_cfg}",
                atk_cfg.len()
            ),
        );
        assert_eq!(
            http_status(&r_atk_cfg),
            403,
            "expected 403 setting role=coding on fullbot: {r_atk_cfg}"
        );

        // H2-R: Setting coding_workspace over HTTP on a full-access bot must return 403 Forbidden.
        let atk_cw_body = serde_json::to_string(&json!({
            "coding_workspace": ws_code.to_string_lossy(),
        }))
        .unwrap();
        let r_atk_cw = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/fullbot/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{atk_cw_body}",
                atk_cw_body.len()
            ),
        );
        assert_eq!(
            http_status(&r_atk_cw),
            403,
            "expected 403 setting coding_workspace on fullbot: {r_atk_cw}"
        );

        // Even if role=coding + coding_workspace are set via CLI, HTTP /v1/bots, /api/ui/code, and /api/ui/tasks MUST require HITL!
        let other_ws = base.join("ws-other");
        fs::create_dir_all(&other_ws).unwrap();
        orch.edit_bot(
            "fullbot",
            EditBotParams {
                name: None,
                description: None,
                access_mode: None,
                workspace: None,
                model: None,
                provider: None,
                agent: Some(CliAgentKind::Agy),
                role: Some(AgentRole::Coding),
                orca_account: None,
                managed_account: None,
                coding_workspace: Some(ws_code.to_string_lossy().to_string()),
                thinking: None,
                paused: None,
                allow_mcp_in_readonly: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                clear_provider: false,
                clear_agent: false,
                clear_role: false,
                ..Default::default()
            },
        )
        .unwrap();
        let v1_body = serde_json::to_string(&json!({
            "bot": "fullbot",
            "prompt": "v1 path",
            "dry_run": false,
        }))
        .unwrap();
        let r_v1 = send_http(
            addr,
            &format!(
                "POST /v1/bots HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{v1_body}",
                v1_body.len()
            ),
        );
        assert_eq!(
            http_status(&r_v1),
            202,
            "expected 202 needs_confirm on POST /v1/bots for full+coding bot: {r_v1}"
        );
        let v1_json: Value = serde_json::from_str(http_body(&r_v1)).unwrap();
        assert_eq!(v1_json["needs_confirm"], true, "{v1_json}");
        assert!(
            !ws_code.join("WROTE_BY_AGY").exists() && !other_ws.join("WROTE_BY_AGY").exists(),
            "POST /v1/bots must not execute coding agent without confirmation"
        );
        let atk_code = serde_json::to_string(&json!({
            "bot": "fullbot",
            "prompt": "touch other repo",
            "workspace": other_ws.to_string_lossy(),
            "dry_run": false,
        }))
        .unwrap();
        let r_atk_code = send_http(
            addr,
            &format!(
                "POST /api/ui/code HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{atk_code}",
                atk_code.len()
            ),
        );
        assert_eq!(http_status(&r_atk_code), 201, "{r_atk_code}");
        assert_eq!(
            serde_json::from_str::<Value>(http_body(&r_atk_code)).unwrap()["needs_confirm"],
            true
        );
        let atk_task = serde_json::to_string(&json!({
            "bot": "fullbot",
            "prompt": "run coding via tasks",
            "role": "coding",
            "dry_run": false,
        }))
        .unwrap();
        let r_atk_task = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{atk_task}",
                atk_task.len()
            ),
        );
        assert_eq!(http_status(&r_atk_task), 201, "{r_atk_task}");
        assert_eq!(
            serde_json::from_str::<Value>(http_body(&r_atk_task)).unwrap()["task"]["state"],
            "needs_confirm"
        );

        // M2-R: Verify bots[].workspace, dry-run text, result_text, error_text, and bot create audit rows scrub raw host paths.
        let r_state = send_http(
            addr,
            &format!(
                "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&r_state), 200);
        let state_body = http_body(&r_state);
        assert!(
            !state_body.contains(&ws_code.to_string_lossy().to_string()),
            "raw workspace leaked in /api/ui/state: {state_body}"
        );
        assert!(!state_body.contains("/private/tmp/"), "{state_body}");

        let dry_confirm_task_id = serde_json::from_str::<Value>(http_body(&r_atk_code)).unwrap()
            ["task_id"]
            .as_u64()
            .unwrap();
        let dry_conf_body = r#"{"choice_index":1}"#;
        let r_dry_conf = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks/{dry_confirm_task_id}/confirm HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{dry_conf_body}",
                dry_conf_body.len()
            ),
        );
        assert_eq!(http_status(&r_dry_conf), 200, "{r_dry_conf}");
        let dry_deadline = Instant::now() + Duration::from_secs(30);
        let dry_final_raw = loop {
            let get = send_http(
                addr,
                &format!(
                    "GET /api/ui/tasks/{dry_confirm_task_id} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&get), 200, "{get}");
            let body = http_body(&get).to_string();
            let v: Value = serde_json::from_str(&body).unwrap();
            let st = v["task"]["state"].as_str().unwrap_or("");
            if st == "done" || st == "failed" || st == "cancelled" {
                break body;
            }
            assert!(Instant::now() < dry_deadline, "dry-run task timed out: {v}");
            thread::sleep(Duration::from_millis(30));
        };
        assert!(
            !dry_final_raw.contains(&other_ws.to_string_lossy().to_string())
                && !dry_final_raw.contains("/private/tmp/"),
            "raw workspace leaked in [2] dry-run result_text: {dry_final_raw}"
        );

        let leak_task = {
            let db = home.open_db().unwrap();
            let t = db
                .create_task(jeo_bot_store::NewTaskInput {
                    bot_slug: "fullbot".into(),
                    title: "leak check".into(),
                    prompt: "check".into(),
                    mode: "agent:agy".into(),
                    requested_thinking: ThinkingLevel::Low,
                    parent_task_id: None,
                    execution_options: jeo_bot_types::TaskExecutionOptions {
                        workspace_override: Some(ws_code.to_string_lossy().to_string()),
                        ..Default::default()
                    },
                })
                .unwrap();
            let _ = db.claim_task_running(t.id, std::process::id());
            let _ = db.fail_task(
                t.id,
                &format!(
                    "failed in /Users/Shared/jbr-ws/a.rs and {}",
                    ws_code.display()
                ),
                Some(5),
            );
            let t2 = db
                .create_task(jeo_bot_store::NewTaskInput {
                    bot_slug: "fullbot".into(),
                    title: "result leak".into(),
                    prompt: "check".into(),
                    mode: "agent:agy".into(),
                    requested_thinking: ThinkingLevel::Low,
                    parent_task_id: None,
                    execution_options: jeo_bot_types::TaskExecutionOptions::default(),
                })
                .unwrap();
            let _ = db.claim_task_running(t2.id, std::process::id());
            let _ = db.complete_task(
                t2.id,
                jeo_bot_store::CompleteTaskInput {
                    provider: Some("agy-cli".into()),
                    model: Some("gemini-4-neon-high".into()),
                    effective_thinking: Some(ThinkingLevel::Low),
                    thinking_note: None,
                    route_summary: None,
                    fallback_count: 0,
                    latency_ms: Some(5),
                    result_text: format!(
                        "done in /Users/Shared/jbr-ws/a.rs and {}",
                        ws_code.display()
                    ),
                },
            );
            let audits = db.list_audit_events(20).unwrap();
            for ev in audits {
                if ev.category == "bot" && ev.action == "create" {
                    let s = serde_json::to_string(&ev.detail).unwrap();
                    assert!(
                        !s.contains(&ws_code.to_string_lossy().to_string())
                            && !s.contains("/private/tmp/"),
                        "raw workspace leaked in bot create audit row: {s}"
                    );
                }
            }
            (t.id, t2.id)
        };
        for check_id in [leak_task.0, leak_task.1] {
            let r_chk = send_http(
                addr,
                &format!(
                    "GET /api/ui/tasks/{check_id} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&r_chk), 200);
            let raw = http_body(&r_chk);
            assert!(
                !raw.contains("/Users/Shared/jbr-ws")
                    && !raw.contains(&ws_code.to_string_lossy().to_string())
                    && !raw.contains("/private/tmp/"),
                "raw path leaked in task {check_id}: {raw}"
            );
        }

        // Confirm [1] Proceed (choice_index: 0) -> executes fake agy CLI to done!
        let conf_body = r#"{"choice_index":0}"#;
        let r_conf = send_http(
            addr,
            &format!(
                "POST /api/ui/tasks/{task_id}/confirm HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{conf_body}",
                conf_body.len()
            ),
        );
        assert_eq!(http_status(&r_conf), 200, "{r_conf}");

        let deadline = Instant::now() + Duration::from_secs(30);
        let final_task = loop {
            let get = send_http(
                addr,
                &format!(
                    "GET /api/ui/tasks/{task_id} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                ),
            );
            assert_eq!(http_status(&get), 200, "{get}");
            let v: Value = serde_json::from_str(http_body(&get)).unwrap();
            let st = v["task"]["state"].as_str().unwrap_or("");
            if st == "done" || st == "failed" || st == "cancelled" {
                break v["task"].clone();
            }
            assert!(Instant::now() < deadline, "coding task timed out: {v}");
            thread::sleep(Duration::from_millis(30));
        };
        assert_eq!(final_task["state"], "done", "{final_task}");
        assert!(
            final_task["result_text"]
                .as_str()
                .unwrap_or("")
                .contains("CODED_BY_AGY"),
            "{final_task}"
        );

        // 5. Bot config supports agent:<kind>/<model>, role, coding_workspace, and clearing back to router:default
        let cfg_agent = serde_json::to_string(&json!({
            "mode": "agent:agy/gemini-4-neon-high",
            "role": "coding",
            "coding_workspace": ws_code.to_string_lossy(),
        }))
        .unwrap();
        let r_cfg1 = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/coder/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{cfg_agent}",
                cfg_agent.len()
            ),
        );
        assert_eq!(http_status(&r_cfg1), 200, "{r_cfg1}");
        let c1: Value = serde_json::from_str(http_body(&r_cfg1)).unwrap();
        assert_eq!(c1["execution_mode"], "agent:agy/gemini-4-neon-high");
        assert_eq!(c1["bot"]["agent"], "agy");
        assert_eq!(c1["bot"]["role"], "coding");

        let cfg_rtr = r#"{"mode":"router:default","role":null}"#;
        let r_cfg2 = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/coder/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{cfg_rtr}",
                cfg_rtr.len()
            ),
        );
        assert_eq!(http_status(&r_cfg2), 200, "{r_cfg2}");
        let c2: Value = serde_json::from_str(http_body(&r_cfg2)).unwrap();
        assert_eq!(c2["execution_mode"], "router:default");
        assert!(c2["bot"]["agent"].is_null());
        assert!(c2["bot"]["role"].is_null());

        // 6. Verify static assets include Phase 2 sections without style= or .style.
        assert!(UI_INDEX_HTML.contains("agents-router-section"));
        assert!(UI_INDEX_HTML.contains("coding-workspace-bar"));
        assert!(!UI_INDEX_HTML.contains("style="));
        assert!(!UI_APP_JS.contains(".style."));

        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn phase3_ui_accounts_endpoints_enforce_auth_csrf_masking_and_switch_live() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-ui-accounts-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home_dir = base.join("home");
        let bin_dir = base.join("bins");
        fs::create_dir_all(&bin_dir).unwrap();
        let mock_jeo = bin_dir.join("jeo");
        fs::write(
            &mock_jeo,
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "0.9.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  mkdir -p "$JEO_CONFIG_DIR"
  echo "${JEO_CONFIG_DIR##*/}" > "$JEO_CONFIG_DIR/acct.txt"
  exit 0
fi
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  ID="sys"
  [ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/acct.txt" ] && ID=$(cat "$JEO_CONFIG_DIR/acct.txt")
  echo "{\"version\":\"0.9.0\",\"defaultModel\":\"anthropic/jeo-${ID}\",\"providers\":[{\"name\":\"anthropic\",\"ready\":true,\"authKind\":\"oauth\",\"loggedIn\":true}]}"
  exit 0
fi
echo ""
exit 0
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&mock_jeo, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let home = BotHome::new(home_dir);
        let no_cli = bin_dir.join("no-cli").to_string_lossy().to_string();
        let bins = jeo_bot_ai::AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Agy, no_cli.clone())
            .with_bin(CliAgentKind::Claude, no_cli.clone())
            .with_bin(CliAgentKind::Codex, no_cli.clone())
            .with_bin(CliAgentKind::Gemini, no_cli.clone())
            .with_bin(CliAgentKind::OpenCode, no_cli.clone())
            .with_bin(CliAgentKind::Pi, no_cli)
            .with_bin(CliAgentKind::Jeo, mock_jeo.to_string_lossy().to_string())
            .with_orca_bin(bin_dir.join("no-orca").to_string_lossy().to_string());
        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(bins.clone());
        let _ = orch
            .account_add(jeo_bot_bots::AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("alice@example.test".into()),
                jeo_provider: Some("anthropic".into()),
                device_auth: false,
                select: true,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        let b_res = orch
            .account_add(jeo_bot_bots::AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("work-b".into()),
                jeo_provider: Some("openai".into()),
                device_auth: false,
                select: false,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();

        let token = "PHASE3ACCOUNTSTOKEN0123456789ABCDEF012".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let exec = Arc::new(
            TaskExecutor::start_with_options(
                BotOrchestrator::new(home.clone()).with_binary_overrides(bins.clone()),
                None,
                false,
            )
            .unwrap(),
        );
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let e_c = Arc::clone(&exec);
        let s_c = Arc::clone(&shutdown);
        let b_c = bins.clone();
        let handle = thread::spawn(move || {
            let ui_state = Arc::new(UiServerState::with_token_scrub_and_bins(
                addr,
                None,
                false,
                Some(e_c),
                Arc::clone(&s_c),
                Some(t_c.clone()),
                b_c,
            ));
            let runtime = RuntimeIngressConfig {
                sse_poll_interval: Duration::from_millis(40),
                sse_ping_interval: Duration::from_secs(10),
                ui: Some(ui_state),
                shutdown: Some(s_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(h_c, listener, t_c, 300, None, runtime);
        });

        // 1. Unauthenticated GET /api/ui/accounts -> 401
        wait_for_ui_ready(addr);
        let r_unauth = send_http(
            addr,
            &format!("GET /api/ui/accounts HTTP/1.1\r\nHost: {host}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_unauth), 401, "{r_unauth}");

        // 2. Fetch CSRF token via /api/ui/state
        let r_state = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_state), 200);
        let st_json: Value = serde_json::from_str(http_body(&r_state)).unwrap();
        let csrf = st_json["csrf_token"].as_str().unwrap().to_string();

        // 3. Authenticated GET /api/ui/accounts -> masked labels + applies_to_direct_cli: true
        let r_list = send_http(
            addr,
            &format!("GET /api/ui/accounts?agent=jeo HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_list), 200, "{r_list}");
        let body_list = http_body(&r_list);
        assert!(!body_list.contains("alice@example.test"), "{body_list}");
        assert!(body_list.contains("a***@example.test"), "{body_list}");
        let list_v: Value = serde_json::from_str(body_list).unwrap();
        assert!(list_v["managed_accounts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["applies_to_direct_cli"] == true));

        // 4. POST /api/ui/accounts/select without CSRF -> 403
        let sel_body = serde_json::to_string(&json!({
            "agent": "jeo",
            "account": b_res.account.id,
        }))
        .unwrap();
        let r_nocsrf = send_http(
            addr,
            &format!(
                "POST /api/ui/accounts/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sel_body}",
                sel_body.len()
            ),
        );
        assert_eq!(http_status(&r_nocsrf), 403, "{r_nocsrf}");

        // 5. POST /api/ui/accounts/select with CSRF -> 200 and live model switch
        let r_ok = send_http(
            addr,
            &format!(
                "POST /api/ui/accounts/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sel_body}",
                sel_body.len()
            ),
        );
        assert_eq!(http_status(&r_ok), 200, "{r_ok}");
        let ok_v: Value = serde_json::from_str(http_body(&r_ok)).unwrap();
        assert_eq!(ok_v["selected"]["selected_account"], b_res.account.id);
        let jeo_card = ok_v["agents"]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["agent"] == "jeo")
            .unwrap();
        assert_eq!(jeo_card["active_managed_account"], b_res.account.id);
        assert_eq!(jeo_card["default_model"], "anthropic/jeo-work-b");

        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn pass5_l2_scrubs_volumes_and_opt_paths_and_l4_clears_managed_account() {
        let mut task = jeo_bot_types::TaskRecord {
            id: 77,
            bot_slug: "sec".into(),
            mode: "agent:claude".into(),
            title: "check".into(),
            prompt: "check".into(),
            state: TaskState::Done,
            stage: "done".into(),
            provider: Some("claude-cli".into()),
            model: Some("sonnet".into()),
            requested_thinking: ThinkingLevel::Auto,
            effective_thinking: None,
            thinking_note: None,
            fallback_count: 0,
            route_summary: None,
            latency_ms: Some(12),
            result_text: Some(
                "read /Volumes/WorkSSD/repo/src/lib.rs and /opt/homebrew/bin/node.".into(),
            ),
            error_text: Some("missing /opt/custom/tool".into()),
            error_code: None,
            confirm_question: None,
            confirm_options: vec![],
            confirm_choice_index: None,
            confirm_choice_label: None,
            dry_run: false,
            started_at: None,
            finished_at: None,
            parent_task_id: None,
            session_id: None,
            execution_options: jeo_bot_types::TaskExecutionOptions::default(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        };
        let scrubbed_task = sanitize_task_for_ui_with_workspaces(&task, &[]);
        let res_s = scrubbed_task["result_text"].as_str().unwrap();
        let err_s = scrubbed_task["error_text"].as_str().unwrap();
        assert!(
            !res_s.contains("/Volumes/") && !res_s.contains("/opt/homebrew"),
            "{res_s}"
        );
        assert!(
            res_s.contains(".../lib.rs") && res_s.contains(".../node."),
            "{res_s}"
        );
        assert!(
            !err_s.contains("/opt/custom") && err_s.contains(".../tool"),
            "{err_s}"
        );
        // R4-L4: URLs and relative paths stay intact while standalone /opt/ paths go. After a space a
        // new word may begin, which must not disappear with the path before it.
        assert_eq!(
            scrub_ui_text_with_workspaces("https://ex.com/opt/docs/x.html", &[]),
            "https://ex.com/opt/docs/x.html"
        );
        assert_eq!(
            scrub_ui_text_with_workspaces("src/opt/mod.rs", &[]),
            "src/opt/mod.rs"
        );
        assert_eq!(
            scrub_ui_text_with_workspaces("/opt/secret/file.rs", &[]),
            ".../file.rs"
        );
        assert_eq!(
            scrub_ui_text_with_workspaces("/Volumes/My Disk/secret/f.rs", &[]),
            ".../My Disk/secret/f.rs"
        );

        task.result_text = None;
        let ev = TaskEventRecord {
            id: 1,
            task_id: 77,
            event_kind: "progress".into(),
            stage: Some("running".into()),
            message: "loaded /Volumes/Ext/app/main.rs via /opt/homebrew/bin/cargo".into(),
            payload_json: Some(json!({ "path": "/opt/homebrew/lib/foo.dylib" })),
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let ev_v = sanitize_task_event_for_ui(&ev, &[]);
        let ev_s = serde_json::to_string(&ev_v).unwrap();
        assert!(
            !ev_s.contains("/Volumes/") && !ev_s.contains("/opt/homebrew"),
            "{ev_s}"
        );

        // L4: Switching mode to router:default via Web UI clears stale managed_account.
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-ui-l4-{}-{}",
            std::process::id(),
            jeo_bot_store::now_ms()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        let mut bot = orch
            .create_bot(CreateBotParams {
                name: "Sec".into(),
                slug: Some("sec".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws,
                model: Some("sonnet".into()),
                provider: Some("claude-cli".into()),
                agent: Some(CliAgentKind::Claude),
                role: Some(AgentRole::Chat),
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: None,
                template_id: None,
                soul: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap();
        bot.managed_account = Some("work".into());
        home.save_bot(&bot).unwrap();

        let token = "L4TESTTOKEN0123456789ABCDEF012345".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let shutdown = Arc::new(AtomicBool::new(false));
        let exec = Arc::new(
            TaskExecutor::start_with_options(BotOrchestrator::new(home.clone()), None, false)
                .unwrap(),
        );
        let h_c = home.clone();
        let t_c = token.clone();
        let e_c = Arc::clone(&exec);
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let ui_state = Arc::new(UiServerState::with_token_scrub_and_bins(
                addr,
                None,
                false,
                Some(e_c),
                Arc::clone(&s_c),
                Some(t_c.clone()),
                jeo_bot_ai::AgentBinaryOverrides::default(),
            ));
            let runtime = RuntimeIngressConfig {
                sse_poll_interval: Duration::from_millis(40),
                sse_ping_interval: Duration::from_secs(10),
                ui: Some(ui_state),
                shutdown: Some(s_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(h_c, listener, t_c, 100, Some(2), runtime);
        });
        let r_state = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        let csrf = serde_json::from_str::<Value>(http_body(&r_state)).unwrap()["csrf_token"]
            .as_str()
            .unwrap()
            .to_string();
        let body = json!({ "mode": "router:default" }).to_string();
        let r_cfg = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert_eq!(http_status(&r_cfg), 200, "{r_cfg}");
        assert_eq!(home.load_bot("sec").unwrap().managed_account, None);

        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ui_providers_endpoints_auth_csrf_origin_ssrf_and_zero_secret_leak() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-ui-providers-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "Secretary".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let token = random_hex(24).unwrap();
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let ui_state = Arc::new(UiServerState::with_token_scrub_and_bins(
                addr,
                None,
                true,
                None,
                Arc::clone(&s_c),
                Some(t_c.clone()),
                jeo_bot_ai::AgentBinaryOverrides::default(),
            ));
            let runtime = RuntimeIngressConfig {
                sse_poll_interval: Duration::from_millis(40),
                sse_ping_interval: Duration::from_secs(10),
                ui: Some(ui_state),
                shutdown: Some(s_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(h_c, listener, t_c, 120, Some(40), runtime);
        });

        let secret = "sk-proj-UIPROVIDERSSECRET88776655";

        // 1. Unauthenticated GET rejected 401
        let r_unauth = send_http(
            addr,
            &format!("GET /api/ui/providers HTTP/1.1\r\nHost: {host}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_unauth), 401, "{r_unauth}");

        // 2. Method enforcement: POST /api/ui/providers -> 405, GET /api/ui/providers/configure -> 405
        let r_405a = send_http(
            addr,
            &format!("POST /api/ui/providers HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"),
        );
        assert_eq!(http_status(&r_405a), 405, "{r_405a}");
        let r_405b = send_http(
            addr,
            &format!("GET /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_405b), 405, "{r_405b}");

        // 3. Evil Origin rejected 403
        let r_origin = send_http(
            addr,
            &format!("GET /api/ui/providers HTTP/1.1\r\nHost: {host}\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_origin), 403, "{r_origin}");

        // 4. Fetch CSRF token from /api/ui/state
        let r_state = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_state), 200);
        let csrf = serde_json::from_str::<Value>(http_body(&r_state)).unwrap()["csrf_token"]
            .as_str()
            .unwrap()
            .to_string();

        // 5. Missing CSRF rejected 403
        let cfg_body = json!({
            "provider": "openai",
            "model": "gpt-ui-custom-2026",
            "auth_source": "stored_key",
            "api_key": secret,
            "sync_router": true,
        })
        .to_string();
        let r_nocsrf = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{cfg_body}",
                cfg_body.len()
            ),
        );
        assert_eq!(http_status(&r_nocsrf), 403, "{r_nocsrf}");

        // 6. SSRF bad base_url rejected 400 and never echoes secret
        let ssrf_body = json!({
            "provider": "openai",
            "model": "gpt-ui-custom-2026",
            "auth_source": "stored_key",
            "api_key": secret,
            "base_url": "https://evil.example/v1",
        })
        .to_string();
        let r_ssrf = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ssrf_body}",
                ssrf_body.len()
            ),
        );
        assert_eq!(http_status(&r_ssrf), 400, "{r_ssrf}");
        assert!(!r_ssrf.contains(secret));
        assert!(!r_ssrf.contains("UIPROVIDERSSECRET"));

        // 7. Valid configure succeeds, stores 0600 credentials.json, echoes ZERO secret characters
        let r_cfg = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{cfg_body}",
                cfg_body.len()
            ),
        );
        assert_eq!(http_status(&r_cfg), 200, "{r_cfg}");
        assert!(!r_cfg.contains(secret));
        assert!(!r_cfg.contains("UIPROVIDERSSECRET"));
        let cfg_json: Value = serde_json::from_str(http_body(&r_cfg)).unwrap();
        assert_eq!(cfg_json["provider"]["has_stored_key"], true);
        assert_eq!(cfg_json["provider"]["default_model"], "gpt-ui-custom-2026");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(home.credentials_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // 8. GET /api/ui/providers & /api/ui/state contain ZERO secret characters
        let r_list = send_http(
            addr,
            &format!("GET /api/ui/providers HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert_eq!(http_status(&r_list), 200, "{r_list}");
        assert!(!r_list.contains(secret));
        assert!(!r_list.contains("UIPROVIDERSSECRET"));
        let r_state2 = send_http(
            addr,
            &format!("GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"),
        );
        assert!(!r_state2.contains(secret));

        // 9. Select configured API provider for bot (preserves custom model)
        let sel_body =
            json!({ "provider": "openai", "bot": "sec", "sync_router": true }).to_string();
        let r_sel = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sel_body}",
                sel_body.len()
            ),
        );
        assert_eq!(http_status(&r_sel), 200, "{r_sel}");
        let sel_json: Value = serde_json::from_str(http_body(&r_sel)).unwrap();
        assert_eq!(sel_json["selection"]["provider"], "openai");
        assert_eq!(sel_json["selection"]["model"], "gpt-ui-custom-2026");

        // 10. Remove API provider
        let rm_body = json!({ "provider": "openai", "sync_router": true }).to_string();
        let r_rm = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/remove HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{rm_body}",
                rm_body.len()
            ),
        );
        assert_eq!(http_status(&r_rm), 200, "{r_rm}");
        let rm_json: Value = serde_json::from_str(http_body(&r_rm)).unwrap();
        assert_eq!(rm_json["removed"]["removed_credentials"], true);

        // 11. M2 + L6: validation errors (secret in model/api_key_env, invalid/unknown bot, coding-role mismatch) MUST return 400 (never 500)
        let pasted_sec = "sk-proj-UIPASTEDSECRET1234567890";
        for sync_r in [false, true] {
            let b = json!({
                "provider": "openai",
                "model": pasted_sec,
                "auth_source": "stored_key",
                "api_key": "sk-proj-REALUIKEY987654",
                "sync_router": sync_r
            })
            .to_string();
            let r = send_http(
                addr,
                &format!(
                    "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}",
                    b.len()
                ),
            );
            assert_eq!(http_status(&r), 400, "{r}");
            assert!(!r.contains("UIPASTEDSECRET"), "{r}");
            assert!(
                home.load_provider_credentials()
                    .unwrap()
                    .providers
                    .is_empty(),
                "rejected configure must not write credentials.json"
            );
        }
        let bad_env_b = json!({
            "provider": "openai",
            "auth_source": "env_var",
            "api_key_env": pasted_sec
        })
        .to_string();
        let r_bad_env = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_env_b}",
                bad_env_b.len()
            ),
        );
        assert_eq!(http_status(&r_bad_env), 400, "{r_bad_env}");
        assert!(!r_bad_env.contains("UIPASTEDSECRET"), "{r_bad_env}");

        for bad_sel in [
            json!({ "provider": "openai", "bot": "../bad" }),
            json!({ "provider": "openai", "bot": 123 }),
            json!({ "provider": "openai", "bot": "ghost-bot" }),
        ] {
            let bs = bad_sel.to_string();
            let r = send_http(
                addr,
                &format!(
                    "POST /api/ui/providers/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bs}",
                    bs.len()
                ),
            );
            assert_eq!(http_status(&r), 400, "sel={bs} resp={r}");
        }

        // Configure valid openai key, then confirm M4 coding-role bot returns 400.
        let ws_code = base.join("ws-code");
        fs::create_dir_all(&ws_code).unwrap();
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "CodeBot".into(),
            slug: Some("codebot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws_code,
            model: None,
            provider: None,
            agent: None,
            role: Some(jeo_bot_types::AgentRole::Coding),
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        orch.provider_set(jeo_bot_bots::ProviderSetParams {
            provider: "openai".into(),
            model: Some("gpt-4.1".into()),
            auth_source: Some(jeo_bot_types::ApiAuthSource::StoredKey),
            api_key: Some("sk-proj-CODETESTKEY123456".into()),
            api_key_env: None,
            base_url: None,
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();
        let code_sel = json!({ "provider": "openai", "bot": "codebot" }).to_string();
        let r_code_sel = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{code_sel}",
                code_sel.len()
            ),
        );
        assert_eq!(http_status(&r_code_sel), 400, "{r_code_sel}");

        // 11b. N5: POST /api/ui/bots/{name}/config rejects coding-role + non-CLI API provider and role switch.
        let bad_code_mode = json!({ "mode": "pinned:openai/gpt-4.1" }).to_string();
        let r_bad_code_mode = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/codebot/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_code_mode}",
                bad_code_mode.len()
            ),
        );
        assert_eq!(http_status(&r_bad_code_mode), 400, "{r_bad_code_mode}");
        assert!(r_bad_code_mode.contains("coding"), "{r_bad_code_mode}");

        // Pin chat bot `sec` to openai, then confirm switching role -> coding returns 400.
        let pin_sec = json!({ "mode": "pinned:openai/gpt-4.1" }).to_string();
        let r_pin_sec = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{pin_sec}",
                pin_sec.len()
            ),
        );
        assert_eq!(http_status(&r_pin_sec), 200, "{r_pin_sec}");
        let bad_role_sw = json!({ "role": "coding" }).to_string();
        let r_bad_role_sw = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_role_sw}",
                bad_role_sw.len()
            ),
        );
        assert_eq!(http_status(&r_bad_role_sw), 400, "{r_bad_role_sw}");
        assert!(r_bad_role_sw.contains("openai"), "{r_bad_role_sw}");
        // Switching role -> coding together with mode -> auto succeeds (200)!
        let ok_role_sw = json!({ "role": "coding", "mode": "auto" }).to_string();
        let r_ok_role_sw = send_http(
            addr,
            &format!(
                "POST /api/ui/bots/sec/config HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ok_role_sw}",
                ok_role_sw.len()
            ),
        );
        assert_eq!(http_status(&r_ok_role_sw), 200, "{r_ok_role_sw}");

        // 11c. N6: non-boolean sync_router must return 400 across configure/remove/select.
        for bad_sync in [json!("yes"), json!(1)] {
            let b_cfg = json!({
                "provider": "openai",
                "auth_source": "env_var",
                "api_key_env": "OPENAI_API_KEY",
                "sync_router": bad_sync
            })
            .to_string();
            let r_cfg = send_http(
                addr,
                &format!(
                    "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b_cfg}",
                    b_cfg.len()
                ),
            );
            assert_eq!(http_status(&r_cfg), 400, "{r_cfg}");
            assert!(r_cfg.contains("invalid_sync_router_field_type"), "{r_cfg}");

            let b_rm = json!({ "provider": "openai", "sync_router": bad_sync }).to_string();
            let r_rm = send_http(
                addr,
                &format!(
                    "POST /api/ui/providers/remove HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b_rm}",
                    b_rm.len()
                ),
            );
            assert_eq!(http_status(&r_rm), 400, "{r_rm}");

            let b_sel = json!({ "provider": "openai", "sync_router": bad_sync }).to_string();
            let r_sel = send_http(
                addr,
                &format!(
                    "POST /api/ui/providers/select HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b_sel}",
                    b_sel.len()
                ),
            );
            assert_eq!(http_status(&r_sel), 400, "{r_sel}");
        }

        // 12. L1 + N7: corrupt credentials.json returns HTTP 500 naming credentials.json,
        // includes safe oauth_providers + oauth_agents so UI renders OAuth cards + inline banner,
        // and leaks ZERO raw vault bytes.
        fs::write(home.credentials_path(), "{bad json sk-UICORRUPT999").unwrap();
        let r_corrupt = send_http(
            addr,
            &format!(
                "GET /api/ui/providers HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&r_corrupt), 500, "{r_corrupt}");
        assert!(r_corrupt.contains("credentials.json"), "{r_corrupt}");
        assert!(!r_corrupt.contains("UICORRUPT"), "{r_corrupt}");
        let corrupt_json: Value = serde_json::from_str(http_body(&r_corrupt)).unwrap();
        assert!(
            corrupt_json["vault_error"]
                .as_str()
                .is_some_and(|s| s.contains("credentials.json")),
            "{corrupt_json}"
        );
        assert_eq!(
            corrupt_json["oauth_agents"].as_array().map(|a| a.len()),
            Some(jeo_bot_types::CliAgentKind::ALL.len()),
            "{corrupt_json}"
        );
        assert_eq!(
            corrupt_json["oauth_providers"]["agents"]
                .as_array()
                .map(|a| a.len()),
            Some(jeo_bot_types::CliAgentKind::ALL.len()),
            "{corrupt_json}"
        );
        assert_eq!(
            corrupt_json["api_providers"].as_array().map(|a| a.len()),
            Some(0)
        );

        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ui_providers_local_servers_test_endpoint_and_ssrf() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-ui-local-prov-test-{}-{}",
            std::process::id(),
            random_hex(4).unwrap()
        ));
        let home_dir = base.join("home");
        fs::create_dir_all(&home_dir).unwrap();
        let home = BotHome::new(home_dir);
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();

        let mock_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        mock_listener.set_nonblocking(true).unwrap();
        let mock_port = mock_listener.local_addr().unwrap().port();
        let mock_stop = Arc::new(AtomicBool::new(false));
        let mock_stop_c = Arc::clone(&mock_stop);
        let saw_vllm_bearer = Arc::new(AtomicBool::new(false));
        let saw_vllm_bearer_c = Arc::clone(&saw_vllm_bearer);
        let vllm_secret = "sk-vllm-UILOCALTESTSECRET998877";
        let expected_auth = format!("authorization: bearer {vllm_secret}").to_ascii_lowercase();
        let mock_thread = thread::spawn(move || {
            while !mock_stop_c.load(Ordering::SeqCst) {
                match mock_listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut req_bytes = Vec::new();
                        let mut tmp = [0u8; 4096];
                        while !req_bytes.windows(4).any(|w| w == b"\r\n\r\n") {
                            match stream.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => {
                                    req_bytes.extend_from_slice(&tmp[..n]);
                                    if req_bytes.len() > 16_384 {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let req = String::from_utf8_lossy(&req_bytes).to_ascii_lowercase();
                        if req.contains(&expected_auth) {
                            saw_vllm_bearer_c.store(true, Ordering::SeqCst);
                        }
                        if req.starts_with("get /v1/models") {
                            let body = r#"{"object":"list","data":[{"id":"qwen2.5-coder-32b"},{"id":"llama-3.3-70b"}]}"#;
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                            let _ = stream.flush();
                        }
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let host = format!("127.0.0.1:{}", addr.port());
        let token = random_hex(24).unwrap();
        let shutdown = Arc::new(AtomicBool::new(false));
        let h_c = home.clone();
        let t_c = token.clone();
        let s_c = Arc::clone(&shutdown);
        let handle = thread::spawn(move || {
            let ui_state = Arc::new(UiServerState::with_token_scrub_and_bins(
                addr,
                None,
                true,
                None,
                Arc::clone(&s_c),
                Some(t_c.clone()),
                jeo_bot_ai::AgentBinaryOverrides::default(),
            ));
            let runtime = RuntimeIngressConfig {
                sse_poll_interval: Duration::from_millis(40),
                sse_ping_interval: Duration::from_secs(10),
                ui: Some(ui_state),
                shutdown: Some(s_c),
                ..Default::default()
            };
            let _ = crate::serve_with_runtime(h_c, listener, t_c, 120, Some(40), runtime);
        });

        // 1. Auth, method, and CSRF enforcement on /api/ui/providers/test
        let test_llama_body = json!({ "provider": "llama-cpp", "timeout_ms": 2000 }).to_string();
        let r_unauth = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/test HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{test_llama_body}",
                test_llama_body.len()
            ),
        );
        assert_eq!(http_status(&r_unauth), 401, "{r_unauth}");

        let r_get = send_http(
            addr,
            &format!(
                "GET /api/ui/providers/test HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&r_get), 405, "{r_get}");

        let r_nocsrf = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/test HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{test_llama_body}",
                test_llama_body.len()
            ),
        );
        assert_eq!(http_status(&r_nocsrf), 403, "{r_nocsrf}");

        let r_state = send_http(
            addr,
            &format!(
                "GET /api/ui/state HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        );
        assert_eq!(http_status(&r_state), 200);
        let csrf = serde_json::from_str::<Value>(http_body(&r_state)).unwrap()["csrf_token"]
            .as_str()
            .unwrap()
            .to_string();

        // Reject active UI token in provider field and invalid timeout_ms type
        let r_tok_in_prov = json!({ "provider": token }).to_string();
        let r_tok = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/test HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{r_tok_in_prov}",
                r_tok_in_prov.len()
            ),
        );
        assert_eq!(http_status(&r_tok), 400, "{r_tok}");

        // 2. Configure llama-cpp as keyless local and test against loopback mock /v1/models
        let llama_cfg = json!({
            "provider": "llama-cpp",
            "model": "qwen2.5-coder-32b",
            "auth_source": "local",
            "base_url": format!("http://127.0.0.1:{mock_port}/v1"),
            "sync_router": false
        })
        .to_string();
        let r_llama_cfg = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{llama_cfg}",
                llama_cfg.len()
            ),
        );
        assert_eq!(http_status(&r_llama_cfg), 200, "{r_llama_cfg}");
        let llama_cfg_json: Value = serde_json::from_str(http_body(&r_llama_cfg)).unwrap();
        assert_eq!(llama_cfg_json["provider"]["auth_source"], "local");
        assert_eq!(llama_cfg_json["provider"]["supports_api_key"], true);
        assert_eq!(llama_cfg_json["provider"]["supports_keyless_local"], true);

        let r_llama_test = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/test HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{test_llama_body}",
                test_llama_body.len()
            ),
        );
        assert_eq!(http_status(&r_llama_test), 200, "{r_llama_test}");
        let llama_test_json: Value = serde_json::from_str(http_body(&r_llama_test)).unwrap();
        assert_eq!(llama_test_json["ok"], true, "{llama_test_json}");
        assert_eq!(llama_test_json["result"]["ok"], true, "{llama_test_json}");
        assert_eq!(
            llama_test_json["result"]["discovered_models"],
            json!(["qwen2.5-coder-32b", "llama-3.3-70b"])
        );
        assert!(llama_test_json["providers"]["api_providers"].is_array());

        // 3. Configure vllm with stored_key, verify zero secret leak and Bearer sent on test
        let vllm_key_cfg = json!({
            "provider": "vllm",
            "model": "qwen2.5-coder-32b",
            "auth_source": "stored_key",
            "api_key": vllm_secret,
            "base_url": format!("http://127.0.0.1:{mock_port}/v1"),
            "sync_router": false
        })
        .to_string();
        let r_vllm_key = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{vllm_key_cfg}",
                vllm_key_cfg.len()
            ),
        );
        assert_eq!(http_status(&r_vllm_key), 200, "{r_vllm_key}");
        assert!(!r_vllm_key.contains(vllm_secret), "{r_vllm_key}");
        assert!(!r_vllm_key.contains("UILOCALTESTSECRET"), "{r_vllm_key}");
        let vllm_key_json: Value = serde_json::from_str(http_body(&r_vllm_key)).unwrap();
        assert_eq!(vllm_key_json["provider"]["auth_source"], "stored_key");
        assert_eq!(vllm_key_json["provider"]["has_stored_key"], true);

        let test_vllm_body = json!({ "provider": "vllm", "timeout_ms": 2000 }).to_string();
        let r_vllm_test = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/test HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{test_vllm_body}",
                test_vllm_body.len()
            ),
        );
        assert_eq!(http_status(&r_vllm_test), 200, "{r_vllm_test}");
        assert!(!r_vllm_test.contains(vllm_secret), "{r_vllm_test}");
        assert!(!r_vllm_test.contains("UILOCALTESTSECRET"), "{r_vllm_test}");
        assert!(
            saw_vllm_bearer.load(Ordering::SeqCst),
            "mock /v1/models server must receive Authorization: Bearer header for vllm stored_key"
        );
        let vllm_test_json: Value = serde_json::from_str(http_body(&r_vllm_test)).unwrap();
        assert_eq!(vllm_test_json["ok"], true, "{vllm_test_json}");
        assert_eq!(
            vllm_test_json["result"]["discovered_models"],
            json!(["qwen2.5-coder-32b", "llama-3.3-70b"])
        );

        // 4. Configure vllm with env_var mode
        let vllm_env_cfg = json!({
            "provider": "vllm",
            "model": "qwen2.5-coder-32b",
            "auth_source": "env_var",
            "api_key_env": "VLLM_API_KEY",
            "base_url": format!("http://127.0.0.1:{mock_port}/v1"),
            "sync_router": false
        })
        .to_string();
        let r_vllm_env = send_http(
            addr,
            &format!(
                "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{vllm_env_cfg}",
                vllm_env_cfg.len()
            ),
        );
        assert_eq!(http_status(&r_vllm_env), 200, "{r_vllm_env}");
        assert!(!r_vllm_env.contains(vllm_secret), "{r_vllm_env}");
        let vllm_env_json: Value = serde_json::from_str(http_body(&r_vllm_env)).unwrap();
        assert_eq!(vllm_env_json["provider"]["auth_source"], "env_var");
        assert_eq!(vllm_env_json["provider"]["api_key_env"], "VLLM_API_KEY");
        assert_eq!(vllm_env_json["provider"]["has_stored_key"], false);

        // 5. Reject SSRF URLs for llama-cpp and vllm without echoing secrets
        for (prov, bad_url) in [
            ("vllm", "http://169.254.169.254:8000/v1"),
            ("vllm", "http://remote.example/v1"),
            ("llama-cpp", "http://169.254.169.254:8080/v1"),
            ("llama-cpp", "http://remote.example/v1"),
        ] {
            let bad_cfg = json!({
                "provider": prov,
                "auth_source": "stored_key",
                "api_key": vllm_secret,
                "base_url": bad_url,
            })
            .to_string();
            let r_bad = send_http(
                addr,
                &format!(
                    "POST /api/ui/providers/configure HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_cfg}",
                    bad_cfg.len()
                ),
            );
            assert_eq!(
                http_status(&r_bad),
                400,
                "prov={prov} url={bad_url} resp={r_bad}"
            );
            assert!(!r_bad.contains(vllm_secret), "{r_bad}");
            assert!(!r_bad.contains("UILOCALTESTSECRET"), "{r_bad}");
        }

        mock_stop.store(true, Ordering::SeqCst);
        let _ = mock_thread.join();
        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        let _ = fs::remove_dir_all(&base);
    }

    fn post_json_with_csrf(
        addr: SocketAddr,
        path: &str,
        token: &str,
        csrf: &str,
        body: &Value,
    ) -> String {
        let host = format!("127.0.0.1:{}", addr.port());
        let b = body.to_string();
        send_http(
            addr,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}",
                b.len()
            ),
        )
    }

    fn get_with_bearer(addr: SocketAddr, path: &str, token: &str) -> String {
        let host = format!("127.0.0.1:{}", addr.port());
        send_http(
            addr,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
            ),
        )
    }

    fn http_json_body(resp: &str) -> Value {
        serde_json::from_str(http_body(resp))
            .unwrap_or_else(|e| panic!("invalid JSON body ({e}): {resp}"))
    }

    #[test]
    fn v05_orch_sessions_channels_rooms_bots_and_jev_mode() {
        let (base, home, addr, token, shutdown, handle, exec) = setup_ui_home("v05-orch");
        let host = format!("127.0.0.1:{}", addr.port());
        let st_resp = get_with_bearer(addr, "/api/ui/state", &token);
        assert_eq!(http_status(&st_resp), 200, "{st_resp}");
        let st_json = http_json_body(&st_resp);
        let csrf = st_json["csrf_token"].as_str().unwrap().to_string();
        assert!(st_json.get("orch").is_some());
        assert!(st_json.get("backends").is_some());
        assert_eq!(
            st_json["ingress_paths"]["slack"],
            "/v1/channels/slack/events"
        );
        assert_eq!(
            st_json["ingress_paths"]["discord"],
            "/v1/channels/discord/interactions"
        );

        // CSRF guard on new mutating routes
        let no_csrf = send_http(
            addr,
            &format!(
                "POST /api/ui/sessions HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
            ),
        );
        assert_eq!(http_status(&no_csrf), 403, "{no_csrf}");
        let no_csrf_jev = send_http(
            addr,
            &format!(
                "POST /api/ui/evolve/jev/mode HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 14\r\n\r\n{{\"mode\":\"off\"}}"
            ),
        );
        assert_eq!(http_status(&no_csrf_jev), 403, "{no_csrf_jev}");

        // Bot create: full -> 403, readonly -> 201, pause/resume -> 200
        let r_full = post_json_with_csrf(
            addr,
            "/api/ui/bots",
            &token,
            &csrf,
            &json!({ "name": "Danger", "access_mode": "full" }),
        );
        assert_eq!(http_status(&r_full), 403, "{r_full}");

        let r_bot = post_json_with_csrf(
            addr,
            "/api/ui/bots",
            &token,
            &csrf,
            &json!({ "name": "Helper", "slug": "helper", "access_mode": "readonly", "provider": "mock" }),
        );
        assert_eq!(http_status(&r_bot), 201, "{r_bot}");
        let r_pause = post_json_with_csrf(
            addr,
            "/api/ui/bots/helper/pause",
            &token,
            &csrf,
            &json!({ "paused": true }),
        );
        assert_eq!(http_status(&r_pause), 200, "{r_pause}");
        assert_eq!(http_json_body(&r_pause)["bot"]["paused"], true);
        let r_resume = post_json_with_csrf(
            addr,
            "/api/ui/bots/helper/pause",
            &token,
            &csrf,
            &json!({ "paused": false }),
        );
        assert_eq!(http_status(&r_resume), 200, "{r_resume}");
        assert_eq!(http_json_body(&r_resume)["bot"]["paused"], false);

        // Session CRUD + task link + bot remove 409 while referenced
        let r_sess = post_json_with_csrf(
            addr,
            "/api/ui/sessions",
            &token,
            &csrf,
            &json!({ "title": "Helper chat", "kind": "direct", "bot_slug": "helper" }),
        );
        assert_eq!(http_status(&r_sess), 201, "{r_sess}");
        let sess_id = http_json_body(&r_sess)["session"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let r_rm_busy = post_json_with_csrf(
            addr,
            "/api/ui/bots/helper/remove",
            &token,
            &csrf,
            &json!({}),
        );
        assert_eq!(http_status(&r_rm_busy), 409, "{r_rm_busy}");

        let r_disp = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/dispatch"),
            &token,
            &csrf,
            &json!({ "prompt": "hello session", "dry_run": true }),
        );
        assert_eq!(http_status(&r_disp), 201, "{r_disp}");
        let disp_json = http_json_body(&r_disp);
        assert_eq!(disp_json["task"]["session_id"], sess_id);
        let tid = disp_json["task"]["id"].as_u64().unwrap();
        assert_eq!(disp_json["session"]["last_task_id"], tid);

        let r_task_link = post_json_with_csrf(
            addr,
            "/api/ui/tasks",
            &token,
            &csrf,
            &json!({ "bot": "helper", "prompt": "second", "session_id": sess_id, "dry_run": true }),
        );
        assert_eq!(http_status(&r_task_link), 201, "{r_task_link}");
        assert_eq!(http_json_body(&r_task_link)["task"]["session_id"], sess_id);

        let r_sess_upd = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/update"),
            &token,
            &csrf,
            &json!({ "title": "Renamed helper chat", "status": "paused" }),
        );
        assert_eq!(http_status(&r_sess_upd), 200, "{r_sess_upd}");
        assert_eq!(
            http_json_body(&r_sess_upd)["session"]["title"],
            "Renamed helper chat"
        );

        // Dispatch and task submit on paused session must fail with 409
        let r_disp_paused = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/dispatch"),
            &token,
            &csrf,
            &json!({ "prompt": "blocked paused", "dry_run": true }),
        );
        assert_eq!(http_status(&r_disp_paused), 409, "{r_disp_paused}");
        let r_task_paused = post_json_with_csrf(
            addr,
            "/api/ui/tasks",
            &token,
            &csrf,
            &json!({ "bot": "helper", "prompt": "blocked paused", "session_id": sess_id, "dry_run": true }),
        );
        assert_eq!(http_status(&r_task_paused), 409, "{r_task_paused}");

        // Archive session: dispatch/submit rejected, archived -> paused rejected, non-status edit rejected
        let r_sess_arch = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/update"),
            &token,
            &csrf,
            &json!({ "status": "archived" }),
        );
        assert_eq!(http_status(&r_sess_arch), 200, "{r_sess_arch}");
        let r_disp_arch = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/dispatch"),
            &token,
            &csrf,
            &json!({ "prompt": "blocked archived", "dry_run": true }),
        );
        assert_eq!(http_status(&r_disp_arch), 409, "{r_disp_arch}");
        let r_task_arch = post_json_with_csrf(
            addr,
            "/api/ui/tasks",
            &token,
            &csrf,
            &json!({ "bot": "helper", "prompt": "blocked archived", "session_id": sess_id, "dry_run": true }),
        );
        assert_eq!(http_status(&r_task_arch), 409, "{r_task_arch}");
        let r_arch_to_paused = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/update"),
            &token,
            &csrf,
            &json!({ "status": "paused" }),
        );
        assert_eq!(http_status(&r_arch_to_paused), 409, "{r_arch_to_paused}");
        let r_arch_edit = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/update"),
            &token,
            &csrf,
            &json!({ "title": "Should fail while archived" }),
        );
        assert_eq!(http_status(&r_arch_edit), 409, "{r_arch_edit}");

        // Restore archived -> active succeeds, then dispatch succeeds
        let r_arch_to_active = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/update"),
            &token,
            &csrf,
            &json!({ "status": "active" }),
        );
        assert_eq!(http_status(&r_arch_to_active), 200, "{r_arch_to_active}");
        let r_disp_resumed = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/dispatch"),
            &token,
            &csrf,
            &json!({ "prompt": "resumed session", "dry_run": true }),
        );
        assert_eq!(http_status(&r_disp_resumed), 201, "{r_disp_resumed}");

        let r_sess_list = get_with_bearer(addr, "/api/ui/sessions?bot=helper", &token);
        assert_eq!(http_status(&r_sess_list), 200, "{r_sess_list}");
        assert_eq!(http_json_body(&r_sess_list)["sessions"][0]["task_count"], 3);

        // Channel CRUD + raw secret rejection without echo + in-place update preserving cursor
        let raw_secret = "xoxb-SUPERSECRETRAWTOKEN123456";
        let r_bad_ch = post_json_with_csrf(
            addr,
            "/api/ui/channels",
            &token,
            &csrf,
            &json!({
                "name": "bad-ch",
                "kind": "slack",
                "bot_slug": "helper",
                "token_env": raw_secret,
            }),
        );
        assert_eq!(http_status(&r_bad_ch), 400, "{r_bad_ch}");
        assert!(!r_bad_ch.contains(raw_secret), "{r_bad_ch}");

        let r_room = post_json_with_csrf(
            addr,
            "/api/ui/rooms",
            &token,
            &csrf,
            &json!({ "name": "Ops Room", "members": ["sec", "helper"] }),
        );
        assert_eq!(http_status(&r_room), 201, "{r_room}");
        let room_id = http_json_body(&r_room)["room"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let r_ch = post_json_with_csrf(
            addr,
            "/api/ui/channels",
            &token,
            &csrf,
            &json!({
                "name": "ops-slack",
                "kind": "slack",
                "bot_slug": "helper",
                "room_id": room_id,
                "token_env": "JEO_TEST_UNUSED_SLACK_TOKEN",
                "channel_id": "C12345678",
                "require_mention": true,
            }),
        );
        assert_eq!(http_status(&r_ch), 201, "{r_ch}");
        {
            let db = home.open_db().unwrap();
            db.record_event_and_advance_cursor(
                "ops-slack",
                "1700000001.0001",
                "1700000001.0001",
                10,
            )
            .unwrap();
        }
        let r_ch_upd = post_json_with_csrf(
            addr,
            "/api/ui/channels/ops-slack/update",
            &token,
            &csrf,
            &json!({ "require_mention": false }),
        );
        assert_eq!(http_status(&r_ch_upd), 200, "{r_ch_upd}");
        let ch_upd_json = http_json_body(&r_ch_upd);
        assert_eq!(ch_upd_json["channel"]["cursor"], "1700000001.0001");
        assert_eq!(ch_upd_json["channel"]["channel"]["require_mention"], false);

        // Channel listen rejects interval_secs > 3600 with 400
        let r_listen_too_high = post_json_with_csrf(
            addr,
            "/api/ui/channels/ops-slack/listen/start",
            &token,
            &csrf,
            &json!({ "interval_secs": 3601 }),
        );
        assert_eq!(http_status(&r_listen_too_high), 400, "{r_listen_too_high}");

        // Room remove blocked while referenced by channel -> 409
        let r_room_busy = post_json_with_csrf(
            addr,
            &format!("/api/ui/rooms/{room_id}/remove"),
            &token,
            &csrf,
            &json!({}),
        );
        assert_eq!(http_status(&r_room_busy), 409, "{r_room_busy}");

        // Room post -> 202 queued, history -> 200, stop -> 200
        let r_post = post_json_with_csrf(
            addr,
            &format!("/api/ui/rooms/{room_id}/post"),
            &token,
            &csrf,
            &json!({ "text": "hello @sec", "dry_run": true }),
        );
        assert_eq!(http_status(&r_post), 202, "{r_post}");
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let r_hist = get_with_bearer(addr, &format!("/api/ui/rooms/{room_id}"), &token);
            assert_eq!(http_status(&r_hist), 200, "{r_hist}");
            let h_json = http_json_body(&r_hist);
            if h_json["messages"].as_array().is_some_and(|m| !m.is_empty()) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "room post never appeared in history"
            );
            thread::sleep(Duration::from_millis(25));
        }
        let r_stop = post_json_with_csrf(
            addr,
            &format!("/api/ui/rooms/{room_id}/stop"),
            &token,
            &csrf,
            &json!({}),
        );
        assert_eq!(http_status(&r_stop), 200, "{r_stop}");

        // Clean up channel -> room -> session -> bot
        host_loops::remember_listener(&home, "ops-slack", Some(30));
        let r_ch_rm = post_json_with_csrf(
            addr,
            "/api/ui/channels/ops-slack/remove",
            &token,
            &csrf,
            &json!({}),
        );
        assert_eq!(http_status(&r_ch_rm), 200, "{r_ch_rm}");
        assert!(host_loops::read_listeners(&home).is_empty());
        let r_room_rm = post_json_with_csrf(
            addr,
            &format!("/api/ui/rooms/{room_id}/remove"),
            &token,
            &csrf,
            &json!({}),
        );
        assert_eq!(http_status(&r_room_rm), 200, "{r_room_rm}");
        let r_sess_del = post_json_with_csrf(
            addr,
            &format!("/api/ui/sessions/{sess_id}/delete"),
            &token,
            &csrf,
            &json!({}),
        );
        assert_eq!(http_status(&r_sess_del), 200, "{r_sess_del}");
        let r_bot_rm = post_json_with_csrf(
            addr,
            "/api/ui/bots/helper/remove",
            &token,
            &csrf,
            &json!({}),
        );
        assert_eq!(http_status(&r_bot_rm), 200, "{r_bot_rm}");

        // JEV mode toggle off -> advisory -> off
        let r_adv = post_json_with_csrf(
            addr,
            "/api/ui/evolve/jev/mode",
            &token,
            &csrf,
            &json!({ "mode": "advisory" }),
        );
        assert_eq!(http_status(&r_adv), 200, "{r_adv}");
        assert_eq!(http_json_body(&r_adv)["mode"], "advisory");
        let r_off = post_json_with_csrf(
            addr,
            "/api/ui/evolve/jev/mode",
            &token,
            &csrf,
            &json!({ "mode": "off" }),
        );
        assert_eq!(http_status(&r_off), 200, "{r_off}");
        assert_eq!(http_json_body(&r_off)["mode"], "off");

        // SSE snapshot includes orch fields & emits orch_update when a room is created
        let mut sse_stream = TcpStream::connect(addr).unwrap();
        sse_stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        sse_stream
            .write_all(
                format!(
                    "GET /api/ui/events HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
        let mut sse_reader = std::io::BufReader::new(sse_stream);
        let mut saw_snapshot = false;
        let mut saw_orch_update = false;
        let mut triggered = false;
        let sse_deadline = Instant::now() + Duration::from_secs(30);
        let mut line = String::new();
        while Instant::now() < sse_deadline {
            line.clear();
            match sse_reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if line.contains("event: snapshot") {
                        saw_snapshot = true;
                    }
                    if saw_snapshot && !triggered && line.contains("\"ingress_paths\"") {
                        triggered = true;
                        let r_new_room = post_json_with_csrf(
                            addr,
                            "/api/ui/rooms",
                            &token,
                            &csrf,
                            &json!({ "name": "SSE Room", "members": ["sec"] }),
                        );
                        assert_eq!(http_status(&r_new_room), 201, "{r_new_room}");
                    }
                    if line.contains("event: orch_update") {
                        saw_orch_update = true;
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        assert!(saw_snapshot, "SSE must emit snapshot");
        assert!(saw_orch_update, "SSE must emit orch_update");

        shutdown.store(true, Ordering::SeqCst);
        let _ = handle.join();
        exec.shutdown_and_join();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn orch_payload_and_state_snapshot_match_after_batching() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-ui-orch-state-batch-{}",
            random_hex(6).unwrap()
        ));
        let ws_a = base.join("ws-a");
        let ws_b = base.join("ws-b");
        fs::create_dir_all(&ws_a).unwrap();
        fs::create_dir_all(&ws_b).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Alpha".into(),
            slug: Some("alpha".into()),
            description: Some("First".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws_a,
            model: Some("gpt-test".into()),
            provider: Some("openai".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::Medium),
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        orch.create_bot(CreateBotParams {
            name: "Beta".into(),
            slug: Some("beta".into()),
            description: Some("Second".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws_b,
            model: Some("claude-test".into()),
            provider: Some("anthropic".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        home.write_memory_md_lines("alpha", &["line one".into(), "line two".into()])
            .unwrap();

        let db = home.open_db().unwrap();
        db.add_memories_batch(
            "alpha",
            &[
                ("manual".into(), "alpha recall one".into(), vec![]),
                ("manual".into(), "alpha recall two".into(), vec![]),
            ],
        )
        .unwrap();
        let room = db
            .create_room("Ops Room", &["alpha".into(), "beta".into()], 4, 12)
            .unwrap();
        let (_msg, reserved) = db
            .post_human_message_and_reserve(&room.id, "human", "hello room", &["beta".into()])
            .unwrap();
        assert_eq!(reserved.len(), 1);
        db.add_channel(&jeo_bot_types::ChannelConfig {
            name: "ops-slack".into(),
            kind: ChannelKind::Slack,
            bot_slug: "alpha".into(),
            room_id: Some(room.id.clone()),
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: None,
            channel_id: None,
            allowed_channels: Vec::new(),
            allowed_users: Vec::new(),
            require_mention: true,
            created_at: String::new(),
            updated_at: String::new(),
        })
        .unwrap();
        db.set_channel_cursor("ops-slack", "1700000000.000001")
            .unwrap();
        let _ = db
            .record_channel_event_if_new("ops-slack", "evt-1", 100)
            .unwrap();
        let sess = db
            .create_session(&BotSessionRecord {
                id: "sess-batch-ui".into(),
                title: "UI Session".into(),
                kind: SessionKind::Room,
                status: SessionStatus::Active,
                bot_slug: "alpha".into(),
                room_id: Some(room.id.clone()),
                channel_name: Some("ops-slack".into()),
                external_thread_id: None,
                mode: None,
                thinking: None,
                workspace: None,
                last_task_id: None,
                created_at: String::new(),
                updated_at: String::new(),
            })
            .unwrap();
        db.create_task_needing_confirm_in_session(
            jeo_bot_store::NewTaskInput {
                bot_slug: "alpha".into(),
                title: "Confirm task".into(),
                prompt: "check".into(),
                mode: "auto".into(),
                requested_thinking: ThinkingLevel::Auto,
                parent_task_id: None,
                execution_options: jeo_bot_types::TaskExecutionOptions::default(),
            },
            "Proceed?",
            &["Proceed".into(), "Cancel".into()],
            Some(&sess.id),
        )
        .unwrap();
        drop(db);

        let shutdown = Arc::new(AtomicBool::new(false));
        let ui_state = UiServerState::with_token_scrub(
            "127.0.0.1:0".parse().unwrap(),
            Some("alpha".into()),
            true,
            None,
            shutdown,
            None,
        );
        let orch_payload = build_orch_payload(&home, &ui_state);
        let state_payload = read_ui_state_payload(&home, &ui_state, true, None).unwrap();

        assert_eq!(state_payload.get("orch"), orch_payload.get("orch"));
        assert_eq!(state_payload.get("backends"), orch_payload.get("backends"));
        assert_eq!(state_payload.get("rooms"), orch_payload.get("rooms"));
        assert_eq!(state_payload.get("sessions"), orch_payload.get("sessions"));
        assert_eq!(state_payload.get("channels"), orch_payload.get("channels"));
        assert_eq!(state_payload["rooms_count"], json!(1));
        assert_eq!(state_payload["sessions_count"], json!(1));
        assert_eq!(state_payload["channels_count"], json!(1));
        assert_eq!(state_payload["rooms"][0]["message_count"], json!(1));
        assert_eq!(state_payload["rooms"][0]["handoff_count"], json!(1));
        assert_eq!(state_payload["rooms"][0]["active_handoff_count"], json!(1));
        assert_eq!(state_payload["sessions"][0]["task_count"], json!(1));
        assert_eq!(
            state_payload["sessions"][0]["pending_confirm_count"],
            json!(1)
        );
        assert_eq!(
            state_payload["channels"][0]["cursor"],
            json!("1700000000.000001")
        );
        assert_eq!(
            state_payload["channels"][0]["recent_events"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let bots = state_payload["bots"].as_array().unwrap();
        let alpha = bots.iter().find(|b| b["slug"] == "alpha").unwrap();
        assert_eq!(alpha["memory_core_lines"], json!(2));
        assert_eq!(alpha["memory_recall_entries"], json!(2));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sanitize_fast_path_matches_full_scanner_on_edge_cases() {
        fn full_reference(s: &str, active_token: Option<&str>) -> String {
            let cleaned = strip_ansi_and_controls(s);
            let mut ranges = find_split_secret_and_token_ranges(&cleaned, active_token);
            if ranges.is_empty() {
                return redact_secrets(&cleaned).text;
            }
            merge_ranges(&mut ranges);
            let orig_redacted = redact_secrets(&cleaned);
            if orig_redacted.redacted_lines > 0 {
                let mut extra_ranges: Vec<(usize, usize)> = Vec::new();
                let mut range_idx = 0usize;
                let mut line_start = 0usize;
                let mut redacted_lines_iter = orig_redacted.text.split('\n');
                for raw_line in cleaned.split('\n') {
                    let line_end = line_start + raw_line.len();
                    let orig_line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                    while range_idx < ranges.len() && ranges[range_idx].1 <= line_start {
                        range_idx += 1;
                    }
                    let mut has_overlap = false;
                    let mut needs_full_line = false;
                    let mut j = range_idx;
                    while j < ranges.len() && ranges[j].0 < line_end {
                        let (rs, _) = ranges[j];
                        has_overlap = true;
                        if rs < line_start || orig_line.contains('=') || orig_line.contains(':') {
                            needs_full_line = true;
                            break;
                        }
                        j += 1;
                    }
                    if orig_redacted.dropped_key_blocks == 0 {
                        if let Some(red_line) = redacted_lines_iter.next() {
                            if needs_full_line
                                && line_end > line_start
                                && orig_line != red_line
                                && red_line == REDACTED_LINE_MARKER
                            {
                                extra_ranges.push((line_start, line_end));
                            }
                        }
                    } else if needs_full_line
                        && has_overlap
                        && line_end > line_start
                        && !orig_line.contains("-----BEGIN ")
                        && redact_secrets(orig_line).redacted_lines > 0
                    {
                        extra_ranges.push((line_start, line_end));
                    }
                    line_start = line_end + 1;
                }
                if !extra_ranges.is_empty() {
                    ranges.extend(extra_ranges);
                    merge_ranges(&mut ranges);
                }
            }
            let after_split = apply_merged_redaction_ranges(&cleaned, &ranges);
            redact_secrets(&after_split).text
        }

        assert!(matches!(
            strip_ansi_and_controls("plain ascii\n\ttext"),
            Cow::Borrowed(_)
        ));
        assert!(matches!(
            strip_ansi_and_controls("안녕하세요 정상 UTF-8 텍스트"),
            Cow::Borrowed(_)
        ));

        let active = "tok_live_secret_9876543210abcdef";
        let cases = [
            "",
            "simple status ok",
            "multi line\n\tclean text here",
            "안녕하세요 정상 한국어 메시지",
            "task completed with no secrets at all",
            "ANSI \x1b[31mred\x1b[0m and \x1b]52;c;AAAA\x07ok",
            "split active tok_\u{200b}live_secret_9876543210abcdef here",
            "space active tok_ live_secret_9876543210abcdef here",
            "lsep active tok_\u{2028}live_secret_9876543210abcdef here",
            "sk-ant-api03-1234567890abcdef",
            "s k-\u{200b}ant-api03-1234567890abcdef",
            "ghp_123456789012345678901234567890123456",
            "g h p _ 123456789012345678901234567890123456",
            "xoxb-\n12345678-abcdefgh",
            "AIzaSyDummyKey12345678901234567890123",
            "AKIA1234567890ABCDEF",
            "ASIA1234567890ABCDEF",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "eyJ\nheader123.payload123.sig1234",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabcdef",
            "Authorization: Bearer abcdef1234567890",
            "bearer abcdef1234567890xyz",
            "api_key=supersecretvalue123",
            "비밀번호: mysecretpassword",
            "https://user:pass@example.com/path",
            "re_12345678901234567890",
            "SG.12345678901234567890",
            "tvly-1234567890123456",
            "npm_123456789012345678901234",
            "prefix eyJ without dots",
            "contains Bearer short",
            "has AKIA prefix only",
        ];
        for case in cases {
            assert_eq!(
                sanitize_and_redact_text(case, Some(active)),
                full_reference(case, Some(active)),
                "mismatch with active token on case: {case:?}"
            );
            assert_eq!(
                sanitize_and_redact_text(case, None),
                full_reference(case, None),
                "mismatch without active token on case: {case:?}"
            );
        }
    }

    #[test]
    fn concurrent_stop_channel_listener_cannot_spawn_duplicate_listener() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-ui-listener-stop-{}",
            random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "ops".into(),
            slug: Some("ops".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        std::env::set_var("TEST_UI_STOP_SLACK_TOK", "xoxb-ui-stop-tok");
        orch.channel_add(jeo_bot_bots::AddChannelParams {
            name: "ops-stop".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_UI_STOP_SLACK_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C123456".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let cfg = UiServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            bot: Some("ops".into()),
            token: Some("ui-stop-secret-token-0123456789abcd".into()),
            dry_run: true,
            no_executor: true,
            allow_non_loopback: false,
            rate_limit_per_min: 300,
            token_env_name: None,
        };
        let (srv_listener, srv_addr, token, _) = bind_ui_server(home.clone(), &cfg).unwrap();
        let ui_state = Arc::new(UiServerState::with_token_scrub(
            srv_addr,
            Some("ops".into()),
            true,
            None,
            Arc::new(AtomicBool::new(false)),
            Some(token.clone()),
        ));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let turn = CancelToken::new();
        let release_worker = Arc::new(AtomicBool::new(false));
        let release_bg = Arc::clone(&release_worker);
        let state_pair = Arc::new((Mutex::new(ListenerLifecycle::Running), Condvar::new()));
        let state_bg = Arc::clone(&state_pair);
        let status = Arc::new(Mutex::new(ChannelListenerSnapshot {
            channel_name: "ops-stop".into(),
            running: true,
            interval_secs: 5,
            dry_run: true,
            ..Default::default()
        }));
        let status_bg = Arc::clone(&status);
        let handle = thread::spawn(move || {
            while !release_bg.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(20));
            }
            status_bg.lock().unwrap().running = false;
            let (lock, cvar) = &*state_bg;
            *lock.lock().unwrap() = ListenerLifecycle::Stopped;
            cvar.notify_all();
        });
        ui_state.channel_listeners.lock().unwrap().insert(
            "ops-stop".into(),
            ManagedChannelListener {
                generation: 1,
                state: state_pair,
                stop: stop_flag,
                turn: turn.clone(),
                status,
                handle: Some(handle),
            },
        );

        // First stop waits 1s and leaves entry in Stopping while worker is still alive.
        let ui_s1 = Arc::clone(&ui_state);
        let t1 = thread::spawn(move || ui_s1.stop_channel_listener("ops-stop"));
        thread::sleep(Duration::from_millis(50));
        // Second concurrent stop returns immediately without removing the Stopping entry.
        let t_start = Instant::now();
        assert!(
            turn.is_cancelled(),
            "Stop reaches the agent that is answering"
        );
        let snap2 = ui_state.stop_channel_listener("ops-stop").unwrap();
        assert!(t_start.elapsed() < Duration::from_millis(900));
        assert!(snap2.running);
        assert!(ui_state
            .channel_listeners
            .lock()
            .unwrap()
            .contains_key("ops-stop"));

        // `/listen/start` must reject with 409 Conflict while Stopping.
        let csrf = ui_state.bearer_csrf_token.clone();
        let shutdown = Arc::new(AtomicBool::new(false));
        let ui_srv = Arc::clone(&ui_state);
        let home_srv = home.clone();
        let tok_srv = token.clone();
        let shut_srv = Arc::clone(&shutdown);
        let srv_thread = thread::spawn(move || {
            let _ = crate::serve_with_runtime(
                home_srv,
                srv_listener,
                tok_srv,
                300,
                None,
                crate::RuntimeIngressConfig {
                    ui: Some(ui_srv),
                    shutdown: Some(shut_srv),
                    ..crate::RuntimeIngressConfig::default()
                },
            );
        });
        let r_start = post_json_with_csrf(
            srv_addr,
            "/api/ui/channels/ops-stop/listen/start",
            &token,
            &csrf,
            &json!({ "interval_secs": 5 }),
        );
        assert_eq!(http_status(&r_start), 409, "{r_start}");
        let _ = t1.join().unwrap();
        // Still Stopping after 1s timeout, so still present and still 409.
        assert!(ui_state
            .channel_listeners
            .lock()
            .unwrap()
            .contains_key("ops-stop"));
        release_worker.store(true, Ordering::Relaxed);
        ui_state.shutdown_channel_listeners();
        shutdown.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(srv_addr);
        let _ = srv_thread.join();
        let _ = fs::remove_dir_all(&base);
    }

    /// UI server on a home with a mock bot (`sec`), an `agy` CLI that is signed in and a `claude`
    /// CLI that is not. `dry_run` is off, so a room turn really calls the fake CLI.
    #[cfg(unix)]
    struct AgentUi {
        base: PathBuf,
        home: BotHome,
        addr: SocketAddr,
        token: String,
        csrf: String,
        shutdown: Arc<AtomicBool>,
        handle: thread::JoinHandle<()>,
        exec: Arc<TaskExecutor>,
    }

    #[cfg(unix)]
    impl AgentUi {
        fn start(tag: &str) -> Self {
            use std::os::unix::fs::PermissionsExt;

            let base =
                std::env::temp_dir().join(format!("jeo-bot-ui-{tag}-{}", random_hex(6).unwrap()));
            let write_exec = |name: &str, body: &str| -> String {
                let p = base.join(name);
                fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
                fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
                p.to_string_lossy().to_string()
            };
            let ws = base.join("ws-bot");
            fs::create_dir_all(&ws).unwrap();
            let agy = write_exec(
                "agy",
                r#"case "${1:-}" in
  --version) echo "1.6.4";;
  login) echo "Signed in as alice@example.test (Google OAuth).";;
  models) printf 'gemini-4-neon-high  Gemini Neon (High)\ngemini-4-flash  Gemini Flash\n';;
  --output-format) printf '{"status":"SUCCESS","response":"ANSWERED_BY_AGY","model":"gemini-4-flash"}\n';;
esac"#,
            );
            let claude = write_exec(
                "claude",
                r#"case "${1:-}" in
  --version) echo "2.1.354";;
  auth) echo '{"loggedIn":false}'; exit 1;;
esac"#,
            );
            let missing = base.join("missing-bin").to_string_lossy().to_string();
            let bins = AgentBinaryOverrides::default()
                .with_bin(CliAgentKind::Agy, agy)
                .with_bin(CliAgentKind::Claude, claude)
                .with_bin(CliAgentKind::Codex, missing.clone())
                .with_bin(CliAgentKind::Jeo, missing.clone())
                .with_bin(CliAgentKind::Gemini, missing.clone())
                .with_bin(CliAgentKind::OpenCode, missing.clone())
                .with_bin(CliAgentKind::Pi, missing.clone())
                .with_orca_bin(missing);

            let home = BotHome::new(base.join("home"));
            let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(bins.clone());
            orch.init().unwrap();
            orch.create_bot(CreateBotParams {
                name: "Secretary".into(),
                slug: Some("sec".into()),
                description: None,
                access_mode: AccessMode::WorktreeWrite,
                workspace: ws,
                model: None,
                provider: Some("mock".into()),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: Some(ThinkingLevel::Medium),
                template_id: None,
                soul: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap();

            let token = "SESSIONDEFAULTSTOKEN0123456789ABCDEF01".to_string();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let exec = Arc::new(TaskExecutor::start_with_options(orch, None, false).unwrap());
            let shutdown = Arc::new(AtomicBool::new(false));
            let ui_state = Arc::new(UiServerState::with_token_scrub_and_bins(
                addr,
                Some("sec".into()),
                false,
                Some(Arc::clone(&exec)),
                Arc::clone(&shutdown),
                Some(token.clone()),
                bins,
            ));
            let runtime = RuntimeIngressConfig {
                ui: Some(ui_state),
                shutdown: Some(Arc::clone(&shutdown)),
                ..Default::default()
            };
            let home_srv = home.clone();
            let token_srv = token.clone();
            let handle = thread::spawn(move || {
                let _ =
                    crate::serve_with_runtime(home_srv, listener, token_srv, 300, None, runtime);
            });
            wait_for_ui_ready(addr);
            let csrf = fetch_csrf_bearer(addr, &token);
            Self {
                base,
                home,
                addr,
                token,
                csrf,
                shutdown,
                handle,
                exec,
            }
        }

        fn post(&self, path: &str, body: &Value) -> (u16, Value) {
            let resp = post_json_with_csrf(self.addr, path, &self.token, &self.csrf, body);
            (http_status(&resp), http_json_body(&resp))
        }

        fn create_session(&self, body: &Value) -> String {
            let (status, json) = self.post("/api/ui/sessions", body);
            assert_eq!(status, 201, "{json}");
            json["session"]["id"].as_str().unwrap().to_string()
        }

        /// Text of the first bot reply in the room, once the background turn has written it.
        fn wait_for_room_reply(&self, room_id: &str) -> String {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                let resp =
                    get_with_bearer(self.addr, &format!("/api/ui/rooms/{room_id}"), &self.token);
                let json = http_json_body(&resp);
                let reply = json["messages"].as_array().and_then(|msgs| {
                    msgs.iter()
                        .find(|m| m["sender"] == "sec")
                        .and_then(|m| m["text"].as_str())
                });
                if let Some(text) = reply {
                    return text.to_string();
                }
                assert!(Instant::now() < deadline, "no bot reply in room: {json}");
                thread::sleep(Duration::from_millis(25));
            }
        }

        fn stop(self) {
            self.shutdown.store(true, Ordering::SeqCst);
            let _ = self.handle.join();
            self.exec.shutdown_and_join();
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    #[cfg(unix)]
    fn session_mode_and_thinking_are_the_defaults_for_chat_tasks() {
        let ui = AgentUi::start("sess-task-defaults");
        let sid = ui.create_session(&json!({
            "title": "Pinned", "kind": "direct", "bot_slug": "sec",
            "mode": "pinned:openai/gpt-5", "thinking": "low",
        }));

        // Nothing named in the request: the session decides.
        let (status, json) = ui.post(
            "/api/ui/tasks",
            &json!({ "bot": "sec", "prompt": "hi", "session_id": sid, "dry_run": true }),
        );
        assert_eq!(status, 201, "{json}");
        assert_eq!(json["task"]["mode"], "pinned:openai/gpt-5", "{json}");
        assert_eq!(json["task"]["requested_thinking"], "low", "{json}");

        // Named in the request: the request decides.
        let (status, json) = ui.post(
            "/api/ui/tasks",
            &json!({
                "bot": "sec", "prompt": "hi", "session_id": sid, "dry_run": true,
                "mode": "pinned:mock/other", "thinking": "high",
            }),
        );
        assert_eq!(status, 201, "{json}");
        assert_eq!(json["task"]["mode"], "pinned:mock/other", "{json}");
        assert_eq!(json["task"]["requested_thinking"], "high", "{json}");
        let (status, json) = ui.post(
            "/api/ui/tasks",
            &json!({
                "bot": "sec", "prompt": "hi", "session_id": sid, "dry_run": true,
                "provider": "mock",
            }),
        );
        assert_eq!(status, 201, "{json}");
        assert_eq!(json["task"]["mode"], "pinned:mock", "{json}");

        // No session: the bot decides, as before.
        let (status, json) = ui.post(
            "/api/ui/tasks",
            &json!({ "bot": "sec", "prompt": "hi", "dry_run": true }),
        );
        assert_eq!(status, 201, "{json}");
        assert_eq!(json["task"]["mode"], "pinned:mock", "{json}");
        assert_eq!(json["task"]["requested_thinking"], "medium", "{json}");

        // A mode that does not parse is reported, not silently replaced by the bot's.
        let bad = ui.create_session(&json!({
            "title": "Typo", "kind": "direct", "bot_slug": "sec", "mode": "opus",
        }));
        let (status, json) = ui.post(
            "/api/ui/tasks",
            &json!({ "bot": "sec", "prompt": "hi", "session_id": bad, "dry_run": true }),
        );
        assert_eq!(status, 400, "{json}");
        assert!(
            json["error"]
                .as_str()
                .unwrap()
                .contains("invalid execution mode"),
            "{json}"
        );
        ui.stop();
    }

    #[test]
    #[cfg(unix)]
    fn session_workspace_agent_and_thinking_are_the_defaults_for_coding() {
        let ui = AgentUi::start("sess-code-defaults");
        let ws = ui.base.join("ws-session");
        fs::create_dir_all(&ws).unwrap();
        let sid = ui.create_session(&json!({
            "title": "Repo", "kind": "direct", "bot_slug": "sec",
            "mode": "agent:agy/gemini-4-flash", "thinking": "low",
            "workspace": ws.to_string_lossy(),
        }));
        let sess_resp = get_with_bearer(ui.addr, "/api/ui/sessions", &ui.token);
        let shown = http_json_body(&sess_resp)["sessions"][0]["workspace"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            shown.contains("ws-session") && shown != ws.to_string_lossy(),
            "{shown}"
        );

        let (status, json) = ui.post(
            "/api/ui/code",
            &json!({ "bot": "sec", "prompt": "add tests", "session_id": sid, "dry_run": true }),
        );
        assert_eq!(status, 200, "{json}");
        let plan = &json["result"]["plan"];
        assert_eq!(plan["workspace"], shown.as_str(), "{json}");
        assert_eq!(plan["agent"], "agy", "{json}");
        assert_eq!(plan["model"], "gemini-4-flash", "{json}");
        assert_eq!(plan["thinking"], "low", "{json}");
        assert!(
            !json.to_string().contains(&*ws.to_string_lossy()),
            "raw session workspace leaked: {json}"
        );

        // Without the session the bot's own workspace is used, and a posted one still wins.
        let (status, json) = ui.post(
            "/api/ui/code",
            &json!({ "bot": "sec", "prompt": "add tests", "agent": "agy", "dry_run": true }),
        );
        assert_eq!(status, 200, "{json}");
        let bot_ws = json["result"]["plan"]["workspace"].as_str().unwrap();
        assert!(bot_ws.contains("ws-bot"), "{json}");
        let other = ui.base.join("ws-other");
        fs::create_dir_all(&other).unwrap();
        let (status, json) = ui.post(
            "/api/ui/code",
            &json!({
                "bot": "sec", "prompt": "add tests", "session_id": sid, "dry_run": true,
                "workspace": other.to_string_lossy(), "model": "gemini-4-neon-high", "agent": "agy",
            }),
        );
        assert_eq!(status, 200, "{json}");
        let plan = &json["result"]["plan"];
        assert!(
            plan["workspace"].as_str().unwrap().contains("ws-other"),
            "{json}"
        );
        assert_eq!(plan["model"], "gemini-4-neon-high", "{json}");
        ui.stop();
    }

    /// The same words as in the bot editor, and the same checks as for a whole path.
    #[test]
    #[cfg(unix)]
    fn a_folder_may_start_with_the_home_folder() {
        let ui = AgentUi::start("code-tilde");
        let ws = ui.base.join("ws-tilde");
        fs::create_dir_all(&ws).unwrap();
        let run = |folder: &str| {
            ui.post(
                "/api/ui/code",
                &json!({ "bot": "sec", "prompt": "x", "agent": "agy", "dry_run": true, "workspace": folder }),
            )
        };
        // From the home folder up to `/`, so that nothing is made in a real home.
        let home = fs::canonicalize(bot_folders::user_home().unwrap()).unwrap();
        let up = "../".repeat(home.components().count());
        let (status, json) = run(&format!("~/{up}{}", ws.display()));
        assert_eq!(status, 200, "{json}");
        let shown = json["result"]["plan"]["workspace"].as_str().unwrap();
        assert!(shown.contains("ws-tilde"), "{json}");

        for (folder, why) in [
            ("~/", "home directory"),
            ("~", "home directory"),
            ("~nobody/app", "cannot canonicalize"),
        ] {
            let (status, json) = run(folder);
            assert_eq!(status, 400, "{folder}: {json}");
            assert!(json["error"].as_str().unwrap().contains(why), "{json}");
        }

        // The folder of a chat, new and changed, and of a new bot.
        let folder = format!("~/{up}{}", ws.display());
        let mut chat = json!({
            "title": "Repo", "kind": "direct", "bot_slug": "sec", "workspace": folder,
        });
        let made = ui.create_session(&chat);
        chat["workspace"] = Value::Null;
        let changed = ui.create_session(&chat);
        let update = format!("/api/ui/sessions/{changed}/update");
        let (status, json) = ui.post(&update, &json!({ "workspace": folder }));
        assert_eq!(status, 200, "{json}");
        let db = ui.home.open_db().unwrap();
        for id in [made, changed] {
            let stored = db.get_session(&id).unwrap().unwrap().workspace.unwrap();
            assert_eq!(Path::new(&stored), fs::canonicalize(&ws).unwrap());
        }
        let (status, json) = ui.post(&update, &json!({ "workspace": "~/" }));
        assert_eq!(status, 400, "{json}");
        let (status, json) = ui.post(
            "/api/ui/bots",
            &json!({ "name": "Tilde", "workspace": folder }),
        );
        assert_eq!(status, 201, "{json}");
        let bot = ui
            .home
            .load_bot(json["bot"]["slug"].as_str().unwrap())
            .unwrap();
        assert!(bot.workspace.ends_with("ws-tilde"), "{}", bot.workspace);
        ui.stop();
    }

    /// The stored session path gets the checks of a posted one on every run, not only when saved.
    #[test]
    #[cfg(unix)]
    fn stored_session_workspace_is_validated_again_for_each_coding_run() {
        let ui = AgentUi::start("sess-ws-recheck");
        let ws = ui.base.join("ws-session");
        fs::create_dir_all(&ws).unwrap();
        let sid = ui.create_session(&json!({
            "title": "Repo", "kind": "direct", "bot_slug": "sec", "workspace": ws.to_string_lossy(),
        }));
        let run = || {
            ui.post(
                "/api/ui/code",
                &json!({ "bot": "sec", "prompt": "x", "session_id": sid, "agent": "agy", "dry_run": true }),
            )
        };
        assert_eq!(run().0, 200);

        // The directory is swapped for a link into the config home after the session was saved.
        fs::remove_dir(&ws).unwrap();
        std::os::unix::fs::symlink(&ui.home.root, &ws).unwrap();
        let (status, json) = run();
        assert_eq!(status, 400, "{json}");
        let err = json["error"].as_str().unwrap();
        assert!(err.contains("forbidden config root"), "{json}");

        fs::remove_file(&ws).unwrap();
        let (status, json) = run();
        assert_eq!(status, 400, "{json}");
        assert!(
            !json.to_string().contains(&*ws.to_string_lossy()),
            "raw session workspace leaked: {json}"
        );
        ui.stop();
    }

    #[test]
    #[cfg(unix)]
    fn session_workspace_cannot_be_moved_onto_a_full_access_bot() {
        let ui = AgentUi::start("sess-ws-full");
        let ws = ui.base.join("ws-session");
        fs::create_dir_all(&ws).unwrap();
        for (slug, access_mode) in [("boss", AccessMode::Full), ("peer", AccessMode::Readonly)] {
            BotOrchestrator::new(ui.home.clone())
                .create_bot(CreateBotParams {
                    name: slug.into(),
                    slug: Some(slug.into()),
                    description: None,
                    access_mode,
                    workspace: ws.clone(),
                    model: None,
                    provider: Some("mock".into()),
                    agent: None,
                    role: None,
                    orca_account: None,
                    managed_account: None,
                    coding_workspace: None,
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
        let with_ws = ui.create_session(&json!({
            "title": "Repo", "kind": "direct", "bot_slug": "sec", "workspace": ws.to_string_lossy(),
        }));
        let plain = ui.create_session(&json!({
            "title": "Plain", "kind": "direct", "bot_slug": "sec",
        }));
        for (sid, body, want) in [
            (&with_ws, json!({ "bot_slug": "boss" }), 403),
            (&with_ws, json!({ "bot_slug": "sec", "mode": "auto" }), 200),
            (&with_ws, json!({ "bot_slug": "peer" }), 200),
            (
                &with_ws,
                json!({ "bot_slug": "boss", "workspace": null }),
                200,
            ),
            (&plain, json!({ "bot_slug": "boss" }), 200),
            // Already on the full-access bot and without a workspace: ordinary edits still work.
            (&plain, json!({ "bot_slug": "boss", "mode": "auto" }), 200),
        ] {
            let (status, json) = ui.post(&format!("/api/ui/sessions/{sid}/update"), &body);
            assert_eq!(status, want, "{body}: {json}");
        }
        ui.stop();
    }

    #[test]
    #[cfg(unix)]
    fn session_mode_applies_to_room_and_channel_dispatch() {
        let ui = AgentUi::start("sess-room-mode");
        let room = |name: &str| -> String {
            let (status, json) = ui.post(
                "/api/ui/rooms",
                &json!({ "name": name, "members": ["sec"] }),
            );
            assert_eq!(status, 201, "{json}");
            json["room"]["id"].as_str().unwrap().to_string()
        };
        let room_session = |room_id: &str, mode: &str| -> String {
            ui.create_session(&json!({
                "title": "Room", "kind": "room", "bot_slug": "sec", "room_id": room_id, "mode": mode,
            }))
        };

        // The member bot is on `mock`; only the session's mode can reach the agy CLI.
        let r1 = room("Dispatch");
        let sid = room_session(&r1, "agent:agy/gemini-4-flash");
        let (status, json) = ui.post(
            &format!("/api/ui/sessions/{sid}/dispatch"),
            &json!({ "prompt": "@sec hello" }),
        );
        assert_eq!(status, 202, "{json}");
        assert_eq!(ui.wait_for_room_reply(&r1), "ANSWERED_BY_AGY");

        // The Chat view posts to the room directly and passes the session's mode along.
        let r2 = room("Chat view");
        let (status, json) = ui.post(
            &format!("/api/ui/rooms/{r2}/post"),
            &json!({ "text": "@sec hello", "mode": "agent:agy/gemini-4-flash", "thinking": "low" }),
        );
        assert_eq!(status, 202, "{json}");
        assert_eq!(ui.wait_for_room_reply(&r2), "ANSWERED_BY_AGY");

        // A bad mode fails before the message is queued.
        let r3 = room("Bad mode");
        let sid = room_session(&r3, "pinned:no-such-provider/x");
        for (path, body) in [
            (
                format!("/api/ui/sessions/{sid}/dispatch"),
                json!({ "prompt": "@sec hello" }),
            ),
            (
                format!("/api/ui/rooms/{r3}/post"),
                json!({ "text": "@sec hello", "mode": "opus" }),
            ),
        ] {
            let (status, json) = ui.post(&path, &body);
            assert_eq!(status, 400, "{path}: {json}");
        }
        let messages = ui.home.open_db().unwrap().count_room_messages(&r3).unwrap();
        assert_eq!(messages, 0, "a rejected dispatch must not post to the room");

        let (status, json) = ui.post(
            "/api/ui/channels",
            &json!({
                "name": "ops", "kind": "slack", "bot_slug": "sec",
                "token_env": "JEO_TEST_UNUSED_SLACK_TOKEN", "channel_id": "C12345678",
            }),
        );
        assert_eq!(status, 201, "{json}");
        // `claude` is signed out, so an answer from it is refused even in a dry run. The refusal
        // shows that the session's mode reached the channel turn.
        let bad = "pinned:no-such-provider/x";
        for (mode, action, want, needle) in [
            ("agent:claude", "ask_and_send", 500, "auth login claude"),
            (bad, "ask_and_send", 400, "unknown provider"),
            (bad, "poll_once", 400, "unknown provider"),
        ] {
            let sid = ui.create_session(&json!({
                "title": mode, "kind": "slack", "bot_slug": "sec", "channel_name": "ops",
                "mode": mode,
            }));
            let (status, json) = ui.post(
                &format!("/api/ui/sessions/{sid}/dispatch"),
                &json!({ "prompt": "hello", "action": action, "dry_run": true }),
            );
            assert_eq!(status, want, "{mode} {action}: {json}");
            assert!(
                json["error"].as_str().unwrap().contains(needle),
                "{mode}: {json}"
            );
        }
        ui.stop();
    }

    #[test]
    fn execution_mode_maps_onto_ask_options() {
        let ask_for = |mode: &str| -> Result<AskOptions, String> {
            let mut ask = AskOptions::default();
            apply_execution_mode(&mut ask, &parse_ui_execution_mode(mode)?)?;
            Ok(ask)
        };
        let auto = ask_for("auto").unwrap();
        assert!(auto.provider.is_none() && auto.model.is_none() && auto.router_profile.is_none());
        let router = ask_for("router:fast").unwrap();
        assert_eq!(router.provider, Some(ProviderKind::Router));
        assert_eq!(router.router_profile, Some(RouterProfile::Fast));
        let pinned = ask_for("pinned:openai/gpt-5").unwrap();
        assert_eq!(pinned.provider, Some(ProviderKind::OpenAi));
        assert_eq!(pinned.model.as_deref(), Some("gpt-5"));
        let agent = ask_for("agent:agy/gemini-4-flash").unwrap();
        assert_eq!(agent.agent, Some(CliAgentKind::Agy));
        assert_eq!(
            agent.provider,
            Some(ProviderKind::from_cli_agent(CliAgentKind::Agy))
        );
        assert_eq!(agent.model.as_deref(), Some("gemini-4-flash"));
        assert!(agent.require_agent_login_even_in_dry_run);
        assert!(ask_for("pinned:no-such-provider/x").is_err());
    }
}
