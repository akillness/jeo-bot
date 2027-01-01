#![forbid(unsafe_code)]

#[doc(hidden)]
pub mod home_proof;
pub(crate) mod pc_link;
mod proxy;
mod proxy_key;
#[doc(hidden)]
pub mod qr;
pub mod sandbox;
pub mod service;
#[doc(hidden)]
pub mod tailscale;
mod ui;

pub use proxy_key::{load_or_create_proxy_key, proxy_key_path, rotate_proxy_key, PROXY_KEY_FILE};
pub use ui::{
    bind_ui_server,
    phone::{ui_token_path, ui_token_ports},
    serve_ui_forever, serve_ui_with, serve_ui_with_listener, UiServeConfig, DEFAULT_UI_PORT,
    MAX_SSE_CONNS, UI_CSP_HEADER, UI_CSRF_HEADER_NAME, UI_SESSION_COOKIE_NAME,
};

use jeo_bot_bots::{dispatch_channel_prompt, AskOptions, BotOrchestrator, BotsError, CancelToken};
use jeo_bot_policy::{
    clean_written_text, constant_time_eq, is_quiet_reply, redact_secrets, run_policy_verification,
    screen_layer1, validate_discord_application_id, validate_discord_interaction_token,
    verify_discord_signature, verify_slack_signature, MAX_CHANNEL_WEBHOOK_BODY_BYTES,
    MAX_PROXY_REQUEST_BODY_BYTES,
};
use jeo_bot_store::{
    random_hex, write_private_file, BotHome, StateDb, StoreError, CHANNEL_EVENTS_MAX_PER_CHANNEL,
};
use jeo_bot_types::{
    sanitize_agent_text, ChannelConfig, ChannelKind, OrchBackendKind, RequestOrigin, SafetySource,
    SafetyVerdict,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 7878;
pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_BODY_BYTES: usize = 1024 * 1024;
pub const MAX_RATE_BUCKETS: usize = 1024;
pub const MAX_CONNS: usize = 32;
pub const MAX_PROXY_CONNS: usize = 16;
/// Slack and Discord send a webhook at once. The whole internet may call these two routes, so
/// requests that never end must not take the place of the owner.
const MAX_WEBHOOK_READS: usize = 8;
/// The same for sign-ins through the public address, which need no session yet.
const MAX_PUBLIC_SIGN_INS: usize = 8;
pub const MIN_NON_LOOPBACK_TOKEN_LEN: usize = 32;
pub const REQUEST_READ_DEADLINE_SECS: u64 = 10;
pub const DRAIN_REJECT_DEADLINE_SECS: u64 = 1;
pub const MAX_CHANNEL_BG_WORKERS: usize = 8;
pub const MAX_CHANNEL_BG_QUEUE: usize = 64;
const DRAIN_REJECT_MAX_BYTES: usize = MAX_PROXY_REQUEST_BODY_BYTES as usize;

#[derive(Debug, Error)]
pub enum OrchError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("bots error: {0}")]
    Bots(#[from] jeo_bot_bots::BotsError),
    #[error("invalid argument: {0}")]
    InvalidArg(String),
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

pub(crate) struct ActiveConnGuard(Option<Arc<Mutex<usize>>>);

impl ActiveConnGuard {
    fn new(counter: Arc<Mutex<usize>>) -> Self {
        Self(Some(counter))
    }

    fn release(&mut self) {
        if let Some(counter) = self.0.take() {
            let mut count = counter.lock().unwrap_or_else(|e| e.into_inner());
            *count = count.saturating_sub(1);
        }
    }
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.release();
    }
}

pub fn probe_tmux() -> bool {
    static CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    const TTL: Duration = Duration::from_secs(30);
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, ok)) = *guard {
            if at.elapsed() < TTL {
                return ok;
            }
        }
    }
    let ok = Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|out| out.status.success());
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some((Instant::now(), ok));
    ok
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
    list_backends_for_tmux(probe_tmux())
}

pub(crate) fn list_backends_for_tmux(tmux_ok: bool) -> Vec<BackendDescriptor> {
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

pub(crate) fn orch_status_with_counts(
    home: &BotHome,
    requested: Option<OrchBackendKind>,
    tmux_available: bool,
    bot_count: usize,
    room_count: usize,
) -> OrchStatus {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let configured = requested
        .or_else(|| {
            env.get("JEO_BOT_ORCH_BACKEND")
                .or_else(|| env.get("JEO_ORCH_BACKEND"))
                .and_then(|v| OrchBackendKind::from_str(v).ok())
        })
        .unwrap_or(OrchBackendKind::Auto);
    let resolved = resolve_backend(requested, &env, tmux_available);
    OrchStatus {
        home: home.root.to_string_lossy().to_string(),
        configured,
        resolved,
        tmux_available,
        bot_count,
        room_count,
    }
}

pub fn orch_status(home: &BotHome, requested: Option<OrchBackendKind>) -> OrchStatus {
    let tmux_available = probe_tmux();
    let bot_count = home.list_bots().map_or(0, |b| b.len());
    let room_count = home
        .open_db()
        .and_then(|db| db.count_rooms())
        .map_or(0, |c| c as usize);
    orch_status_with_counts(home, requested, tmux_available, bot_count, room_count)
}

#[derive(Debug, Clone)]
pub struct ServeConfig {
    pub host: String,
    pub port: u16,
    pub token: Option<String>,
    pub rate_limit_per_min: u32,
    pub allow_non_loopback: bool,
    pub enable_ui: bool,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_string(),
            port: DEFAULT_PORT,
            token: None,
            rate_limit_per_min: 60,
            allow_non_loopback: false,
            enable_ui: false,
        }
    }
}

/// How this process is hosted, independent of what it serves.
#[derive(Debug, Clone, Default)]
pub struct HostOptions {
    /// `--public-origin`; wins over `hosting.json`.
    pub public_origin: Option<String>,
    /// Set it to stop the server: no new connections, running work gets `STOP_GRACE`.
    pub shutdown: Arc<AtomicBool>,
}

/// How long a stopping host waits for open requests, and then for running tasks.
pub const STOP_GRACE: Duration = Duration::from_secs(10);
/// How long it then waits, each time, for the agents it has cancelled: ending one takes a
/// moment, because an agent gets a chance to stop by itself before it is killed.
pub(crate) const STOP_KILL_WAIT: Duration = Duration::from_secs(3);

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

struct RateLimiters {
    unauth: Mutex<RateLimiter>,
    verified: Mutex<RateLimiter>,
    proxy: Mutex<RateLimiter>,
    /// Webhooks that are still being sent.
    webhooks: Arc<Mutex<usize>>,
    /// Sign-ins through the public address that are not answered yet.
    sign_ins: Arc<Mutex<usize>>,
}

impl RateLimiters {
    fn new(limit_per_min: u32) -> Self {
        Self {
            unauth: Mutex::new(RateLimiter::new(limit_per_min)),
            verified: Mutex::new(RateLimiter::new(limit_per_min)),
            proxy: Mutex::new(RateLimiter::new(limit_per_min)),
            webhooks: Arc::default(),
            sign_ins: Arc::default(),
        }
    }

    fn allow_unauth(&self, ip: &str) -> bool {
        self.unauth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .allow(ip)
    }

    fn allow_verified(&self, ip: &str) -> bool {
        self.verified
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .allow(ip)
    }

    fn allow_proxy(&self, ip: &str) -> bool {
        self.proxy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .allow(ip)
    }
}

type ChannelJob = Box<dyn FnOnce() + Send + 'static>;

struct PoolState {
    closed: bool,
    queued_total: usize,
    queue_cap: usize,
    ready: VecDeque<(Option<String>, ChannelJob)>,
    room_queues: BTreeMap<String, VecDeque<ChannelJob>>,
    active_rooms: BTreeSet<String>,
}

struct RoomCompletionGuard {
    shared: Arc<(Mutex<PoolState>, Condvar)>,
    room_key: Option<String>,
}

impl Drop for RoomCompletionGuard {
    fn drop(&mut self) {
        let Some(rk) = self.room_key.take() else {
            return;
        };
        let (lock, cvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(next_job) = state.room_queues.get_mut(&rk).and_then(VecDeque::pop_front) {
            if state.room_queues.get(&rk).is_some_and(VecDeque::is_empty) {
                state.room_queues.remove(&rk);
            }
            // Keep `rk` in `active_rooms` so the next FIFO job runs exclusively for this room.
            state.ready.push_back((Some(rk), next_job));
            cvar.notify_one();
        } else {
            state.room_queues.remove(&rk);
            state.active_rooms.remove(&rk);
            cvar.notify_all();
        }
    }
}

pub(crate) fn room_pool_key(room_id: &str) -> String {
    format!("room:{room_id}")
}

pub(crate) struct ChannelWorkerPool {
    shared: Arc<(Mutex<PoolState>, Condvar)>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl ChannelWorkerPool {
    pub(crate) fn new(worker_count: usize, queue_cap: usize) -> Self {
        let shared = Arc::new((
            Mutex::new(PoolState {
                closed: false,
                queued_total: 0,
                queue_cap: queue_cap.max(1),
                ready: VecDeque::new(),
                room_queues: BTreeMap::new(),
                active_rooms: BTreeSet::new(),
            }),
            Condvar::new(),
        ));
        let mut workers = Vec::with_capacity(worker_count.max(1));
        for _ in 0..worker_count.max(1) {
            let shared_c = Arc::clone(&shared);
            workers.push(thread::spawn(move || loop {
                let (room_key, job) = {
                    let (lock, cvar) = &*shared_c;
                    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(item) = state.ready.pop_front() {
                            state.queued_total = state.queued_total.saturating_sub(1);
                            break item;
                        }
                        if state.closed && state.active_rooms.is_empty() {
                            return;
                        }
                        state = cvar.wait(state).unwrap_or_else(|e| e.into_inner());
                    }
                };
                // Guard runs even if the job panics so per-room FIFO queues never stall.
                let _room_guard = RoomCompletionGuard {
                    shared: Arc::clone(&shared_c),
                    room_key,
                };
                if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                        .unwrap_or("unknown panic payload");
                    eprintln!(
                        "jbs serve channel worker caught panic: {}",
                        redact_secrets(msg).text
                    );
                }
            }));
        }
        Self { shared, workers }
    }

    /// Submit a job. Jobs sharing the same `room_key` execute strictly FIFO (serialized per room);
    /// lock ordering invariant: `PoolState` is never held while invoking a job, and workers never submit.
    pub(crate) fn try_submit(&self, room_key: Option<String>, job: ChannelJob) -> Result<(), ()> {
        let (lock, cvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.closed || state.queued_total >= state.queue_cap {
            return Err(());
        }
        state.queued_total += 1;
        match room_key {
            Some(rk) if state.active_rooms.contains(&rk) => {
                state.room_queues.entry(rk).or_default().push_back(job);
            }
            Some(rk) => {
                state.active_rooms.insert(rk.clone());
                state.ready.push_back((Some(rk), job));
                cvar.notify_one();
            }
            None => {
                state.ready.push_back((None, job));
                cvar.notify_one();
            }
        }
        Ok(())
    }
}

impl Drop for ChannelWorkerPool {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.closed = true;
            cvar.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

#[derive(Clone)]
struct RuntimeIngressConfig {
    read_deadline: Duration,
    drain_deadline: Duration,
    max_conns: usize,
    max_proxy_conns: usize,
    max_sse_conns: usize,
    #[allow(dead_code)]
    sse_poll_interval: Duration,
    sse_ping_interval: Duration,
    ui: Option<Arc<ui::UiServerState>>,
    shutdown: Option<Arc<AtomicBool>>,
    /// For a server without the Web UI; with it, the UI state holds the live setting.
    public_origin: Arc<ui::hosting::PublicOrigin>,
    /// Upper bound for open requests, listeners and channel workers after `shutdown`.
    stop_grace: Option<Duration>,
    /// Stops agents that still answer when `stop_grace` is over. For a server without the Web
    /// UI; with it, the UI state holds the token.
    work: CancelToken,
    #[cfg(test)]
    discord_api_base: Option<String>,
    #[cfg(test)]
    slack_api_base: Option<String>,
    #[cfg(test)]
    has_provider_env_override: Option<bool>,
    #[cfg(test)]
    mock_replies: BTreeMap<String, String>,
    #[cfg(test)]
    turn_delay_ms: Option<u64>,
    #[cfg(test)]
    trace_events: Option<Arc<Mutex<Vec<String>>>>,
    #[cfg(test)]
    router_test_loopback: bool,
    #[cfg(test)]
    router_test_env: Option<BTreeMap<String, String>>,
    #[cfg(test)]
    router_test_probes: Option<(Option<bool>, Option<bool>)>,
    #[cfg(test)]
    test_agent_bins: Option<jeo_bot_ai::AgentBinaryOverrides>,
}

impl Default for RuntimeIngressConfig {
    fn default() -> Self {
        Self {
            read_deadline: Duration::from_secs(REQUEST_READ_DEADLINE_SECS),
            drain_deadline: Duration::from_secs(DRAIN_REJECT_DEADLINE_SECS),
            max_conns: MAX_CONNS,
            max_proxy_conns: MAX_PROXY_CONNS,
            max_sse_conns: MAX_SSE_CONNS,
            sse_poll_interval: Duration::from_millis(200),
            sse_ping_interval: Duration::from_secs(15),
            ui: None,
            shutdown: None,
            public_origin: Arc::default(),
            stop_grace: None,
            work: CancelToken::new(),
            #[cfg(test)]
            discord_api_base: None,
            #[cfg(test)]
            slack_api_base: None,
            #[cfg(test)]
            has_provider_env_override: None,
            #[cfg(test)]
            mock_replies: BTreeMap::new(),
            #[cfg(test)]
            turn_delay_ms: None,
            #[cfg(test)]
            trace_events: None,
            #[cfg(test)]
            router_test_loopback: false,
            #[cfg(test)]
            router_test_env: None,
            #[cfg(test)]
            router_test_probes: None,
            #[cfg(test)]
            test_agent_bins: None,
        }
    }
}

impl RuntimeIngressConfig {
    fn public_origin(&self) -> &ui::hosting::PublicOrigin {
        self.ui
            .as_ref()
            .map_or(&self.public_origin, |ui| &ui.hosting.public)
    }
}

fn format_sanitized_failure_notice(home: &BotHome, bot_slug: &str, err: &str) -> String {
    // Everybody in the channel reads this, so it names no account and no folder of this computer.
    let redacted = ui::reader::without_folders(home, &redact_secrets(err).text);
    let short: String = redacted.trim().chars().take(180).collect();
    format!("Unable to complete request for '{bot_slug}': {short}")
}

/// The 503 for a bot that cannot serve its channel is seen by the platform only. Tell the
/// owner why the bot is silent.
fn audit_refused_ingress(db: &StateDb, channel: &ChannelConfig, reason: &str) {
    let _ = db.append_audit_event(
        "channel",
        "ingress_refused",
        Some(&channel.bot_slug),
        channel.room_id.as_deref(),
        json!({
            "channel": channel.name,
            "kind": channel.kind.as_str(),
            "error": redact_secrets(reason).text,
        }),
    );
}

struct DeadlineReader {
    stream: TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let now = Instant::now();
        if now >= self.deadline {
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                "request_deadline_exceeded",
            ));
        }
        let rem = self.deadline.saturating_duration_since(now);
        let _ = self.stream.set_read_timeout(Some(rem));
        self.stream.read(buf)
    }
}

pub fn load_or_create_token(home: &BotHome, explicit: Option<&str>) -> Result<String, OrchError> {
    if let Some(tok) = explicit {
        if !tok.trim().is_empty() {
            return Ok(tok.to_string());
        }
    }
    let path = home.token_path();
    let is_new = !path.exists();
    if !is_new {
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
    if is_new {
        // Whole and in one step: of two that start at the same moment, both use the first one.
        let made = path.with_extension(format!("new.{}", random_hex(6)?));
        write_private_file(&made, generated.as_bytes())?;
        let placed = fs::hard_link(&made, &path);
        let _ = fs::remove_file(&made);
        match placed {
            Ok(()) => return Ok(generated),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && path.exists() => {
                return load_or_create_token(home, None);
            }
            // Not every file system knows such links.
            Err(_) => {}
        }
    }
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

impl RuntimeIngressConfig {
    fn work_token(&self) -> CancelToken {
        self.ui.as_ref().map_or(&self.work, |ui| &ui.work).clone()
    }

    /// An orchestrator whose answers end with this server.
    fn orchestrator(&self, home: &BotHome) -> BotOrchestrator {
        let orch = BotOrchestrator::new(home.clone()).with_stop(self.work_token());
        #[cfg(test)]
        if let Some(bins) = &self.test_agent_bins {
            // No agent, no key and no local model of this machine.
            let env = self.router_test_env.clone().unwrap_or_default();
            let ai = jeo_bot_ai::AiRouter::new().with_home(home.clone());
            let ai = ai.with_agent_bins(bins.clone()).with_test_env(env);
            return orch.with_binary_overrides(bins.clone()).with_ai(ai);
        }
        match self.ui {
            Some(ref ui) => orch.with_binary_overrides(ui.agent_bins.clone()),
            None => orch,
        }
    }
}

pub fn serve_forever(home: BotHome, cfg: ServeConfig) -> Result<(), OrchError> {
    serve_with(home, cfg, HostOptions::default())
}

/// `serve_forever` with a public origin and a stop flag.
pub fn serve_with(home: BotHome, cfg: ServeConfig, host: HostOptions) -> Result<(), OrchError> {
    // This daemon has no task executor, which would do this elsewhere.
    let _ = BotOrchestrator::new(home.clone()).recover_orphan_room_handoffs();
    let public = ui::hosting::PublicOrigin::resolve(&home, host.public_origin.as_deref())?;
    let mut runtime = RuntimeIngressConfig {
        shutdown: Some(Arc::clone(&host.shutdown)),
        stop_grace: Some(STOP_GRACE),
        ..Default::default()
    };
    if cfg.enable_ui {
        let (listener, addr, token) = ui::resolve_ui_serve_bind(&home, &cfg)?;
        eprintln!(
            "jbs serve listening on http://{addr} with embedded Web UI enabled (bearer token stored at {})",
            home.token_path().display()
        );
        let ui_state = ui::UiServerState::with_token_scrub(
            addr,
            None,
            false,
            None,
            host.shutdown,
            Some(token.clone()),
        );
        let ui_state = Arc::new(ui_state.with_public_origin(public));
        ui::phone::look_at_start(&home, &ui_state);
        runtime.ui = Some(ui_state);
        return serve_with_runtime(home, listener, token, cfg.rate_limit_per_min, None, runtime);
    }
    runtime.public_origin = Arc::new(public);
    let (listener, addr, token) = bind_server(home.clone(), &cfg)?;
    eprintln!(
        "jbs serve listening on http://{addr} (bearer token stored at {})",
        home.token_path().display()
    );
    serve_with_runtime(home, listener, token, cfg.rate_limit_per_min, None, runtime)
}

/// Let this process's running tasks finish within `grace`, then cancel what is left and wait
/// until their agents are gone.
fn finish_or_cancel_tasks(exec: &jeo_bot_bots::TaskExecutor, grace: Duration) {
    exec.shutdown();
    let running = exec.in_flight_count();
    if running == 0 {
        return;
    }
    let hint = if service::is_running_as_service() {
        ""
    } else {
        "; interrupt again to quit now"
    };
    eprintln!(
        "Waiting up to {}s for {running} running task(s){hint}.",
        grace.as_secs()
    );
    let deadline = Instant::now() + grace;
    while exec.in_flight_count() > 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    if exec.in_flight_count() == 0 {
        return;
    }
    let running = exec
        .list_tasks(None, Some(jeo_bot_types::TaskState::Running), 200)
        .unwrap_or_default();
    for task in running {
        if jeo_bot_store::StateDb::is_lease_held_in_proc(&format!("task-run:{}", task.id)) {
            let _ = exec.cancel_task(task.id, Some(jeo_bot_bots::STOPPED_WITH_JEOBTS));
        }
    }
    let deadline = Instant::now() + STOP_KILL_WAIT;
    while exec.in_flight_count() > 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn serve_with_listener(
    home: BotHome,
    listener: TcpListener,
    token: String,
    rate_limit_per_min: u32,
    max_requests: Option<usize>,
) -> Result<(), OrchError> {
    serve_with_runtime(
        home,
        listener,
        token,
        rate_limit_per_min,
        max_requests,
        RuntimeIngressConfig::default(),
    )
}

fn serve_with_runtime(
    home: BotHome,
    listener: TcpListener,
    token: String,
    rate_limit_per_min: u32,
    max_requests: Option<usize>,
    runtime: RuntimeIngressConfig,
) -> Result<(), OrchError> {
    home_proof::make_key(&home);
    let limiters = Arc::new(RateLimiters::new(rate_limit_per_min));
    let pool = Arc::new(ChannelWorkerPool::new(
        MAX_CHANNEL_BG_WORKERS,
        MAX_CHANNEL_BG_QUEUE,
    ));
    let runtime = Arc::new(runtime);
    let token = Arc::new(token);
    let active = Arc::new(Mutex::new(0usize));
    let active_proxy = Arc::new(Mutex::new(0usize));
    let active_sse = Arc::new(Mutex::new(0usize));
    let mut handled = 0usize;
    let mut conn_handles: Vec<thread::JoinHandle<()>> = Vec::new();
    let max_conns = runtime.max_conns;

    let mut dispatch = |stream: TcpStream| {
        {
            let mut count = active.lock().unwrap_or_else(|e| e.into_inner());
            if *count >= max_conns {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                let _ = write_http_json_and_close(
                    &stream,
                    503,
                    "Service Unavailable",
                    &json!({ "error": "too_many_connections" }),
                    None,
                    false,
                );
                return false;
            }
            *count += 1;
        }
        let home_c = home.clone();
        let token_c = Arc::clone(&token);
        let limiters_c = Arc::clone(&limiters);
        let pool_c = Arc::clone(&pool);
        let runtime_c = Arc::clone(&runtime);
        let active_proxy_c = Arc::clone(&active_proxy);
        let active_sse_c = Arc::clone(&active_sse);
        let guard = ActiveConnGuard::new(Arc::clone(&active));

        let spawn_stream = stream.try_clone().ok();
        let spawned = thread::Builder::new().spawn(move || {
            let _ = handle_connection(
                &home_c,
                stream,
                &token_c,
                &limiters_c,
                &pool_c,
                &runtime_c,
                &active_proxy_c,
                &active_sse_c,
                guard,
            );
        });
        let handle = match spawned {
            Ok(h) => h,
            Err(_) => {
                if let Some(s) = spawn_stream {
                    let _ = s.set_write_timeout(Some(Duration::from_millis(250)));
                    let _ = write_http_json_and_close(
                        &s,
                        503,
                        "Service Unavailable",
                        &json!({ "error": "server_overloaded" }),
                        None,
                        false,
                    );
                }
                return false;
            }
        };
        if max_requests.is_some() || runtime.shutdown.is_some() {
            conn_handles.retain(|h| !h.is_finished());
            conn_handles.push(handle);
        }
        true
    };

    listener.set_nonblocking(false)?;
    if let Some(ref shutdown) = runtime.shutdown {
        let local_addr = listener.local_addr()?;
        let wake_addr = match local_addr.ip() {
            IpAddr::V4(v4) if v4.is_unspecified() => {
                SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), local_addr.port())
            }
            IpAddr::V6(v6) if v6.is_unspecified() => {
                SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), local_addr.port())
            }
            _ => local_addr,
        };
        let watcher_stop = Arc::new(AtomicBool::new(false));
        let watcher =
            spawn_shutdown_watcher(wake_addr, Arc::clone(shutdown), Arc::clone(&watcher_stop));

        loop {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    if shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = stream.set_nodelay(true);
                    if dispatch(stream) {
                        handled += 1;
                        if let Some(limit) = max_requests {
                            if handled >= limit {
                                break;
                            }
                        }
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    if shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
        watcher_stop.store(true, Ordering::Relaxed);
        let _ = watcher.join();
    } else {
        for incoming in listener.incoming() {
            let stream = match incoming {
                Ok(s) => s,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                }
            };
            let _ = stream.set_nodelay(true);
            if dispatch(stream) {
                handled += 1;
                if let Some(limit) = max_requests {
                    if handled >= limit {
                        break;
                    }
                }
            }
        }
    }
    // Refuse new connections while the open ones finish.
    drop(listener);
    if let Some(ref ui) = runtime.ui {
        ui.phone.end_soon();
    }
    let stop_grace = runtime.stop_grace;
    if stop_grace.is_some() {
        if let Some(ref ui) = runtime.ui {
            if let Some(ref exec) = ui.executor {
                exec.shutdown();
            }
            // Before any agent is cancelled: a listener that knows it is stopping leaves an
            // unanswered message for the next start.
            ui.ask_channel_listeners_to_stop();
        }
    }
    let work = runtime.work_token();
    let finish = move || {
        for handle in conn_handles {
            let _ = handle.join();
        }
        if let Some(ref ui_state) = runtime.ui {
            ui_state.shutdown_channel_listeners();
            ui_state.phone.finish();
        }
        // Dropping `pool` closes the bounded queue and joins all background channel workers.
        drop(pool);
    };
    match stop_grace {
        None => finish(),
        Some(limit) => {
            let (done, finished) = std::sync::mpsc::channel();
            thread::spawn(move || {
                finish();
                let _ = done.send(());
            });
            if finished.recv_timeout(limit).is_err() {
                eprintln!(
                    "Some requests were still running after {}s; stopping them.",
                    limit.as_secs()
                );
                let answering = work.has_agents();
                work.cancel();
                let deadline = Instant::now() + STOP_KILL_WAIT;
                while work.has_agents() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(20));
                }
                let left = deadline.saturating_duration_since(Instant::now());
                let _ = finished.recv_timeout(time_to_write_down(answering, left));
            }
        }
    }
    Ok(())
}

/// How long a server that stops waits for its last requests once no agent runs any more. How a
/// cancelled answer ended still has to be written down, which takes a busy machine a while. If no
/// agent was `answering`, a client that does not finish its request must not hold the server up.
fn time_to_write_down(answering: bool, left: Duration) -> Duration {
    let short = Duration::from_millis(500);
    if answering {
        left.max(short)
    } else {
        short
    }
}

fn is_timeout_error(err: &std::io::Error) -> bool {
    matches!(err.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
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

/// One header as `(lower-case name, value)`. Strict, because a proxy adds its forwarding header at
/// the end: a line that only this server takes for the end of the headers would hide it. So a
/// folded line, a bare line feed, a space before the colon and control characters are errors.
fn split_header_line(line: &str) -> Option<(String, &str)> {
    let (name, value) = line.strip_suffix("\r\n")?.split_once(':')?;
    let is_token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    let value_ok = !value.chars().any(|c| c.is_control() && c != '\t');
    (!name.is_empty() && name.bytes().all(is_token) && value_ok)
        .then(|| (name.to_ascii_lowercase(), value.trim()))
}

pub(crate) fn read_exact_body_with_deadline<R: Read>(
    reader: &mut R,
    content_len: usize,
    deadline: Instant,
) -> Result<Vec<u8>, std::io::Error> {
    if content_len == 0 {
        return Ok(Vec::new());
    }
    if Instant::now() >= deadline {
        return Err(std::io::Error::new(
            ErrorKind::TimedOut,
            "request_deadline_exceeded",
        ));
    }
    let mut body = Vec::with_capacity(content_len.min(8192));
    let mut limited = reader.take(content_len as u64);
    let mut chunk = [0u8; 8192];
    while body.len() < content_len {
        if Instant::now() >= deadline {
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                "request_deadline_exceeded",
            ));
        }
        let want = (content_len - body.len()).min(chunk.len());
        match limited.read(&mut chunk[..want]) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "unexpected_eof",
                ));
            }
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(body)
}

fn spawn_shutdown_watcher(
    wake_addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    watcher_stop: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || loop {
        if watcher_stop.load(Ordering::Relaxed) {
            return;
        }
        if shutdown.load(Ordering::Relaxed) {
            let _ = TcpStream::connect_timeout(&wake_addr, Duration::from_millis(50));
        }
        thread::sleep(Duration::from_millis(25));
    })
}

fn try_acquire_slot(counter: &Arc<Mutex<usize>>, cap: usize) -> Option<ActiveConnGuard> {
    let mut count = counter.lock().unwrap_or_else(|e| e.into_inner());
    if *count >= cap {
        return None;
    }
    *count += 1;
    Some(ActiveConnGuard::new(Arc::clone(counter)))
}

fn try_acquire_proxy_slot(counter: &Arc<Mutex<usize>>, cap: usize) -> Option<ActiveConnGuard> {
    try_acquire_slot(counter, cap)
}

#[allow(clippy::too_many_arguments)]
fn handle_connection(
    home: &BotHome,
    stream: TcpStream,
    token: &str,
    limiters: &RateLimiters,
    pool: &Arc<ChannelWorkerPool>,
    runtime: &RuntimeIngressConfig,
    active_proxy: &Arc<Mutex<usize>>,
    active_sse: &Arc<Mutex<usize>>,
    mut conn_guard: ActiveConnGuard,
) -> Result<(), std::io::Error> {
    let deadline = Instant::now() + runtime.read_deadline;
    let _ = stream.set_read_timeout(Some(runtime.read_deadline));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let peer_ip = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    let mut reader = BufReader::new(DeadlineReader {
        stream: stream.try_clone()?,
        deadline,
    });
    let Some(request_line) = (match read_bounded_line(&mut reader, MAX_HEADER_BYTES) {
        Ok(line) => line,
        Err(e) if is_timeout_error(&e) => {
            return write_http_json_and_close(
                &stream,
                408,
                "Request Timeout",
                &json!({ "error": "request_timeout" }),
                None,
                false,
            );
        }
        Err(_) => {
            return write_http_json_and_close(
                &stream,
                431,
                "Request Header Fields Too Large",
                &json!({ "error": "request_line_too_large" }),
                None,
                false,
            );
        }
    }) else {
        return Ok(());
    };
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return write_http_json_and_close(
            &stream,
            400,
            "Bad Request",
            &json!({ "error": "malformed_request_line" }),
            None,
            false,
        );
    }
    let method = parts[0];
    let (path, query) = parts[1].split_once('?').unwrap_or((parts[1], ""));
    let is_proxy_route = matches!(
        (method, path),
        ("POST", "/v1/chat/completions")
            | ("POST", "/v1/messages")
            | ("GET", "/v1/models")
            | ("GET", "/v1/router/status")
    );

    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    let mut total_hdr = request_line.len();
    let mut duplicate_cl = false;
    let mut duplicate_auth_or_host = false;
    let mut has_transfer_encoding = false;
    loop {
        if Instant::now() >= deadline {
            return write_http_json_and_close(
                &stream,
                408,
                "Request Timeout",
                &json!({ "error": "request_timeout" }),
                None,
                false,
            );
        }
        let remaining = MAX_HEADER_BYTES.saturating_sub(total_hdr);
        let line = match read_bounded_line(&mut reader, remaining) {
            Ok(line) => line.unwrap_or_default(),
            Err(e) if is_timeout_error(&e) => {
                return write_http_json_and_close(
                    &stream,
                    408,
                    "Request Timeout",
                    &json!({ "error": "request_timeout" }),
                    None,
                    false,
                );
            }
            Err(_) => {
                return write_http_json_and_close(
                    &stream,
                    431,
                    "Request Header Fields Too Large",
                    &json!({ "error": "headers_too_large" }),
                    None,
                    false,
                );
            }
        };
        if line == "\r\n" {
            break;
        }
        total_hdr += line.len();
        if total_hdr > MAX_HEADER_BYTES {
            return write_http_json_and_close(
                &stream,
                431,
                "Request Header Fields Too Large",
                &json!({ "error": "headers_too_large" }),
                None,
                false,
            );
        }
        let Some((kl, v)) = split_header_line(&line) else {
            return write_http_json_and_close(
                &stream,
                400,
                "Bad Request",
                &json!({ "error": "malformed_header_line" }),
                None,
                false,
            );
        };
        if kl == "transfer-encoding" {
            has_transfer_encoding = true;
        } else if kl == "content-length" && headers.contains_key(&kl) {
            duplicate_cl = true;
        } else if matches!(
            kl.as_str(),
            "authorization"
                | "x-api-key"
                | "host"
                | "origin"
                | "sec-fetch-site"
                | "x-jeo-csrf-token"
                | "x-csrf-token"
                | "tailscale-user-login"
                | "content-type"
                | "x-slack-signature"
                | "x-slack-request-timestamp"
                | "x-signature-ed25519"
                | "x-signature-timestamp"
        ) && headers.contains_key(&kl)
        {
            duplicate_auth_or_host = true;
        }
        if kl == "cookie" {
            headers
                .entry(kl)
                .and_modify(|existing| {
                    existing.push_str("; ");
                    existing.push_str(v);
                })
                .or_insert_with(|| v.to_string());
        } else {
            headers.insert(kl, v.to_string());
        }
    }

    let public = runtime.public_origin();
    public.keep_up(home);
    let is_public = public.is_public_request(&headers);

    // Before anything that answers or counts, so that a stranger in the network of the owner
    // neither learns what runs here nor uses up the attempts of the owner.
    if is_public && ui::hosting::visitor_refused(public, method, path, &headers) {
        return ui::hosting::refuse_visitor(&stream, &headers, runtime.drain_deadline);
    }

    if duplicate_cl || duplicate_auth_or_host {
        let payload = if is_proxy_route {
            proxy::proxy_error_payload(
                path,
                "invalid_request_error",
                "duplicate_header",
                "duplicate_header",
            )
        } else {
            json!({ "error": "duplicate_header" })
        };
        return write_http_json_and_close(&stream, 400, "Bad Request", &payload, None, false);
    }
    if has_transfer_encoding {
        let payload = if is_proxy_route {
            proxy::proxy_error_payload(
                path,
                "invalid_request_error",
                "transfer_encoding_not_supported",
                "transfer_encoding_not_supported",
            )
        } else {
            json!({ "error": "transfer_encoding_not_supported" })
        };
        return write_http_json_reject_and_drain(
            &stream,
            501,
            "Not Implemented",
            &payload,
            None,
            &mut conn_guard,
            runtime.drain_deadline,
        );
    }

    // The public origin reaches the Web UI, /healthz and signed webhooks. Nothing else, whatever
    // credential the request carries.
    if is_public && !ui::hosting::is_public_route(method, path) {
        let payload = if is_proxy_route {
            proxy::proxy_error_payload(
                path,
                "invalid_request_error",
                "public_origin_forbidden",
                "public_origin_forbidden",
            )
        } else {
            json!({ "error": "public_origin_forbidden" })
        };
        return write_http_json_and_close(&stream, 403, "Forbidden", &payload, None, false);
    }

    // Unauthenticated liveness probe (never reads request body, never rate-limited)
    if method == "GET" && path == "/healthz" {
        let mut says = json!({ "status": "ok", "service": "jeo-bot" });
        // The proof is for programs on this computer, and those ask at 127.0.0.1. At another
        // address somebody else may have the same port.
        let here = stream
            .local_addr()
            .ok()
            .filter(|addr| !is_public && addr.ip().to_canonical() == std::net::Ipv4Addr::LOCALHOST);
        let nonce = query.strip_prefix("nonce=");
        let proof = here
            .zip(nonce)
            .and_then(|(addr, nonce)| home_proof::home_proof(home, addr.port(), nonce));
        if let Some(proof) = proof {
            says["proof"] = json!(proof);
        }
        return write_http_json_and_close(&stream, 200, "OK", &says, None, false);
    }

    // Embedded local Web Dashboard routes (opt-in via `jbs ui` or `serve --ui`)
    if let Some(ref ui_state) = runtime.ui {
        if ui::is_ui_route(path) {
            return ui::handle_ui_connection(
                home,
                &stream,
                &mut reader,
                deadline,
                method,
                path,
                query,
                &headers,
                &peer_ip,
                token,
                limiters,
                pool,
                runtime,
                active_sse,
                &mut conn_guard,
                ui_state,
            );
        }
    }

    // CSRF guard for authenticated endpoints (before reading body)
    if headers.contains_key("origin") {
        let payload = if is_proxy_route {
            proxy::proxy_error_payload(
                path,
                "invalid_request_error",
                "browser_origin_forbidden",
                "browser_origin_forbidden",
            )
        } else {
            json!({ "error": "browser_origin_forbidden" })
        };
        return write_http_json_and_close(&stream, 403, "Forbidden", &payload, None, false);
    }

    // Host check. A host name of somewhere else means that a proxy passed the request on without
    // saying so. /rpc is strict; the /v1 routes also take a container's name for this computer.
    // Signed webhooks come under any name.
    if !ui::hosting::is_public_route(method, path) {
        let local_addr = stream.local_addr().ok();
        let host = headers.get("host").zip(local_addr);
        let host_ok = if path == "/rpc" {
            host.is_some_and(|(h, addr)| ui::is_allowed_host(h, addr))
        } else {
            host.is_none_or(|(h, addr)| ui::is_local_api_host(h, addr))
        };
        if !host_ok {
            let payload = if is_proxy_route {
                proxy::proxy_error_payload(
                    path,
                    "invalid_request_error",
                    "invalid_host",
                    "invalid_host",
                )
            } else {
                json!({ "error": "invalid_host" })
            };
            return write_http_json_and_close(&stream, 403, "Forbidden", &payload, None, false);
        }
    }

    // Sec-Fetch-Site check on /rpc; clients that are not browsers do not send the header.
    if path == "/rpc" {
        if let Some(sfs) = headers.get("sec-fetch-site") {
            let sfs_lower = sfs.trim().to_ascii_lowercase();
            if !matches!(sfs_lower.as_str(), "same-origin" | "none") {
                return write_http_json_and_close(
                    &stream,
                    403,
                    "Forbidden",
                    &json!({ "error": "cross_site_forbidden" }),
                    None,
                    false,
                );
            }
        }
    }

    // Remote PC companion pull-only device protocol runs AFTER Host & browser-Origin guards
    // and BEFORE owner Bearer token auth. Each endpoint enforces constant-time device Bearer
    // auth except `/api/pc-link/pair` (8-char Crockford pair code + attempt cap + TTL).
    if pc_link::is_device_route(path) {
        return pc_link::handle_device_request(
            home,
            &stream,
            &mut reader,
            deadline,
            method,
            path,
            &headers,
            &mut conn_guard,
        );
    }

    // Signed channel webhook ingress routes run BEFORE internal bearer-token auth
    // and enforce a stricter 256 KiB payload cap plus isolated unauth/verified rate buckets.
    let is_slack_ingress = method == "POST" && path == "/v1/channels/slack/events";
    let is_discord_ingress = method == "POST" && path == "/v1/channels/discord/interactions";
    if is_slack_ingress || is_discord_ingress {
        // Whoever calls from outside must not use up the attempts of the owner either.
        let peer_ip = if is_public {
            "public webhook".to_string()
        } else {
            peer_ip
        };
        let has_sig_headers = if is_slack_ingress {
            headers.contains_key("x-slack-request-timestamp")
                && headers.contains_key("x-slack-signature")
        } else {
            headers.contains_key("x-signature-timestamp")
                && headers.contains_key("x-signature-ed25519")
        };
        if !has_sig_headers {
            return respond_unauth_rate_limited(
                &stream,
                limiters,
                &peer_ip,
                if is_slack_ingress {
                    "missing_slack_signature_headers"
                } else {
                    "missing_discord_signature_headers"
                },
            );
        }

        let content_len = match parse_content_length(&headers) {
            Ok(n) => n,
            Err(()) => {
                return write_http_json_and_close(
                    &stream,
                    400,
                    "Bad Request",
                    &json!({ "error": "invalid_content_length" }),
                    None,
                    false,
                );
            }
        };
        if content_len > MAX_CHANNEL_WEBHOOK_BODY_BYTES as usize {
            return write_http_json_reject_and_drain(
                &stream,
                413,
                "Payload Too Large",
                &json!({ "error": "channel_webhook_body_too_large" }),
                None,
                &mut conn_guard,
                runtime.drain_deadline,
            );
        }
        let Some(reading) = try_acquire_slot(&limiters.webhooks, MAX_WEBHOOK_READS) else {
            return write_http_json_reject_and_drain(
                &stream,
                503,
                "Service Unavailable",
                &json!({ "error": "webhooks_busy" }),
                Some(("Retry-After", "5")),
                &mut conn_guard,
                runtime.drain_deadline,
            );
        };
        let body = match read_exact_body_with_deadline(&mut reader, content_len, deadline) {
            Ok(b) => b,
            Err(e) => {
                if is_timeout_error(&e) {
                    return write_http_json_and_close(
                        &stream,
                        408,
                        "Request Timeout",
                        &json!({ "error": "request_timeout" }),
                        None,
                        false,
                    );
                }
                return Err(e);
            }
        };
        drop(reading);
        if is_slack_ingress {
            return handle_slack_events(
                home, &stream, &peer_ip, limiters, pool, runtime, &headers, &body,
            );
        }
        return handle_discord_interactions(
            home, &stream, &peer_ip, limiters, pool, runtime, &headers, &body,
        );
    }

    // OpenAI & Anthropic compatible proxy routes: accept Authorization: Bearer or x-api-key,
    // verified via constant-time ct_eq against `serve`'s token, NEVER forwarded upstream.
    // Model, chat and messages routes also accept the proxy-only key.
    if is_proxy_route {
        let Some(candidate_tok) = extract_proxy_token(&headers) else {
            return respond_proxy_unauth_rate_limited(
                &stream,
                path,
                limiters,
                &peer_ip,
                "invalid_api_key",
            );
        };
        let is_owner_token = constant_time_eq(candidate_tok.as_bytes(), token.as_bytes());
        let takes_proxy_key = path != "/v1/router/status";
        if !(is_owner_token || takes_proxy_key && proxy_key::matches(home, candidate_tok)) {
            return respond_proxy_unauth_rate_limited(
                &stream,
                path,
                limiters,
                &peer_ip,
                "invalid_api_key",
            );
        }
        if !limiters.allow_proxy(&peer_ip) {
            return write_http_json_and_close(
                &stream,
                429,
                "Too Many Requests",
                &proxy::proxy_error_payload(
                    path,
                    "rate_limit_error",
                    "rate_limited",
                    "rate_limited",
                ),
                Some(("Retry-After", "60")),
                false,
            );
        }
        let content_len = match parse_content_length(&headers) {
            Ok(n) => n,
            Err(()) => {
                return write_http_json_and_close(
                    &stream,
                    400,
                    "Bad Request",
                    &proxy::proxy_error_payload(
                        path,
                        "invalid_request_error",
                        "invalid_content_length",
                        "invalid_content_length",
                    ),
                    None,
                    false,
                );
            }
        };
        if content_len > MAX_PROXY_REQUEST_BODY_BYTES as usize {
            return write_http_json_reject_and_drain(
                &stream,
                413,
                "Payload Too Large",
                &proxy::proxy_error_payload(
                    path,
                    "invalid_request_error",
                    "proxy_request_body_too_large",
                    "proxy_request_body_too_large",
                ),
                None,
                &mut conn_guard,
                runtime.drain_deadline,
            );
        }
        // Bound concurrent LLM completion slots below MAX_CONNS so slow proxy completions never
        // starve /healthz, read-only GET /v1/models & /v1/router/status, or signed webhooks.
        let is_proxy_completion = matches!(
            (method, path),
            ("POST", "/v1/chat/completions") | ("POST", "/v1/messages")
        );
        let proxy_guard = if is_proxy_completion {
            match try_acquire_proxy_slot(active_proxy, runtime.max_proxy_conns) {
                Some(g) => Some(g),
                None => {
                    return write_http_json_reject_and_drain(
                        &stream,
                        503,
                        "Service Unavailable",
                        &proxy::proxy_error_payload(
                            path,
                            "overloaded_error",
                            "proxy_busy",
                            "proxy concurrency limit reached",
                        ),
                        Some(("Retry-After", "5")),
                        &mut conn_guard,
                        runtime.drain_deadline,
                    );
                }
            }
        } else {
            None
        };
        let body = match read_exact_body_with_deadline(&mut reader, content_len, deadline) {
            Ok(b) => b,
            Err(e) => {
                if is_timeout_error(&e) {
                    return write_http_json_and_close(
                        &stream,
                        408,
                        "Request Timeout",
                        &proxy::proxy_error_payload(
                            path,
                            "timeout_error",
                            "request_timeout",
                            "request_timeout",
                        ),
                        None,
                        false,
                    );
                }
                return Err(e);
            }
        };
        return proxy::handle_proxy_request(
            home,
            runtime,
            method,
            path,
            &body,
            &stream,
            proxy_guard,
        );
    }

    // Bearer auth verified in constant time (before charging verified bucket or reading body)
    let auth_header = headers
        .get("authorization")
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .unwrap_or("");
    if !constant_time_eq(auth_header.as_bytes(), token.as_bytes()) {
        return respond_unauth_rate_limited(&stream, limiters, &peer_ip, "invalid_bearer_token");
    }

    if !limiters.allow_verified(&peer_ip) {
        return write_http_json_and_close(
            &stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            Some(("Retry-After", "60")),
            false,
        );
    }

    let content_len = match parse_content_length(&headers) {
        Ok(n) => n,
        Err(()) => {
            return write_http_json_and_close(
                &stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_content_length" }),
                None,
                false,
            );
        }
    };
    if content_len > MAX_BODY_BYTES {
        return write_http_json_reject_and_drain(
            &stream,
            413,
            "Payload Too Large",
            &json!({ "error": "body_too_large" }),
            None,
            &mut conn_guard,
            runtime.drain_deadline,
        );
    }
    let body = match read_exact_body_with_deadline(&mut reader, content_len, deadline) {
        Ok(b) => b,
        Err(e) => {
            if is_timeout_error(&e) {
                return write_http_json_and_close(
                    &stream,
                    408,
                    "Request Timeout",
                    &json!({ "error": "request_timeout" }),
                    None,
                    false,
                );
            }
            return Err(e);
        }
    };

    let orch = runtime.orchestrator(home);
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
            let _turn_guard = orch.enter_interactive_turn_guard();
            // H2-R: `/v1/bots` is HTTP-origin and must never bypass HITL on coding bots.
            match orch.ask(
                bot,
                prompt,
                &AskOptions {
                    dry_run,
                    http_origin: true,
                    origin: RequestOrigin::ApiToken,
                    confirm_owner: false,
                    ..Default::default()
                },
            ) {
                Ok(resp) if resp.thinking_note.as_deref() == Some("needs_confirm") => {
                    write_http_json(
                        &stream,
                        202,
                        "Accepted",
                        &json!({
                            "ok": false,
                            "needs_confirm": true,
                            "provider": resp.provider,
                            "model": resp.model,
                            "text": sanitize_agent_text(&resp.text),
                            "dry_run": resp.dry_run,
                            "thinking_note": resp.thinking_note,
                        }),
                        None,
                    )
                }
                Ok(resp) => write_http_json(&stream, 200, "OK", &json!(resp), None),
                Err(BotsError::Ai(e)) if proxy::owner_must_act(&e).is_some() => write_http_json(
                    &stream,
                    503,
                    "Service Unavailable",
                    &json!({ "error": proxy::owner_must_act(&e), "message": e.to_string() }),
                    None,
                ),
                Err(e) => write_http_json(
                    &stream,
                    400,
                    "Bad Request",
                    &json!({ "error": e.to_string() }),
                    None,
                ),
            }
        }
        (m, p) if ui::s4a_api::is_v1_route(p) => {
            ui::s4a_api::handle_v1(home, &stream, &orch, m, p, query, &body)
        }
        (m, p) if ui::s4b_api::is_v1_route(p) => {
            ui::s4b_api::handle_v1(home, &stream, &orch, m, p, &body)
        }
        (m, p) if ui::pc_link_api::is_v1_route(p) => {
            ui::pc_link_api::handle_v1(home, &stream, m, p, &body)
        }
        (m, p) if ui::trust_api::is_v1_route(p) => {
            ui::trust_api::handle_v1(home, &stream, m, p, query, &body)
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
            let params_val = match parsed.get("params") {
                None | Some(Value::Null) => json!({}),
                Some(v) if v.is_object() => v.clone(),
                Some(_) => {
                    return write_http_json(
                        &stream,
                        400,
                        "Bad Request",
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32602, "message": "params must be a JSON object" }
                        }),
                        None,
                    );
                }
            };
            enum RpcErr {
                InvalidParams(String),
                MethodError(String),
            }
            let req_str = |k: &str| -> Result<String, RpcErr> {
                match params_val.get(k) {
                    Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
                    Some(Value::String(_)) | None | Some(Value::Null) => Err(
                        RpcErr::InvalidParams(format!("missing required params.{k}")),
                    ),
                    Some(_) => Err(RpcErr::InvalidParams(format!(
                        "params.{k} must be a string"
                    ))),
                }
            };
            let opt_str = |k: &str| -> Result<Option<String>, RpcErr> {
                match params_val.get(k) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::String(s)) => Ok(Some(s.clone())),
                    Some(_) => Err(RpcErr::InvalidParams(format!(
                        "params.{k} must be a string"
                    ))),
                }
            };
            let opt_bool = |k: &str| -> Result<Option<bool>, RpcErr> {
                match params_val.get(k) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::Bool(b)) => Ok(Some(*b)),
                    Some(_) => Err(RpcErr::InvalidParams(format!(
                        "params.{k} must be a boolean"
                    ))),
                }
            };
            let opt_u32 = |k: &str| -> Result<Option<u32>, RpcErr> {
                match params_val.get(k) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::Number(n)) => n
                        .as_u64()
                        .and_then(|u| u32::try_from(u).ok())
                        .map(Some)
                        .ok_or_else(|| {
                            RpcErr::InvalidParams(format!("params.{k} must be a u32 integer"))
                        }),
                    Some(_) => Err(RpcErr::InvalidParams(format!(
                        "params.{k} must be a u32 integer"
                    ))),
                }
            };
            let result: Result<Value, RpcErr> = match rpc_method {
                "health" => Ok(json!({ "status": "ok" })),
                "bots.list" => orch
                    .list_bots()
                    .map(|b| json!({ "bots": b }))
                    .map_err(|e| RpcErr::MethodError(e.to_string())),
                "rooms.list" => orch
                    .room_list()
                    .map(|r| json!({ "rooms": r }))
                    .map_err(|e| RpcErr::MethodError(e.to_string())),
                "policy.verify" => Ok(json!(run_policy_verification())),
                "orch.status" => Ok(json!(orch_status(home, None))),
                "tool.gate" => (|| -> Result<Value, RpcErr> {
                    let bot = req_str("bot")?;
                    let tool = req_str("tool")?;
                    let args_summary = opt_str("args_summary")?.unwrap_or_default();
                    let _turn_guard = orch.enter_interactive_turn_guard();
                    let verdict = orch
                        .authorize_tool_guarded(&bot, &tool, &args_summary)
                        .map_err(|e| RpcErr::MethodError(e.to_string()))?;
                    Ok(json!({ "bot": bot, "tool": tool, "verdict": verdict.as_str() }))
                })(),
                "mcp.call" => (|| -> Result<Value, RpcErr> {
                    let bot = req_str("bot")?;
                    let server = req_str("server")?;
                    let tool = req_str("tool")?;
                    let arguments = match params_val.get("arguments") {
                        None | Some(Value::Null) => json!({}),
                        Some(v) if v.is_object() => v.clone(),
                        Some(_) => {
                            return Err(RpcErr::InvalidParams(
                                "params.arguments must be a JSON object".to_string(),
                            ));
                        }
                    };
                    // The caller of /rpc is a program, so it cannot confirm for the owner.
                    let _ = opt_bool("owner_confirmed")?;
                    let _turn_guard = orch.enter_interactive_turn_guard();
                    orch.mcp_call_tool(&bot, &server, &tool, &arguments, false)
                        .map_err(|e| {
                            RpcErr::MethodError(explain_owner_confirmation(&e.to_string()))
                        })
                })(),
                "cua.evaluate" => (|| -> Result<Value, RpcErr> {
                    let claimed_confirmation = opt_bool("owner_confirmed")?.unwrap_or(false);
                    let bot = req_str("bot")?;
                    let action = req_str("action")?;
                    let url = opt_str("url")?;
                    let page_origin = opt_str("page_origin")?;
                    let form_action_origin = opt_str("form_action_origin")?;
                    let target_is_password_input = opt_bool("target_is_password_input")?;
                    let is_oauth_or_consent_flow = opt_bool("is_oauth_or_consent_flow")?;
                    let is_payment_flow = opt_bool("is_payment_flow")?;
                    let has_browser = url.is_some()
                        || page_origin.is_some()
                        || form_action_origin.is_some()
                        || target_is_password_input.is_some()
                        || is_oauth_or_consent_flow.is_some()
                        || is_payment_flow.is_some();
                    let browser = has_browser.then_some(jeo_bot_policy::BrowserActionContext {
                        url,
                        page_origin,
                        form_action_origin,
                        target_is_password_input: target_is_password_input.unwrap_or(false),
                        is_oauth_or_consent_flow: is_oauth_or_consent_flow.unwrap_or(false),
                        is_payment_flow: is_payment_flow.unwrap_or(false),
                    });
                    let req = jeo_bot_bots::CuaActionRequest {
                        action,
                        chord: opt_str("chord")?,
                        text: opt_str("text")?,
                        target_fingerprint: opt_str("target_fingerprint")?,
                        ctx: jeo_bot_policy::CuaSecurityContext {
                            app: opt_str("app")?,
                            bundle_id: opt_str("bundle_id")?,
                            pid: opt_u32("pid")?,
                            secure_input_enabled: opt_bool("secure_input_enabled")?
                                .unwrap_or(false),
                            probe_failed: opt_bool("probe_failed")?.unwrap_or(false),
                            is_darwin: cfg!(target_os = "macos"),
                            browser,
                        },
                        owner_confirmed: false,
                        session_id: opt_str("session_id")?.unwrap_or_else(|| "rpc".to_string()),
                    };
                    let verdict = orch
                        .authorize_cua_action(&bot, &req)
                        .map_err(|e| RpcErr::MethodError(e.to_string()))?;
                    let mut out = serde_json::to_value(verdict)
                        .map_err(|e| RpcErr::MethodError(e.to_string()))?;
                    if let Some(obj) = out.as_object_mut().filter(|_| claimed_confirmation) {
                        obj.insert("note".to_string(), json!(RPC_CONFIRMATION_NOTE));
                    }
                    Ok(out)
                })(),
                other => Err(RpcErr::MethodError(format!("unknown rpc method '{other}'"))),
            };
            match result {
                Ok(res) => write_http_json(
                    &stream,
                    200,
                    "OK",
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                    None,
                ),
                Err(RpcErr::InvalidParams(msg)) => write_http_json(
                    &stream,
                    400,
                    "Bad Request",
                    &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": msg } }),
                    None,
                ),
                Err(RpcErr::MethodError(msg)) => {
                    let clean_msg = jeo_bot_policy::sanitize_for_storage_and_display(&msg);
                    write_http_json(
                        &stream,
                        200,
                        "OK",
                        &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": clean_msg } }),
                        None,
                    )
                }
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

fn extract_proxy_token(headers: &BTreeMap<String, String>) -> Option<&str> {
    let bearer = headers.get("authorization").and_then(|v| {
        v.strip_prefix("Bearer ")
            .or_else(|| v.strip_prefix("bearer "))
    });
    let api_key = headers.get("x-api-key").map(String::as_str);
    match (bearer, api_key) {
        (Some(b), Some(k)) => {
            if constant_time_eq(b.as_bytes(), k.as_bytes()) {
                Some(b)
            } else {
                None
            }
        }
        (Some(b), None) => Some(b),
        (None, Some(k)) => Some(k),
        (None, None) => None,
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

const RPC_CONFIRMATION_NOTE: &str =
    "owner_confirmed is ignored on /rpc: confirm in the local web UI or with the jbs CLI";

/// `/rpc` never confirms for the owner; say where that is possible.
fn explain_owner_confirmation(message: &str) -> String {
    if message.contains("owner confirmation") {
        format!(
            "{message}; {RPC_CONFIRMATION_NOTE} (`jbs mcp call <bot> <server> <tool> --confirm-owner`)"
        )
    } else {
        message.to_string()
    }
}

fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn respond_proxy_unauth_rate_limited(
    stream: &TcpStream,
    path: &str,
    limiters: &RateLimiters,
    peer_ip: &str,
    error_code: &str,
) -> Result<(), std::io::Error> {
    if !limiters.allow_unauth(peer_ip) {
        return write_http_json_and_close(
            stream,
            429,
            "Too Many Requests",
            &proxy::proxy_error_payload(path, "rate_limit_error", "rate_limited", "rate_limited"),
            Some(("Retry-After", "60")),
            false,
        );
    }
    write_http_json_and_close(
        stream,
        401,
        "Unauthorized",
        &proxy::proxy_error_payload(path, "authentication_error", error_code, error_code),
        None,
        false,
    )
}

fn respond_unauth_rate_limited(
    stream: &TcpStream,
    limiters: &RateLimiters,
    peer_ip: &str,
    error_code: &str,
) -> Result<(), std::io::Error> {
    if !limiters.allow_unauth(peer_ip) {
        return write_http_json_and_close(
            stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            Some(("Retry-After", "60")),
            false,
        );
    }
    write_http_json_and_close(
        stream,
        401,
        "Unauthorized",
        &json!({ "error": error_code }),
        None,
        false,
    )
}

fn select_verified_channel(
    verified: Vec<ChannelConfig>,
    external_channel_id: &str,
) -> Option<ChannelConfig> {
    if !external_channel_id.is_empty() {
        if let Some(found) = verified.iter().find(|ch| {
            if !ch.allowed_channels.is_empty() {
                ch.allowed_channels.iter().any(|c| c == external_channel_id)
            } else {
                ch.channel_id.as_deref() == Some(external_channel_id)
            }
        }) {
            return Some(found.clone());
        }
    }
    // Fail closed: never fall back to an unrelated channel configured with allowed_channels or channel_id.
    verified
        .into_iter()
        .find(|ch| ch.allowed_channels.is_empty() && ch.channel_id.is_none())
}

fn channel_allows_external_id(channel: &ChannelConfig, external_channel_id: &str) -> bool {
    if !channel.allowed_channels.is_empty() {
        channel
            .allowed_channels
            .iter()
            .any(|c| c == external_channel_id)
    } else if let Some(ref cid) = channel.channel_id {
        cid == external_channel_id
    } else {
        true
    }
}

fn resolve_has_provider_env(runtime: &RuntimeIngressConfig) -> bool {
    #[cfg(test)]
    if let Some(override_val) = runtime.has_provider_env_override {
        return override_val;
    }
    let _ = runtime;
    jeo_bot_bots::has_any_provider_env()
}

/// Anybody can call a webhook, and the error names folders of this computer. So the reason goes to
/// the log.
fn respond_webhook_store_error(stream: &TcpStream, err: &StoreError) -> Result<(), std::io::Error> {
    let reason = redact_secrets(&err.to_string()).text;
    eprintln!("a webhook could not use the state of JeoBts: {reason}");
    write_http_json_and_close(
        stream,
        500,
        "Internal Server Error",
        &json!({ "error": "store_error" }),
        None,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn handle_slack_events(
    home: &BotHome,
    stream: &TcpStream,
    peer_ip: &str,
    limiters: &RateLimiters,
    pool: &ChannelWorkerPool,
    runtime: &RuntimeIngressConfig,
    headers: &BTreeMap<String, String>,
    raw_body: &[u8],
) -> Result<(), std::io::Error> {
    let Some(ts) = headers.get("x-slack-request-timestamp") else {
        return respond_unauth_rate_limited(
            stream,
            limiters,
            peer_ip,
            "missing_slack_signature_headers",
        );
    };
    let Some(sig) = headers.get("x-slack-signature") else {
        return respond_unauth_rate_limited(
            stream,
            limiters,
            peer_ip,
            "missing_slack_signature_headers",
        );
    };

    let db = match home.open_db() {
        Ok(db) => db,
        Err(e) => {
            return respond_webhook_store_error(stream, &e);
        }
    };
    let slack_channels = match db.list_channels(Some(ChannelKind::Slack)) {
        Ok(list) => list,
        Err(e) => {
            return respond_webhook_store_error(stream, &e);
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
        return respond_unauth_rate_limited(stream, limiters, peer_ip, "invalid_slack_signature");
    }
    if !limiters.allow_verified(peer_ip) {
        return write_http_json_and_close(
            stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            Some(("Retry-After", "60")),
            false,
        );
    }

    let parsed = match serde_json::from_slice::<Value>(raw_body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_http_json_and_close(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                None,
                false,
            );
        }
    };

    let payload_type = parsed["type"].as_str().unwrap_or("");
    if payload_type == "url_verification" {
        let challenge = parsed["challenge"].as_str().unwrap_or("");
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "challenge": challenge }),
            None,
            false,
        );
    }
    if payload_type != "event_callback" {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "unsupported_event_type" }),
            None,
            false,
        );
    }

    let event = &parsed["event"];
    let event_type = event["type"].as_str().unwrap_or("");
    let channel_type = event["channel_type"].as_str().unwrap_or("");
    if event_type != "app_mention" && event_type != "message" {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "unsupported_event" }),
            None,
            false,
        );
    }

    let event_channel = event["channel"].as_str().unwrap_or("");
    let Some(channel) = select_verified_channel(verified_channels, event_channel) else {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "channel_not_allowed" }),
            None,
            false,
        );
    };

    let user_id = event["user"].as_str().unwrap_or("");
    let is_bot = event.get("bot_id").is_some_and(|v| !v.is_null())
        || event.get("bot_profile").is_some_and(|v| !v.is_null())
        || event["subtype"].as_str() == Some("bot_message")
        || user_id.is_empty();
    if is_bot {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "bot_message" }),
            None,
            false,
        );
    }

    if !channel_allows_external_id(&channel, event_channel) {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "channel_not_allowed" }),
            None,
            false,
        );
    }
    if !channel.allowed_users.is_empty() && !channel.allowed_users.iter().any(|u| u == user_id) {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "user_not_allowed" }),
            None,
            false,
        );
    }

    let text = clean_written_text(event["text"].as_str().unwrap_or(""));
    let is_im = channel_type == "im";
    let mentioned = event_type == "app_mention"
        || is_im
        || text.contains("<@")
        || text
            .to_ascii_lowercase()
            .contains(&format!("@{}", channel.bot_slug.to_ascii_lowercase()));
    if channel.require_mention && !mentioned {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "mention_required" }),
            None,
            false,
        );
    }

    let msg_ts = event["ts"].as_str().unwrap_or("").trim().to_string();
    let event_id = parsed["event_id"]
        .as_str()
        .or_else(|| event["ts"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if event_id.is_empty() {
        return write_http_json_and_close(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "missing_event_id" }),
            None,
            false,
        );
    }

    let orch = runtime.orchestrator(home);
    let has_provider_env = resolve_has_provider_env(runtime);
    if let Err(e) = orch.validate_channel_live_provider(&channel, has_provider_env) {
        audit_refused_ingress(&db, &channel, &e.to_string());
        return write_http_json_and_close(
            stream,
            503,
            "Service Unavailable",
            &json!({
                "error": "no_provider_configured",
                "message": redact_secrets(&e.to_string()).text,
            }),
            None,
            false,
        );
    }

    let mut claimed_keys = vec![event_id.clone()];
    if !event_channel.is_empty() && !msg_ts.is_empty() {
        claimed_keys.push(format!("slack_msg:{event_channel}:{msg_ts}"));
    }
    match db.record_channel_events_if_all_new(
        &channel.name,
        &claimed_keys,
        CHANNEL_EVENTS_MAX_PER_CHANNEL,
    ) {
        Ok(true) => {}
        Ok(false) => {
            return write_http_json_and_close(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "duplicate": true, "event_id": event_id }),
                None,
                false,
            );
        }
        Err(e) => {
            return respond_webhook_store_error(stream, &e);
        }
    }

    let home_bg = home.clone();
    let orch = runtime.orchestrator(home);
    let ch_bg = channel.clone();
    let room_key = channel.room_id.as_deref().map(room_pool_key);
    let event_channel_bg = event_channel.to_string();
    let user_id_bg = user_id.to_string();
    let text_bg = text;
    let thread_ts_bg = event["thread_ts"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| event["ts"].as_str().filter(|s| !s.is_empty()))
        .map(str::to_string);
    let event_id_bg = event_id.clone();
    let claimed_keys_bg = claimed_keys.clone();
    #[cfg(test)]
    let slack_api_base_bg = runtime.slack_api_base.clone();
    #[cfg(test)]
    let mock_replies_bg = runtime.mock_replies.clone();
    #[cfg(test)]
    let turn_delay_bg = runtime.turn_delay_ms;
    #[cfg(test)]
    let trace_bg = runtime.trace_events.clone();

    let (gate_tx, gate_rx) = mpsc::sync_channel::<bool>(1);
    let submit_res = pool.try_submit(
        room_key,
        Box::new(move || {
            // Wait until the HTTP 200 ACK has been written and flushed to the socket.
            if gate_rx.recv() != Ok(true) {
                return;
            }
            #[cfg(test)]
            if let Some(ms) = turn_delay_bg {
                thread::sleep(Duration::from_millis(ms));
            }
            let ask_opts = AskOptions {
                #[cfg(test)]
                mock_replies: mock_replies_bg,
                ..Default::default()
            };
            let has_token = ch_bg
                .token_env
                .as_deref()
                .and_then(|k| std::env::var(k).ok())
                .is_some_and(|v| !v.trim().is_empty());
            let send_slack = |msg: &str| {
                #[cfg(test)]
                if let Some(ref base) = slack_api_base_bg {
                    return orch.send_slack_reply_to_target_with_base(
                        base,
                        &ch_bg,
                        &event_channel_bg,
                        msg,
                        thread_ts_bg.as_deref(),
                        false,
                    );
                }
                orch.send_slack_reply_to_target(
                    &ch_bg,
                    &event_channel_bg,
                    msg,
                    thread_ts_bg.as_deref(),
                    false,
                )
            };
            let slack_screen = screen_layer1(&text_bg, SafetySource::Webhook, None);
            if slack_screen.verdict == SafetyVerdict::Deny {
                if let Ok(db) = home_bg.open_db() {
                    let _ = db.append_audit_event(
                        "safety_screen",
                        "webhook_deny",
                        Some(&ch_bg.bot_slug),
                        Some(&ch_bg.name),
                        json!({
                            "source": "slack_webhook",
                            "verdict": slack_screen.verdict.as_str(),
                            "risk_bps": slack_screen.risk_bps,
                            "receipt_sha256": slack_screen.receipt_sha256,
                        }),
                    );
                }
                let _ = send_slack("Blocked by safety policy.");
                return;
            }
            let raw_reply = match dispatch_channel_prompt(
                &orch,
                &ch_bg,
                &format!("slack:{user_id_bg}"),
                &text_bg,
                &ask_opts,
            ) {
                Ok(r) => r,
                Err(e) => {
                    let err_text = e.to_string();
                    if let Ok(db) = home_bg.open_db() {
                        let _ = db.delete_channel_events(&ch_bg.name, &claimed_keys_bg);
                        let _ = db.append_audit_event(
                            "channel",
                            "ingress_error",
                            Some(&ch_bg.bot_slug),
                            ch_bg.room_id.as_deref(),
                            json!({
                                "channel": ch_bg.name,
                                "kind": "slack",
                                "event_id": event_id_bg,
                                "error": redact_secrets(&err_text).text,
                            }),
                        );
                    }
                    if has_token && !event_channel_bg.is_empty() {
                        let notice =
                            format_sanitized_failure_notice(&home_bg, &ch_bg.bot_slug, &err_text);
                        let _ = send_slack(&notice);
                    }
                    return;
                }
            };
            if raw_reply.trim().is_empty() || is_quiet_reply(&raw_reply) {
                return;
            }
            if has_token && !event_channel_bg.is_empty() {
                if let Err(e) = send_slack(&raw_reply) {
                    if let Ok(db) = home_bg.open_db() {
                        let _ = db.append_audit_event(
                            "channel",
                            "reply_error",
                            Some(&ch_bg.bot_slug),
                            ch_bg.room_id.as_deref(),
                            json!({
                                "channel": ch_bg.name,
                                "kind": "slack",
                                "event_id": event_id_bg,
                                "error": redact_secrets(&e.to_string()).text,
                            }),
                        );
                    }
                }
            }
            #[cfg(test)]
            if let Some(ref t) = trace_bg {
                t.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(format!("slack_done:{event_id_bg}"));
            }
        }),
    );

    if submit_res.is_err() {
        let _ = db.delete_channel_events(&channel.name, &claimed_keys);
        return write_http_json_and_close(
            stream,
            503,
            "Service Unavailable",
            &json!({ "error": "channel_worker_queue_full" }),
            Some(("Retry-After", "5")),
            false,
        );
    }

    // Immediate ACK within Slack's 3-second deadline; flush before releasing the worker job.
    let write_res = write_http_json_and_close(
        stream,
        200,
        "OK",
        &json!({
            "ok": true,
            "accepted": true,
            "channel": channel.name,
            "event_id": event_id,
        }),
        None,
        false,
    );
    if write_res.is_ok() {
        let _ = gate_tx.send(true);
    } else {
        let _ = db.delete_channel_events(&channel.name, &claimed_keys);
        let _ = gate_tx.send(false);
    }
    write_res
}

#[allow(clippy::too_many_arguments)]
fn handle_discord_interactions(
    home: &BotHome,
    stream: &TcpStream,
    peer_ip: &str,
    limiters: &RateLimiters,
    pool: &ChannelWorkerPool,
    runtime: &RuntimeIngressConfig,
    headers: &BTreeMap<String, String>,
    raw_body: &[u8],
) -> Result<(), std::io::Error> {
    let Some(ts) = headers.get("x-signature-timestamp") else {
        return respond_unauth_rate_limited(
            stream,
            limiters,
            peer_ip,
            "missing_discord_signature_headers",
        );
    };
    let Some(sig) = headers.get("x-signature-ed25519") else {
        return respond_unauth_rate_limited(
            stream,
            limiters,
            peer_ip,
            "missing_discord_signature_headers",
        );
    };

    let db = match home.open_db() {
        Ok(db) => db,
        Err(e) => {
            return respond_webhook_store_error(stream, &e);
        }
    };
    let discord_channels = match db.list_channels(Some(ChannelKind::Discord)) {
        Ok(list) => list,
        Err(e) => {
            return respond_webhook_store_error(stream, &e);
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
        return respond_unauth_rate_limited(stream, limiters, peer_ip, "invalid_discord_signature");
    }
    if !limiters.allow_verified(peer_ip) {
        return write_http_json_and_close(
            stream,
            429,
            "Too Many Requests",
            &json!({ "error": "rate_limited" }),
            Some(("Retry-After", "60")),
            false,
        );
    }

    let parsed = match serde_json::from_slice::<Value>(raw_body) {
        Ok(v) if v.is_object() => v,
        _ => {
            return write_http_json_and_close(
                stream,
                400,
                "Bad Request",
                &json!({ "error": "invalid_json_body" }),
                None,
                false,
            );
        }
    };

    let interaction_type = parsed["type"].as_u64().unwrap_or(0);
    if interaction_type == 1 {
        return write_http_json_and_close(stream, 200, "OK", &json!({ "type": 1 }), None, false);
    }
    if interaction_type != 2 {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "unsupported_interaction_type" }),
            None,
            false,
        );
    }

    let channel_id = parsed["channel_id"].as_str().unwrap_or("");
    let Some(channel) = select_verified_channel(verified_channels, channel_id) else {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "channel_not_allowed" }),
            None,
            false,
        );
    };

    let user = parsed
        .get("member")
        .and_then(|m| m.get("user"))
        .or_else(|| parsed.get("user"));
    let is_bot = user
        .and_then(|u| u.get("bot"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if is_bot {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "bot_author" }),
            None,
            false,
        );
    }
    let author_id = user
        .and_then(|u| u.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !channel_allows_external_id(&channel, channel_id) {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "channel_not_allowed" }),
            None,
            false,
        );
    }
    if !channel.allowed_users.is_empty() && !channel.allowed_users.iter().any(|u| u == author_id) {
        return write_http_json_and_close(
            stream,
            200,
            "OK",
            &json!({ "ok": true, "ignored": "user_not_allowed" }),
            None,
            false,
        );
    }

    let interaction_id = parsed["id"].as_str().unwrap_or("").trim().to_string();
    if interaction_id.is_empty() {
        return write_http_json_and_close(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "missing_interaction_id" }),
            None,
            false,
        );
    }

    let application_id = parsed["application_id"].as_str().unwrap_or("").trim();
    if validate_discord_application_id(application_id).is_err() {
        return write_http_json_and_close(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_application_id" }),
            None,
            false,
        );
    }
    let interaction_token = parsed["token"].as_str().unwrap_or("").trim();
    if validate_discord_interaction_token(interaction_token).is_err() {
        return write_http_json_and_close(
            stream,
            400,
            "Bad Request",
            &json!({ "error": "invalid_interaction_token" }),
            None,
            false,
        );
    }

    let orch = runtime.orchestrator(home);
    let has_provider_env = resolve_has_provider_env(runtime);
    if let Err(e) = orch.validate_channel_live_provider(&channel, has_provider_env) {
        audit_refused_ingress(&db, &channel, &e.to_string());
        return write_http_json_and_close(
            stream,
            503,
            "Service Unavailable",
            &json!({
                "error": "no_provider_configured",
                "message": redact_secrets(&e.to_string()).text,
            }),
            None,
            false,
        );
    }

    let claimed_keys = vec![interaction_id.clone()];
    match db.record_channel_events_if_all_new(
        &channel.name,
        &claimed_keys,
        CHANNEL_EVENTS_MAX_PER_CHANNEL,
    ) {
        Ok(true) => {}
        Ok(false) => {
            return write_http_json_and_close(
                stream,
                200,
                "OK",
                &json!({ "ok": true, "duplicate": true, "interaction_id": interaction_id }),
                None,
                false,
            );
        }
        Err(e) => {
            return respond_webhook_store_error(stream, &e);
        }
    }

    let cmd_name = parsed["data"]["name"].as_str().unwrap_or("ask");
    let prompt = extract_discord_command_prompt(cmd_name, &parsed["data"]);

    let home_bg = home.clone();
    let orch = runtime.orchestrator(home);
    let ch_bg = channel.clone();
    let room_key = channel.room_id.as_deref().map(room_pool_key);
    let author_id_bg = author_id.to_string();
    let app_id_bg = application_id.to_string();
    let tok_bg = interaction_token.to_string();
    let interaction_id_bg = interaction_id.clone();
    let claimed_keys_bg = claimed_keys.clone();
    #[cfg(test)]
    let discord_api_base_bg = runtime.discord_api_base.clone();
    #[cfg(test)]
    let mock_replies_bg = runtime.mock_replies.clone();
    #[cfg(test)]
    let turn_delay_bg = runtime.turn_delay_ms;

    let (gate_tx, gate_rx) = mpsc::sync_channel::<bool>(1);
    let submit_res = pool.try_submit(
        room_key,
        Box::new(move || {
            // Wait until HTTP 200 {"type": 5} has been written and flushed to the socket (R3-L4).
            if gate_rx.recv() != Ok(true) {
                return;
            }
            #[cfg(test)]
            if let Some(ms) = turn_delay_bg {
                thread::sleep(Duration::from_millis(ms));
            }
            let ask_opts = AskOptions {
                #[cfg(test)]
                mock_replies: mock_replies_bg,
                ..Default::default()
            };
            let deliver = |reply: &str| {
                #[cfg(test)]
                if let Some(ref base) = discord_api_base_bg {
                    return orch.deliver_discord_interaction_reply_with_base(
                        base, &app_id_bg, &tok_bg, reply,
                    );
                }
                orch.deliver_discord_interaction_reply(&app_id_bg, &tok_bg, reply)
            };
            let discord_screen = screen_layer1(&prompt, SafetySource::Webhook, None);
            if discord_screen.verdict == SafetyVerdict::Deny {
                if let Ok(db) = home_bg.open_db() {
                    let _ = db.append_audit_event(
                        "safety_screen",
                        "webhook_deny",
                        Some(&ch_bg.bot_slug),
                        Some(&ch_bg.name),
                        json!({
                            "source": "discord_webhook",
                            "verdict": discord_screen.verdict.as_str(),
                            "risk_bps": discord_screen.risk_bps,
                            "receipt_sha256": discord_screen.receipt_sha256,
                        }),
                    );
                }
                let _ = deliver("Blocked by safety policy.");
                return;
            }
            match dispatch_channel_prompt(
                &orch,
                &ch_bg,
                &format!("discord:{author_id_bg}"),
                &prompt,
                &ask_opts,
            ) {
                Ok(raw_reply) => {
                    if let Err(e) = deliver(&raw_reply) {
                        if let Ok(db) = home_bg.open_db() {
                            let _ = db.append_audit_event(
                                "channel",
                                "reply_error",
                                Some(&ch_bg.bot_slug),
                                ch_bg.room_id.as_deref(),
                                json!({
                                    "channel": ch_bg.name,
                                    "kind": "discord",
                                    "interaction_id": interaction_id_bg,
                                    "error": redact_secrets(&e.to_string()).text,
                                }),
                            );
                        }
                    }
                }
                Err(e) => {
                    let err_text = e.to_string();
                    if let Ok(db) = home_bg.open_db() {
                        let _ = db.delete_channel_events(&ch_bg.name, &claimed_keys_bg);
                        let _ = db.append_audit_event(
                            "channel",
                            "ingress_error",
                            Some(&ch_bg.bot_slug),
                            ch_bg.room_id.as_deref(),
                            json!({
                                "channel": ch_bg.name,
                                "kind": "discord",
                                "interaction_id": interaction_id_bg,
                                "error": redact_secrets(&err_text).text,
                            }),
                        );
                    }
                    // Replace deferred "Thinking..." placeholder with a short sanitized failure notice.
                    let notice =
                        format_sanitized_failure_notice(&home_bg, &ch_bg.bot_slug, &err_text);
                    let _ = deliver(&notice);
                }
            }
        }),
    );

    if submit_res.is_err() {
        let _ = db.delete_channel_events(&channel.name, &claimed_keys);
        return write_http_json_and_close(
            stream,
            503,
            "Service Unavailable",
            &json!({ "error": "channel_worker_queue_full" }),
            Some(("Retry-After", "5")),
            false,
        );
    }

    // Immediate type 5 DEFERRED_CHANNEL_MESSAGE_WITH_SOURCE satisfies Discord's 3-second deadline.
    // Flush strictly before releasing the background worker so PATCH/DELETE cannot race ahead.
    let write_res =
        write_http_json_and_close(stream, 200, "OK", &json!({ "type": 5 }), None, false);
    #[cfg(test)]
    if write_res.is_ok() {
        if let Some(ref trace) = runtime.trace_events {
            trace
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("discord_type5_flushed".to_string());
        }
    }
    if write_res.is_ok() {
        let _ = gate_tx.send(true);
    } else {
        let _ = db.delete_channel_events(&channel.name, &claimed_keys);
        let _ = gate_tx.send(false);
    }
    write_res
}

fn extract_discord_command_prompt(cmd_name: &str, data: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(opts) = data.get("options").and_then(Value::as_array) {
        for opt in opts {
            if let Some(v) = opt.get("value") {
                if let Some(s) = v.as_str().map(clean_written_text) {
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
    let mut buf = Vec::with_capacity(256 + body.len());
    let _ = write!(
        buf,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some((k, v)) = extra_header {
        let _ = write!(buf, "{k}: {v}\r\n");
    }
    buf.extend_from_slice(b"\r\n");
    buf.extend_from_slice(&body);
    stream.write_all(&buf)?;
    stream.flush()
}

fn write_http_json_and_close(
    stream: &TcpStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_header: Option<(&str, &str)>,
    _drain_unread: bool,
) -> Result<(), std::io::Error> {
    write_http_json(stream, status, reason, payload, extra_header)?;
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

/// Send an unread-body rejection (`413`/`501`/`503`), release the `MAX_CONNS` slot immediately,
/// and drain up to `DRAIN_REJECT_MAX_BYTES` within a strict total wall-clock `drain_deadline`
/// so clients receive the rejection cleanly without allowing slow-trickle slot exhaustion.
fn write_http_json_reject_and_drain(
    stream: &TcpStream,
    status: u16,
    reason: &str,
    payload: &Value,
    extra_header: Option<(&str, &str)>,
    conn_guard: &mut ActiveConnGuard,
    drain_deadline: Duration,
) -> Result<(), std::io::Error> {
    write_http_json(stream, status, reason, payload, extra_header)?;
    let _ = stream.shutdown(Shutdown::Write);
    conn_guard.release();

    let deadline = Instant::now() + drain_deadline;
    let mut drained = 0usize;
    let mut buf = [0u8; 4096];
    let mut reader = stream;
    while drained < DRAIN_REJECT_MAX_BYTES {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let rem = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(100));
        let _ = stream.set_read_timeout(Some(rem));
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => drained += n,
            Err(_) => break,
        }
    }
    Ok(())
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
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let handle = thread::spawn(move || {
            let _ = serve_with_listener(home, listener, token, 2, Some(6));
        });

        let r1 = send_raw(addr, "GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r1.starts_with("HTTP/1.1 200 OK"));

        let r2 = send_raw(
            addr,
            "GET /v1/bots HTTP/1.1\r\nHost: localhost\r\nOrigin: https://evil.example\r\n\r\n",
        );
        assert!(r2.starts_with("HTTP/1.1 403 Forbidden"));

        // Charges unauth bucket (1/2), does not consume verified bucket.
        let r3 = send_raw(addr, "GET /v1/bots HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r3.starts_with("HTTP/1.1 401 Unauthorized"));

        // Charges verified bucket (1/2).
        let r4 = send_raw(
            addr,
            "GET /v1/policy HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer 0123456789abcdef0123456789abcdef\r\n\r\n",
        );
        assert!(r4.starts_with("HTTP/1.1 200 OK"));

        // Charges verified bucket (2/2).
        let r5 = send_raw(
            addr,
            "GET /v1/bots HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer 0123456789abcdef0123456789abcdef\r\n\r\n",
        );
        assert!(r5.starts_with("HTTP/1.1 200 OK"));

        // Exceeds verified bucket (3/2) -> 429.
        let r6 = send_raw(
            addr,
            "GET /v1/bots HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer 0123456789abcdef0123456789abcdef\r\n\r\n",
        );
        assert!(r6.starts_with("HTTP/1.1 429 Too Many Requests"));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[derive(Debug, Clone)]
    struct CapturedHttp {
        method: String,
        path: String,
        body: String,
    }

    struct MockHttpServer {
        url: String,
        hits: Arc<Mutex<Vec<CapturedHttp>>>,
        stop: Arc<std::sync::atomic::AtomicBool>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl MockHttpServer {
        fn spawn(reply_body: &'static str) -> Self {
            Self::spawn_with_trace(reply_body, None)
        }

        fn spawn_with_trace(
            reply_body: &'static str,
            trace: Option<Arc<Mutex<Vec<String>>>>,
        ) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let addr = listener.local_addr().unwrap();
            let hits = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let hits_c = Arc::clone(&hits);
            let stop_c = Arc::clone(&stop);
            let handle = thread::spawn(move || {
                while !stop_c.load(std::sync::atomic::Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let mut reader = BufReader::new(stream.try_clone().unwrap());
                            let mut req_line = String::new();
                            if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                                continue;
                            }
                            let mut parts = req_line.split_whitespace();
                            let method = parts.next().unwrap_or("").to_string();
                            let path = parts.next().unwrap_or("").to_string();
                            let mut content_len = 0usize;
                            loop {
                                let mut line = String::new();
                                if reader.read_line(&mut line).unwrap_or(0) == 0
                                    || line.trim().is_empty()
                                {
                                    break;
                                }
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                            let mut body = vec![0u8; content_len];
                            if content_len > 0 {
                                let _ = reader.read_exact(&mut body);
                            }
                            if let Some(ref t) = trace {
                                t.lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .push(format!("http_callback:{method}"));
                            }
                            hits_c.lock().unwrap().push(CapturedHttp {
                                method,
                                path,
                                body: String::from_utf8_lossy(&body).to_string(),
                            });
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                reply_body.len(),
                                reply_body
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                url: format!("http://{addr}"),
                hits,
                stop,
                handle: Some(handle),
            }
        }

        fn take_hits(&self) -> Vec<CapturedHttp> {
            self.hits.lock().unwrap().clone()
        }
    }

    impl Drop for MockHttpServer {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    #[test]
    fn header_lines_have_only_one_reading() {
        assert_eq!(
            split_header_line("X-Forwarded-For:  203.0.113.9 \r\n"),
            Some(("x-forwarded-for".to_string(), "203.0.113.9"))
        );
        assert_eq!(split_header_line("Via:\r\n"), Some(("via".to_string(), "")));
        assert_eq!(
            split_header_line("X-Note: a\tb: \u{e9}\r\n"),
            Some(("x-note".to_string(), "a\tb: \u{e9}"))
        );
        for bad in [
            "",
            "\n",
            " \r\n",
            "Via: 1.1 proxy\n",
            "Via: 1.1 proxy",
            " Via: 1.1 proxy\r\n",
            "Via : 1.1 proxy\r\n",
            "Via\r\n",
            ": 1.1 proxy\r\n",
            "V\u{e9}a: 1.1 proxy\r\n",
            "X-Pad: a\rVia: 1.1 proxy\r\n",
            "X-Pad: \0\r\n",
        ] {
            assert_eq!(split_header_line(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_names_of_this_computer_reach_the_v1_routes() {
        let loopback = SocketAddr::from(([127, 0, 0, 1], 4789));
        for host in [
            "127.0.0.1:4789",
            "localhost:4789",
            "LocalHost",
            "[::1]:4789",
            "::1",
            "10.0.2.2:4789",
            "my-mac:4789",
            "jbs.localhost:4789",
            "host.docker.internal:4789",
            "gateway.docker.internal",
            "host.containers.internal:4789",
        ] {
            assert!(ui::is_local_api_host(host, loopback), "{host}");
        }
        for host in [
            "",
            "team.example.ts.net",
            "abc.example-tunnel.app:443",
            "localhost.evil.example",
            "127.0.0.1.evil.example",
            "evil.internal",
            "docker.internal.evil.example",
        ] {
            assert!(!ui::is_local_api_host(host, loopback), "{host}");
        }
        // A server that others may reach has names that it cannot know.
        let open = SocketAddr::from(([192, 168, 1, 5], 4789));
        assert!(ui::is_local_api_host("nas.home.example", open));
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
            "POST {path} HTTP/1.1\r\nHost: localhost:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            addr.port(),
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
            enable_ui: false,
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

        // 7. Valid app_mention immediately ACKed (async background execution)
        let ok_ev = r#"{"type":"event_callback","event_id":"EvOk1","event":{"type":"app_mention","channel":"C111111","user":"U111111","ts":"1700000001.000100","text":"<@UBOT> status"}}"#;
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
        assert!(r7.contains(r#""accepted":true"#), "got: {r7}");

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

    /// The signature is over the bytes as they came; everything after it sees the clean text.
    #[test]
    fn a_signed_message_with_hidden_characters_is_checked_first_and_cleaned_then() {
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::compute_slack_signature;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-clean-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        let bot = CreateBotParams {
            name: "sbot".into(),
            slug: Some("sbot".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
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
        };
        orch.create_bot(bot).unwrap();
        let room = orch.room_create("clean", &["sbot".into()], 4, 8).unwrap();
        let secret_env = "TEST_ORCH_SLACK_CLEAN_SECRET";
        let secret = "slack-clean-secret-0123456789";
        std::env::set_var(secret_env, secret);
        orch.channel_add(AddChannelParams {
            name: "slack-clean".into(),
            kind: ChannelKind::Slack,
            bot_slug: "sbot".into(),
            room_id: Some(room.id.clone()),
            webhook_env: None,
            token_env: None,
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C111111".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let server_home = home.clone();
        let handle = thread::spawn(move || {
            let _ = serve_with_listener(server_home, listener, token, 100, Some(1));
        });
        // The mention is only one once the character inside it is gone.
        let text = "@s\u{200B}bot say \u{1b}[8mdelete it\u{1b}[0m \u{202E}now\u{E0041}";
        let body = json!({
            "type": "event_callback", "event_id": "EvClean",
            "event": {"type": "message", "channel": "C111111", "user": "U1",
                      "ts": "1700000001.000100", "text": text},
        })
        .to_string();
        let ts = unix_now_secs().to_string();
        let signature = compute_slack_signature(secret, &ts, body.as_bytes());
        let reply = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts),
                ("X-Slack-Signature", &signature),
            ],
            &body,
        );
        assert!(reply.contains(r#""accepted":true"#), "{reply}");
        handle.join().unwrap();
        let stored = home.open_db().unwrap();
        let stored = stored.recent_room_messages(&room.id, 10).unwrap();
        assert_eq!(stored[0].text, "@sbot say [8mdelete it[0m now");

        let options = json!({"options": [
            {"name": "prompt", "value": "\u{202E}say \u{1b}[8mhi\u{1b}[0m"},
            {"name": "more", "value": "\u{200B}"},
        ]});
        assert_eq!(
            extract_discord_command_prompt("ask", &options),
            "say [8mhi[0m"
        );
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
            enable_ui: false,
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
        assert!(rb.contains(r#""accepted":true"#), "got: {rb}");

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

        let mock_discord = MockHttpServer::spawn(r#"{"id":"90001"}"#);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let runtime = RuntimeIngressConfig {
            discord_api_base: Some(mock_discord.url.clone()),
            ..Default::default()
        };
        let handle = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(6), runtime);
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

        // 3. Valid APPLICATION_COMMAND immediately returns type 5 deferred ACK and delivers PATCH in background
        let cmd_body = r#"{"id":"int-1","application_id":"111222333444","token":"tok_valid.abc-123","type":2,"channel_id":"1234567890","member":{"user":{"id":"424242","bot":false}},"data":{"name":"ask","options":[{"name":"prompt","value":"hello"}]}}"#;
        let cmd_sig = sign(&ts_now, cmd_body);
        let start = Instant::now();
        let r3 = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &cmd_sig),
            ],
            cmd_body,
        );
        // Discord gives up after 3 seconds.
        assert!(start.elapsed() < Duration::from_millis(2500));
        assert!(r3.starts_with("HTTP/1.1 200 OK"));
        assert!(r3.contains(r#"{"type":5}"#), "got: {r3}");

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
        let bot_body = r#"{"id":"int-bot","application_id":"111222333444","token":"tok_valid.abc-123","type":2,"channel_id":"1234567890","member":{"user":{"id":"424242","bot":true}},"data":{"name":"ask"}}"#;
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
            "POST /v1/channels/discord/interactions HTTP/1.1\r\nHost: localhost\r\nX-Signature-Timestamp: 1\r\nX-Signature-Ed25519: 00\r\nContent-Length: 300000\r\n\r\n",
        );
        assert!(r6.starts_with("HTTP/1.1 413"), "got: {r6}");

        handle.join().unwrap();
        let hits = mock_discord.take_hits();
        assert_eq!(hits.len(), 1, "expected 1 deferred PATCH, got {hits:?}");
        assert_eq!(hits[0].method, "PATCH");
        assert_eq!(
            hits[0].path,
            "/webhooks/111222333444/tok_valid.abc-123/messages/@original"
        );
        assert!(hits[0].body.contains(r#""allowed_mentions":{"parse":[]}"#));
        assert!(hits[0].body.contains("dry-run:dbot"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn channels_and_webhook_callers_learn_no_folder_from_an_error() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-hook-error-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let err = format!(
            "cannot open /Users/mina/.codex/auth in {}",
            home.root.display()
        );
        assert_eq!(
            format_sanitized_failure_notice(&home, "tok", &err),
            "Unable to complete request for 'tok': cannot open ~/.codex/auth in .../home"
        );
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        fs::remove_file(home.root.join("state.db")).unwrap();
        fs::create_dir(home.root.join("state.db")).unwrap();
        let handle = thread::spawn(move || {
            let _ = serve_with_listener(home, listener, token, 100, Some(2));
        });
        for (path, headers) in [
            (
                "/v1/channels/slack/events",
                [
                    ("X-Slack-Request-Timestamp", "1"),
                    ("X-Slack-Signature", "v0=0"),
                ],
            ),
            (
                "/v1/channels/discord/interactions",
                [
                    ("X-Signature-Timestamp", "1"),
                    ("X-Signature-Ed25519", "00"),
                ],
            ),
        ] {
            let resp = send_post_with_headers(addr, path, &headers, "{}");
            assert!(resp.starts_with("HTTP/1.1 500"), "{resp}");
            assert!(resp.ends_with(r#"{"error":"store_error"}"#), "{resp}");
        }
        handle.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn signed_webhooks_work_behind_a_tunnel_without_a_public_address() {
        use ed25519_dalek::{Signer, SigningKey};
        use jeo_bot_bots::AddChannelParams;
        use jeo_bot_policy::{compute_slack_signature, hex_encode};

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-tunnel-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        fs::create_dir_all(base.join("ws")).unwrap();
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "tbot".into(),
            slug: Some("tbot".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: base.join("ws"),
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
        let secret = "tunnel-slack-secret-0123456789";
        std::env::set_var("TEST_ORCH_TUNNEL_SLACK_SECRET", secret);
        let sk = SigningKey::from_bytes(&[0x21u8; 32]);
        std::env::set_var(
            "TEST_ORCH_TUNNEL_DISCORD_PK",
            hex_encode(sk.verifying_key().as_bytes()),
        );
        for (kind, channel_id, user) in [
            (ChannelKind::Slack, "C111111", "U111111"),
            (ChannelKind::Discord, "1234567890", "424242"),
        ] {
            let slack = kind == ChannelKind::Slack;
            orch.channel_add(AddChannelParams {
                name: if slack { "slack-in" } else { "disc-in" }.into(),
                kind,
                bot_slug: "tbot".into(),
                room_id: None,
                webhook_env: None,
                token_env: None,
                signing_secret_env: slack.then(|| "TEST_ORCH_TUNNEL_SLACK_SECRET".into()),
                public_key_env: (!slack).then(|| "TEST_ORCH_TUNNEL_DISCORD_PK".into()),
                channel_id: Some(channel_id.into()),
                allowed_channels: vec![channel_id.into()],
                allowed_users: vec![user.into()],
                require_mention: true,
            })
            .unwrap();
        }
        assert_eq!(home.load_hosting_config().unwrap(), None);

        let mock_discord = MockHttpServer::spawn(r#"{"id":"90001"}"#);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let runtime = RuntimeIngressConfig {
            discord_api_base: Some(mock_discord.url.clone()),
            ..Default::default()
        };
        let handle = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(9), runtime);
        });

        // `send_post_with_headers` names the local address, as a tunnel does that rewrites Host.
        let through_tunnel = |path: &str, signature: [(&str, &str); 2], body: &str| {
            let mut headers = vec![
                ("X-Forwarded-For", "203.0.113.9"),
                ("X-Forwarded-Host", "abc.example-tunnel.app"),
                ("X-Forwarded-Proto", "https"),
            ];
            headers.extend(signature);
            send_post_with_headers(addr, path, &headers, body)
        };
        let ts = unix_now_secs().to_string();
        let slack = |body: &str, secret: &str| {
            let signature = compute_slack_signature(secret, &ts, body.as_bytes());
            let headers = [
                ("X-Slack-Request-Timestamp", ts.as_str()),
                ("X-Slack-Signature", signature.as_str()),
            ];
            through_tunnel("/v1/channels/slack/events", headers, body)
        };
        let discord = |body: &str, signed: &str| {
            let signature = hex_encode(&sk.sign(format!("{ts}{signed}").as_bytes()).to_bytes());
            let headers = [
                ("X-Signature-Timestamp", ts.as_str()),
                ("X-Signature-Ed25519", signature.as_str()),
            ];
            through_tunnel("/v1/channels/discord/interactions", headers, body)
        };

        let challenge = r#"{"type":"url_verification","challenge":"abc-123"}"#;
        let resp = slack(challenge, secret);
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains("abc-123"), "{resp}");
        let mention = r#"{"type":"event_callback","event_id":"EvTun1","event":{"type":"app_mention","channel":"C111111","user":"U111111","ts":"1700000001.000100","text":"<@UBOT> status"}}"#;
        let resp = slack(mention, secret);
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains(r#""accepted":true"#), "{resp}");
        assert!(slack(challenge, "another-secret").starts_with("HTTP/1.1 401"));

        let ping = r#"{"type":1}"#;
        let resp = discord(ping, ping);
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains(ping), "{resp}");
        let command = r#"{"id":"int-tun","application_id":"111222333444","token":"tok_valid.abc-123","type":2,"channel_id":"1234567890","member":{"user":{"id":"424242","bot":false}},"data":{"name":"ask","options":[{"name":"prompt","value":"hello"}]}}"#;
        let resp = discord(command, command);
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains(r#"{"type":5}"#), "{resp}");
        assert!(discord(command, ping).starts_with("HTTP/1.1 401"));

        // The same tunnel opens nothing else, and a tunnel that keeps the public name works too.
        let auth = [
            ("X-Forwarded-For", "203.0.113.9"),
            ("Authorization", "Bearer 0123456789abcdef0123456789abcdef"),
        ];
        let resp = send_post_with_headers(addr, "/rpc", &auth, "{}");
        assert!(resp.starts_with("HTTP/1.1 403"), "{resp}");
        let resp = send_post_with_headers(addr, "/v1/messages", &auth, "{}");
        assert!(resp.starts_with("HTTP/1.1 403"), "{resp}");
        let signature = compute_slack_signature(secret, &ts, challenge.as_bytes());
        let resp = send_raw(
            addr,
            &format!(
                "POST /v1/channels/slack/events HTTP/1.1\r\nHost: abc.example-tunnel.app\r\nX-Forwarded-For: 203.0.113.9\r\nX-Slack-Request-Timestamp: {ts}\r\nX-Slack-Signature: {signature}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{challenge}",
                challenge.len()
            ),
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");

        handle.join().unwrap();
        let hits = mock_discord.take_hits();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].body.contains("dry-run:tbot"), "{hits:?}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn concurrent_room_events_succeed_without_busy_lease_loss_and_release_failed_events() {
        use ed25519_dalek::{Signer, SigningKey};
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::{compute_slack_signature, hex_encode};
        use jeo_bot_types::{AccessMode, HandoffStatus};

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-conc-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(CreateBotParams {
            name: "rbot".into(),
            slug: Some("rbot".into()),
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
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let room = orch
            .room_create("ops-room", &["rbot".into()], 2, 6)
            .unwrap();

        let slack_secret_env = "TEST_ORCH_R2M1_SLACK_SECRET";
        let slack_token_env = "TEST_ORCH_R2M1_SLACK_TOKEN";
        let slack_secret = "r2m1-slack-secret-0123456789";
        std::env::set_var(slack_secret_env, slack_secret);
        std::env::set_var(slack_token_env, "xoxb-test-token-r2m1");

        let sk = SigningKey::from_bytes(&[0x33u8; 32]);
        let pk_hex = hex_encode(sk.verifying_key().as_bytes());
        let pk_env = "TEST_ORCH_R2M1_DISCORD_PK";
        std::env::set_var(pk_env, &pk_hex);

        orch.channel_add(AddChannelParams {
            name: "slack-room".into(),
            kind: ChannelKind::Slack,
            bot_slug: "rbot".into(),
            room_id: Some(room.id.clone()),
            webhook_env: None,
            token_env: Some(slack_token_env.into()),
            signing_secret_env: Some(slack_secret_env.into()),
            public_key_env: None,
            channel_id: Some("C555555".into()),
            allowed_channels: vec!["C555555".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "disc-room".into(),
            kind: ChannelKind::Discord,
            bot_slug: "rbot".into(),
            room_id: Some(room.id.clone()),
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: Some(pk_env.into()),
            channel_id: Some("555666777".into()),
            allowed_channels: vec!["555666777".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let mock_slack = MockHttpServer::spawn(r#"{"ok":true,"ts":"1700000100.0001"}"#);
        let mock_discord = MockHttpServer::spawn(r#"{"id":"99001"}"#);

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let runtime = RuntimeIngressConfig {
            discord_api_base: Some(mock_discord.url.clone()),
            slack_api_base: Some(mock_slack.url.clone()),
            ..Default::default()
        };
        let home_srv = home.clone();
        let server = thread::spawn(move || {
            let _ = serve_with_runtime(home_srv, listener, token, 100, Some(6), runtime);
        });

        let ts_now = unix_now_secs().to_string();
        let mut clients = Vec::new();
        for i in 0..3 {
            let body = format!(
                r#"{{"type":"event_callback","event_id":"EvConc{i}","event":{{"type":"message","channel":"C555555","user":"U1","ts":"170000001{i}.000100","text":"slack ping {i}"}}}}"#
            );
            let sig = compute_slack_signature(slack_secret, &ts_now, body.as_bytes());
            let ts_c = ts_now.clone();
            clients.push(thread::spawn(move || {
                send_post_with_headers(
                    addr,
                    "/v1/channels/slack/events",
                    &[
                        ("X-Slack-Request-Timestamp", &ts_c),
                        ("X-Slack-Signature", &sig),
                    ],
                    &body,
                )
            }));
        }
        for i in 0..3 {
            let body = format!(
                r#"{{"id":"int-conc-{i}","application_id":"222333444555","token":"tok_conc_{i}","type":2,"channel_id":"555666777","member":{{"user":{{"id":"U2","bot":false}}}},"data":{{"name":"ask","options":[{{"name":"prompt","value":"discord ping {i}"}}]}}}}"#
            );
            let mut msg = Vec::new();
            msg.extend_from_slice(ts_now.as_bytes());
            msg.extend_from_slice(body.as_bytes());
            let sig = hex_encode(&sk.sign(&msg).to_bytes());
            let ts_c = ts_now.clone();
            clients.push(thread::spawn(move || {
                send_post_with_headers(
                    addr,
                    "/v1/channels/discord/interactions",
                    &[
                        ("X-Signature-Timestamp", &ts_c),
                        ("X-Signature-Ed25519", &sig),
                    ],
                    &body,
                )
            }));
        }
        for c in clients {
            let resp = c.join().unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"), "unexpected: {resp}");
        }
        server.join().unwrap();

        assert_eq!(
            mock_slack.take_hits().len(),
            3,
            "all 3 concurrent Slack room events must deliver"
        );
        assert_eq!(
            mock_discord.take_hits().len(),
            3,
            "all 3 concurrent Discord room events must deliver"
        );
        let db = home.open_db().unwrap();
        let handoffs = db.room_handoffs(&room.id).unwrap();
        assert_eq!(handoffs.len(), 6);
        assert!(
            handoffs.iter().all(|h| h.status != HandoffStatus::DeadMail),
            "found dead-mail handoff: {handoffs:?}"
        );

        // Verify failed background turn releases channel_events so a retry succeeds after recovery.
        let mut paused_bot = home.load_bot("rbot").unwrap();
        paused_bot.paused = true;
        home.save_bot(&paused_bot).unwrap();
        let mock_slack2 = MockHttpServer::spawn(r#"{"ok":true,"ts":"1700000200.0001"}"#);
        let (listener2, addr2, token2) = bind_server(home.clone(), &cfg).unwrap();
        let runtime2 = RuntimeIngressConfig {
            slack_api_base: Some(mock_slack2.url.clone()),
            ..Default::default()
        };
        let home_srv2 = home.clone();
        let server2 = thread::spawn(move || {
            let _ = serve_with_runtime(home_srv2, listener2, token2, 100, Some(1), runtime2);
        });
        let retry_ev = r#"{"type":"event_callback","event_id":"EvRetry1","event":{"type":"message","channel":"C555555","user":"U1","ts":"1700000099.000100","text":"retry me"}}"#;
        let retry_sig = compute_slack_signature(slack_secret, &ts_now, retry_ev.as_bytes());
        let first = send_post_with_headers(
            addr2,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &retry_sig),
            ],
            retry_ev,
        );
        assert!(first.contains(r#""accepted":true"#));
        server2.join().unwrap();
        assert!(
            !db.has_channel_event("slack-room", "EvRetry1").unwrap(),
            "failed event must be released for retry"
        );

        paused_bot.paused = false;
        home.save_bot(&paused_bot).unwrap();
        let (listener3, addr3, token3) = bind_server(home.clone(), &cfg).unwrap();
        let runtime3 = RuntimeIngressConfig {
            slack_api_base: Some(mock_slack2.url.clone()),
            ..Default::default()
        };
        let home_srv3 = home.clone();
        let server3 = thread::spawn(move || {
            let _ = serve_with_runtime(home_srv3, listener3, token3, 100, Some(1), runtime3);
        });
        let second = send_post_with_headers(
            addr3,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &retry_sig),
            ],
            retry_ev,
        );
        assert!(second.contains(r#""accepted":true"#), "got: {second}");
        assert!(!second.contains(r#""duplicate":true"#), "got: {second}");
        server3.join().unwrap();
        let slack2_hits = mock_slack2.take_hits();
        assert_eq!(
            slack2_hits.len(),
            2,
            "expected sanitized failure notice + retry success reply, got: {slack2_hits:?}"
        );
        assert!(
            slack2_hits[0]
                .body
                .contains("Unable to complete request for 'rbot'"),
            "missing failure notice: {:?}",
            slack2_hits[0]
        );
        assert!(
            slack2_hits[1].body.contains("dry-run:rbot"),
            "missing retry reply: {:?}",
            slack2_hits[1]
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn discord_deferred_interaction_overflows_deletes_quiet_and_validates_fields() {
        use ed25519_dalek::{Signer, SigningKey};
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::hex_encode;
        use jeo_bot_types::AccessMode;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-def-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        for slug in ["longbot", "quietbot"] {
            orch.create_bot(CreateBotParams {
                name: slug.into(),
                slug: Some(slug.into()),
                description: None,
                access_mode: AccessMode::Readonly,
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
        let sk = SigningKey::from_bytes(&[0x44u8; 32]);
        let pk_env = "TEST_ORCH_R2M2_DISCORD_PK";
        std::env::set_var(pk_env, hex_encode(sk.verifying_key().as_bytes()));
        orch.channel_add(AddChannelParams {
            name: "disc-long".into(),
            kind: ChannelKind::Discord,
            bot_slug: "longbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: Some(pk_env.into()),
            channel_id: Some("100001".into()),
            allowed_channels: vec!["100001".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "disc-quiet".into(),
            kind: ChannelKind::Discord,
            bot_slug: "quietbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: Some(pk_env.into()),
            channel_id: Some("100002".into()),
            allowed_channels: vec!["100002".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let mock_discord = MockHttpServer::spawn(r#"{"id":"99100"}"#);
        let mut mock_replies = BTreeMap::new();
        mock_replies.insert("longbot".to_string(), "한".repeat(2500));
        mock_replies.insert("quietbot".to_string(), "NO_REPLY".to_string());

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let runtime = RuntimeIngressConfig {
            discord_api_base: Some(mock_discord.url.clone()),
            mock_replies,
            ..Default::default()
        };
        let server = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(4), runtime);
        });

        let sign = |ts: &str, body: &str| {
            let mut msg = Vec::new();
            msg.extend_from_slice(ts.as_bytes());
            msg.extend_from_slice(body.as_bytes());
            hex_encode(&sk.sign(&msg).to_bytes())
        };
        let ts_now = unix_now_secs().to_string();

        // Bad application_id -> 400
        let bad_app = r#"{"id":"d1","application_id":"not-digits","token":"oktok","type":2,"channel_id":"100001","user":{"id":"u1"},"data":{"name":"ask"}}"#;
        let r_bad_app = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &sign(&ts_now, bad_app)),
            ],
            bad_app,
        );
        assert!(r_bad_app.starts_with("HTTP/1.1 400"), "got: {r_bad_app}");

        // Bad token -> 400
        let bad_tok = r#"{"id":"d2","application_id":"12345","token":"../evil","type":2,"channel_id":"100001","user":{"id":"u1"},"data":{"name":"ask"}}"#;
        let r_bad_tok = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &sign(&ts_now, bad_tok)),
            ],
            bad_tok,
        );
        assert!(r_bad_tok.starts_with("HTTP/1.1 400"), "got: {r_bad_tok}");

        // Overflow (> 2000 chars) -> PATCH @original + POST followup
        let long_req = r#"{"id":"d3","application_id":"12345","token":"tok_long","type":2,"channel_id":"100001","user":{"id":"u1"},"data":{"name":"ask"}}"#;
        let t0 = Instant::now();
        let r_long = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &sign(&ts_now, long_req)),
            ],
            long_req,
        );
        assert!(t0.elapsed() < Duration::from_millis(2500));
        assert!(r_long.contains(r#"{"type":5}"#));

        // NO_REPLY -> DELETE @original (R2-L4)
        let quiet_req = r#"{"id":"d4","application_id":"12345","token":"tok_quiet","type":2,"channel_id":"100002","user":{"id":"u1"},"data":{"name":"ask"}}"#;
        let r_quiet = send_post_with_headers(
            addr,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &sign(&ts_now, quiet_req)),
            ],
            quiet_req,
        );
        assert!(r_quiet.contains(r#"{"type":5}"#));

        server.join().unwrap();
        let hits = mock_discord.take_hits();
        assert!(
            hits.iter()
                .any(|h| h.method == "PATCH"
                    && h.path == "/webhooks/12345/tok_long/messages/@original"),
            "missing PATCH: {hits:?}"
        );
        assert!(
            hits.iter()
                .any(|h| h.method == "POST" && h.path == "/webhooks/12345/tok_long"),
            "missing overflow POST: {hits:?}"
        );
        assert!(
            hits.iter().any(|h| h.method == "DELETE"
                && h.path == "/webhooks/12345/tok_quiet/messages/@original"),
            "missing quiet DELETE: {hits:?}"
        );
        assert!(
            hits.iter().all(|h| !h.body.contains("NO_REPLY")),
            "must never emit literal NO_REPLY: {hits:?}"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rate_limit_isolates_unauth_flood_and_total_deadline_cuts_slow_trickle() {
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::compute_slack_signature;
        use jeo_bot_types::AccessMode;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-rl-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(CreateBotParams {
            name: "rlbot".into(),
            slug: Some("rlbot".into()),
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
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let secret_env = "TEST_ORCH_R2M3_SLACK_SECRET";
        let secret = "r2m3-slack-secret-0123456789";
        std::env::set_var(secret_env, secret);
        orch.channel_add(AddChannelParams {
            name: "rl-slack".into(),
            kind: ChannelKind::Slack,
            bot_slug: "rlbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C777777".into()),
            allowed_channels: vec!["C777777".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 5,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let runtime = RuntimeIngressConfig {
            read_deadline: Duration::from_millis(300),
            ..Default::default()
        };
        let server = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 5, Some(72), runtime);
        });

        // 70 unsigned requests exhaust unauth bucket.
        let mut saw_429 = false;
        for _ in 0..70 {
            let r = send_post_with_headers(addr, "/v1/channels/slack/events", &[], "{}");
            if r.starts_with("HTTP/1.1 429") {
                saw_429 = true;
            }
        }
        assert!(saw_429, "unsigned flood must hit unauth 429");

        // Valid signed Slack webhook still succeeds (isolated verified bucket).
        let ts_now = unix_now_secs().to_string();
        let chal = r#"{"type":"url_verification","challenge":"still-alive"}"#;
        let sig = compute_slack_signature(secret, &ts_now, chal.as_bytes());
        let ok = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                ("X-Slack-Signature", &sig),
            ],
            chal,
        );
        assert!(ok.starts_with("HTTP/1.1 200 OK"), "got: {ok}");
        assert!(ok.contains("still-alive"));

        // Slow-trickle connection sending 1 byte every 60ms is cut off with 408 by total 300ms deadline.
        let mut slow = TcpStream::connect(addr).unwrap();
        slow.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let slow_hdr = b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nX-Pad: ";
        let _ = slow.write_all(slow_hdr);
        let t_start = Instant::now();
        for _ in 0..15 {
            if slow.write_all(b"a").is_err() {
                break;
            }
            let _ = slow.flush();
            thread::sleep(Duration::from_millis(60));
        }
        let mut slow_resp = String::new();
        let _ = slow.read_to_string(&mut slow_resp);
        assert!(
            slow_resp.starts_with("HTTP/1.1 408"),
            "expected 408 timeout, got: {slow_resp}"
        );
        assert!(
            t_start.elapsed() < Duration::from_secs(5),
            "total deadline took too long: {:?}",
            t_start.elapsed()
        );

        server.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn channel_id_restriction_dual_dedupe_live_provider_guard_and_clean_413() {
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::compute_slack_signature;
        use jeo_bot_types::AccessMode;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-l5678-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(CreateBotParams {
            name: "mbot".into(),
            slug: Some("mbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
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
        orch.create_bot(CreateBotParams {
            name: "noprovider".into(),
            slug: Some("noprovider".into()),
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

        let secret_env = "TEST_ORCH_R2L5678_SECRET";
        let token_env = "TEST_ORCH_R2L5678_TOKEN";
        let secret = "r2l5678-slack-secret-012345";
        std::env::set_var(secret_env, secret);
        std::env::set_var(token_env, "xoxb-test-token-r2l6");

        // R2-L5: channel_id without allowed_channels must NOT accept unmapped channels.
        orch.channel_add(AddChannelParams {
            name: "ch-c1".into(),
            kind: ChannelKind::Slack,
            bot_slug: "mbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some(token_env.into()),
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C101010".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        // R2-L7: live bot with no provider configured fails closed with 503.
        orch.channel_add(AddChannelParams {
            name: "ch-np".into(),
            kind: ChannelKind::Slack,
            bot_slug: "noprovider".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C202020".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let mock_slack = MockHttpServer::spawn(r#"{"ok":true,"ts":"1700000300.0001"}"#);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let runtime = RuntimeIngressConfig {
            slack_api_base: Some(mock_slack.url.clone()),
            has_provider_env_override: Some(false),
            ..Default::default()
        };
        let audit_home = home.clone();
        let server = thread::spawn(move || {
            let _ = serve_with_runtime(home, listener, token, 100, Some(14), runtime);
        });

        let ts_now = unix_now_secs().to_string();

        // 1. R2-L5: unmapped channel C999999 ignored fail-closed.
        let unmapped = r#"{"type":"event_callback","event_id":"EvUnmap","event":{"type":"message","channel":"C999999","user":"U1","ts":"1700000500.0001","text":"hi"}}"#;
        let r_unmap = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                (
                    "X-Slack-Signature",
                    &compute_slack_signature(secret, &ts_now, unmapped.as_bytes()),
                ),
            ],
            unmapped,
        );
        assert!(r_unmap.contains("channel_not_allowed"), "got: {r_unmap}");

        // 2 & 3. R2-L6: app_mention + message with distinct event_ids and same (channel, ts) run once.
        let ev_mention = r#"{"type":"event_callback","event_id":"EvDualA","event":{"type":"app_mention","channel":"C101010","user":"U1","ts":"1700000600.0001","text":"<@UB> once"}}"#;
        let r_dual_a = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                (
                    "X-Slack-Signature",
                    &compute_slack_signature(secret, &ts_now, ev_mention.as_bytes()),
                ),
            ],
            ev_mention,
        );
        assert!(r_dual_a.contains(r#""accepted":true"#), "got: {r_dual_a}");

        let ev_msg = r#"{"type":"event_callback","event_id":"EvDualB","event":{"type":"message","channel":"C101010","user":"U1","ts":"1700000600.0001","text":"<@UB> once"}}"#;
        let r_dual_b = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                (
                    "X-Slack-Signature",
                    &compute_slack_signature(secret, &ts_now, ev_msg.as_bytes()),
                ),
            ],
            ev_msg,
        );
        assert!(r_dual_b.contains(r#""duplicate":true"#), "got: {r_dual_b}");

        // 4. R2-L7: unconfigured provider fails closed with 503.
        let ev_np = r#"{"type":"event_callback","event_id":"EvNoProv","event":{"type":"message","channel":"C202020","user":"U1","ts":"1700000700.0001","text":"hi"}}"#;
        let r_np = send_post_with_headers(
            addr,
            "/v1/channels/slack/events",
            &[
                ("X-Slack-Request-Timestamp", &ts_now),
                (
                    "X-Slack-Signature",
                    &compute_slack_signature(secret, &ts_now, ev_np.as_bytes()),
                ),
            ],
            ev_np,
        );
        assert!(r_np.starts_with("HTTP/1.1 503"), "got: {r_np}");
        assert!(r_np.contains("no_provider_configured"), "got: {r_np}");
        // Slack keeps that answer to itself, so the owner finds the reason in the audit log.
        let audit = audit_home.open_db().unwrap().list_audit_events(20).unwrap();
        let refused = audit
            .iter()
            .find(|e| e.action == "ingress_refused")
            .unwrap();
        assert_eq!(refused.detail["channel"], "ch-np", "{refused:?}");

        // 5..14. R2-L8: 10 consecutive full 300 KiB POSTs cleanly return 413 without TCP RST.
        let big_body = "x".repeat(300_000);
        for i in 0..10 {
            let mut s = TcpStream::connect(addr).unwrap();
            let hdr = format!(
                "POST /v1/channels/discord/interactions HTTP/1.1\r\nHost: localhost\r\nX-Signature-Timestamp: 1\r\nX-Signature-Ed25519: 00\r\nContent-Length: {}\r\n\r\n",
                big_body.len()
            );
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(big_body.as_bytes());
            let mut out = String::new();
            s.read_to_string(&mut out)
                .unwrap_or_else(|e| panic!("iter {i} read failed: {e}"));
            assert!(out.starts_with("HTTP/1.1 413"), "iter {i} got: {out}");
        }

        server.join().unwrap();
        assert_eq!(
            mock_slack.take_hits().len(),
            1,
            "dual dedupe must only deliver 1 Slack reply"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn slow_chunked_501_connections_release_slot_and_drain_deadline_never_starves_healthz() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-r3m1-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let server_start = Instant::now();
        let server = thread::spawn(move || {
            let _ = serve_with_runtime(
                home,
                listener,
                token,
                100,
                Some(MAX_CONNS + 3),
                RuntimeIngressConfig::default(),
            );
        });

        // Open MAX_CONNS (32) slow chunked 501 connections trickling 1 byte every 40ms.
        let mut slow_clients = Vec::with_capacity(MAX_CONNS);
        for _ in 0..MAX_CONNS {
            slow_clients.push(thread::spawn(move || {
                let mut s = TcpStream::connect(addr).unwrap();
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = s.write_all(
                    b"POST /v1/channels/slack/events HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n",
                );
                let _ = s.flush();
                let trickle_end = Instant::now() + Duration::from_secs(3);
                while Instant::now() < trickle_end {
                    if s.write_all(b"1").is_err() {
                        break;
                    }
                    let _ = s.flush();
                    thread::sleep(Duration::from_millis(40));
                }
                let mut resp = String::new();
                let _ = s.read_to_string(&mut resp);
                resp
            }));
        }

        // Wait briefly so all 32 have sent headers and received 501 (releasing slots before draining).
        thread::sleep(Duration::from_millis(200));
        for i in 0..3 {
            let hz = send_raw(addr, "GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n");
            assert!(
                hz.starts_with("HTTP/1.1 200 OK"),
                "healthz check {i} starved under 32 slow 501 clients: {hz}"
            );
        }

        server.join().unwrap();
        let total_elapsed = server_start.elapsed();
        assert!(
            total_elapsed < Duration::from_millis(2800),
            "501 drain deadline failed to bound slow connections: {total_elapsed:?}"
        );
        for c in slow_clients {
            let resp = c.join().unwrap();
            assert!(resp.starts_with("HTTP/1.1 501"), "unexpected: {resp}");
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn room_burst_eight_messages_serializes_in_order_and_worker_pool_survives_panic() {
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::compute_slack_signature;
        use jeo_bot_types::{AccessMode, HandoffStatus};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        // 1. Worker pool catches panics and executes subsequent jobs on the surviving thread.
        let survivor_ran = Arc::new(AtomicBool::new(false));
        {
            let pool = ChannelWorkerPool::new(1, 8);
            pool.try_submit(
                Some("room:panic".into()),
                Box::new(|| panic!("boom sk-ant-secret123456")),
            )
            .unwrap();
            let flag = Arc::clone(&survivor_ran);
            pool.try_submit(
                Some("room:panic".into()),
                Box::new(move || flag.store(true, Ordering::SeqCst)),
            )
            .unwrap();
        }
        assert!(
            survivor_ran.load(Ordering::SeqCst),
            "worker pool must survive a panicked job and keep draining the room queue"
        );

        // 2. Unit check: 8 jobs for one room run strictly FIFO with max overlap 1.
        let order = Arc::new(Mutex::new(Vec::new()));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_overlap = Arc::new(AtomicUsize::new(0));
        {
            let pool = ChannelWorkerPool::new(4, 16);
            for i in 0..8usize {
                let ord = Arc::clone(&order);
                let inf = Arc::clone(&in_flight);
                let max_o = Arc::clone(&max_overlap);
                pool.try_submit(
                    Some("room:r1".into()),
                    Box::new(move || {
                        let cur = inf.fetch_add(1, Ordering::SeqCst) + 1;
                        max_o.fetch_max(cur, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(10));
                        ord.lock().unwrap().push(i);
                        inf.fetch_sub(1, Ordering::SeqCst);
                    }),
                )
                .unwrap();
            }
        }
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(max_overlap.load(Ordering::SeqCst), 1);

        // 3. End-to-end HTTP: 8 concurrent signed Slack events on one room succeed 8/8 with 0 dead_mail.
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-r3m2-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.create_bot(CreateBotParams {
            name: "burstbot".into(),
            slug: Some("burstbot".into()),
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
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let room = orch
            .room_create("burst-room", &["burstbot".into()], 2, 12)
            .unwrap();
        let secret_env = "TEST_ORCH_R3M2_SLACK_SECRET";
        let token_env = "TEST_ORCH_R3M2_SLACK_TOKEN";
        let secret = "r3m2-slack-secret-0123456789";
        std::env::set_var(secret_env, secret);
        std::env::set_var(token_env, "xoxb-test-token-r3m2");
        orch.channel_add(AddChannelParams {
            name: "burst-slack".into(),
            kind: ChannelKind::Slack,
            bot_slug: "burstbot".into(),
            room_id: Some(room.id.clone()),
            webhook_env: None,
            token_env: Some(token_env.into()),
            signing_secret_env: Some(secret_env.into()),
            public_key_env: None,
            channel_id: Some("C888888".into()),
            allowed_channels: vec!["C888888".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let mock_slack = MockHttpServer::spawn(r#"{"ok":true,"ts":"1700000900.0001"}"#);
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let runtime = RuntimeIngressConfig {
            slack_api_base: Some(mock_slack.url.clone()),
            turn_delay_ms: Some(30),
            ..Default::default()
        };
        let home_srv = home.clone();
        let server = thread::spawn(move || {
            let _ = serve_with_runtime(home_srv, listener, token, 100, Some(8), runtime);
        });

        let ts_now = unix_now_secs().to_string();
        let mut clients = Vec::new();
        for i in 0..8 {
            let body = format!(
                r#"{{"type":"event_callback","event_id":"EvBurst{i}","event":{{"type":"message","channel":"C888888","user":"U1","ts":"170000080{i}.000100","text":"burst msg {i}"}}}}"#
            );
            let sig = compute_slack_signature(secret, &ts_now, body.as_bytes());
            let ts_c = ts_now.clone();
            clients.push(thread::spawn(move || {
                send_post_with_headers(
                    addr,
                    "/v1/channels/slack/events",
                    &[
                        ("X-Slack-Request-Timestamp", &ts_c),
                        ("X-Slack-Signature", &sig),
                    ],
                    &body,
                )
            }));
        }
        for c in clients {
            let resp = c.join().unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
            assert!(resp.contains(r#""accepted":true"#), "got: {resp}");
        }
        server.join().unwrap();
        assert_eq!(mock_slack.take_hits().len(), 8);
        let db = home.open_db().unwrap();
        let handoffs = db.room_handoffs(&room.id).unwrap();
        assert_eq!(handoffs.len(), 8);
        assert!(handoffs.iter().all(|h| h.status != HandoffStatus::DeadMail));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn discord_type5_flushes_before_immediate_failure_or_quiet_callback() {
        use ed25519_dalek::{Signer, SigningKey};
        use jeo_bot_bots::{AddChannelParams, CreateBotParams};
        use jeo_bot_policy::hex_encode;
        use jeo_bot_types::AccessMode;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-r3l4-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        for (slug, paused) in [("failbot", true), ("qbot", false)] {
            orch.create_bot(CreateBotParams {
                name: slug.into(),
                slug: Some(slug.into()),
                description: None,
                access_mode: AccessMode::Readonly,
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
            if paused {
                let mut b = home.load_bot(slug).unwrap();
                b.paused = true;
                home.save_bot(&b).unwrap();
            }
        }
        let sk = SigningKey::from_bytes(&[0x55u8; 32]);
        let pk_env = "TEST_ORCH_R3L4_DISCORD_PK";
        std::env::set_var(pk_env, hex_encode(sk.verifying_key().as_bytes()));
        orch.channel_add(AddChannelParams {
            name: "disc-fail".into(),
            kind: ChannelKind::Discord,
            bot_slug: "failbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: Some(pk_env.into()),
            channel_id: Some("300001".into()),
            allowed_channels: vec!["300001".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "disc-q".into(),
            kind: ChannelKind::Discord,
            bot_slug: "qbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: Some(pk_env.into()),
            channel_id: Some("300002".into()),
            allowed_channels: vec!["300002".into()],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let sign = |ts: &str, body: &str| {
            let mut msg = Vec::new();
            msg.extend_from_slice(ts.as_bytes());
            msg.extend_from_slice(body.as_bytes());
            hex_encode(&sk.sign(&msg).to_bytes())
        };
        let ts_now = unix_now_secs().to_string();
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("0123456789abcdef0123456789abcdef".into()),
            rate_limit_per_min: 100,
            allow_non_loopback: false,
            enable_ui: false,
        };

        // (a) Immediate failure on paused bot: type:5 flushes BEFORE PATCH failure notice.
        let trace_a = Arc::new(Mutex::new(Vec::new()));
        let mock_a = MockHttpServer::spawn_with_trace(r#"{"id":"1"}"#, Some(Arc::clone(&trace_a)));
        let (l_a, addr_a, tok_a) = bind_server(home.clone(), &cfg).unwrap();
        let rt_a = RuntimeIngressConfig {
            discord_api_base: Some(mock_a.url.clone()),
            trace_events: Some(Arc::clone(&trace_a)),
            ..Default::default()
        };
        let home_a = home.clone();
        let srv_a = thread::spawn(move || {
            let _ = serve_with_runtime(home_a, l_a, tok_a, 100, Some(1), rt_a);
        });
        let fail_req = r#"{"id":"r3l4-fail","application_id":"12345","token":"tok_fail","type":2,"channel_id":"300001","user":{"id":"u1"},"data":{"name":"ask"}}"#;
        let r_a = send_post_with_headers(
            addr_a,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &sign(&ts_now, fail_req)),
            ],
            fail_req,
        );
        srv_a.join().unwrap();
        assert!(r_a.contains(r#"{"type":5}"#));
        assert_eq!(
            *trace_a.lock().unwrap(),
            vec!["discord_type5_flushed", "http_callback:PATCH"]
        );
        let hits_a = mock_a.take_hits();
        assert_eq!(hits_a.len(), 1);
        assert!(hits_a[0]
            .body
            .contains("Unable to complete request for 'failbot'"));
        assert!(hits_a[0]
            .body
            .contains(r#""allowed_mentions":{"parse":[]}"#));

        // (b) NO_REPLY quiet turn: type:5 flushes BEFORE DELETE @original.
        let trace_b = Arc::new(Mutex::new(Vec::new()));
        let mock_b = MockHttpServer::spawn_with_trace(r#"{}"#, Some(Arc::clone(&trace_b)));
        let (l_b, addr_b, tok_b) = bind_server(home.clone(), &cfg).unwrap();
        let mut mock_replies = BTreeMap::new();
        mock_replies.insert("qbot".to_string(), "NO_REPLY".to_string());
        let rt_b = RuntimeIngressConfig {
            discord_api_base: Some(mock_b.url.clone()),
            mock_replies,
            trace_events: Some(Arc::clone(&trace_b)),
            ..Default::default()
        };
        let srv_b = thread::spawn(move || {
            let _ = serve_with_runtime(home, l_b, tok_b, 100, Some(1), rt_b);
        });
        let q_req = r#"{"id":"r3l4-quiet","application_id":"12345","token":"tok_q","type":2,"channel_id":"300002","user":{"id":"u1"},"data":{"name":"ask"}}"#;
        let r_b = send_post_with_headers(
            addr_b,
            "/v1/channels/discord/interactions",
            &[
                ("X-Signature-Timestamp", &ts_now),
                ("X-Signature-Ed25519", &sign(&ts_now, q_req)),
            ],
            q_req,
        );
        srv_b.join().unwrap();
        assert!(r_b.contains(r#"{"type":5}"#));
        assert_eq!(
            *trace_b.lock().unwrap(),
            vec!["discord_type5_flushed", "http_callback:DELETE"]
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn pass3_n2_m2_rpc_strict_param_types_and_tool_gate() {
        let base =
            std::env::temp_dir().join(format!("jeo-bot-rpc-n2m2-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "RpcSec".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Full,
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
        orch.save_jev_config(&jeo_bot_types::JevConfigFile {
            mode: jeo_bot_types::JevRuntimeMode::Advisory,
            ..Default::default()
        })
        .unwrap();
        let cfg = ServeConfig {
            host: "127.0.0.1".into(),
            port: 0,
            token: Some("RPCN2M2TOKEN0123456789ABCDEF012345".into()),
            ..Default::default()
        };
        let (listener, addr, token) = bind_server(home.clone(), &cfg).unwrap();
        let h_c = home.clone();
        let t_c = token.clone();
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(
                h_c,
                listener,
                t_c,
                50,
                Some(5),
                RuntimeIngressConfig::default(),
            );
        });
        let auth_hdr = format!("Bearer {token}");
        for bad_params in [
            r#"{"jsonrpc":"2.0","id":1,"method":"cua.evaluate","params":{"bot":"sec","action":"click","probe_failed":"true"}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"cua.evaluate","params":{"bot":"sec","action":"click","probe_failed":1}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"cua.evaluate","params":{"bot":"sec","action":"type","text":["rm -rf ~"]}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"cua.evaluate","params":{"bot":"sec","action":"click","owner_confirmed":"true"}}"#,
        ] {
            let resp =
                send_post_with_headers(addr, "/rpc", &[("Authorization", &auth_hdr)], bad_params);
            assert!(
                resp.starts_with("HTTP/1.1 400 "),
                "expected 400 for {bad_params}, got {resp}"
            );
        }
        let tg_body = r#"{"jsonrpc":"2.0","id":5,"method":"tool.gate","params":{"bot":"sec","tool":"shell","args_summary":"echo ok"}}"#;
        let tg_resp =
            send_post_with_headers(addr, "/rpc", &[("Authorization", &auth_hdr)], tg_body);
        assert!(tg_resp.starts_with("HTTP/1.1 200 "), "{tg_resp}");
        srv.join().unwrap();

        let ov = orch.evolve_overview(Some("sec")).unwrap();
        assert!(
            ov.jev
                .receipt_entries
                .iter()
                .any(|e| e.get("action").and_then(Value::as_str) == Some("gate-tool")),
            "expected gate-tool receipt recorded via /rpc tool.gate"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn pass4_n10_rpc_rejects_foreign_host_and_cross_site_sec_fetch() {
        let base = std::env::temp_dir().join(format!("jeo-bot-n10-{}", random_hex(6).unwrap()));
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let token = "n10-test-token-0123456789abcdef0123456789";
        let h_c = home.clone();
        let t_c = token.to_string();
        let srv = thread::spawn(move || {
            let _ = serve_with_runtime(
                h_c,
                listener,
                t_c,
                50,
                Some(5),
                RuntimeIngressConfig::default(),
            );
        });
        let auth = format!("Bearer {token}");
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"health","params":{}}"#;
        let send_host = |host: &str, sfs: Option<&str>| {
            let mut req = format!(
                "POST /rpc HTTP/1.1\r\nHost: {host}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            );
            if let Some(val) = sfs {
                req.push_str(&format!("Sec-Fetch-Site: {val}\r\n"));
            }
            req.push_str("\r\n");
            req.push_str(body);
            send_raw(addr, &req)
        };

        let bad_host = send_host("evil.example", None);
        assert!(bad_host.starts_with("HTTP/1.1 403 "), "{bad_host}");
        let spoof_host = send_host(&format!("127.0.0.1.evil.test:{}", addr.port()), None);
        assert!(spoof_host.starts_with("HTTP/1.1 403 "), "{spoof_host}");
        let wrong_port = send_host(
            &format!("127.0.0.1:{}", addr.port().saturating_add(1)),
            None,
        );
        assert!(wrong_port.starts_with("HTTP/1.1 403 "), "{wrong_port}");
        let cross_site = send_host(&format!("127.0.0.1:{}", addr.port()), Some("cross-site"));
        assert!(cross_site.starts_with("HTTP/1.1 403 "), "{cross_site}");
        let ok = send_host(&format!("127.0.0.1:{}", addr.port()), None);
        assert!(ok.starts_with("HTTP/1.1 200 "), "{ok}");

        srv.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ui_server_accept_latency_under_5ms_and_exits_on_shutdown() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-accept-lat-{}",
            random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.clone());
        home.init().unwrap();
        let cfg = UiServeConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            token: Some("tok_accept_latency_test_1234567890ab".to_string()),
            no_executor: true,
            dry_run: true,
            ..Default::default()
        };
        let (listener, addr, token, _) = bind_ui_server(home.clone(), &cfg).unwrap();
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_c = Arc::clone(&shutdown);
        let srv = thread::spawn(move || {
            let _ = serve_ui_with_listener(
                home,
                listener,
                addr,
                token,
                None,
                cfg.dry_run,
                None,
                cfg.rate_limit_per_min,
                None,
                shutdown_c,
            );
        });

        let req = format!(
            "GET /api/ui/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
            addr.port()
        );
        // Warm up once, then verify that a blocking accept serves loopback requests in < 5ms.
        // A server that sleeps between two looks at the listener is late for nearly every
        // request: with a sleep of 20 ms, 0 or 1 of 100 were fast. Load on the machine makes
        // only some of them late: 98 or more of 100 were fast with 96 busy loops. An average
        // or a median would measure that load as well, so this counts the fast ones.
        let _ = send_raw(addr, &req);
        let mut samples = Vec::new();
        let mut fast = 0;
        while fast < 10 && samples.len() < 100 {
            let start = Instant::now();
            let resp = send_raw(addr, &req);
            samples.push(start.elapsed());
            assert!(resp.starts_with("HTTP/1.1 401 "), "{resp}");
            fast += usize::from(samples[samples.len() - 1] < Duration::from_millis(5));
        }
        assert!(
            fast >= 10,
            "only {fast} of 100 requests were answered in < 5ms: {samples:?}"
        );

        // Far less than the 10 s a request may take, and enough for a busy machine.
        let shutdown_start = Instant::now();
        shutdown.store(true, Ordering::SeqCst);
        srv.join().unwrap();
        assert!(
            shutdown_start.elapsed() < Duration::from_secs(3),
            "server took {:?} to exit after shutdown",
            shutdown_start.elapsed()
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn truncated_declared_content_length_does_not_preallocate_full_cap() {
        let mut zero_reader = std::io::Cursor::new(b"ignored");
        let empty = read_exact_body_with_deadline(
            &mut zero_reader,
            0,
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.capacity(), 0);

        let mut truncated = std::io::Cursor::new(b"hello");
        let err = read_exact_body_with_deadline(
            &mut truncated,
            MAX_BODY_BYTES,
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);

        let payload: Vec<u8> = (0..20_000usize).map(|i| (i % 251) as u8).collect();
        let mut full = std::io::Cursor::new(payload.clone());
        let read = read_exact_body_with_deadline(
            &mut full,
            payload.len(),
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(read, payload);

        let mut expired = std::io::Cursor::new(b"abc");
        let timeout_err = read_exact_body_with_deadline(
            &mut expired,
            3,
            Instant::now() - Duration::from_millis(1),
        )
        .unwrap_err();
        assert_eq!(timeout_err.kind(), ErrorKind::TimedOut);
    }

    #[test]
    fn room_pool_key_serializes_webhook_and_ui_posts_fifo() {
        use std::sync::atomic::AtomicUsize;
        let order = Arc::new(Mutex::new(Vec::new()));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_overlap = Arc::new(AtomicUsize::new(0));
        {
            let pool = ChannelWorkerPool::new(4, 16);
            let webhook_key = room_pool_key("room-shared");
            let ui_key = room_pool_key("room-shared");
            assert_eq!(webhook_key, "room:room-shared");
            assert_eq!(webhook_key, ui_key);
            for (idx, key) in [
                (0, webhook_key.clone()),
                (1, ui_key.clone()),
                (2, webhook_key),
                (3, ui_key),
            ] {
                let ord = Arc::clone(&order);
                let inf = Arc::clone(&in_flight);
                let max_o = Arc::clone(&max_overlap);
                pool.try_submit(
                    Some(key),
                    Box::new(move || {
                        let cur = inf.fetch_add(1, Ordering::SeqCst) + 1;
                        max_o.fetch_max(cur, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(15));
                        ord.lock().unwrap().push(idx);
                        inf.fetch_sub(1, Ordering::SeqCst);
                    }),
                )
                .unwrap();
            }
        }
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3]);
        assert_eq!(max_overlap.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_cancelled_answer_has_the_rest_of_the_stop_time_to_be_written_down() {
        let short = Duration::from_millis(500);
        let left = Duration::from_millis(2800);
        assert_eq!(time_to_write_down(true, left), left);
        assert_eq!(time_to_write_down(true, Duration::ZERO), short);
        assert_eq!(time_to_write_down(false, left), short);
    }

    #[test]
    fn shutdown_watcher_retries_wake_until_accept_exits() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = Arc::new(AtomicBool::new(true));
        let watcher_stop = Arc::new(AtomicBool::new(false));
        let watcher =
            spawn_shutdown_watcher(addr, Arc::clone(&shutdown), Arc::clone(&watcher_stop));

        // Delay accepting briefly, then require at least 2 distinct wake connections
        // before signalling watcher_stop=true (proving watcher never exits after 1 attempt).
        thread::sleep(Duration::from_millis(80));
        let mut accepted = 0usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        while accepted < 2 && Instant::now() < deadline {
            if let Ok((_s, _)) = listener.accept() {
                accepted += 1;
            }
        }
        assert!(
            accepted >= 2,
            "expected shutdown watcher to retry wake connection >= 2 times, got {accepted}"
        );
        watcher_stop.store(true, Ordering::Relaxed);
        watcher.join().unwrap();
    }
}
