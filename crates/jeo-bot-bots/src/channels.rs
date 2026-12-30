//! Discord & Slack outbound delivery, local polling bridge (`channel listen`),
//! and shared dispatch helpers for signed HTTP ingress and scheduled rules.

use crate::slack_threads::SlackThreads;
use crate::{AskOptions, BotOrchestrator, BotsError};
use jeo_bot_ai::{agent_has_toolless_chat, AiError, AiRouter};
use jeo_bot_policy::{
    clean_written_text, discord_message_payload, is_quiet_reply, is_valid_channel_poll_interval,
    next_channel_poll_backoff_secs, prepare_outbound_chunks, redact_secrets, slack_message_payload,
    validate_channel_id, validate_channel_name, validate_cursor_or_ts, validate_discord_api_url,
    validate_discord_application_id, validate_discord_interaction_token,
    validate_discord_webhook_url, validate_env_var_name, validate_slack_api_url,
    validate_slack_webhook_url, CHANNEL_POLL_MAX_BACKOFF_SECS, CHANNEL_POLL_MAX_INTERVAL_SECS,
    CHANNEL_POLL_MIN_INTERVAL_SECS,
};
#[cfg(any(test, feature = "test-loopback"))]
use jeo_bot_policy::{is_exact_loopback_host, parse_http_url_host};
use jeo_bot_store::{now_iso, now_ms, StoreError, CHANNEL_EVENTS_MAX_PER_CHANNEL};
use jeo_bot_types::{
    http_call, AgentRole, ChannelConfig, ChannelEnvStatus, ChannelKind, ChannelListenReport,
    ChannelSendResult, ChannelSummary, CliAgentKind, HandoffStatus, RequestOrigin,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod owner_notice;
pub use owner_notice::ChannelProblem;

pub const DISCORD_API_BASE: &str = "https://discord.com/api/v10";
pub const SLACK_API_BASE: &str = "https://slack.com/api";
const MAX_RATE_RETRIES: usize = 3;
const MAX_RETRY_WAIT_SECS: u64 = 5;
const MAX_POLL_RETRY_WAIT_SECS: u64 = 60;
const MAX_SLACK_HISTORY_PAGES: usize = 10;
const MAX_SLACK_BACKFILL_PAGES: usize = 100;
const MAX_SLACK_REPLIES_PAGES: usize = 5;
const SLACK_HISTORY_PAGE_LIMIT: usize = 200;
const CHANNEL_LEASE_RENEW_INTERVAL: Duration = Duration::from_secs(15);
const MAX_POLL_MESSAGE_RETRIES: u32 = 3;
const MAX_DEAD_LETTER_PAYLOAD_BYTES: usize = 16 * 1024;
const TRANSIENT_BACKOFF_MS: [u64; 3] = [500, 1000, 2000];
const MAX_SLACK_CURSOR_LEN: usize = 1024;

struct BoundedSeenSet {
    set: BTreeSet<String>,
    order: VecDeque<String>,
    cap: usize,
}

impl BoundedSeenSet {
    fn new(cap: usize) -> Self {
        Self {
            set: BTreeSet::new(),
            order: VecDeque::new(),
            cap,
        }
    }

    fn contains(&self, key: &str) -> bool {
        self.set.contains(key)
    }

    fn insert(&mut self, key: String) {
        if self.cap == 0 || !self.set.insert(key.clone()) {
            return;
        }
        self.order.push_back(key);
        while self.order.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
    }
}

fn sleep_with_stop(duration: Duration, stop: &AtomicBool) -> bool {
    let mut remaining = duration;
    while !remaining.is_zero() {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let slice = remaining.min(Duration::from_millis(250));
        std::thread::sleep(slice);
        remaining = remaining.saturating_sub(slice);
    }
    !stop.load(Ordering::Relaxed)
}

fn sleep_with_stop_and_renew<R>(
    duration: Duration,
    stop: &AtomicBool,
    mut renew: R,
) -> Result<bool, BotsError>
where
    R: FnMut() -> Result<(), BotsError>,
{
    let mut remaining = duration;
    let mut since_renew = Duration::ZERO;
    while !remaining.is_zero() {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let slice = remaining.min(Duration::from_millis(250));
        std::thread::sleep(slice);
        remaining = remaining.saturating_sub(slice);
        since_renew = since_renew.saturating_add(slice);
        if since_renew >= CHANNEL_LEASE_RENEW_INTERVAL && !remaining.is_zero() {
            renew()?;
            since_renew = Duration::ZERO;
        }
    }
    Ok(!stop.load(Ordering::Relaxed))
}

fn ensure_channel_lease(
    db: &jeo_bot_store::StateDb,
    lease_key: &str,
    channel_name: &str,
    ttl_ms: i64,
) -> Result<(), BotsError> {
    if db.renew_lease(lease_key, ttl_ms)? {
        return Ok(());
    }
    if db.try_acquire_lease(lease_key, ttl_ms)? {
        return Ok(());
    }
    Err(BotsError::Store(StoreError::Conflict(format!(
        "channel listener '{channel_name}' lost lease"
    ))))
}

fn channel_lease_ttl_ms(interval_secs: u64) -> i64 {
    let secs = CHANNEL_POLL_MAX_BACKOFF_SECS
        .saturating_add(120)
        .max(interval_secs.saturating_mul(3))
        .max(60);
    secs.saturating_mul(1000) as i64
}

fn backoff_delay_with_jitter(retry_idx: usize) -> Duration {
    let base_ms = TRANSIENT_BACKOFF_MS
        .get(retry_idx)
        .copied()
        .unwrap_or(*TRANSIENT_BACKOFF_MS.last().unwrap_or(&2000));
    let jitter_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::from(d.subsec_nanos() % 101))
        .unwrap_or(0);
    Duration::from_millis(base_ms.saturating_add(jitter_ms))
}

fn is_retryable_status(code: u16) -> bool {
    matches!(code, 500 | 502 | 503 | 504)
}

fn is_pre_send_transport_err(err: &ureq::Transport) -> bool {
    matches!(
        err.kind(),
        ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed
    )
}

fn is_transient_transport_err(err: &ureq::Transport) -> bool {
    matches!(
        err.kind(),
        ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed | ureq::ErrorKind::Io
    )
}

fn parse_http_status_from_channel_err(msg: &str) -> Option<u16> {
    let rest = msg.strip_prefix("HTTP ")?;
    let (code_s, _) = rest.split_once(':')?;
    code_s.trim().parse::<u16>().ok()
}

/// Returns `true` only for permanent / message-specific errors that should count
/// toward the per-message poison-pill cap (`MAX_POLL_MESSAGE_RETRIES`).
/// Transient outages (`Io`, `Timeout`, `Dns`, `ConnectionFailed`, HTTP `429`/`5xx`,
/// `SQLITE_BUSY`) and listener stop signals always return `false`.
fn is_permanent_poll_error(err: &BotsError, stop: &AtomicBool) -> bool {
    !stop.load(Ordering::Relaxed) && is_permanent_error(err)
}

/// Whether asking again would fail the same way.
pub(crate) fn is_permanent_error(err: &BotsError) -> bool {
    match err {
        BotsError::RoomHandoff { permanent, .. } => *permanent,
        BotsError::BotPaused(_) | BotsError::InvalidArg(_) | BotsError::ChannelPolicy(_) => true,
        BotsError::Store(StoreError::InvalidArg(_) | StoreError::BotNotFound(_)) => true,
        BotsError::Store(_) | BotsError::Io(_) => false,
        BotsError::Ai(ai_err) => match ai_err {
            AiError::HttpStatus { status, .. } => {
                (400..=499).contains(status) && !matches!(status, 408 | 429)
            }
            AiError::Cli {
                retryable: false, ..
            }
            | AiError::BadResponse { .. }
            | AiError::Cancelled { .. }
            | AiError::ToollessChatRequired { .. } => true,
            AiError::Timeout { .. }
            | AiError::Http { .. }
            | AiError::Cli {
                retryable: true, ..
            }
            | AiError::NotAuthenticated { .. }
            | AiError::NotInstalled { .. }
            | AiError::MissingApiKey(..)
            | AiError::NoProviderConfigured(..)
            | AiError::NotRouted(_)
            | AiError::Router(_) => false,
        },
        BotsError::Channel(msg) => {
            let lower = msg.to_ascii_lowercase();
            if lower.contains("channel listener stopped") {
                return false;
            }
            if lower.contains("is paused") {
                return true;
            }
            if let Some(code) = parse_http_status_from_channel_err(msg) {
                return (400..=499).contains(&code) && !matches!(code, 408 | 429);
            }
            if lower.contains("sqlite_busy")
                || lower.contains("database is locked")
                || lower.contains("timed out")
                || lower.contains("timeout")
                || lower.contains("connection")
                || lower.contains("dns")
                || lower.contains("broken pipe")
                || lower.contains("reset by peer")
                || lower.contains("temporarily unavailable")
                || lower.contains("ratelimited")
                || lower.contains("rate limit")
                || lower.contains("service_unavailable")
                || lower.contains("internal_error")
                || lower.contains("fatal_error")
                || lower.contains("io error")
                || lower.contains("eof")
            {
                return false;
            }
            lower.contains("invalid json")
                || lower.contains("malformed")
                || lower.contains("invalid_blocks")
                || lower.contains("msg_too_long")
                || lower.contains("message_limit_exceeded")
                || lower.contains("cannot_reply_to_message")
                || lower.contains("thread_not_found")
                || lower.contains("invalid_arguments")
                || lower.contains("channel_not_found")
                || lower.contains("not_in_channel")
                || lower.contains("cant_update_message")
        }
        _ => false,
    }
}

fn url_encode_query_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn validate_slack_pagination_cursor(cursor: &str) -> Result<(), BotsError> {
    if cursor.is_empty()
        || cursor.len() > MAX_SLACK_CURSOR_LEN
        || !cursor.bytes().all(|b| (0x21..=0x7E).contains(&b))
    {
        return Err(BotsError::Channel(
            "slack returned invalid pagination cursor".to_string(),
        ));
    }
    Ok(())
}

struct OwnedLeaseGuard {
    db: jeo_bot_store::StateDb,
    key: String,
}

impl Drop for OwnedLeaseGuard {
    fn drop(&mut self) {
        let _ = self.db.release_lease(&self.key);
    }
}

#[derive(Debug, Clone)]
pub struct AddChannelParams {
    pub name: String,
    pub kind: ChannelKind,
    pub bot_slug: String,
    pub room_id: Option<String>,
    pub webhook_env: Option<String>,
    pub token_env: Option<String>,
    pub signing_secret_env: Option<String>,
    pub public_key_env: Option<String>,
    pub channel_id: Option<String>,
    pub allowed_channels: Vec<String>,
    pub allowed_users: Vec<String>,
    pub require_mention: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateChannelParams {
    pub bot_slug: Option<String>,
    pub room_id: Option<Option<String>>,
    pub webhook_env: Option<Option<String>>,
    pub token_env: Option<Option<String>>,
    pub signing_secret_env: Option<Option<String>>,
    pub public_key_env: Option<Option<String>>,
    pub channel_id: Option<Option<String>>,
    pub allowed_channels: Option<Vec<String>>,
    pub allowed_users: Option<Vec<String>>,
    pub require_mention: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct ChannelListenOptions {
    pub once: bool,
    pub interval_secs: u64,
    pub max_polls: Option<usize>,
    pub dry_run: bool,
    pub ask_opts: AskOptions,
}

impl Default for ChannelListenOptions {
    fn default() -> Self {
        Self {
            once: false,
            interval_secs: CHANNEL_POLL_MIN_INTERVAL_SECS,
            max_polls: None,
            dry_run: false,
            ask_opts: AskOptions::default(),
        }
    }
}

#[derive(Clone)]
pub struct ChannelTransport {
    discord_api_base: String,
    slack_api_base: String,
    #[cfg(any(test, feature = "test-loopback"))]
    allow_test_loopback: bool,
    agent: ureq::Agent,
}

impl ChannelTransport {
    pub(crate) fn production() -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(15))
            .redirects(0)
            .build();
        Self {
            discord_api_base: DISCORD_API_BASE.to_string(),
            slack_api_base: SLACK_API_BASE.to_string(),
            #[cfg(any(test, feature = "test-loopback"))]
            allow_test_loopback: false,
            agent,
        }
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn for_test(discord_api_base: String, slack_api_base: String) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(15))
            .max_idle_connections(0)
            .redirects(0)
            .build();
        Self {
            discord_api_base,
            slack_api_base,
            allow_test_loopback: true,
            agent,
        }
    }

    fn verify_webhook_url(&self, kind: ChannelKind, url: &str) -> Result<(), BotsError> {
        #[cfg(any(test, feature = "test-loopback"))]
        if self.allow_test_loopback {
            if let Some((scheme, host, _)) = parse_http_url_host(url) {
                if scheme == "http" && is_exact_loopback_host(&host) {
                    return Ok(());
                }
            }
            return Err(BotsError::Channel(
                "test loopback transport only permits http://127.0.0.1/localhost/::1".to_string(),
            ));
        }
        match kind {
            ChannelKind::Discord => validate_discord_webhook_url(url)?,
            ChannelKind::Slack => validate_slack_webhook_url(url)?,
        }
        Ok(())
    }

    fn verify_api_url(&self, kind: ChannelKind, url: &str) -> Result<(), BotsError> {
        #[cfg(any(test, feature = "test-loopback"))]
        if self.allow_test_loopback {
            if let Some((scheme, host, _)) = parse_http_url_host(url) {
                if scheme == "http" && is_exact_loopback_host(&host) {
                    return Ok(());
                }
            }
            return Err(BotsError::Channel(
                "test loopback transport only permits http://127.0.0.1/localhost/::1".to_string(),
            ));
        }
        match kind {
            ChannelKind::Discord => validate_discord_api_url(url)?,
            ChannelKind::Slack => validate_slack_api_url(url)?,
        }
        Ok(())
    }

    fn post_json_with_retry(
        &self,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        payload: &Value,
    ) -> Result<String, BotsError> {
        let never_stop = AtomicBool::new(false);
        self.send_json_with_retry_stop(
            "POST",
            url,
            auth_header,
            secret_to_scrub,
            payload,
            &never_stop,
            MAX_RETRY_WAIT_SECS,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn post_json_with_retry_stop(
        &self,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        payload: &Value,
        stop: &AtomicBool,
        max_retry_wait_secs: u64,
    ) -> Result<String, BotsError> {
        self.send_json_with_retry_stop(
            "POST",
            url,
            auth_header,
            secret_to_scrub,
            payload,
            stop,
            max_retry_wait_secs,
        )
    }

    fn patch_json_with_retry(
        &self,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        payload: &Value,
    ) -> Result<String, BotsError> {
        let never_stop = AtomicBool::new(false);
        self.send_json_with_retry_stop(
            "PATCH",
            url,
            auth_header,
            secret_to_scrub,
            payload,
            &never_stop,
            MAX_RETRY_WAIT_SECS,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn send_json_with_retry_stop(
        &self,
        method: &str,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        payload: &Value,
        stop: &AtomicBool,
        max_retry_wait_secs: u64,
    ) -> Result<String, BotsError> {
        let is_post = method.eq_ignore_ascii_case("POST");
        let mut attempts = 0usize;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(BotsError::Channel("channel listener stopped".to_string()));
            }
            let mut req = self
                .agent
                .request(method, url)
                .set("content-type", "application/json");
            if let Some(auth) = auth_header {
                req = req.set("authorization", auth);
            }
            match http_call(|| req.send_json(payload.clone())) {
                Ok(resp) => {
                    return resp.into_string().map_err(|e| {
                        BotsError::Channel(scrub_err(&e.to_string(), secret_to_scrub))
                    });
                }
                Err(ureq::Error::Status(429, resp)) if attempts < MAX_RATE_RETRIES => {
                    attempts += 1;
                    let header_wait = resp.header("retry-after").map(str::to_string);
                    let reset_wait = resp.header("x-ratelimit-reset-after").map(str::to_string);
                    let body = resp.into_string().unwrap_or_default();
                    let wait = parse_retry_after_secs(
                        header_wait.as_deref(),
                        reset_wait.as_deref(),
                        &body,
                        max_retry_wait_secs,
                    );
                    if wait > 0 && !sleep_with_stop(Duration::from_secs(wait), stop) {
                        return Err(BotsError::Channel("channel listener stopped".to_string()));
                    }
                }
                Err(ureq::Error::Status(code, resp))
                    if !is_post && is_retryable_status(code) && attempts < MAX_RATE_RETRIES =>
                {
                    let _ = resp.into_string();
                    let delay = backoff_delay_with_jitter(attempts);
                    attempts += 1;
                    if !sleep_with_stop(delay, stop) {
                        return Err(BotsError::Channel("channel listener stopped".to_string()));
                    }
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    return Err(BotsError::Channel(scrub_err(
                        &format!("HTTP {code}: {body}"),
                        secret_to_scrub,
                    )));
                }
                Err(ureq::Error::Transport(tr))
                    if attempts < MAX_RATE_RETRIES
                        && if is_post {
                            is_pre_send_transport_err(&tr)
                        } else {
                            is_transient_transport_err(&tr)
                        } =>
                {
                    let delay = backoff_delay_with_jitter(attempts);
                    attempts += 1;
                    if !sleep_with_stop(delay, stop) {
                        return Err(BotsError::Channel("channel listener stopped".to_string()));
                    }
                }
                Err(e) => {
                    return Err(BotsError::Channel(scrub_err(
                        &e.to_string(),
                        secret_to_scrub,
                    )));
                }
            }
        }
    }

    fn delete_with_retry(
        &self,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
    ) -> Result<String, BotsError> {
        let never_stop = AtomicBool::new(false);
        let mut attempts = 0usize;
        loop {
            let mut req = self.agent.delete(url);
            if let Some(auth) = auth_header {
                req = req.set("authorization", auth);
            }
            match http_call(|| req.call()) {
                Ok(resp) => {
                    return resp.into_string().map_err(|e| {
                        BotsError::Channel(scrub_err(&e.to_string(), secret_to_scrub))
                    });
                }
                Err(ureq::Error::Status(429, resp)) if attempts < MAX_RATE_RETRIES => {
                    attempts += 1;
                    let header_wait = resp.header("retry-after").map(str::to_string);
                    let reset_wait = resp.header("x-ratelimit-reset-after").map(str::to_string);
                    let body = resp.into_string().unwrap_or_default();
                    let wait = parse_retry_after_secs(
                        header_wait.as_deref(),
                        reset_wait.as_deref(),
                        &body,
                        MAX_RETRY_WAIT_SECS,
                    );
                    if wait > 0 && !sleep_with_stop(Duration::from_secs(wait), &never_stop) {
                        return Err(BotsError::Channel("channel listener stopped".to_string()));
                    }
                }
                Err(ureq::Error::Status(code, resp))
                    if is_retryable_status(code) && attempts < MAX_RATE_RETRIES =>
                {
                    let _ = resp.into_string();
                    let delay = backoff_delay_with_jitter(attempts);
                    attempts += 1;
                    let _ = sleep_with_stop(delay, &never_stop);
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    return Err(BotsError::Channel(scrub_err(
                        &format!("HTTP {code}: {body}"),
                        secret_to_scrub,
                    )));
                }
                Err(ureq::Error::Transport(tr))
                    if is_transient_transport_err(&tr) && attempts < MAX_RATE_RETRIES =>
                {
                    let delay = backoff_delay_with_jitter(attempts);
                    attempts += 1;
                    let _ = sleep_with_stop(delay, &never_stop);
                }
                Err(e) => {
                    return Err(BotsError::Channel(scrub_err(
                        &e.to_string(),
                        secret_to_scrub,
                    )));
                }
            }
        }
    }

    fn get_with_retry_stop(
        &self,
        url: &str,
        auth_header: &str,
        secret_to_scrub: &str,
        stop: &AtomicBool,
        max_retry_wait_secs: u64,
    ) -> Result<String, BotsError> {
        let mut attempts = 0usize;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(BotsError::Channel("channel listener stopped".to_string()));
            }
            match http_call(|| self.agent.get(url).set("authorization", auth_header).call()) {
                Ok(resp) => {
                    return resp.into_string().map_err(|e| {
                        BotsError::Channel(scrub_err(&e.to_string(), Some(secret_to_scrub)))
                    });
                }
                Err(ureq::Error::Status(429, resp)) if attempts < MAX_RATE_RETRIES => {
                    attempts += 1;
                    let header_wait = resp.header("retry-after").map(str::to_string);
                    let reset_wait = resp.header("x-ratelimit-reset-after").map(str::to_string);
                    let body = resp.into_string().unwrap_or_default();
                    let wait = parse_retry_after_secs(
                        header_wait.as_deref(),
                        reset_wait.as_deref(),
                        &body,
                        max_retry_wait_secs,
                    );
                    if wait > 0 && !sleep_with_stop(Duration::from_secs(wait), stop) {
                        return Err(BotsError::Channel("channel listener stopped".to_string()));
                    }
                }
                Err(ureq::Error::Status(code, resp))
                    if is_retryable_status(code) && attempts < MAX_RATE_RETRIES =>
                {
                    let _ = resp.into_string();
                    let delay = backoff_delay_with_jitter(attempts);
                    attempts += 1;
                    if !sleep_with_stop(delay, stop) {
                        return Err(BotsError::Channel("channel listener stopped".to_string()));
                    }
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    return Err(BotsError::Channel(scrub_err(
                        &format!("HTTP {code}: {body}"),
                        Some(secret_to_scrub),
                    )));
                }
                Err(ureq::Error::Transport(tr))
                    if is_transient_transport_err(&tr) && attempts < MAX_RATE_RETRIES =>
                {
                    let delay = backoff_delay_with_jitter(attempts);
                    attempts += 1;
                    if !sleep_with_stop(delay, stop) {
                        return Err(BotsError::Channel("channel listener stopped".to_string()));
                    }
                }
                Err(e) => {
                    return Err(BotsError::Channel(scrub_err(
                        &e.to_string(),
                        Some(secret_to_scrub),
                    )));
                }
            }
        }
    }
}

fn parse_retry_after_secs(
    retry_after: Option<&str>,
    reset_after: Option<&str>,
    body: &str,
    max_wait_secs: u64,
) -> u64 {
    for raw in [retry_after, reset_after].into_iter().flatten() {
        if let Ok(secs) = raw.trim().parse::<f64>() {
            if secs.is_finite() && secs >= 0.0 {
                return (secs.ceil() as u64).min(max_wait_secs);
            }
        }
    }
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        if let Some(secs) = val.get("retry_after").and_then(Value::as_f64) {
            if secs.is_finite() && secs >= 0.0 {
                return (secs.ceil() as u64).min(max_wait_secs);
            }
        }
    }
    1
}

fn scrub_err(msg: &str, secret: Option<&str>) -> String {
    let scrubbed = match secret {
        Some(s) if !s.is_empty() => msg.replace(s, "[REDACTED]"),
        _ => msg.to_string(),
    };
    let truncated: String = redact_secrets(&scrubbed).text.chars().take(400).collect();
    truncated
}

fn env_is_set(name: &Option<String>) -> Option<bool> {
    name.as_deref()
        .map(|k| std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty()))
}

pub fn channel_env_status(cfg: &ChannelConfig) -> ChannelEnvStatus {
    ChannelEnvStatus {
        webhook_env_set: env_is_set(&cfg.webhook_env),
        token_env_set: env_is_set(&cfg.token_env),
        signing_secret_env_set: env_is_set(&cfg.signing_secret_env),
        public_key_env_set: env_is_set(&cfg.public_key_env),
    }
}

fn resolve_required_env(field: &str, env_name: &str) -> Result<String, BotsError> {
    validate_env_var_name(field, env_name)?;
    std::env::var(env_name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            BotsError::Channel(format!(
                "environment variable '{env_name}' (for {field}) is not set or empty"
            ))
        })
}

fn normalize_allowlist(values: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for v in values {
        let trimmed = v.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn is_sensitive_json_key(key: &str) -> bool {
    let lk = key.to_ascii_lowercase();
    lk.contains("api_key")
        || lk.contains("apikey")
        || lk.split(['_', '-', '.']).any(|w| {
            matches!(
                w,
                "token"
                    | "secret"
                    | "password"
                    | "passwd"
                    | "pwd"
                    | "credential"
                    | "credentials"
                    | "authorization"
                    | "cookie"
                    | "cookies"
                    | "bearer"
            )
        })
}

fn redact_json_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_secrets(s).text),
        Value::Array(items) => Value::Array(items.iter().map(redact_json_value).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map {
                let ck = redact_secrets(k).text;
                if is_sensitive_json_key(k) {
                    out.insert(ck, Value::String("[REDACTED]".to_string()));
                } else {
                    out.insert(ck, redact_json_value(val));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub(crate) fn parse_slack_ts_key(ts: &str) -> (u64, u64) {
    if let Some((s, f)) = ts.split_once('.') {
        (s.parse().unwrap_or(0), f.parse().unwrap_or(0))
    } else {
        (ts.parse().unwrap_or(0), 0)
    }
}

fn text_has_mention(text: &str, bot_slug: &str, has_structured_mention: bool) -> bool {
    if has_structured_mention {
        return true;
    }
    if text.contains("<@") {
        return true;
    }
    let needle = format!("@{}", bot_slug.to_ascii_lowercase());
    text.to_ascii_lowercase().contains(&needle)
}

/// Dispatch an inbound channel prompt to either the configured room or bot.
///
/// The prompt is treated as written by a stranger, whatever `ask_opts.origin` says.
pub fn dispatch_channel_prompt(
    orch: &BotOrchestrator,
    channel: &ChannelConfig,
    sender: &str,
    prompt: &str,
    ask_opts: &AskOptions,
) -> Result<String, BotsError> {
    dispatch_prompt(
        orch,
        channel,
        sender,
        prompt,
        ask_opts,
        RequestOrigin::Channel,
        None,
    )
}

/// `dispatch_channel_prompt` for a message that is delivered again after a failure.
/// `event_key` names the message, so that a room gets it only once.
fn dispatch_channel_event(
    orch: &BotOrchestrator,
    channel: &ChannelConfig,
    sender: &str,
    prompt: &str,
    ask_opts: &AskOptions,
    event_key: &str,
) -> Result<String, BotsError> {
    dispatch_prompt(
        orch,
        channel,
        sender,
        prompt,
        ask_opts,
        RequestOrigin::Channel,
        Some(event_key),
    )
}

/// Send a prompt that the owner typed in the Web UI through a channel's room or bot.
pub fn dispatch_owner_channel_prompt(
    orch: &BotOrchestrator,
    channel: &ChannelConfig,
    sender: &str,
    prompt: &str,
    ask_opts: &AskOptions,
) -> Result<String, BotsError> {
    dispatch_prompt(
        orch,
        channel,
        sender,
        prompt,
        ask_opts,
        RequestOrigin::OwnerWebUi,
        None,
    )
}

fn dispatch_prompt(
    orch: &BotOrchestrator,
    channel: &ChannelConfig,
    sender: &str,
    prompt: &str,
    ask_opts: &AskOptions,
    origin: RequestOrigin,
    event_key: Option<&str>,
) -> Result<String, BotsError> {
    let _turn_guard = orch.enter_interactive_turn_guard();
    let prompt = &clean_written_text(prompt);
    // H2-R: Remote channel messages (Discord/Slack) must never bypass HITL confirmation
    // on write-capable coding bots.
    let mut remote_opts = ask_opts.clone();
    remote_opts.http_origin = true;
    remote_opts.origin = origin;
    remote_opts.confirm_owner = false;
    if let Some(ref room_id) = channel.room_id {
        let needle = format!("@{}", channel.bot_slug.to_ascii_lowercase());
        let routed_prompt = if prompt.to_ascii_lowercase().contains(&needle) {
            prompt.to_string()
        } else {
            format!("@{} {prompt}", channel.bot_slug)
        };
        let out = orch.room_post_event(room_id, sender, &routed_prompt, &remote_opts, event_key)?;
        let primary_failed = out
            .handoffs
            .iter()
            .find(|h| h.to_bot == channel.bot_slug && h.status == HandoffStatus::DeadMail);
        // Propagate dead-mail handoff failures rather than disguising them as quiet replies.
        if out.bot_messages.is_empty() {
            if let Some(failed) = primary_failed.or_else(|| {
                out.handoffs
                    .iter()
                    .find(|h| h.status == HandoffStatus::DeadMail)
            }) {
                return Err(BotsError::RoomHandoff {
                    bot: failed.to_bot.clone(),
                    message: failed
                        .error
                        .clone()
                        .unwrap_or_else(|| "room_handoff_failed".to_string()),
                    permanent: out
                        .failures
                        .iter()
                        .find(|f| f.to_bot == failed.to_bot)
                        .is_none_or(|f| f.permanent),
                });
            }
        }
        // Other bots did answer: deliver that, and say who is missing.
        let mut lines: Vec<String> = out
            .bot_messages
            .iter()
            .map(|m| format!("[{}] {}", m.sender, m.text))
            .collect();
        if let Some(failed) = primary_failed {
            lines.push(format!(
                "[{}] (could not answer this message)",
                failed.to_bot
            ));
        }
        Ok(lines.join("\n"))
    } else {
        let resp = orch.ask(&channel.bot_slug, prompt, &remote_opts)?;
        Ok(resp.text)
    }
}

pub fn has_any_provider_env() -> bool {
    AiRouter::has_any_provider_env()
}

pub(crate) fn dispatch_pinned_webhook_url(
    url: &str,
    content: &str,
    kind_hint: Option<ChannelKind>,
) -> Result<ChannelSendResult, BotsError> {
    let kind = match kind_hint {
        Some(k) => k,
        None => {
            if validate_discord_webhook_url(url).is_ok() {
                ChannelKind::Discord
            } else if validate_slack_webhook_url(url).is_ok() {
                ChannelKind::Slack
            } else {
                return Err(BotsError::Webhook(
                    "webhook URL must be pinned to https://discord.com/api/webhooks/..., https://discordapp.com/api/webhooks/..., or https://hooks.slack.com/services/..."
                        .to_string(),
                ));
            }
        }
    };
    let transport = ChannelTransport::production();
    send_webhook_chunks(kind, url, content, "webhook", false, &transport)
}

fn send_webhook_chunks(
    kind: ChannelKind,
    webhook_url: &str,
    message: &str,
    channel_name: &str,
    dry_run: bool,
    transport: &ChannelTransport,
) -> Result<ChannelSendResult, BotsError> {
    if message.trim().is_empty() {
        return Err(BotsError::InvalidArg(
            "outbound channel message must not be empty".to_string(),
        ));
    }
    let prepared = prepare_outbound_chunks(kind, message);
    let payloads: Vec<Value> = prepared
        .chunks
        .iter()
        .map(|chunk| match kind {
            ChannelKind::Discord => discord_message_payload(chunk, None),
            ChannelKind::Slack => slack_message_payload(chunk, None, None),
        })
        .collect();
    let transport_name = match kind {
        ChannelKind::Discord => "discord_webhook",
        ChannelKind::Slack => "slack_webhook",
    };
    if dry_run {
        return Ok(ChannelSendResult {
            channel: channel_name.to_string(),
            kind,
            dry_run: true,
            transport: transport_name.to_string(),
            chunks_sent: 0,
            redacted_lines: prepared.redacted_lines,
            scrubbed_urls: prepared.scrubbed_urls,
            payloads,
            message_ids: Vec::new(),
        });
    }
    transport.verify_webhook_url(kind, webhook_url)?;
    let mut message_ids = Vec::new();
    for payload in &payloads {
        let body = transport.post_json_with_retry(webhook_url, None, Some(webhook_url), payload)?;
        if kind == ChannelKind::Discord {
            if let Ok(val) = serde_json::from_str::<Value>(&body) {
                if let Some(id) = val.get("id").and_then(Value::as_str) {
                    message_ids.push(id.to_string());
                }
            }
        }
    }
    Ok(ChannelSendResult {
        channel: channel_name.to_string(),
        kind,
        dry_run: false,
        transport: transport_name.to_string(),
        chunks_sent: payloads.len(),
        redacted_lines: prepared.redacted_lines,
        scrubbed_urls: prepared.scrubbed_urls,
        payloads,
        message_ids,
    })
}

fn send_channel_with_transport(
    cfg: &ChannelConfig,
    target_channel_override: Option<&str>,
    message: &str,
    reply_or_thread: Option<&str>,
    dry_run: bool,
    transport: &ChannelTransport,
) -> Result<ChannelSendResult, BotsError> {
    if message.trim().is_empty() {
        return Err(BotsError::InvalidArg(
            "outbound channel message must not be empty".to_string(),
        ));
    }
    match cfg.kind {
        ChannelKind::Discord => {
            send_discord_with_transport(cfg, message, reply_or_thread, dry_run, transport)
        }
        ChannelKind::Slack => send_slack_with_transport(
            cfg,
            target_channel_override,
            message,
            reply_or_thread,
            dry_run,
            transport,
        ),
    }
}

fn send_discord_with_transport(
    cfg: &ChannelConfig,
    message: &str,
    reply_to_message_id: Option<&str>,
    dry_run: bool,
    transport: &ChannelTransport,
) -> Result<ChannelSendResult, BotsError> {
    let never_stop = AtomicBool::new(false);
    send_discord_with_progress(
        cfg,
        message,
        reply_to_message_id,
        dry_run,
        transport,
        &never_stop,
        MAX_RETRY_WAIT_SECS,
    )
    .map_err(|(_, e)| e)
}

fn send_discord_with_progress(
    cfg: &ChannelConfig,
    message: &str,
    reply_to_message_id: Option<&str>,
    dry_run: bool,
    transport: &ChannelTransport,
    stop: &AtomicBool,
    max_retry_wait_secs: u64,
) -> Result<ChannelSendResult, (usize, BotsError)> {
    let use_bot_api =
        if reply_to_message_id.is_some() && cfg.token_env.is_some() && cfg.channel_id.is_some() {
            true
        } else if cfg.webhook_env.is_some() {
            false
        } else if cfg.token_env.is_some() && cfg.channel_id.is_some() {
            true
        } else {
            return Err((
                0,
                BotsError::Channel(format!(
                    "discord channel '{}' requires either webhook_env or (token_env + channel_id)",
                    cfg.name
                )),
            ));
        };

    if !use_bot_api {
        let webhook_env = cfg.webhook_env.as_deref().unwrap_or("");
        if dry_run {
            return send_webhook_chunks(
                ChannelKind::Discord,
                "",
                message,
                &cfg.name,
                true,
                transport,
            )
            .map_err(|e| (0, e));
        }
        let webhook_url = resolve_required_env("webhook_env", webhook_env).map_err(|e| (0, e))?;
        return send_webhook_chunks(
            ChannelKind::Discord,
            &webhook_url,
            message,
            &cfg.name,
            false,
            transport,
        )
        .map_err(|e| (0, e));
    }

    let channel_id = cfg.channel_id.as_deref().ok_or_else(|| {
        (
            0,
            BotsError::Channel("discord Bot API requires channel_id".to_string()),
        )
    })?;
    validate_channel_id(ChannelKind::Discord, channel_id).map_err(|e| (0, e.into()))?;
    let prepared = prepare_outbound_chunks(ChannelKind::Discord, message);
    let payloads: Vec<Value> = prepared
        .chunks
        .iter()
        .enumerate()
        .map(|(idx, chunk)| {
            discord_message_payload(chunk, if idx == 0 { reply_to_message_id } else { None })
        })
        .collect();
    if dry_run {
        return Ok(ChannelSendResult {
            channel: cfg.name.clone(),
            kind: ChannelKind::Discord,
            dry_run: true,
            transport: "discord_bot_api".to_string(),
            chunks_sent: 0,
            redacted_lines: prepared.redacted_lines,
            scrubbed_urls: prepared.scrubbed_urls,
            payloads,
            message_ids: Vec::new(),
        });
    }
    let token_env = cfg.token_env.as_deref().ok_or_else(|| {
        (
            0,
            BotsError::Channel("discord Bot API requires token_env".to_string()),
        )
    })?;
    let token = resolve_required_env("token_env", token_env).map_err(|e| (0, e))?;
    let url = format!(
        "{}/channels/{}/messages",
        transport.discord_api_base.trim_end_matches('/'),
        channel_id
    );
    transport
        .verify_api_url(ChannelKind::Discord, &url)
        .map_err(|e| (0, e))?;
    let auth = format!("Bot {token}");
    let mut message_ids = Vec::new();
    for (sent, payload) in payloads.iter().enumerate() {
        let body = transport
            .post_json_with_retry_stop(
                &url,
                Some(&auth),
                Some(&token),
                payload,
                stop,
                max_retry_wait_secs,
            )
            .map_err(|e| (sent, e))?;
        if let Ok(val) = serde_json::from_str::<Value>(&body) {
            if let Some(id) = val.get("id").and_then(Value::as_str) {
                message_ids.push(id.to_string());
            }
        }
    }
    Ok(ChannelSendResult {
        channel: cfg.name.clone(),
        kind: ChannelKind::Discord,
        dry_run: false,
        transport: "discord_bot_api".to_string(),
        chunks_sent: payloads.len(),
        redacted_lines: prepared.redacted_lines,
        scrubbed_urls: prepared.scrubbed_urls,
        payloads,
        message_ids,
    })
}

fn send_slack_with_transport(
    cfg: &ChannelConfig,
    target_channel_override: Option<&str>,
    message: &str,
    thread_ts: Option<&str>,
    dry_run: bool,
    transport: &ChannelTransport,
) -> Result<ChannelSendResult, BotsError> {
    let never_stop = AtomicBool::new(false);
    send_slack_with_progress(
        cfg,
        target_channel_override,
        message,
        thread_ts,
        dry_run,
        transport,
        &never_stop,
        MAX_RETRY_WAIT_SECS,
    )
    .map_err(|(_, e)| e)
}

#[allow(clippy::too_many_arguments)]
fn send_slack_with_progress(
    cfg: &ChannelConfig,
    target_channel_override: Option<&str>,
    message: &str,
    thread_ts: Option<&str>,
    dry_run: bool,
    transport: &ChannelTransport,
    stop: &AtomicBool,
    max_retry_wait_secs: u64,
) -> Result<ChannelSendResult, (usize, BotsError)> {
    let target_channel = target_channel_override.or(cfg.channel_id.as_deref());
    let use_web_api = if (thread_ts.is_some() || target_channel_override.is_some())
        && cfg.token_env.is_some()
        && target_channel.is_some()
    {
        true
    } else if cfg.webhook_env.is_some() {
        false
    } else if cfg.token_env.is_some() && target_channel.is_some() {
        true
    } else {
        return Err((
            0,
            BotsError::Channel(format!(
                "slack channel '{}' requires either webhook_env or (token_env + channel_id)",
                cfg.name
            )),
        ));
    };

    if !use_web_api {
        let webhook_env = cfg.webhook_env.as_deref().unwrap_or("");
        if dry_run {
            return send_webhook_chunks(
                ChannelKind::Slack,
                "",
                message,
                &cfg.name,
                true,
                transport,
            )
            .map_err(|e| (0, e));
        }
        let webhook_url = resolve_required_env("webhook_env", webhook_env).map_err(|e| (0, e))?;
        return send_webhook_chunks(
            ChannelKind::Slack,
            &webhook_url,
            message,
            &cfg.name,
            false,
            transport,
        )
        .map_err(|e| (0, e));
    }

    let channel_id = target_channel.ok_or_else(|| {
        (
            0,
            BotsError::Channel("slack Web API requires channel_id".to_string()),
        )
    })?;
    validate_channel_id(ChannelKind::Slack, channel_id).map_err(|e| (0, e.into()))?;
    if let Some(ts) = thread_ts {
        validate_cursor_or_ts(ChannelKind::Slack, ts).map_err(|e| (0, e.into()))?;
    }
    let prepared = prepare_outbound_chunks(ChannelKind::Slack, message);
    let payloads: Vec<Value> = prepared
        .chunks
        .iter()
        .map(|chunk| slack_message_payload(chunk, Some(channel_id), thread_ts))
        .collect();
    if dry_run {
        return Ok(ChannelSendResult {
            channel: cfg.name.clone(),
            kind: ChannelKind::Slack,
            dry_run: true,
            transport: "slack_web_api".to_string(),
            chunks_sent: 0,
            redacted_lines: prepared.redacted_lines,
            scrubbed_urls: prepared.scrubbed_urls,
            payloads,
            message_ids: Vec::new(),
        });
    }
    let token_env = cfg.token_env.as_deref().ok_or_else(|| {
        (
            0,
            BotsError::Channel("slack Web API requires token_env".to_string()),
        )
    })?;
    let token = resolve_required_env("token_env", token_env).map_err(|e| (0, e))?;
    let url = format!(
        "{}/chat.postMessage",
        transport.slack_api_base.trim_end_matches('/')
    );
    transport
        .verify_api_url(ChannelKind::Slack, &url)
        .map_err(|e| (0, e))?;
    let auth = format!("Bearer {token}");
    let mut message_ids = Vec::new();
    for (sent, payload) in payloads.iter().enumerate() {
        let body = transport
            .post_json_with_retry_stop(
                &url,
                Some(&auth),
                Some(&token),
                payload,
                stop,
                max_retry_wait_secs,
            )
            .map_err(|e| (sent, e))?;
        let val: Value = serde_json::from_str(&body).map_err(|e| {
            (
                sent,
                BotsError::Channel(format!("slack chat.postMessage returned invalid JSON: {e}")),
            )
        })?;
        if val.get("ok").and_then(Value::as_bool) != Some(true) {
            let err_code = val
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown_error");
            return Err((
                sent,
                BotsError::Channel(format!("slack chat.postMessage failed: {err_code}")),
            ));
        }
        if let Some(ts) = val.get("ts").and_then(Value::as_str) {
            message_ids.push(ts.to_string());
        }
    }
    Ok(ChannelSendResult {
        channel: cfg.name.clone(),
        kind: ChannelKind::Slack,
        dry_run: false,
        transport: "slack_web_api".to_string(),
        chunks_sent: payloads.len(),
        redacted_lines: prepared.redacted_lines,
        scrubbed_urls: prepared.scrubbed_urls,
        payloads,
        message_ids,
    })
}

impl BotOrchestrator {
    pub fn channel_add(&self, params: AddChannelParams) -> Result<ChannelSummary, BotsError> {
        validate_channel_name(&params.name)?;
        let _ = self.home.load_bot(&params.bot_slug)?;
        let db = self.home.open_db()?;
        if let Some(ref room_id) = params.room_id {
            let _ = db.get_room(room_id)?;
        }
        if params.kind == ChannelKind::Discord && params.signing_secret_env.is_some() {
            return Err(BotsError::InvalidArg(
                "--signing-secret-env is only valid for slack channels; use --public-key-env for discord"
                    .to_string(),
            ));
        }
        if params.kind == ChannelKind::Slack && params.public_key_env.is_some() {
            return Err(BotsError::InvalidArg(
                "--public-key-env is only valid for discord channels; use --signing-secret-env for slack"
                    .to_string(),
            ));
        }
        if let Some(ref v) = params.webhook_env {
            validate_env_var_name("webhook_env", v)?;
        }
        if let Some(ref v) = params.token_env {
            validate_env_var_name("token_env", v)?;
        }
        if let Some(ref v) = params.signing_secret_env {
            validate_env_var_name("signing_secret_env", v)?;
        }
        if let Some(ref v) = params.public_key_env {
            validate_env_var_name("public_key_env", v)?;
        }
        if let Some(ref id) = params.channel_id {
            validate_channel_id(params.kind, id)?;
        }
        let ts = now_iso();
        let cfg = ChannelConfig {
            name: params.name,
            kind: params.kind,
            bot_slug: params.bot_slug,
            room_id: params.room_id,
            webhook_env: params.webhook_env,
            token_env: params.token_env,
            signing_secret_env: params.signing_secret_env,
            public_key_env: params.public_key_env,
            channel_id: params.channel_id,
            allowed_channels: normalize_allowlist(params.allowed_channels),
            allowed_users: normalize_allowlist(params.allowed_users),
            require_mention: params.require_mention,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let stored = db.add_channel(&cfg)?;
        let _ = db.append_audit_event(
            "channel",
            "add",
            Some(&stored.bot_slug),
            stored.room_id.as_deref(),
            json!({ "channel": stored.name, "kind": stored.kind.as_str() }),
        );
        Ok(ChannelSummary {
            env_status: channel_env_status(&stored),
            cursor: None,
            channel: stored,
        })
    }

    pub fn channel_list(&self) -> Result<Vec<ChannelSummary>, BotsError> {
        let db = self.home.open_db()?;
        let channels = db.list_channels(None)?;
        let cursors = db.list_channel_cursors()?;
        let mut out = Vec::with_capacity(channels.len());
        for ch in channels {
            let cursor = cursors.get(&ch.name).cloned();
            out.push(ChannelSummary {
                env_status: channel_env_status(&ch),
                cursor,
                channel: ch,
            });
        }
        Ok(out)
    }

    pub fn channel_show(&self, name: &str) -> Result<ChannelSummary, BotsError> {
        let db = self.home.open_db()?;
        let ch = db.get_channel(name)?;
        let cursor = db.get_channel_cursor(&ch.name)?;
        Ok(ChannelSummary {
            env_status: channel_env_status(&ch),
            cursor,
            channel: ch,
        })
    }

    pub fn channel_remove(&self, name: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        let removed = db.remove_channel(name)?;
        if removed {
            let _ =
                db.append_audit_event("channel", "remove", None, None, json!({ "channel": name }));
        }
        Ok(removed)
    }

    pub fn channel_update(
        &self,
        name: &str,
        params: UpdateChannelParams,
    ) -> Result<ChannelConfig, BotsError> {
        validate_channel_name(name)?;
        let db = self.home.open_db()?;
        let mut cfg = db.get_channel(name)?;
        if let Some(slug) = params.bot_slug {
            let _ = self.home.load_bot(&slug)?;
            cfg.bot_slug = slug;
        }
        if let Some(room_opt) = params.room_id {
            if let Some(ref room_id) = room_opt {
                let _ = db.get_room(room_id)?;
            }
            cfg.room_id = room_opt;
        }
        if let Some(webhook_opt) = params.webhook_env {
            if let Some(ref v) = webhook_opt {
                validate_env_var_name("webhook_env", v)?;
            }
            cfg.webhook_env = webhook_opt;
        }
        if let Some(token_opt) = params.token_env {
            if let Some(ref v) = token_opt {
                validate_env_var_name("token_env", v)?;
            }
            cfg.token_env = token_opt;
        }
        if let Some(signing_opt) = params.signing_secret_env {
            if cfg.kind == ChannelKind::Discord && signing_opt.is_some() {
                return Err(BotsError::InvalidArg(
                    "--signing-secret-env is only valid for slack channels; use --public-key-env for discord"
                        .to_string(),
                ));
            }
            if let Some(ref v) = signing_opt {
                validate_env_var_name("signing_secret_env", v)?;
            }
            cfg.signing_secret_env = signing_opt;
        }
        if let Some(pk_opt) = params.public_key_env {
            if cfg.kind == ChannelKind::Slack && pk_opt.is_some() {
                return Err(BotsError::InvalidArg(
                    "--public-key-env is only valid for discord channels; use --signing-secret-env for slack"
                        .to_string(),
                ));
            }
            if let Some(ref v) = pk_opt {
                validate_env_var_name("public_key_env", v)?;
            }
            cfg.public_key_env = pk_opt;
        }
        if let Some(cid_opt) = params.channel_id {
            if let Some(ref id) = cid_opt {
                validate_channel_id(cfg.kind, id)?;
            }
            cfg.channel_id = cid_opt;
        }
        if let Some(ac) = params.allowed_channels {
            cfg.allowed_channels = normalize_allowlist(ac);
        }
        if let Some(au) = params.allowed_users {
            cfg.allowed_users = normalize_allowlist(au);
        }
        if let Some(rm) = params.require_mention {
            cfg.require_mention = rm;
        }
        let updated = db.update_channel(&cfg)?;
        if !updated {
            return Err(BotsError::Store(
                jeo_bot_store::StoreError::ChannelNotFound(name.to_string()),
            ));
        }
        let stored = db.get_channel(name)?;
        let _ = db.append_audit_event(
            "channel",
            "update",
            Some(&stored.bot_slug),
            stored.room_id.as_deref(),
            json!({ "channel": stored.name, "kind": stored.kind.as_str() }),
        );
        Ok(stored)
    }

    pub fn channel_reset_cursor(&self, name: &str) -> Result<(), BotsError> {
        validate_channel_name(name)?;
        let db = self.home.open_db()?;
        let cfg = db.get_channel(name)?;
        let _ = db.reset_channel_cursor(&cfg.name)?;
        let _ = db.append_audit_event(
            "channel",
            "reset_cursor",
            Some(&cfg.bot_slug),
            cfg.room_id.as_deref(),
            json!({ "channel": cfg.name, "kind": cfg.kind.as_str() }),
        );
        Ok(())
    }

    pub fn channel_test(
        &self,
        name: &str,
        message: Option<&str>,
        dry_run: bool,
    ) -> Result<ChannelSendResult, BotsError> {
        let text = message.unwrap_or("jbs channel connectivity test");
        self.channel_send(name, text, None, dry_run)
    }

    pub fn channel_send(
        &self,
        name: &str,
        message: &str,
        thread_ts: Option<&str>,
        dry_run: bool,
    ) -> Result<ChannelSendResult, BotsError> {
        let transport = ChannelTransport::production();
        self.channel_send_with_transport(name, message, thread_ts, dry_run, &transport)
    }

    pub(crate) fn channel_send_with_transport(
        &self,
        name: &str,
        message: &str,
        thread_ts: Option<&str>,
        dry_run: bool,
        transport: &ChannelTransport,
    ) -> Result<ChannelSendResult, BotsError> {
        let db = self.home.open_db()?;
        let cfg = db.get_channel(name)?;
        let res = send_channel_with_transport(&cfg, None, message, thread_ts, dry_run, transport)?;
        let _ = db.append_audit_event(
            "channel",
            if dry_run { "send_dry_run" } else { "send" },
            Some(&cfg.bot_slug),
            cfg.room_id.as_deref(),
            json!({
                "channel": cfg.name,
                "kind": cfg.kind.as_str(),
                "transport": res.transport,
                "chunks_sent": res.chunks_sent,
                "redacted_lines": res.redacted_lines,
            }),
        );
        Ok(res)
    }

    pub fn validate_channel_live_provider(
        &self,
        channel: &ChannelConfig,
        has_provider_env: bool,
    ) -> Result<(), BotsError> {
        let bot = self.home.load_bot(&channel.bot_slug)?;
        // Signed webhooks ask this when a message arrives, to refuse it at once. While the
        // channel is being set up, `channel_problems` tells the owner the same.
        // A coding bot outside a room parks a confirmation card and starts no chat agent.
        let parks_coding = bot.role == Some(AgentRole::Coding) && channel.room_id.is_none();
        let pinned_cli = bot
            .provider
            .as_deref()
            .and_then(CliAgentKind::from_provider_name);
        if let Some(agent) = pinned_cli.filter(|a| !parks_coding && !agent_has_toolless_chat(*a)) {
            return Err(BotsError::Ai(AiError::ToollessChatRequired {
                provider: agent.provider_name(),
                message: format!(
                    "bot '{}' cannot serve a channel with it because it can read files on this computer while it answers. Give the bot the claude, pi or jeo agent or an API provider",
                    bot.slug
                ),
            }));
        }
        let router_ready = self
            .home
            .load_router_config()
            .ok()
            .flatten()
            .is_some_and(|cfg| cfg.routes.iter().any(|r| r.enabled));
        if bot.provider.as_deref() == Some("router") {
            if !router_ready {
                return Err(BotsError::Ai(AiError::Router(format!(
                    "bot '{}' uses provider 'router' but router.json has no enabled routes",
                    bot.slug
                ))));
            }
            return Ok(());
        }
        if bot.provider.is_none() && !has_provider_env && !router_ready {
            let error = AiError::NoProviderConfigured(bot.slug);
            // The platform waits for an answer, so no login check starts here.
            let logins = self.runtime_hub().team.recent_logins();
            return Err(BotsError::Ai(self.or_not_routed(
                error,
                jeo_bot_types::RequestOrigin::Channel,
                logins.as_deref(),
            )));
        }
        Ok(())
    }

    pub fn send_slack_reply_to_target(
        &self,
        channel: &ChannelConfig,
        target_channel_id: &str,
        message: &str,
        thread_ts: Option<&str>,
        dry_run: bool,
    ) -> Result<ChannelSendResult, BotsError> {
        let transport = ChannelTransport::production();
        send_slack_with_transport(
            channel,
            Some(target_channel_id),
            message,
            thread_ts,
            dry_run,
            &transport,
        )
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn send_slack_reply_to_target_with_base(
        &self,
        slack_api_base: &str,
        channel: &ChannelConfig,
        target_channel_id: &str,
        message: &str,
        thread_ts: Option<&str>,
        dry_run: bool,
    ) -> Result<ChannelSendResult, BotsError> {
        let transport = ChannelTransport::for_test(
            "http://127.0.0.1:1".to_string(),
            slack_api_base.to_string(),
        );
        send_slack_with_transport(
            channel,
            Some(target_channel_id),
            message,
            thread_ts,
            dry_run,
            &transport,
        )
    }

    pub fn deliver_discord_interaction_reply(
        &self,
        application_id: &str,
        interaction_token: &str,
        raw_reply: &str,
    ) -> Result<ChannelSendResult, BotsError> {
        let transport = ChannelTransport::production();
        self.deliver_discord_interaction_reply_with_transport(
            application_id,
            interaction_token,
            raw_reply,
            &transport,
        )
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn deliver_discord_interaction_reply_with_base(
        &self,
        discord_api_base: &str,
        application_id: &str,
        interaction_token: &str,
        raw_reply: &str,
    ) -> Result<ChannelSendResult, BotsError> {
        let transport = ChannelTransport::for_test(
            discord_api_base.to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        self.deliver_discord_interaction_reply_with_transport(
            application_id,
            interaction_token,
            raw_reply,
            &transport,
        )
    }

    fn deliver_discord_interaction_reply_with_transport(
        &self,
        application_id: &str,
        interaction_token: &str,
        raw_reply: &str,
        transport: &ChannelTransport,
    ) -> Result<ChannelSendResult, BotsError> {
        validate_discord_application_id(application_id)?;
        validate_discord_interaction_token(interaction_token)?;
        let base = transport.discord_api_base.trim_end_matches('/');
        let original_url =
            format!("{base}/webhooks/{application_id}/{interaction_token}/messages/@original");
        transport.verify_api_url(ChannelKind::Discord, &original_url)?;

        // Quiet reply (NO_REPLY or empty) deletes the deferred "Thinking..." placeholder.
        if raw_reply.trim().is_empty() || is_quiet_reply(raw_reply) {
            transport.delete_with_retry(&original_url, None, Some(interaction_token))?;
            return Ok(ChannelSendResult {
                channel: "discord-interaction".to_string(),
                kind: ChannelKind::Discord,
                dry_run: false,
                transport: "discord_interaction_delete".to_string(),
                chunks_sent: 0,
                redacted_lines: 0,
                scrubbed_urls: 0,
                payloads: Vec::new(),
                message_ids: Vec::new(),
            });
        }

        let prepared = prepare_outbound_chunks(ChannelKind::Discord, raw_reply);
        let followup_url = format!("{base}/webhooks/{application_id}/{interaction_token}");
        transport.verify_api_url(ChannelKind::Discord, &followup_url)?;
        let mut payloads = Vec::with_capacity(prepared.chunks.len());
        let mut message_ids = Vec::new();
        for (idx, chunk) in prepared.chunks.iter().enumerate() {
            let payload = discord_message_payload(chunk, None);
            let body = if idx == 0 {
                transport.patch_json_with_retry(
                    &original_url,
                    None,
                    Some(interaction_token),
                    &payload,
                )?
            } else {
                transport.post_json_with_retry(
                    &followup_url,
                    None,
                    Some(interaction_token),
                    &payload,
                )?
            };
            if let Ok(val) = serde_json::from_str::<Value>(&body) {
                if let Some(id) = val.get("id").and_then(Value::as_str) {
                    message_ids.push(id.to_string());
                }
            }
            payloads.push(payload);
        }
        Ok(ChannelSendResult {
            channel: "discord-interaction".to_string(),
            kind: ChannelKind::Discord,
            dry_run: false,
            transport: "discord_interaction_deferred".to_string(),
            chunks_sent: payloads.len(),
            redacted_lines: prepared.redacted_lines,
            scrubbed_urls: prepared.scrubbed_urls,
            payloads,
            message_ids,
        })
    }

    pub(crate) fn deliver_scheduled_channel(
        &self,
        mode_kind: ChannelKind,
        target: &str,
        message: &str,
        dry_run: bool,
        transport: &ChannelTransport,
    ) -> Result<ChannelSendResult, BotsError> {
        let db = self.home.open_db()?;
        if let Ok(ch) = db.get_channel(target) {
            if ch.kind != mode_kind {
                return Err(BotsError::Channel(format!(
                    "channel '{}' is kind '{}', expected '{}'",
                    ch.name,
                    ch.kind.as_str(),
                    mode_kind.as_str()
                )));
            }
            return send_channel_with_transport(&ch, None, message, None, dry_run, transport);
        }
        validate_env_var_name("webhook_env", target)?;
        if dry_run {
            return send_webhook_chunks(mode_kind, "", message, target, true, transport);
        }
        let webhook_url = resolve_required_env("webhook_env", target)?;
        send_webhook_chunks(mode_kind, &webhook_url, message, target, false, transport)
    }

    pub fn channel_listen(
        &self,
        name: &str,
        opts: &ChannelListenOptions,
    ) -> Result<ChannelListenReport, BotsError> {
        self.channel_listen_with_stop(
            name,
            opts.clone(),
            Arc::new(AtomicBool::new(false)),
            |_, _| {},
        )
    }

    pub fn channel_listen_with_stop<F>(
        &self,
        name: &str,
        opts: ChannelListenOptions,
        stop: Arc<AtomicBool>,
        on_report: F,
    ) -> Result<ChannelListenReport, BotsError>
    where
        F: FnMut(&ChannelListenReport, Option<&str>),
    {
        let transport = ChannelTransport::production();
        self.channel_listen_with_transport_and_stop(name, &opts, &transport, stop, on_report)
    }

    #[cfg(test)]
    pub(crate) fn channel_listen_with_transport(
        &self,
        name: &str,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
    ) -> Result<ChannelListenReport, BotsError> {
        self.channel_listen_with_transport_and_stop(
            name,
            opts,
            transport,
            Arc::new(AtomicBool::new(false)),
            |_, _| {},
        )
    }

    pub(crate) fn channel_listen_with_transport_and_stop<F>(
        &self,
        name: &str,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
        stop: Arc<AtomicBool>,
        on_report: F,
    ) -> Result<ChannelListenReport, BotsError>
    where
        F: FnMut(&ChannelListenReport, Option<&str>),
    {
        self.channel_listen_inner(
            name,
            opts,
            transport,
            stop,
            on_report,
            |wait_secs, stop_flag, renew| {
                sleep_with_stop_and_renew(Duration::from_secs(wait_secs), stop_flag, renew)
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn channel_listen_with_transport_stop_and_sleep<F, S>(
        &self,
        name: &str,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
        stop: Arc<AtomicBool>,
        on_report: F,
        mut sleep_wait: S,
    ) -> Result<ChannelListenReport, BotsError>
    where
        F: FnMut(&ChannelListenReport, Option<&str>),
        S: FnMut(u64, &AtomicBool) -> bool,
    {
        self.channel_listen_inner(
            name,
            opts,
            transport,
            stop,
            on_report,
            |wait_secs, stop_flag, _renew| Ok(sleep_wait(wait_secs, stop_flag)),
        )
    }

    fn channel_listen_inner<F, S>(
        &self,
        name: &str,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
        stop: Arc<AtomicBool>,
        mut on_report: F,
        mut sleep_wait: S,
    ) -> Result<ChannelListenReport, BotsError>
    where
        F: FnMut(&ChannelListenReport, Option<&str>),
        S: FnMut(
            u64,
            &AtomicBool,
            &mut dyn FnMut() -> Result<(), BotsError>,
        ) -> Result<bool, BotsError>,
    {
        if !is_valid_channel_poll_interval(opts.interval_secs) {
            return Err(BotsError::InvalidArg(format!(
                "--interval-secs must be in {CHANNEL_POLL_MIN_INTERVAL_SECS}..={CHANNEL_POLL_MAX_INTERVAL_SECS}"
            )));
        }
        if opts.max_polls == Some(0) {
            return Err(BotsError::InvalidArg(
                "--max-polls must be >= 1".to_string(),
            ));
        }
        let (cfg, mut cursor) = {
            let db = self.home.open_db()?;
            let cfg = db.get_channel(name)?;
            let cursor = db.get_channel_cursor(&cfg.name)?;
            (cfg, cursor)
        };
        let token_env = cfg.token_env.as_deref().ok_or_else(|| {
            BotsError::Channel(format!(
                "channel '{}' requires token_env for local polling",
                cfg.name
            ))
        })?;
        let channel_id = cfg.channel_id.as_deref().ok_or_else(|| {
            BotsError::Channel(format!(
                "channel '{}' requires channel_id for local polling",
                cfg.name
            ))
        })?;
        validate_channel_id(cfg.kind, channel_id)?;
        let token = resolve_required_env("token_env", token_env)?;

        let lease_key = format!("channel-listen:{}", cfg.name);
        let lease_ttl_ms = channel_lease_ttl_ms(opts.interval_secs);
        let lease_db = self.home.open_db()?;
        if !lease_db.try_acquire_lease(&lease_key, lease_ttl_ms)? {
            return Err(BotsError::Store(StoreError::Conflict(format!(
                "channel listener '{}' is already active (lease held)",
                cfg.name
            ))));
        }
        let _lease_guard = OwnedLeaseGuard {
            db: lease_db,
            key: lease_key.clone(),
        };

        let total_polls = if opts.once { Some(1) } else { opts.max_polls };
        let mut dry_run_seen = BoundedSeenSet::new(CHANNEL_EVENTS_MAX_PER_CHANNEL);
        let mut retry_counts = BTreeMap::<String, u32>::new();
        let mut consecutive_errors: u32 = 0;
        let mut report = ChannelListenReport {
            channel: cfg.name.clone(),
            kind: cfg.kind,
            polls: 0,
            messages_seen: 0,
            messages_processed: 0,
            messages_skipped: 0,
            replies_sent: 0,
            cursor: cursor.clone(),
            dry_run: opts.dry_run,
            poll_errors: 0,
            first_poll: false,
        };

        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            ensure_channel_lease(&_lease_guard.db, &lease_key, &cfg.name, lease_ttl_ms)?;
            report.polls += 1;
            let poll_res = {
                let db = self.home.open_db()?;
                match cfg.kind {
                    ChannelKind::Discord => self.poll_discord_once(
                        &db,
                        &_lease_guard.db,
                        &lease_key,
                        lease_ttl_ms,
                        &cfg,
                        channel_id,
                        &token,
                        &mut cursor,
                        &mut dry_run_seen,
                        &mut retry_counts,
                        &stop,
                        opts,
                        transport,
                        &mut report,
                    ),
                    ChannelKind::Slack => self.poll_slack_once(
                        &db,
                        &_lease_guard.db,
                        &lease_key,
                        lease_ttl_ms,
                        &cfg,
                        channel_id,
                        &token,
                        &mut cursor,
                        &mut dry_run_seen,
                        &mut retry_counts,
                        &stop,
                        opts,
                        transport,
                        &mut report,
                    ),
                }
            };
            if stop.load(Ordering::Relaxed) {
                report.cursor = cursor.clone();
                on_report(&report, None);
                return Ok(report);
            }
            let mut last_err: Option<String> = None;
            match poll_res {
                Ok(()) => {
                    consecutive_errors = 0;
                }
                Err(BotsError::Store(StoreError::Conflict(msg))) if msg.contains("lost lease") => {
                    return Err(BotsError::Store(StoreError::Conflict(msg)));
                }
                Err(err) => {
                    if opts.once {
                        return Err(err);
                    }
                    consecutive_errors = consecutive_errors.saturating_add(1);
                    report.poll_errors += 1;
                    let redacted = redact_secrets(&err.to_string()).text;
                    eprintln!(
                        "warning: channel '{}' poll #{} failed (retrying): {}",
                        cfg.name, report.polls, redacted
                    );
                    last_err = Some(redacted);
                }
            }
            report.cursor = cursor.clone();
            on_report(&report, last_err.as_deref());
            if let Some(limit) = total_polls {
                if report.polls >= limit {
                    break;
                }
            }
            ensure_channel_lease(&_lease_guard.db, &lease_key, &cfg.name, lease_ttl_ms)?;
            let wait_secs = next_channel_poll_backoff_secs(opts.interval_secs, consecutive_errors);
            let mut renew_cb =
                || ensure_channel_lease(&_lease_guard.db, &lease_key, &cfg.name, lease_ttl_ms);
            if !sleep_wait(wait_secs, &stop, &mut renew_cb)? {
                return Ok(report);
            }
        }

        Ok(report)
    }

    #[allow(clippy::too_many_arguments)]
    fn record_poll_dead_letter(
        db: &jeo_bot_store::StateDb,
        cfg: &ChannelConfig,
        event_keys: &[String],
        message_id: &str,
        raw_message: &Value,
        monotonic_cursor: &str,
        attempts: u32,
        reason: &str,
        err: &BotsError,
        dry_run: bool,
        dry_run_seen: &mut BoundedSeenSet,
        retry_counts: &mut BTreeMap<String, u32>,
    ) -> Result<(), BotsError> {
        let redacted = redact_secrets(&err.to_string()).text;
        if dry_run {
            for k in event_keys {
                dry_run_seen.insert(k.clone());
            }
        } else {
            let redacted_payload = serde_json::to_string(&redact_json_value(raw_message))
                .unwrap_or_else(|_| "{}".into());
            let payload_capped =
                truncate_utf8_bytes(&redacted_payload, MAX_DEAD_LETTER_PAYLOAD_BYTES);
            db.insert_dead_letter_event(
                &cfg.name,
                cfg.kind.as_str(),
                message_id,
                attempts,
                reason,
                &redacted,
                payload_capped,
            )?;
            db.record_events_and_advance_cursor(
                &cfg.name,
                event_keys,
                monotonic_cursor,
                CHANNEL_EVENTS_MAX_PER_CHANNEL,
            )?;
            let _ = db.append_audit_event(
                "channel",
                "poll_dead_letter",
                Some(&cfg.bot_slug),
                cfg.room_id.as_deref(),
                json!({
                    "channel": cfg.name,
                    "kind": cfg.kind.as_str(),
                    "message_id": message_id,
                    "attempts": attempts,
                    "reason": reason,
                    "error": redacted,
                }),
            );
        }
        retry_counts.remove(message_id);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn poll_discord_once(
        &self,
        db: &jeo_bot_store::StateDb,
        lease_db: &jeo_bot_store::StateDb,
        lease_key: &str,
        lease_ttl_ms: i64,
        cfg: &ChannelConfig,
        channel_id: &str,
        token: &str,
        cursor: &mut Option<String>,
        dry_run_seen: &mut BoundedSeenSet,
        retry_counts: &mut BTreeMap<String, u32>,
        stop: &AtomicBool,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
        report: &mut ChannelListenReport,
    ) -> Result<(), BotsError> {
        let seeding = cursor.is_none();
        let mut url = format!(
            "{}/channels/{}/messages?limit=20",
            transport.discord_api_base.trim_end_matches('/'),
            channel_id
        );
        if let Some(ref cur) = cursor {
            validate_cursor_or_ts(ChannelKind::Discord, cur)?;
            url.push_str(&format!("&after={cur}"));
        }
        transport.verify_api_url(ChannelKind::Discord, &url)?;
        let auth = format!("Bot {token}");
        let raw =
            transport.get_with_retry_stop(&url, &auth, token, stop, MAX_POLL_RETRY_WAIT_SECS)?;
        let mut items: Vec<Value> = serde_json::from_str(&raw).map_err(|e| {
            BotsError::Channel(format!("discord messages returned invalid JSON: {e}"))
        })?;
        items.sort_by_key(|m| {
            let id = m.get("id").and_then(Value::as_str).unwrap_or("");
            (id.parse::<u128>().unwrap_or(0), id.to_string())
        });

        // First poll with no saved cursor seeds cursor to the latest ID (or "0" on an empty channel)
        // without replying to historical messages.
        if seeding {
            report.first_poll = true;
            let mut latest: Option<String> = None;
            for msg in &items {
                let Some(id) = msg
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if validate_cursor_or_ts(ChannelKind::Discord, id).is_err() {
                    continue;
                }
                report.messages_seen += 1;
                report.messages_skipped += 1;
                latest = Some(id.to_string());
            }
            let seed_id = latest.unwrap_or_else(|| "0".to_string());
            if !opts.dry_run {
                db.set_channel_cursor(&cfg.name, &seed_id)?;
            }
            *cursor = Some(seed_id);
            return Ok(());
        }

        for msg in items {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let Some(id) = msg
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if validate_cursor_or_ts(ChannelKind::Discord, id).is_err() {
                continue;
            }
            report.messages_seen += 1;
            let monotonic_cursor = match cursor.as_deref() {
                Some(cur) if cur.parse::<u128>().unwrap_or(0) > id.parse::<u128>().unwrap_or(0) => {
                    cur.to_string()
                }
                _ => id.to_string(),
            };
            let already =
                db.has_channel_event(&cfg.name, id)? || (opts.dry_run && dry_run_seen.contains(id));
            if already {
                if !opts.dry_run {
                    db.set_channel_cursor(&cfg.name, &monotonic_cursor)?;
                }
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }

            let author = msg.get("author");
            let is_bot = author
                .and_then(|a| a.get("bot"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let author_id = author
                .and_then(|a| a.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let content = msg.get("content").and_then(Value::as_str).unwrap_or("");
            let content = &clean_written_text(content);
            let has_mentions = msg
                .get("mentions")
                .and_then(Value::as_array)
                .is_some_and(|arr| !arr.is_empty());

            if is_bot
                || content.trim().is_empty()
                || (!cfg.allowed_users.is_empty()
                    && !cfg.allowed_users.iter().any(|u| u == author_id))
                || (cfg.require_mention && !text_has_mention(content, &cfg.bot_slug, has_mentions))
            {
                if opts.dry_run {
                    dry_run_seen.insert(id.to_string());
                } else {
                    db.record_event_and_advance_cursor(
                        &cfg.name,
                        id,
                        &monotonic_cursor,
                        CHANNEL_EVENTS_MAX_PER_CHANNEL,
                    )?;
                }
                retry_counts.remove(id);
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }

            let event_keys = [id.to_string()];
            ensure_channel_lease(lease_db, lease_key, &cfg.name, lease_ttl_ms)?;
            let reply = match dispatch_channel_event(
                self,
                cfg,
                &format!("discord:{author_id}"),
                content,
                &opts.ask_opts,
                &format!("discord_msg:{channel_id}:{id}"),
            ) {
                Ok(r) => r,
                Err(err) => {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    if !is_permanent_poll_error(&err, stop) {
                        return Err(err);
                    }
                    let attempts = {
                        let e = retry_counts.entry(id.to_string()).or_insert(0);
                        *e = e.saturating_add(1);
                        *e
                    };
                    if attempts >= MAX_POLL_MESSAGE_RETRIES {
                        Self::record_poll_dead_letter(
                            db,
                            cfg,
                            &event_keys,
                            id,
                            &msg,
                            &monotonic_cursor,
                            attempts,
                            "retry_cap_exceeded",
                            &err,
                            opts.dry_run,
                            dry_run_seen,
                            retry_counts,
                        )?;
                        *cursor = Some(monotonic_cursor);
                        report.messages_skipped += 1;
                        continue;
                    }
                    return Err(err);
                }
            };
            ensure_channel_lease(lease_db, lease_key, &cfg.name, lease_ttl_ms)?;
            let mut sent_chunks = 0usize;
            if !reply.trim().is_empty() && !is_quiet_reply(&reply) {
                match send_discord_with_progress(
                    cfg,
                    &reply,
                    Some(id),
                    opts.dry_run,
                    transport,
                    stop,
                    MAX_POLL_RETRY_WAIT_SECS,
                ) {
                    Ok(res) => {
                        if !opts.dry_run {
                            sent_chunks = res.chunks_sent;
                        }
                    }
                    Err((chunks_ok, err)) if chunks_ok > 0 => {
                        // Avoid duplicating already-delivered chunk(s) on the next poll.
                        if opts.dry_run {
                            dry_run_seen.insert(id.to_string());
                        } else {
                            db.record_event_and_advance_cursor(
                                &cfg.name,
                                id,
                                &monotonic_cursor,
                                CHANNEL_EVENTS_MAX_PER_CHANNEL,
                            )?;
                        }
                        retry_counts.remove(id);
                        *cursor = Some(monotonic_cursor);
                        report.messages_processed += 1;
                        report.replies_sent += chunks_ok;
                        return Err(err);
                    }
                    Err((_, err)) => {
                        if stop.load(Ordering::Relaxed) {
                            return Ok(());
                        }
                        if !is_permanent_poll_error(&err, stop) {
                            return Err(err);
                        }
                        let attempts = {
                            let e = retry_counts.entry(id.to_string()).or_insert(0);
                            *e = e.saturating_add(1);
                            *e
                        };
                        if attempts >= MAX_POLL_MESSAGE_RETRIES {
                            Self::record_poll_dead_letter(
                                db,
                                cfg,
                                &event_keys,
                                id,
                                &msg,
                                &monotonic_cursor,
                                attempts,
                                "retry_cap_exceeded",
                                &err,
                                opts.dry_run,
                                dry_run_seen,
                                retry_counts,
                            )?;
                            *cursor = Some(monotonic_cursor);
                            report.messages_skipped += 1;
                            continue;
                        }
                        return Err(err);
                    }
                }
            }
            // Only record event and advance cursor after the turn and outbound reply succeed.
            if opts.dry_run {
                dry_run_seen.insert(id.to_string());
            } else {
                db.record_event_and_advance_cursor(
                    &cfg.name,
                    id,
                    &monotonic_cursor,
                    CHANNEL_EVENTS_MAX_PER_CHANNEL,
                )?;
            }
            retry_counts.remove(id);
            *cursor = Some(monotonic_cursor);
            report.messages_processed += 1;
            report.replies_sent += sent_chunks;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn poll_slack_once(
        &self,
        db: &jeo_bot_store::StateDb,
        lease_db: &jeo_bot_store::StateDb,
        lease_key: &str,
        lease_ttl_ms: i64,
        cfg: &ChannelConfig,
        channel_id: &str,
        token: &str,
        cursor: &mut Option<String>,
        dry_run_seen: &mut BoundedSeenSet,
        retry_counts: &mut BTreeMap<String, u32>,
        stop: &AtomicBool,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
        report: &mut ChannelListenReport,
    ) -> Result<(), BotsError> {
        let seeding = cursor.is_none();
        if let Some(ref cur) = cursor {
            validate_cursor_or_ts(ChannelKind::Slack, cur)?;
        }
        let auth = format!("Bearer {token}");
        let base_url = format!(
            "{}/conversations.history?channel={}&limit={SLACK_HISTORY_PAGE_LIMIT}&inclusive=false",
            transport.slack_api_base.trim_end_matches('/'),
            url_encode_query_value(channel_id)
        );
        let mut items = Vec::<Value>::new();
        let mut seen_ts = BTreeSet::<String>::new();
        let mut seen_cursors = BTreeSet::<String>::new();
        let mut page_cursor: Option<String> = None;
        let mut truncated_at_cap = false;

        for page in 0..MAX_SLACK_HISTORY_PAGES {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let mut url = base_url.clone();
            if let Some(ref cur) = cursor {
                url.push_str(&format!("&oldest={}", url_encode_query_value(cur)));
            }
            if let Some(ref next_cur) = page_cursor {
                url.push_str(&format!("&cursor={}", url_encode_query_value(next_cur)));
            }
            transport.verify_api_url(ChannelKind::Slack, &url)?;
            let raw = transport.get_with_retry_stop(
                &url,
                &auth,
                token,
                stop,
                MAX_POLL_RETRY_WAIT_SECS,
            )?;
            let val: Value = serde_json::from_str(&raw).map_err(|e| {
                BotsError::Channel(format!(
                    "slack conversations.history returned invalid JSON: {e}"
                ))
            })?;
            if val.get("ok").and_then(Value::as_bool) != Some(true) {
                let err_code = val
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown_error");
                return Err(BotsError::Channel(format!(
                    "slack conversations.history failed: {err_code}"
                )));
            }
            if let Some(arr) = val.get("messages").and_then(Value::as_array) {
                for msg in arr {
                    let ts = msg.get("ts").and_then(Value::as_str).unwrap_or("");
                    if !ts.is_empty() && !seen_ts.insert(ts.to_string()) {
                        continue;
                    }
                    items.push(msg.clone());
                }
            }
            let has_more = val
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let next_cur = val
                .get("response_metadata")
                .and_then(|m| m.get("next_cursor"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if !has_more || next_cur.is_none() {
                break;
            }
            let next_cur = next_cur.unwrap();
            validate_slack_pagination_cursor(next_cur)?;
            if page + 1 >= MAX_SLACK_HISTORY_PAGES {
                truncated_at_cap = true;
                break;
            }
            if !seen_cursors.insert(next_cur.to_string()) {
                break;
            }
            page_cursor = Some(next_cur.to_string());
        }
        if truncated_at_cap {
            if let Some(ref cur) = cursor {
                eprintln!(
                    "warning: channel '{}' slack history hit {} page cap (has_more=true); walking backward to oldest contiguous batch",
                    cfg.name, MAX_SLACK_HISTORY_PAGES
                );
                let cur_key = parse_slack_ts_key(cur);
                let mut oldest_seen_ts = items
                    .iter()
                    .filter_map(|m| m.get("ts").and_then(Value::as_str))
                    .filter(|ts| {
                        !ts.is_empty() && validate_cursor_or_ts(ChannelKind::Slack, ts).is_ok()
                    })
                    .min_by_key(|ts| parse_slack_ts_key(ts))
                    .map(str::to_string);
                let mut oldest_batch: Option<Vec<Value>> = None;
                let mut gap_resolved = false;

                for _ in 0..MAX_SLACK_BACKFILL_PAGES {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    ensure_channel_lease(lease_db, lease_key, &cfg.name, lease_ttl_ms)?;
                    let Some(ref latest_ts) = oldest_seen_ts else {
                        break;
                    };
                    let latest_key = parse_slack_ts_key(latest_ts);
                    let url = format!(
                        "{base_url}&oldest={}&latest={}",
                        url_encode_query_value(cur),
                        url_encode_query_value(latest_ts),
                    );
                    transport.verify_api_url(ChannelKind::Slack, &url)?;
                    let raw = transport.get_with_retry_stop(
                        &url,
                        &auth,
                        token,
                        stop,
                        MAX_POLL_RETRY_WAIT_SECS,
                    )?;
                    let val: Value = serde_json::from_str(&raw).map_err(|e| {
                        BotsError::Channel(format!(
                            "slack conversations.history backfill returned invalid JSON: {e}"
                        ))
                    })?;
                    if val.get("ok").and_then(Value::as_bool) != Some(true) {
                        let err_code = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown_error");
                        return Err(BotsError::Channel(format!(
                            "slack conversations.history backfill failed: {err_code}"
                        )));
                    }
                    let mut page_msgs = Vec::<Value>::new();
                    let mut page_seen_ts = BTreeSet::<String>::new();
                    if let Some(arr) = val.get("messages").and_then(Value::as_array) {
                        for msg in arr {
                            let ts = msg.get("ts").and_then(Value::as_str).unwrap_or("");
                            if ts.is_empty()
                                || validate_cursor_or_ts(ChannelKind::Slack, ts).is_err()
                            {
                                continue;
                            }
                            let key = parse_slack_ts_key(ts);
                            if key <= cur_key || key >= latest_key {
                                continue;
                            }
                            if page_seen_ts.insert(ts.to_string()) {
                                page_msgs.push(msg.clone());
                            }
                        }
                    }
                    let has_more = val
                        .get("has_more")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if page_msgs.is_empty() {
                        if !has_more {
                            gap_resolved = true;
                        }
                        break;
                    }
                    page_msgs.sort_by_key(|m| {
                        let ts = m.get("ts").and_then(Value::as_str).unwrap_or("");
                        parse_slack_ts_key(ts)
                    });
                    let new_oldest_ts = page_msgs[0]
                        .get("ts")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if parse_slack_ts_key(&new_oldest_ts) >= latest_key {
                        break;
                    }
                    oldest_seen_ts = Some(new_oldest_ts);
                    oldest_batch = Some(page_msgs);
                    if !has_more {
                        gap_resolved = true;
                        break;
                    }
                }
                if !gap_resolved {
                    return Err(BotsError::Channel(format!(
                        "slack history backfill for '{}' did not reach cursor before {} page cap; cursor held",
                        cfg.name, MAX_SLACK_BACKFILL_PAGES
                    )));
                }
                if let Some(mut batch) = oldest_batch {
                    batch.truncate(SLACK_HISTORY_PAGE_LIMIT);
                    items = batch;
                } else {
                    items.sort_by_key(|m| {
                        let ts = m.get("ts").and_then(Value::as_str).unwrap_or("");
                        parse_slack_ts_key(ts)
                    });
                    items.truncate(SLACK_HISTORY_PAGE_LIMIT);
                }
            } else {
                eprintln!(
                    "warning: channel '{}' slack history hit {} page cap during initial seed (has_more=true); seeding from latest seen",
                    cfg.name, MAX_SLACK_HISTORY_PAGES
                );
            }
        }
        items.sort_by_key(|m| {
            let ts = m.get("ts").and_then(Value::as_str).unwrap_or("");
            parse_slack_ts_key(ts)
        });

        // First poll with no saved cursor seeds cursor to the latest ts (or "0.0" on an empty channel)
        // without replying to historical messages.
        if seeding {
            report.first_poll = true;
            let mut latest: Option<String> = None;
            for msg in &items {
                let Some(ts) = msg
                    .get("ts")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if validate_cursor_or_ts(ChannelKind::Slack, ts).is_err() {
                    continue;
                }
                report.messages_seen += 1;
                report.messages_skipped += 1;
                latest = Some(ts.to_string());
            }
            let seed_ts = latest.unwrap_or_else(|| "0.0".to_string());
            if !opts.dry_run {
                db.set_channel_cursor(&cfg.name, &seed_ts)?;
            }
            *cursor = Some(seed_ts);
            return Ok(());
        }

        // Fetch thread replies for top-level messages with new thread activity, and for
        // threads the bot takes part in, whose parents the cursor has already passed.
        let now_secs = now_ms() / 1000;
        let mut threads = SlackThreads::load(db, &cfg.name, now_secs)?;
        let poll_start_cursor = cursor.clone().unwrap_or_default();
        // Thread replies never move the channel cursor: a top-level message posted between
        // the two requests would be skipped.
        let mut thread_replies = BTreeSet::<String>::new();
        let mut newest_reply = BTreeMap::<String, String>::new();
        if let Some(ref cur) = cursor {
            if !cur.is_empty() && validate_cursor_or_ts(ChannelKind::Slack, cur).is_ok() {
                let cur_key = parse_slack_ts_key(cur);
                let mut merged_seen_ts: BTreeSet<String> = items
                    .iter()
                    .filter_map(|m| m.get("ts").and_then(Value::as_str))
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                let mut parent_candidates = Vec::<(String, String)>::new();
                let mut seen_parents = BTreeSet::<String>::new();
                for msg in &items {
                    let reply_count = msg.get("reply_count").and_then(Value::as_u64).unwrap_or(0);
                    if reply_count == 0 {
                        continue;
                    }
                    let Some(parent_ts) = msg.get("ts").and_then(Value::as_str).filter(|s| {
                        !s.is_empty() && validate_cursor_or_ts(ChannelKind::Slack, s).is_ok()
                    }) else {
                        continue;
                    };
                    let Some(latest_reply) =
                        msg.get("latest_reply").and_then(Value::as_str).filter(|s| {
                            !s.is_empty() && validate_cursor_or_ts(ChannelKind::Slack, s).is_ok()
                        })
                    else {
                        continue;
                    };
                    if parse_slack_ts_key(latest_reply) <= cur_key {
                        continue;
                    }
                    if seen_parents.insert(parent_ts.to_string()) {
                        parent_candidates.push((parent_ts.to_string(), cur.clone()));
                    }
                }
                let turn = now_secs.unsigned_abs() / opts.interval_secs.max(1);
                for (root, seen) in threads.due(turn) {
                    // A parent that is in this batch itself was handled just above.
                    if !merged_seen_ts.contains(&root) && seen_parents.insert(root.clone()) {
                        parent_candidates.push((root, seen));
                    }
                }
                let replies_base = format!(
                    "{}/conversations.replies?channel={}&limit={SLACK_HISTORY_PAGE_LIMIT}",
                    transport.slack_api_base.trim_end_matches('/'),
                    url_encode_query_value(channel_id)
                );
                let mut extra_replies = Vec::<Value>::new();
                for (parent_ts, oldest) in parent_candidates {
                    let oldest_key = parse_slack_ts_key(&oldest);
                    let mut reply_page_cursor: Option<String> = None;
                    let mut seen_reply_cursors = BTreeSet::<String>::new();
                    for reply_page in 0..MAX_SLACK_REPLIES_PAGES {
                        if stop.load(Ordering::Relaxed) {
                            return Ok(());
                        }
                        ensure_channel_lease(lease_db, lease_key, &cfg.name, lease_ttl_ms)?;
                        let mut url = format!(
                            "{replies_base}&oldest={}&ts={}",
                            url_encode_query_value(&oldest),
                            url_encode_query_value(&parent_ts)
                        );
                        if let Some(ref next_cur) = reply_page_cursor {
                            url.push_str(&format!("&cursor={}", url_encode_query_value(next_cur)));
                        }
                        transport.verify_api_url(ChannelKind::Slack, &url)?;
                        let raw = match transport.get_with_retry_stop(
                            &url,
                            &auth,
                            token,
                            stop,
                            MAX_POLL_RETRY_WAIT_SECS,
                        ) {
                            Ok(s) => s,
                            Err(err) => {
                                if stop.load(Ordering::Relaxed) {
                                    return Ok(());
                                }
                                let safe = redact_secrets(&err.to_string()).text;
                                eprintln!(
                                    "warning: channel '{}' slack conversations.replies failed for thread {}: {}",
                                    cfg.name, parent_ts, safe
                                );
                                break;
                            }
                        };
                        let val: Value = match serde_json::from_str(&raw) {
                            Ok(v) => v,
                            Err(e) => {
                                eprintln!(
                                    "warning: channel '{}' slack conversations.replies returned invalid JSON for thread {}: {}",
                                    cfg.name, parent_ts, e
                                );
                                break;
                            }
                        };
                        if val.get("ok").and_then(Value::as_bool) != Some(true) {
                            let err_code = val
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown_error");
                            if matches!(err_code, "thread_not_found" | "message_not_found") {
                                threads.forget(&parent_ts);
                            } else {
                                eprintln!(
                                    "warning: channel '{}' slack conversations.replies failed for thread {}: {}",
                                    cfg.name, parent_ts, err_code
                                );
                            }
                            break;
                        }
                        if let Some(arr) = val.get("messages").and_then(Value::as_array) {
                            for rmsg in arr {
                                let Some(reply_ts) =
                                    rmsg.get("ts").and_then(Value::as_str).filter(|s| {
                                        !s.is_empty()
                                            && validate_cursor_or_ts(ChannelKind::Slack, s).is_ok()
                                    })
                                else {
                                    continue;
                                };
                                if reply_ts == parent_ts
                                    || parse_slack_ts_key(reply_ts) <= oldest_key
                                {
                                    continue;
                                }
                                let newest = newest_reply.entry(parent_ts.clone()).or_default();
                                if parse_slack_ts_key(reply_ts) > parse_slack_ts_key(newest) {
                                    *newest = reply_ts.to_string();
                                }
                                let reply_user =
                                    rmsg.get("user").and_then(Value::as_str).unwrap_or("");
                                let reply_is_bot = rmsg.get("bot_id").is_some_and(|v| !v.is_null())
                                    || rmsg.get("bot_profile").is_some_and(|v| !v.is_null())
                                    || rmsg.get("subtype").and_then(Value::as_str)
                                        == Some("bot_message")
                                    || reply_user.is_empty();
                                if reply_is_bot {
                                    continue;
                                }
                                if merged_seen_ts.insert(reply_ts.to_string()) {
                                    thread_replies.insert(reply_ts.to_string());
                                    extra_replies.push(rmsg.clone());
                                }
                            }
                        }
                        let has_more = val
                            .get("has_more")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let next_cur = val
                            .get("response_metadata")
                            .and_then(|m| m.get("next_cursor"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        if !has_more || next_cur.is_none() {
                            break;
                        }
                        let next_cur = next_cur.unwrap();
                        if validate_slack_pagination_cursor(next_cur).is_err()
                            || reply_page + 1 >= MAX_SLACK_REPLIES_PAGES
                            || !seen_reply_cursors.insert(next_cur.to_string())
                        {
                            break;
                        }
                        reply_page_cursor = Some(next_cur.to_string());
                    }
                }
                if !extra_replies.is_empty() {
                    items.extend(extra_replies);
                    items.sort_by_key(|m| {
                        let ts = m.get("ts").and_then(Value::as_str).unwrap_or("");
                        parse_slack_ts_key(ts)
                    });
                }
            }
        }

        for msg in items {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let Some(ts) = msg
                .get("ts")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if validate_cursor_or_ts(ChannelKind::Slack, ts).is_err() {
                continue;
            }
            report.messages_seen += 1;
            let monotonic_cursor = match cursor.as_deref() {
                Some(cur)
                    if thread_replies.contains(ts)
                        || parse_slack_ts_key(cur) > parse_slack_ts_key(ts) =>
                {
                    cur.to_string()
                }
                _ => ts.to_string(),
            };
            let slack_msg_key = format!("slack_msg:{channel_id}:{ts}");
            let event_keys = [ts.to_string(), slack_msg_key.clone()];
            let already = db.has_channel_event(&cfg.name, ts)?
                || db.has_channel_event(&cfg.name, &slack_msg_key)?
                || (opts.dry_run
                    && (dry_run_seen.contains(ts) || dry_run_seen.contains(&slack_msg_key)));
            if already {
                if !opts.dry_run {
                    db.record_events_and_advance_cursor(
                        &cfg.name,
                        &event_keys,
                        &monotonic_cursor,
                        CHANNEL_EVENTS_MAX_PER_CHANNEL,
                    )?;
                }
                retry_counts.remove(ts);
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }

            let author_id = msg.get("user").and_then(Value::as_str).unwrap_or("");
            let is_bot = msg.get("bot_id").is_some_and(|v| !v.is_null())
                || msg.get("bot_profile").is_some_and(|v| !v.is_null())
                || msg.get("subtype").and_then(Value::as_str) == Some("bot_message")
                || author_id.is_empty();
            let text = msg.get("text").and_then(Value::as_str).unwrap_or("");
            let text = &clean_written_text(text);

            if is_bot
                || text.trim().is_empty()
                || (!cfg.allowed_users.is_empty()
                    && !cfg.allowed_users.iter().any(|u| u == author_id))
                || (cfg.require_mention && !text_has_mention(text, &cfg.bot_slug, false))
            {
                if opts.dry_run {
                    dry_run_seen.insert(ts.to_string());
                    dry_run_seen.insert(slack_msg_key);
                } else {
                    db.record_events_and_advance_cursor(
                        &cfg.name,
                        &event_keys,
                        &monotonic_cursor,
                        CHANNEL_EVENTS_MAX_PER_CHANNEL,
                    )?;
                }
                retry_counts.remove(ts);
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }

            let reply_thread_ts = msg
                .get("thread_ts")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(ts);
            if !opts.dry_run && validate_cursor_or_ts(ChannelKind::Slack, reply_thread_ts).is_ok() {
                // Before the turn: if it fails, a thread reply is found again next time.
                let start = if reply_thread_ts == ts {
                    ts
                } else {
                    &poll_start_cursor
                };
                threads.follow(reply_thread_ts, start, now_secs);
                threads.save_if_changed(db, &cfg.name)?;
            }
            if !opts.dry_run {
                // Atomically claim both Slack dedup keys BEFORE calling the LLM so a concurrent
                // webhook handler cannot double-reply to the same message.
                let claimed = db.record_channel_events_if_all_new(
                    &cfg.name,
                    &event_keys,
                    CHANNEL_EVENTS_MAX_PER_CHANNEL,
                )?;
                if !claimed {
                    db.set_channel_cursor(&cfg.name, &monotonic_cursor)?;
                    retry_counts.remove(ts);
                    *cursor = Some(monotonic_cursor);
                    report.messages_skipped += 1;
                    continue;
                }
            }
            if let Err(err) = ensure_channel_lease(lease_db, lease_key, &cfg.name, lease_ttl_ms) {
                if !opts.dry_run {
                    let _ = db.delete_channel_events(&cfg.name, &event_keys);
                }
                return Err(err);
            }
            let reply = match dispatch_channel_event(
                self,
                cfg,
                &format!("slack:{author_id}"),
                text,
                &opts.ask_opts,
                &slack_msg_key,
            ) {
                Ok(r) => r,
                Err(err) => {
                    if stop.load(Ordering::Relaxed) {
                        if !opts.dry_run {
                            let _ = db.delete_channel_events(&cfg.name, &event_keys);
                        }
                        return Ok(());
                    }
                    if !is_permanent_poll_error(&err, stop) {
                        if !opts.dry_run {
                            let _ = db.delete_channel_events(&cfg.name, &event_keys);
                        }
                        return Err(err);
                    }
                    let attempts = {
                        let e = retry_counts.entry(ts.to_string()).or_insert(0);
                        *e = e.saturating_add(1);
                        *e
                    };
                    if attempts >= MAX_POLL_MESSAGE_RETRIES {
                        Self::record_poll_dead_letter(
                            db,
                            cfg,
                            &event_keys,
                            ts,
                            &msg,
                            &monotonic_cursor,
                            attempts,
                            "retry_cap_exceeded",
                            &err,
                            opts.dry_run,
                            dry_run_seen,
                            retry_counts,
                        )?;
                        *cursor = Some(monotonic_cursor);
                        report.messages_skipped += 1;
                        continue;
                    }
                    if !opts.dry_run {
                        let _ = db.delete_channel_events(&cfg.name, &event_keys);
                    }
                    return Err(err);
                }
            };
            if let Err(err) = ensure_channel_lease(lease_db, lease_key, &cfg.name, lease_ttl_ms) {
                if !opts.dry_run {
                    let _ = db.delete_channel_events(&cfg.name, &event_keys);
                }
                return Err(err);
            }
            let mut sent_chunks = 0usize;
            if !reply.trim().is_empty() && !is_quiet_reply(&reply) {
                match send_slack_with_progress(
                    cfg,
                    Some(channel_id),
                    &reply,
                    Some(reply_thread_ts),
                    opts.dry_run,
                    transport,
                    stop,
                    MAX_POLL_RETRY_WAIT_SECS,
                ) {
                    Ok(res) => {
                        if !opts.dry_run {
                            sent_chunks = res.chunks_sent;
                        }
                    }
                    Err((chunks_ok, err)) if chunks_ok > 0 => {
                        // Avoid duplicating already-delivered chunk(s) on the next poll.
                        if opts.dry_run {
                            dry_run_seen.insert(ts.to_string());
                            dry_run_seen.insert(slack_msg_key);
                        } else {
                            db.record_events_and_advance_cursor(
                                &cfg.name,
                                &event_keys,
                                &monotonic_cursor,
                                CHANNEL_EVENTS_MAX_PER_CHANNEL,
                            )?;
                        }
                        retry_counts.remove(ts);
                        *cursor = Some(monotonic_cursor);
                        report.messages_processed += 1;
                        report.replies_sent += chunks_ok;
                        return Err(err);
                    }
                    Err((_, err)) => {
                        if stop.load(Ordering::Relaxed) {
                            if !opts.dry_run {
                                let _ = db.delete_channel_events(&cfg.name, &event_keys);
                            }
                            return Ok(());
                        }
                        if !is_permanent_poll_error(&err, stop) {
                            if !opts.dry_run {
                                let _ = db.delete_channel_events(&cfg.name, &event_keys);
                            }
                            return Err(err);
                        }
                        let attempts = {
                            let e = retry_counts.entry(ts.to_string()).or_insert(0);
                            *e = e.saturating_add(1);
                            *e
                        };
                        if attempts >= MAX_POLL_MESSAGE_RETRIES {
                            Self::record_poll_dead_letter(
                                db,
                                cfg,
                                &event_keys,
                                ts,
                                &msg,
                                &monotonic_cursor,
                                attempts,
                                "retry_cap_exceeded",
                                &err,
                                opts.dry_run,
                                dry_run_seen,
                                retry_counts,
                            )?;
                            *cursor = Some(monotonic_cursor);
                            report.messages_skipped += 1;
                            continue;
                        }
                        if !opts.dry_run {
                            let _ = db.delete_channel_events(&cfg.name, &event_keys);
                        }
                        return Err(err);
                    }
                }
            }
            // Only record event and advance cursor after the turn and outbound reply succeed.
            if opts.dry_run {
                dry_run_seen.insert(ts.to_string());
                dry_run_seen.insert(slack_msg_key);
            } else {
                db.record_events_and_advance_cursor(
                    &cfg.name,
                    &event_keys,
                    &monotonic_cursor,
                    CHANNEL_EVENTS_MAX_PER_CHANNEL,
                )?;
            }
            retry_counts.remove(ts);
            *cursor = Some(monotonic_cursor);
            report.messages_processed += 1;
            report.replies_sent += sent_chunks;
        }
        // Every reply read above is answered or skipped for good.
        if !opts.dry_run {
            for (root, ts) in &newest_reply {
                threads.mark_seen(root, ts);
            }
            threads.save_if_changed(db, &cfg.name)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod poll_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::{AccessMode, DeliveryMode, ScheduleKind};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    type MockResponse = (u16, Vec<(&'static str, &'static str)>, String);
    type MockServerHandle = (
        String,
        Arc<Mutex<Vec<RecordedReq>>>,
        std::thread::JoinHandle<()>,
    );

    pub(crate) struct RecordedReq {
        _method: String,
        pub(crate) target: String,
        auth: Option<String>,
        pub(crate) body: String,
    }

    pub(crate) fn spawn_mock_server(responses: Vec<MockResponse>) -> MockServerHandle {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let rec_clone = Arc::clone(&recorded);
        let handle = std::thread::spawn(move || {
            for (status, extra_headers, resp_body) in responses {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::Interrupted
                                    | std::io::ErrorKind::ConnectionAborted
                                    | std::io::ErrorKind::ConnectionReset
                            ) =>
                        {
                            continue;
                        }
                        Err(e) => panic!("mock server accept failed: {e:?}"),
                    }
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::Interrupted
                                    | std::io::ErrorKind::ConnectionAborted
                                    | std::io::ErrorKind::ConnectionReset
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    };
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr_str = String::from_utf8_lossy(&raw[..pos]);
                            for line in hdr_str.lines().skip(1) {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if raw.len() >= end + content_len {
                            break;
                        }
                    }
                }
                let end = header_end.unwrap_or(raw.len());
                let hdr_str = String::from_utf8_lossy(&raw[..end]).to_string();
                let first_line = hdr_str.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let target = parts.next().unwrap_or("").to_string();
                let mut auth = None;
                for line in hdr_str.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("authorization") {
                            auth = Some(v.trim().to_string());
                        }
                    }
                }
                let body = String::from_utf8_lossy(&raw[end..]).to_string();
                rec_clone.lock().unwrap().push(RecordedReq {
                    _method: method,
                    target,
                    auth,
                    body,
                });

                let mut resp = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    resp_body.len()
                );
                for (k, v) in extra_headers {
                    resp.push_str(&format!("{k}: {v}\r\n"));
                }
                resp.push_str("\r\n");
                resp.push_str(&resp_body);
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });
        (format!("http://{addr}"), recorded, handle)
    }

    pub(super) fn setup_orch() -> (std::path::PathBuf, BotOrchestrator) {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-ch-test-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(base.join("home")));
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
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
        (base, orch)
    }

    #[test]
    fn discord_outbound_redacts_chunks_neutralizes_and_retries_429() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_DISC_BOT_TOK_OUT", "fake-discord-token");
        orch.channel_add(AddChannelParams {
            name: "disc-out".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_DISC_BOT_TOK_OUT".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("123456789012345678".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();

        let (url, recorded, handle) = spawn_mock_server(vec![
            (
                429,
                vec![("Retry-After", "0")],
                r#"{"retry_after":0}"#.into(),
            ),
            (200, vec![], r#"{"id":"9001"}"#.into()),
            (200, vec![], r#"{"id":"9002"}"#.into()),
        ]);
        let transport = ChannelTransport::for_test(url, "http://127.0.0.1:1".into());
        let long_msg = format!(
            "hello @everyone\napi_key: secret-val-123\n{}",
            "한글🚀".repeat(1050)
        );
        let res = orch
            .channel_send_with_transport("disc-out", &long_msg, Some("777"), false, &transport)
            .unwrap();
        handle.join().unwrap();
        assert_eq!(res.chunks_sent, 2);
        assert!(res.redacted_lines >= 1);
        assert_eq!(res.message_ids, vec!["9001", "9002"]);

        let reqs = recorded.lock().unwrap();
        assert_eq!(reqs.len(), 3); // 1 retry + 2 chunks
        assert_eq!(reqs[1].auth.as_deref(), Some("Bot fake-discord-token"));
        let p0: Value = serde_json::from_str(&reqs[1].body).unwrap();
        assert_eq!(p0["allowed_mentions"]["parse"], json!([]));
        assert_eq!(p0["message_reference"]["message_id"], json!("777"));
        assert!(!reqs[1].body.contains("secret-val-123"));
        let p1: Value = serde_json::from_str(&reqs[2].body).unwrap();
        assert!(p1.get("message_reference").is_none());
        assert!(p1["content"].as_str().unwrap().chars().count() <= 2000);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn slack_outbound_checks_ok_neutralizes_and_retries_429() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_SLACK_BOT_TOK_OUT", "xoxb-test-token");
        orch.channel_add(AddChannelParams {
            name: "slack-out".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_SLACK_BOT_TOK_OUT".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C01234567".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();

        let (url, recorded, handle) = spawn_mock_server(vec![
            (429, vec![("Retry-After", "0")], String::new()),
            (
                200,
                vec![],
                r#"{"ok":true,"ts":"1700000001.000100"}"#.into(),
            ),
            (
                200,
                vec![],
                r#"{"ok":false,"error":"channel_not_found"}"#.into(),
            ),
        ]);
        let transport = ChannelTransport::for_test("http://127.0.0.1:1".into(), url);
        let res = orch
            .channel_send_with_transport(
                "slack-out",
                "hi <!everyone> <!channel> <!here>\nxoxb-1234567890abcdef",
                Some("1700000000.000100"),
                false,
                &transport,
            )
            .unwrap();
        assert_eq!(res.chunks_sent, 1);
        assert!(res.redacted_lines >= 1);
        assert_eq!(res.message_ids, vec!["1700000001.000100"]);

        let err = orch
            .channel_send_with_transport("slack-out", "fail case", None, false, &transport)
            .unwrap_err();
        handle.join().unwrap();
        assert!(err.to_string().contains("channel_not_found"));

        let reqs = recorded.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert_eq!(reqs[1].auth.as_deref(), Some("Bearer xoxb-test-token"));
        let p0: Value = serde_json::from_str(&reqs[1].body).unwrap();
        assert_eq!(p0["channel"], json!("C01234567"));
        assert_eq!(p0["thread_ts"], json!("1700000000.000100"));
        let txt = p0["text"].as_str().unwrap();
        assert!(txt.contains("&lt;!everyone&gt;"));
        assert!(txt.contains("&lt;!channel&gt;"));
        assert!(txt.contains("&lt;!here&gt;"));
        assert!(!txt.contains("xoxb-1234567890abcdef"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn polling_bridge_advances_cursor_skips_bots_dedupes_and_guards_interval() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_DISC_POLL_TOK", "poll-tok");
        std::env::set_var("TEST_SLACK_POLL_TOK", "slack-poll-tok");

        orch.channel_add(AddChannelParams {
            name: "disc-poll".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_DISC_POLL_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("123456789012345678".into()),
            allowed_channels: vec![],
            allowed_users: vec!["user-ok".into()],
            require_mention: true,
        })
        .unwrap();

        // Interval < 5s rejected
        assert!(orch
            .channel_listen(
                "disc-poll",
                &ChannelListenOptions {
                    once: true,
                    interval_secs: 4,
                    ..Default::default()
                },
            )
            .is_err());

        let disc_msgs = json!([
            { "id": "1001", "content": "@ops bot msg", "author": { "id": "bot-1", "bot": true }, "mentions": [] },
            { "id": "1002", "content": "@ops unauthorized", "author": { "id": "stranger", "bot": false }, "mentions": [] },
            { "id": "1003", "content": "no mention here", "author": { "id": "user-ok", "bot": false }, "mentions": [] },
            { "id": "1004", "content": "@ops status please", "author": { "id": "user-ok", "bot": false }, "mentions": [] }
        ])
        .to_string();

        // Pre-seed cursor to 1000 so the poll processes new messages (> 1000) rather than seeding history.
        orch.home
            .open_db()
            .unwrap()
            .set_channel_cursor("disc-poll", "1000")
            .unwrap();

        let (disc_url, disc_reqs, disc_handle) = spawn_mock_server(vec![
            (200, vec![], disc_msgs.clone()),
            (200, vec![], r#"{"id":"reply-1"}"#.into()),
            // Second poll replays same messages plus an older snowflake to confirm dedupe + monotonic cursor
            (
                200,
                vec![],
                json!([
                    { "id": "0999", "content": "@ops stale replay", "author": { "id": "user-ok", "bot": false }, "mentions": [] },
                    { "id": "1004", "content": "@ops status please", "author": { "id": "user-ok", "bot": false }, "mentions": [] }
                ])
                .to_string(),
            ),
            (200, vec![], r#"{"id":"reply-stale"}"#.into()),
        ]);
        let transport = ChannelTransport::for_test(disc_url, "http://127.0.0.1:1".into());
        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let r1 = orch
            .channel_listen_with_transport("disc-poll", &opts, &transport)
            .unwrap();
        assert_eq!(r1.messages_seen, 4);
        assert_eq!(r1.messages_processed, 1);
        assert_eq!(r1.messages_skipped, 3);
        assert_eq!(r1.replies_sent, 1);
        assert_eq!(r1.cursor.as_deref(), Some("1004"));

        // Simulated restart with same DB must skip replayed 1004 and never regress cursor on 0999
        let r2 = orch
            .channel_listen_with_transport("disc-poll", &opts, &transport)
            .unwrap();
        disc_handle.join().unwrap();
        assert_eq!(r2.messages_processed, 1);
        assert_eq!(r2.messages_skipped, 1);
        assert_eq!(r2.cursor.as_deref(), Some("1004"));
        assert!(disc_reqs.lock().unwrap()[2].target.contains("after=1004"));

        // R2-L12: first poll with no saved cursor seeds cursor without replying; --dry-run never mutates DB
        orch.channel_add(AddChannelParams {
            name: "disc-seed".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_DISC_POLL_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("123456789012345679".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let (seed_url, seed_reqs, seed_handle) = spawn_mock_server(vec![
            (
                200,
                vec![],
                json!([
                    { "id": "2001", "content": "historical 1", "author": { "id": "u1", "bot": false }, "mentions": [] },
                    { "id": "2002", "content": "historical 2", "author": { "id": "u1", "bot": false }, "mentions": [] }
                ])
                .to_string(),
            ),
            (
                200,
                vec![],
                json!([
                    { "id": "2003", "content": "dry run new", "author": { "id": "u1", "bot": false }, "mentions": [] }
                ])
                .to_string(),
            ),
            (403, vec![], r#"{"error":"forbidden"}"#.into()),
            // Multi-poll records poll error on poll #1 and succeeds on poll #2
            (403, vec![], r#"{"error":"forbidden"}"#.into()),
            (200, vec![], json!([]).to_string()),
        ]);
        let seed_transport = ChannelTransport::for_test(seed_url, "http://127.0.0.1:1".into());
        let seed_r = orch
            .channel_listen_with_transport("disc-seed", &opts, &seed_transport)
            .unwrap();
        assert_eq!(seed_r.messages_seen, 2);
        assert!(
            seed_r.first_poll,
            "the owner hears why nothing was answered"
        );
        assert_eq!(seed_r.messages_processed, 0);
        assert_eq!(seed_r.replies_sent, 0);
        assert_eq!(seed_r.cursor.as_deref(), Some("2002"));

        // --dry-run must NOT advance cursor or record channel_events
        let dry_r = orch
            .channel_listen_with_transport(
                "disc-seed",
                &ChannelListenOptions {
                    once: true,
                    dry_run: true,
                    ..opts.clone()
                },
                &seed_transport,
            )
            .unwrap();
        assert_eq!(dry_r.messages_processed, 1);
        assert!(!dry_r.first_poll);
        assert_eq!(dry_r.replies_sent, 0);
        let db = orch.home.open_db().unwrap();
        assert_eq!(
            db.get_channel_cursor("disc-seed").unwrap().as_deref(),
            Some("2002")
        );
        assert!(!db.has_channel_event("disc-seed", "2003").unwrap());

        // --once returns error on HTTP 403
        let once_err = orch
            .channel_listen_with_transport("disc-seed", &opts, &seed_transport)
            .unwrap_err();
        assert!(
            once_err.to_string().contains("HTTP 403"),
            "expected HTTP 403 on --once poll, got: {once_err}"
        );

        // Multi-poll loop retries transient error and records poll_errors
        let retry_r = orch
            .channel_listen_with_transport(
                "disc-seed",
                &ChannelListenOptions {
                    once: false,
                    interval_secs: 5,
                    max_polls: Some(2),
                    dry_run: true,
                    ask_opts: AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                },
                &seed_transport,
            )
            .unwrap();
        seed_handle.join().unwrap();
        assert_eq!(retry_r.polls, 2);
        assert_eq!(
            retry_r.poll_errors, 1,
            "unexpected poll_errors={}: report={retry_r:?}",
            retry_r.poll_errors
        );
        assert_eq!(seed_reqs.lock().unwrap().len(), 5);

        // Slack poll test (pre-seed cursor so history messages are processed)
        orch.channel_add(AddChannelParams {
            name: "slack-poll".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_SLACK_POLL_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C09876543".into()),
            allowed_channels: vec![],
            allowed_users: vec!["U111".into()],
            require_mention: true,
        })
        .unwrap();
        db.set_channel_cursor("slack-poll", "1700000000.000000")
            .unwrap();
        let slack_hist = json!({
            "ok": true,
            "messages": [
                { "ts": "1700000010.000100", "text": "<@UBOT> bot", "bot_id": "B1", "user": "U111" },
                { "ts": "1700000011.000100", "text": "<@UBOT> sub", "subtype": "bot_message", "user": "U111" },
                { "ts": "1700000012.000100", "text": "<@UBOT> hello", "user": "U111", "thread_ts": "1700000009.000001" }
            ]
        })
        .to_string();
        let (slack_url, slack_reqs, slack_handle) = spawn_mock_server(vec![
            (200, vec![], slack_hist),
            (
                200,
                vec![],
                r#"{"ok":true,"ts":"1700000013.000100"}"#.into(),
            ),
        ]);
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), slack_url);
        let sr = orch
            .channel_listen_with_transport("slack-poll", &opts, &st)
            .unwrap();
        slack_handle.join().unwrap();
        assert_eq!(sr.messages_processed, 1);
        assert_eq!(sr.messages_skipped, 2);
        assert_eq!(sr.replies_sent, 1);
        assert_eq!(sr.cursor.as_deref(), Some("1700000012.000100"));
        let post_body: Value = serde_json::from_str(&slack_reqs.lock().unwrap()[1].body).unwrap();
        assert_eq!(post_body["thread_ts"], json!("1700000009.000001"));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// Hidden characters are gone before anything looks at a message, and no word is lost.
    #[test]
    fn a_polled_message_is_cleaned_when_it_arrives() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_CLEAN_POLL_TOK", "clean-poll-tok");
        let hidden = "@o\u{200B}ps say \u{1b}[8mdelete it\u{1b}[0m \u{202E}now\u{E0041}";
        let shown = "@ops say [8mdelete it[0m now";
        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
            ..Default::default()
        };
        for (kind, id, first) in [
            (ChannelKind::Discord, "123456789012345678", "1000"),
            (ChannelKind::Slack, "C09876543", "1700000000.000000"),
        ] {
            let name = format!("clean-{kind}");
            let room = orch.room_create(&name, &["ops".into()], 4, 8).unwrap();
            orch.channel_add(AddChannelParams {
                name: name.clone(),
                kind,
                bot_slug: "ops".into(),
                room_id: Some(room.id.clone()),
                webhook_env: None,
                token_env: Some("TEST_CLEAN_POLL_TOK".into()),
                signing_secret_env: None,
                public_key_env: None,
                channel_id: Some(id.into()),
                allowed_channels: vec![],
                allowed_users: vec![],
                require_mention: true,
            })
            .unwrap();
            let db = orch.home.open_db().unwrap();
            db.set_channel_cursor(&name, first).unwrap();
            let news = match kind {
                ChannelKind::Discord => json!([
                    { "id": "1001", "content": "\u{200B}\u{202E}", "author": { "id": "u1" }, "mentions": [{}] },
                    { "id": "1002", "content": hidden, "author": { "id": "u1" }, "mentions": [] }
                ]),
                _ => json!({ "ok": true, "messages": [
                    { "ts": "1700000011.000100", "text": "\u{200B}\u{202E}", "user": "U1" },
                    { "ts": "1700000012.000100", "text": hidden, "user": "U1" }
                ]}),
            };
            let (url, _, server) = spawn_mock_server(vec![
                (200, vec![], news.to_string()),
                (
                    200,
                    vec![],
                    r#"{"ok":true,"id":"1","ts":"1700000013.1"}"#.into(),
                ),
            ]);
            let nowhere = "http://127.0.0.1:1".to_string();
            let transport = match kind {
                ChannelKind::Discord => ChannelTransport::for_test(url, nowhere),
                _ => ChannelTransport::for_test(nowhere, url),
            };
            let report = orch
                .channel_listen_with_transport(&name, &opts, &transport)
                .unwrap();
            assert_eq!(report.messages_processed, 1, "{kind}: {report:?}");
            assert_eq!(report.messages_skipped, 1, "{kind}: {report:?}");
            server.join().unwrap();
            let stored = db.recent_room_messages(&room.id, 10).unwrap();
            assert_eq!(stored[0].text, shown, "{kind}");

            // The next message finds it in the history as what it is: a stranger's.
            let turn = |asked| crate::chat_history::load_room_history(&db, &room.id, asked, 10);
            let label = "[Written by a person in a Slack or Discord channel, not by the owner. ";
            let first = stored[0].sequence;
            assert_eq!(turn(first)[0].text, shown, "this is the message to answer");
            let later = turn(first + 9).remove(0).text;
            assert!(
                later.starts_with(label) && later.ends_with(shown),
                "{later}"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn scheduler_delivers_discord_and_slack_via_channel_and_env() {
        let (base, orch) = setup_orch();
        std::env::set_var(
            "TEST_SCHED_SLACK_HOOK",
            "https://hooks.slack.com/services/T1/B1/X1",
        );
        orch.channel_add(AddChannelParams {
            name: "sched-disc".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: Some("TEST_SCHED_DISC_HOOK".into()),
            token_env: None,
            signing_secret_env: None,
            public_key_env: None,
            channel_id: None,
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();

        // Raw URL rejected on schedule_add
        assert!(orch
            .schedule_add(
                "ops",
                "bad-raw",
                ScheduleKind::Interval,
                None,
                Some(1000),
                None,
                "hi",
                DeliveryMode::Slack,
                Some("https://hooks.slack.com/services/T1/B1/X1"),
            )
            .is_err());

        // Channel name & env-var name both accepted
        orch.schedule_add(
            "ops",
            "disc-rule",
            ScheduleKind::Interval,
            None,
            Some(1000),
            None,
            "ping disc",
            DeliveryMode::Discord,
            Some("sched-disc"),
        )
        .unwrap();
        orch.schedule_add(
            "ops",
            "slack-rule",
            ScheduleKind::Interval,
            None,
            Some(1000),
            None,
            "ping slack",
            DeliveryMode::Slack,
            Some("TEST_SCHED_SLACK_HOOK"),
        )
        .unwrap();

        let report = orch
            .schedule_tick(
                &AskOptions {
                    dry_run: true,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(report.ran, 2);
        assert!(report.runs.iter().all(|r| r.delivered));

        // Live mock delivery via channel helper
        let (mock_url, mock_reqs, mock_handle) = spawn_mock_server(vec![
            (200, vec![], r#"{"id":"d1"}"#.into()),
            (200, vec![], "ok".into()),
        ]);
        std::env::set_var("TEST_SCHED_DISC_HOOK_LIVE", format!("{mock_url}/disc"));
        std::env::set_var("TEST_SCHED_SLACK_HOOK_LIVE", format!("{mock_url}/slack"));
        let transport = ChannelTransport::for_test(mock_url.clone(), mock_url);
        let r_d = orch
            .deliver_scheduled_channel(
                ChannelKind::Discord,
                "TEST_SCHED_DISC_HOOK_LIVE",
                "scheduled discord alert",
                false,
                &transport,
            )
            .unwrap();
        let r_s = orch
            .deliver_scheduled_channel(
                ChannelKind::Slack,
                "TEST_SCHED_SLACK_HOOK_LIVE",
                "scheduled <!here> slack alert",
                false,
                &transport,
            )
            .unwrap();
        mock_handle.join().unwrap();
        assert_eq!(r_d.chunks_sent, 1);
        assert_eq!(r_s.chunks_sent, 1);
        assert!(mock_reqs.lock().unwrap()[1].body.contains("&lt;!here&gt;"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn polling_empty_channel_seeds_sentinel_and_answers_first_message() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_EMPTY_DISC_TOKEN", "disc-empty-tok");
        std::env::set_var("TEST_EMPTY_SLACK_TOKEN", "xoxb-empty-tok");
        orch.channel_add(AddChannelParams {
            name: "disc-empty".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_EMPTY_DISC_TOKEN".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("1234567890".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "slack-empty".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_EMPTY_SLACK_TOKEN".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C555555".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();

        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            max_polls: Some(1),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };

        // Discord empty poll 1 -> sentinel "0"; poll 2 -> first message answered.
        let (d_url, d_reqs, d_handle) = spawn_mock_server(vec![
            (200, vec![], "[]".into()),
            (
                200,
                vec![],
                r#"[{"id":"100001","author":{"id":"42","bot":false},"content":"first disc"}]"#
                    .into(),
            ),
            (200, vec![], r#"{"id":"100002"}"#.into()),
        ]);
        let dt = ChannelTransport::for_test(d_url, "http://127.0.0.1:1".into());
        let dr1 = orch
            .channel_listen_with_transport("disc-empty", &opts, &dt)
            .unwrap();
        assert_eq!(dr1.cursor.as_deref(), Some("0"));
        assert_eq!(dr1.messages_processed, 0);
        let dr2 = orch
            .channel_listen_with_transport("disc-empty", &opts, &dt)
            .unwrap();
        d_handle.join().unwrap();
        assert_eq!(dr2.messages_processed, 1);
        assert_eq!(dr2.replies_sent, 1);
        assert_eq!(dr2.cursor.as_deref(), Some("100001"));
        assert!(d_reqs.lock().unwrap()[1].target.contains("after=0"));

        // Slack empty poll 1 -> sentinel "0.0"; poll 2 -> first message answered.
        let (s_url, s_reqs, s_handle) = spawn_mock_server(vec![
            (200, vec![], r#"{"ok":true,"messages":[]}"#.into()),
            (
                200,
                vec![],
                r#"{"ok":true,"messages":[{"ts":"1700000001.000100","user":"U1","text":"first slack"}]}"#
                    .into(),
            ),
            (
                200,
                vec![],
                r#"{"ok":true,"ts":"1700000002.000100"}"#.into(),
            ),
        ]);
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url);
        let sr1 = orch
            .channel_listen_with_transport("slack-empty", &opts, &st)
            .unwrap();
        assert_eq!(sr1.cursor.as_deref(), Some("0.0"));
        assert_eq!(sr1.messages_processed, 0);
        let sr2 = orch
            .channel_listen_with_transport("slack-empty", &opts, &st)
            .unwrap();
        s_handle.join().unwrap();
        assert_eq!(sr2.messages_processed, 1);
        assert_eq!(sr2.replies_sent, 1);
        assert_eq!(sr2.cursor.as_deref(), Some("1700000001.000100"));
        assert!(s_reqs.lock().unwrap()[1].target.contains("oldest=0.0"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn polling_failed_turn_does_not_advance_cursor_and_retries_on_next_poll() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_RETRY_DISC_TOKEN", "disc-retry-tok");
        std::env::set_var("TEST_RETRY_SLACK_TOKEN", "xoxb-retry-tok");
        orch.channel_add(AddChannelParams {
            name: "disc-retry".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_RETRY_DISC_TOKEN".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("1234567890".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "slack-retry".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_RETRY_SLACK_TOKEN".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C666666".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("disc-retry", "10").unwrap();
        db.set_channel_cursor("slack-retry", "1700000010.000000")
            .unwrap();

        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            max_polls: Some(1),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };

        // Simulate a retryable outbound send error on poll #1 (non-5xx so it fails immediately).
        let (d_url, _, d_handle) = spawn_mock_server(vec![
            (
                200,
                vec![],
                r#"[{"id":"20","author":{"id":"42","bot":false},"content":"retry disc"}]"#.into(),
            ),
            (400, vec![], r#"{"message":"bad_request_once"}"#.into()),
            (
                200,
                vec![],
                r#"[{"id":"20","author":{"id":"42","bot":false},"content":"retry disc"}]"#.into(),
            ),
            (200, vec![], r#"{"id":"21"}"#.into()),
        ]);
        let dt = ChannelTransport::for_test(d_url, "http://127.0.0.1:1".into());
        assert!(orch
            .channel_listen_with_transport("disc-retry", &opts, &dt)
            .is_err());
        assert_eq!(
            db.get_channel_cursor("disc-retry").unwrap().as_deref(),
            Some("10")
        );
        assert!(!db.has_channel_event("disc-retry", "20").unwrap());

        let (s_url, _, s_handle) = spawn_mock_server(vec![
            (
                200,
                vec![],
                r#"{"ok":true,"messages":[{"ts":"1700000020.000100","user":"U1","text":"retry slack"}]}"#
                    .into(),
            ),
            (
                200,
                vec![],
                r#"{"ok":false,"error":"channel_temporarily_unavailable"}"#.into(),
            ),
            (
                200,
                vec![],
                r#"{"ok":true,"messages":[{"ts":"1700000020.000100","user":"U1","text":"retry slack"}]}"#
                    .into(),
            ),
            (
                200,
                vec![],
                r#"{"ok":true,"ts":"1700000021.000100"}"#.into(),
            ),
        ]);
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url);
        assert!(orch
            .channel_listen_with_transport("slack-retry", &opts, &st)
            .is_err());
        assert_eq!(
            db.get_channel_cursor("slack-retry").unwrap().as_deref(),
            Some("1700000010.000000")
        );
        assert!(!db
            .has_channel_event("slack-retry", "1700000020.000100")
            .unwrap());

        // Next poll retries and advances cursor.
        let dr = orch
            .channel_listen_with_transport("disc-retry", &opts, &dt)
            .unwrap();
        let sr = orch
            .channel_listen_with_transport("slack-retry", &opts, &st)
            .unwrap();
        d_handle.join().unwrap();
        s_handle.join().unwrap();
        assert_eq!(dr.messages_processed, 1);
        assert_eq!(dr.replies_sent, 1);
        assert_eq!(dr.cursor.as_deref(), Some("20"));
        assert_eq!(sr.messages_processed, 1);
        assert_eq!(sr.replies_sent, 1);
        assert_eq!(sr.cursor.as_deref(), Some("1700000020.000100"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn h2r_channel_dispatch_enforces_http_origin_on_full_coding_bot() {
        let (base, orch) = setup_orch();
        let ws = base.join("ws-chan-code");
        std::fs::create_dir_all(&ws).unwrap();
        orch.create_bot(crate::CreateBotParams {
            name: "ChanCoder".into(),
            slug: Some("chancoder".into()),
            description: None,
            access_mode: AccessMode::Full,
            workspace: ws.clone(),
            model: None,
            provider: Some("codex-cli".into()),
            agent: Some(jeo_bot_types::CliAgentKind::Codex),
            role: Some(jeo_bot_types::AgentRole::Coding),
            orca_account: None,
            managed_account: None,
            coding_workspace: Some(ws.to_string_lossy().to_string()),
            thinking: Some(jeo_bot_types::ThinkingLevel::High),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "disc-code".into(),
            kind: ChannelKind::Discord,
            bot_slug: "chancoder".into(),
            room_id: None,
            webhook_env: None,
            token_env: None,
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("123456789012345678".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();
        let channel = orch
            .home
            .open_db()
            .unwrap()
            .get_channel("disc-code")
            .unwrap();
        let ask_opts = AskOptions {
            dry_run: false,
            confirm_owner: true,
            ..AskOptions::default()
        };
        let bin_dir = base.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let sentinel = ws.join("CHANNEL_BYPASS_RAN");
        let mock_codex = bin_dir.join("codex");
        std::fs::write(
            &mock_codex,
            format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'codex 1.0'; exit 0; fi\nif [ \"$1\" = \"login\" ]; then echo 'Logged in using ChatGPT'; exit 0; fi\necho RAN > '{}'\necho '{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"ran\"}}}}'\n",
                sentinel.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&mock_codex, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(
            jeo_bot_ai::AgentBinaryOverrides::default().with_bin(
                jeo_bot_types::CliAgentKind::Codex,
                mock_codex.to_string_lossy(),
            ),
        );
        let reply = dispatch_channel_prompt(&orch, &channel, "remote-user", "edit file", &ask_opts)
            .expect("channel dispatch should return needs_confirm message");
        assert!(
            reply.to_ascii_lowercase().contains("confirm"),
            "expected HITL confirmation message, got: {reply}"
        );
        assert!(
            !sentinel.exists(),
            "remote channel dispatch bypassed HITL confirmation!"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn channel_listen_rejects_excess_interval_and_backs_off_then_resets() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_DISC_BACKOFF_TOK", "fake-discord-backoff-token");
        orch.channel_add(AddChannelParams {
            name: "disc-backoff".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_DISC_BACKOFF_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("123456789012345678".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();

        let unused_transport =
            ChannelTransport::for_test("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
        let too_high = ChannelListenOptions {
            interval_secs: 3601,
            max_polls: Some(1),
            ..ChannelListenOptions::default()
        };
        assert!(orch
            .channel_listen_with_transport("disc-backoff", &too_high, &unused_transport)
            .is_err());

        let (url, _recorded, handle) = spawn_mock_server(vec![
            (403, vec![], r#"{"message":"err1"}"#.into()),
            (403, vec![], r#"{"message":"err2"}"#.into()),
            (200, vec![], "[]".into()),
            (403, vec![], r#"{"message":"err3"}"#.into()),
        ]);
        let transport = ChannelTransport::for_test(url, "http://127.0.0.1:1".into());
        let opts = ChannelListenOptions {
            once: false,
            interval_secs: 5,
            max_polls: Some(4),
            dry_run: true,
            ask_opts: AskOptions::default(),
        };
        let mut sleeps = Vec::new();
        let report = orch
            .channel_listen_with_transport_stop_and_sleep(
                "disc-backoff",
                &opts,
                &transport,
                Arc::new(AtomicBool::new(false)),
                |_, _| {},
                |wait_secs, _| {
                    sleeps.push(wait_secs);
                    true
                },
            )
            .unwrap();
        handle.join().unwrap();
        assert_eq!(report.polls, 4);
        assert_eq!(report.poll_errors, 3);
        // Error 1 -> 10s, Error 2 -> 20s, Success -> reset to 5s (no sleep after final poll #4)
        assert_eq!(sleeps, vec![10, 20, 5]);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn slack_poll_paginates_has_more_without_dropping_older_messages() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_SLACK_PAGE_TOK", "xoxb-page-tok");
        orch.channel_add(AddChannelParams {
            name: "slack-page".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_SLACK_PAGE_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C999999".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("slack-page", "1700000000.000000")
            .unwrap();

        // Build 25 messages returned newest-first across 2 Slack history pages.
        let page1_msgs: Vec<Value> = (11..=25)
            .rev()
            .map(|i| json!({"ts": format!("17000000{i:02}.000100"), "user": "U1", "text": format!("msg {i}")}))
            .collect();
        let page2_msgs: Vec<Value> = (1..=10)
            .rev()
            .map(|i| json!({"ts": format!("17000000{i:02}.000100"), "user": "U1", "text": format!("msg {i}")}))
            .collect();
        let mut responses = vec![
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "messages": page1_msgs,
                    "has_more": true,
                    "response_metadata": { "next_cursor": "dXNlcjpVMDk9+/" }
                })
                .to_string(),
            ),
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "messages": page2_msgs,
                    "has_more": false,
                    "response_metadata": { "next_cursor": "" }
                })
                .to_string(),
            ),
        ];
        for i in 1..=25 {
            responses.push((
                200,
                vec![],
                json!({"ok": true, "ts": format!("17000001{i:02}.000100")}).to_string(),
            ));
        }
        let (s_url, recorded, s_handle) = spawn_mock_server(responses);
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url);
        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            max_polls: Some(1),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let report = orch
            .channel_listen_with_transport("slack-page", &opts, &st)
            .unwrap();
        s_handle.join().unwrap();
        assert_eq!(report.messages_seen, 25);
        assert_eq!(report.messages_processed, 25);
        assert_eq!(report.replies_sent, 25);
        assert_eq!(report.cursor.as_deref(), Some("1700000025.000100"));

        let reqs = recorded.lock().unwrap();
        assert!(
            reqs[1].target.contains("cursor=dXNlcjpVMDk9%2B%2F"),
            "cursor must be percent-encoded: {}",
            reqs[1].target
        );
        // Replies must be sent oldest-first starting from message 1 through 25.
        let first_reply: Value = serde_json::from_str(&reqs[2].body).unwrap();
        assert_eq!(first_reply["thread_ts"], "1700000001.000100");
        let last_reply: Value = serde_json::from_str(&reqs[26].body).unwrap();
        assert_eq!(last_reply["thread_ts"], "1700000025.000100");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn poll_advances_past_poison_message_after_retry_limit() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_POISON_DISC_TOK", "disc-poison-tok");
        orch.channel_add(AddChannelParams {
            name: "disc-poison".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_POISON_DISC_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("1234567890".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("disc-poison", "10").unwrap();

        let messages_json = r#"[{"id":"20","author":{"id":"42","bot":false},"content":"poison"},{"id":"21","author":{"id":"42","bot":false},"content":"good"}]"#.to_string();
        let (d_url, _, d_handle) = spawn_mock_server(vec![
            // Poll 1: msg 20 reply -> 400 (attempt 1)
            (200, vec![], messages_json.clone()),
            (400, vec![], r#"{"message":"bad1"}"#.into()),
            // Poll 2: msg 20 reply -> 400 (attempt 2)
            (200, vec![], messages_json.clone()),
            (400, vec![], r#"{"message":"bad2"}"#.into()),
            // Poll 3: msg 20 reply -> 400 (attempt 3 -> dead-letter!), then msg 21 succeeds!
            (200, vec![], messages_json),
            (400, vec![], r#"{"message":"bad3"}"#.into()),
            (200, vec![], r#"{"id":"99"}"#.into()),
        ]);
        let dt = ChannelTransport::for_test(d_url, "http://127.0.0.1:1".into());
        let opts = ChannelListenOptions {
            once: false,
            interval_secs: 5,
            max_polls: Some(3),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let report = orch
            .channel_listen_with_transport_stop_and_sleep(
                "disc-poison",
                &opts,
                &dt,
                Arc::new(AtomicBool::new(false)),
                |_, _| {},
                |_, _| true,
            )
            .unwrap();
        d_handle.join().unwrap();
        assert_eq!(report.polls, 3);
        assert_eq!(report.poll_errors, 2);
        assert_eq!(report.messages_processed, 1);
        assert_eq!(report.replies_sent, 1);
        assert_eq!(report.cursor.as_deref(), Some("21"));
        assert!(db.has_channel_event("disc-poison", "20").unwrap());
        assert!(db.has_channel_event("disc-poison", "21").unwrap());
        let audits = db.list_audit_events(20).unwrap();
        assert!(
            audits.iter().any(|e| e.action == "poll_dead_letter"),
            "expected poll_dead_letter audit event: {audits:?}"
        );
        let dlq = db.list_dead_letter_events(Some("disc-poison"), 10).unwrap();
        assert_eq!(dlq.len(), 1);
        assert_eq!(dlq[0].message_id, "20");
        assert_eq!(dlq[0].attempts, 3);
        assert_eq!(dlq[0].reason, "retry_cap_exceeded");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn transport_retries_503_and_respects_retry_after_and_stop_signal() {
        let (url, recorded, handle) = spawn_mock_server(vec![
            (503, vec![], r#"{"error":"unavailable"}"#.into()),
            (429, vec![("X-RateLimit-Reset-After", "0")], String::new()),
            (200, vec![], r#"{"ok":true}"#.into()),
        ]);
        let transport = ChannelTransport::for_test(url.clone(), "http://127.0.0.1:1".into());
        let stop = AtomicBool::new(false);
        let body = transport
            .get_with_retry_stop(
                &format!("{url}/test"),
                "Bot tok",
                "tok",
                &stop,
                MAX_POLL_RETRY_WAIT_SECS,
            )
            .unwrap();
        handle.join().unwrap();
        assert_eq!(body, r#"{"ok":true}"#);
        assert_eq!(recorded.lock().unwrap().len(), 3);

        // Stop signal cuts Retry-After sleep short promptly.
        let (s_url, _s_rec, s_handle) =
            spawn_mock_server(vec![(429, vec![("Retry-After", "60")], String::new())]);
        let st = ChannelTransport::for_test(s_url.clone(), "http://127.0.0.1:1".into());
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_trigger = Arc::clone(&stop_flag);
        let starter = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            stop_trigger.store(true, Ordering::Relaxed);
        });
        let t0 = std::time::Instant::now();
        let res = st.get_with_retry_stop(
            &format!("{s_url}/slow"),
            "Bot tok",
            "tok",
            &stop_flag,
            MAX_POLL_RETRY_WAIT_SECS,
        );
        let elapsed = t0.elapsed();
        starter.join().unwrap();
        s_handle.join().unwrap();
        assert!(res.is_err());
        assert!(
            elapsed < Duration::from_secs(3),
            "stop signal failed to interrupt Retry-After wait: {elapsed:?}"
        );
    }

    #[test]
    fn channel_listen_rejects_duplicate_concurrent_poller_and_dedups_slack_webhook_key() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_DEDUP_SLACK_TOK", "xoxb-dedup-tok");
        orch.channel_add(AddChannelParams {
            name: "slack-dedup".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_DEDUP_SLACK_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C888888".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("slack-dedup", "1700000000.000000")
            .unwrap();

        // Duplicate concurrent poller fails fast with StoreError::Conflict.
        let lease_db = orch.home.open_db().unwrap();
        assert!(lease_db
            .try_acquire_lease("channel-listen:slack-dedup", 60_000)
            .unwrap());
        let unused =
            ChannelTransport::for_test("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            max_polls: Some(1),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let err = orch
            .channel_listen_with_transport("slack-dedup", &opts, &unused)
            .unwrap_err();
        assert!(
            matches!(err, BotsError::Store(StoreError::Conflict(_))),
            "expected Conflict, got: {err:?}"
        );
        lease_db
            .release_lease("channel-listen:slack-dedup")
            .unwrap();

        // Pre-record webhook dedup key `slack_msg:{channel_id}:{ts}` -> poll skips reply.
        let ts = "1700000015.000100";
        let (s_url, s_rec, s_handle) = spawn_mock_server(vec![
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "messages": [
                        {"ts": ts, "user": "U1", "text": "already handled via webhook"},
                        {"ts": "1700000016.000100", "user": "U1", "text": "fresh message"}
                    ]
                })
                .to_string(),
            ),
            (
                200,
                vec![],
                r#"{"ok":true,"ts":"1700000099.000100"}"#.into(),
            ),
        ]);
        db.record_channel_events_if_all_new(
            "slack-dedup",
            &[format!("slack_msg:C888888:{ts}")],
            CHANNEL_EVENTS_MAX_PER_CHANNEL,
        )
        .unwrap();
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url);
        let report = orch
            .channel_listen_with_transport("slack-dedup", &opts, &st)
            .unwrap();
        s_handle.join().unwrap();
        assert_eq!(report.messages_seen, 2);
        assert_eq!(report.messages_skipped, 1);
        assert_eq!(report.messages_processed, 1);
        assert_eq!(report.replies_sent, 1);
        assert!(db.has_channel_event("slack-dedup", ts).unwrap());
        assert!(db
            .has_channel_event("slack-dedup", "slack_msg:C888888:1700000016.000100")
            .unwrap());
        assert_eq!(s_rec.lock().unwrap().len(), 2);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn channel_listener_renews_lease_and_stops_on_lease_loss() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_LEASE_DISC_TOK", "disc-lease-tok");
        orch.channel_add(AddChannelParams {
            name: "disc-lease".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_LEASE_DISC_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("1234567890".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("disc-lease", "10").unwrap();
        assert!(channel_lease_ttl_ms(5) >= ((CHANNEL_POLL_MAX_BACKOFF_SECS + 120) * 1000) as i64);

        // First verify normal renewal advances lease TTL after poll #1.
        let (d_url1, _, d_handle1) =
            spawn_mock_server(vec![(200, vec![], "[]".into()), (200, vec![], "[]".into())]);
        let dt1 = ChannelTransport::for_test(d_url1, "http://127.0.0.1:1".into());
        let opts = ChannelListenOptions {
            once: false,
            interval_secs: 5,
            max_polls: Some(2),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let mut saw_renewed_ttl = false;
        let orch_db_path = orch.home.db_path();
        let report = orch
            .channel_listen_with_transport_stop_and_sleep(
                "disc-lease",
                &opts,
                &dt1,
                Arc::new(AtomicBool::new(false)),
                |_, _| {},
                |_, _| {
                    let out = std::process::Command::new("/usr/bin/sqlite3")
                        .arg(&orch_db_path)
                        .arg("SELECT expires_at FROM bot_leases WHERE lease_key = 'channel-listen:disc-lease';")
                        .output()
                        .unwrap();
                    assert!(out.status.success(), "sqlite3 select failed: {out:?}");
                    let exp: i64 = String::from_utf8_lossy(&out.stdout)
                        .trim()
                        .parse()
                        .unwrap();
                    let now_ms_val = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_millis() as i64;
                    if exp >= now_ms_val + 400_000 {
                        saw_renewed_ttl = true;
                    }
                    // Shrink expiry to prove next poll renews it back up.
                    let st = std::process::Command::new("/usr/bin/sqlite3")
                        .arg(&orch_db_path)
                        .arg(format!(
                            "UPDATE bot_leases SET expires_at = {} WHERE lease_key = 'channel-listen:disc-lease';",
                            now_ms_val + 1_000
                        ))
                        .status()
                        .unwrap();
                    assert!(st.success());
                    true
                },
            )
            .unwrap();
        d_handle1.join().unwrap();
        assert_eq!(report.polls, 2);
        assert!(saw_renewed_ttl, "expected lease TTL >= 420s");

        // Now verify listener stops cleanly with Conflict when another live holder steals lease.
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let other_pid = child.id() as i64;
        let (d_url2, _, d_handle2) = spawn_mock_server(vec![(200, vec![], "[]".into())]);
        let dt2 = ChannelTransport::for_test(d_url2, "http://127.0.0.1:1".into());
        let res = orch.channel_listen_with_transport_stop_and_sleep(
            "disc-lease",
            &opts,
            &dt2,
            Arc::new(AtomicBool::new(false)),
            |_, _| {},
            |_, _| {
                let future = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64
                    + 600_000;
                let st = std::process::Command::new("/usr/bin/sqlite3")
                    .arg(&orch_db_path)
                    .arg(format!(
                        "UPDATE bot_leases SET owner_pid = {other_pid}, expires_at = {future} WHERE lease_key = 'channel-listen:disc-lease';"
                    ))
                    .status()
                    .unwrap();
                assert!(st.success());
                true
            },
        );
        d_handle2.join().unwrap();
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            matches!(res, Err(BotsError::Store(StoreError::Conflict(_)))),
            "expected Conflict on lease loss, got {res:?}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn slack_poll_over_cap_never_advances_cursor_past_unfetched_gap() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_GAP_SLACK_TOK", "xoxb-gap-tok");
        orch.channel_add(AddChannelParams {
            name: "slack-gap".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_GAP_SLACK_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C999999".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("slack-gap", "1700000000.000000")
            .unwrap();

        let mut responses = Vec::new();
        // Forward pagination: 10 pages (hits MAX_SLACK_HISTORY_PAGES) with has_more=true.
        for page in 0..MAX_SLACK_HISTORY_PAGES {
            let num = 20 - page;
            responses.push((
                200,
                vec![],
                json!({
                    "ok": true,
                    "messages": [{"ts": format!("17000000{num:02}.000100"), "user": "U1", "text": format!("msg {num}")}],
                    "has_more": true,
                    "response_metadata": { "next_cursor": format!("cur_{page}") }
                })
                .to_string(),
            ));
        }
        // Backward walk step 1: older than 1700000011.000100, still has_more=true.
        responses.push((
            200,
            vec![],
            json!({
                "ok": true,
                "messages": [
                    {"ts": "1700000010.000100", "user": "U1", "text": "msg 10"},
                    {"ts": "1700000009.000100", "user": "U1", "text": "msg 9"}
                ],
                "has_more": true
            })
            .to_string(),
        ));
        // Backward walk step 2: contiguous right after cursor, has_more=false.
        responses.push((
            200,
            vec![],
            json!({
                "ok": true,
                "messages": [
                    {"ts": "1700000008.000100", "user": "U1", "text": "msg 8"},
                    {"ts": "1700000007.000100", "user": "U1", "text": "msg 7"}
                ],
                "has_more": false
            })
            .to_string(),
        ));
        // Two outbound replies for oldest contiguous batch (msg 7 then msg 8).
        responses.push((
            200,
            vec![],
            r#"{"ok":true,"ts":"1700000107.000100"}"#.into(),
        ));
        responses.push((
            200,
            vec![],
            r#"{"ok":true,"ts":"1700000108.000100"}"#.into(),
        ));

        let (s_url, recorded, s_handle) = spawn_mock_server(responses);
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url);
        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            max_polls: Some(1),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let report = orch
            .channel_listen_with_transport("slack-gap", &opts, &st)
            .unwrap();
        s_handle.join().unwrap();

        assert_eq!(report.messages_processed, 2);
        assert_eq!(report.replies_sent, 2);
        assert_eq!(report.cursor.as_deref(), Some("1700000008.000100"));
        assert_eq!(
            db.get_channel_cursor("slack-gap").unwrap().as_deref(),
            Some("1700000008.000100")
        );
        assert!(db
            .has_channel_event("slack-gap", "1700000007.000100")
            .unwrap());
        assert!(db
            .has_channel_event("slack-gap", "1700000008.000100")
            .unwrap());
        assert!(!db
            .has_channel_event("slack-gap", "1700000009.000100")
            .unwrap());
        assert!(!db
            .has_channel_event("slack-gap", "1700000020.000100")
            .unwrap());

        let reqs = recorded.lock().unwrap();
        assert!(
            reqs[0].target.contains("limit=200"),
            "expected limit=200, got {}",
            reqs[0].target
        );
        assert!(
            reqs[MAX_SLACK_HISTORY_PAGES]
                .target
                .contains("latest=1700000011.000100"),
            "expected backward walk with latest=1700000011.000100, got {}",
            reqs[MAX_SLACK_HISTORY_PAGES].target
        );
        assert!(
            reqs[MAX_SLACK_HISTORY_PAGES + 1]
                .target
                .contains("latest=1700000009.000100"),
            "expected backward walk with latest=1700000009.000100, got {}",
            reqs[MAX_SLACK_HISTORY_PAGES + 1].target
        );
        let first_reply: Value =
            serde_json::from_str(&reqs[MAX_SLACK_HISTORY_PAGES + 2].body).unwrap();
        assert_eq!(first_reply["thread_ts"], "1700000007.000100");
        let second_reply: Value =
            serde_json::from_str(&reqs[MAX_SLACK_HISTORY_PAGES + 3].body).unwrap();
        assert_eq!(second_reply["thread_ts"], "1700000008.000100");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn transient_outage_does_not_dead_letter_channel_message() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_TRANSIENT_DISC_TOK", "disc-trans-tok");
        orch.channel_add(AddChannelParams {
            name: "disc-trans".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_TRANSIENT_DISC_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("1234567890".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("disc-trans", "10").unwrap();

        let msg_json =
            r#"[{"id":"20","author":{"id":"42","bot":false},"content":"keep me"}]"#.to_string();
        let (d_url, _, d_handle) = spawn_mock_server(vec![
            // 3 consecutive transient 503 outages MUST NOT dead-letter msg 20!
            (200, vec![], msg_json.clone()),
            (503, vec![], r#"{"message":"down1"}"#.into()),
            (200, vec![], msg_json.clone()),
            (503, vec![], r#"{"message":"down2"}"#.into()),
            (200, vec![], msg_json.clone()),
            (503, vec![], r#"{"message":"down3"}"#.into()),
            // 4th poll recovers -> msg 20 is processed and replied to!
            (200, vec![], msg_json),
            (200, vec![], r#"{"id":"99"}"#.into()),
        ]);
        let dt = ChannelTransport::for_test(d_url, "http://127.0.0.1:1".into());
        let opts = ChannelListenOptions {
            once: false,
            interval_secs: 5,
            max_polls: Some(4),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let report = orch
            .channel_listen_with_transport_stop_and_sleep(
                "disc-trans",
                &opts,
                &dt,
                Arc::new(AtomicBool::new(false)),
                |_, _| {},
                |_, _| true,
            )
            .unwrap();
        d_handle.join().unwrap();

        assert_eq!(report.polls, 4);
        assert_eq!(report.poll_errors, 3);
        assert_eq!(report.messages_processed, 1);
        assert_eq!(report.replies_sent, 1);
        assert_eq!(report.cursor.as_deref(), Some("20"));
        assert!(db.has_channel_event("disc-trans", "20").unwrap());
        let audits = db.list_audit_events(20).unwrap();
        assert!(
            !audits.iter().any(|e| e.action == "poll_dead_letter"),
            "transient 5xx outage must never dead-letter valid message: {audits:?}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn post_io_timeout_is_not_retried_to_avoid_duplicates() {
        // 1. POST encountering EOF/IO transport failure must fail after exactly 1 attempt.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let att_c = Arc::clone(&attempts);
        let io_handle = std::thread::spawn(move || {
            let _ = listener.set_nonblocking(false);
            let (mut stream, _) = listener.accept().unwrap();
            att_c.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            // Drop socket immediately with no response -> ureq::ErrorKind::Io.
            drop(stream);
        });
        let transport =
            ChannelTransport::for_test(format!("http://{addr}"), "http://127.0.0.1:1".into());
        let stop = AtomicBool::new(false);
        let res = transport.post_json_with_retry_stop(
            &format!("http://{addr}/messages"),
            None,
            None,
            &json!({"content": "hi"}),
            &stop,
            5,
        );
        io_handle.join().unwrap();
        assert!(res.is_err());
        assert_eq!(
            attempts.load(Ordering::SeqCst),
            1,
            "POST IO/timeout failure must not be retried"
        );

        // 2. POST encountering 503 must NOT be retried.
        let (url_503, rec_503, h_503) =
            spawn_mock_server(vec![(503, vec![], r#"{"error":"upstream"}"#.into())]);
        let t_503 = ChannelTransport::for_test(url_503.clone(), "http://127.0.0.1:1".into());
        assert!(t_503
            .post_json_with_retry_stop(
                &format!("{url_503}/messages"),
                None,
                None,
                &json!({"content": "hi"}),
                &stop,
                5,
            )
            .is_err());
        h_503.join().unwrap();
        assert_eq!(rec_503.lock().unwrap().len(), 1);

        // 3. POST encountering 429 MUST still retry.
        let (url_429, rec_429, h_429) = spawn_mock_server(vec![
            (429, vec![("Retry-After", "0")], String::new()),
            (200, vec![], r#"{"id":"1"}"#.into()),
        ]);
        let t_429 = ChannelTransport::for_test(url_429.clone(), "http://127.0.0.1:1".into());
        assert!(t_429
            .post_json_with_retry_stop(
                &format!("{url_429}/messages"),
                None,
                None,
                &json!({"content": "hi"}),
                &stop,
                5,
            )
            .is_ok());
        h_429.join().unwrap();
        assert_eq!(rec_429.lock().unwrap().len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn slack_poll_claims_event_before_llm_preventing_webhook_double_reply() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-slack-claim-race-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let ws = base.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let entered_flag = base.join("llm-entered");
        let proceed_flag = base.join("llm-proceed");
        let mock_claude = base.join("mock-claude");
        std::fs::write(
            &mock_claude,
            format!(
                "#!/bin/sh\n\
if [ \"$1\" = \"--version\" ]; then echo 'claude 1.0'; exit 0; fi\n\
if [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then echo '{{\"loggedIn\":true,\"authMethod\":\"oauth\"}}'; exit 0; fi\n\
echo entered > '{}'\n\
i=0; while [ ! -f '{}' ] && [ $i -lt 100 ]; do sleep 0.02; i=$((i+1)); done\n\
echo '{{\"result\":\"polled reply\"}}'\n",
                entered_flag.display(),
                proceed_flag.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&mock_claude, std::fs::Permissions::from_mode(0o755)).unwrap();

        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(
            jeo_bot_ai::AgentBinaryOverrides::default().with_bin(
                jeo_bot_types::CliAgentKind::Claude,
                mock_claude.to_string_lossy(),
            ),
        );
        orch.create_bot(CreateBotParams {
            name: "Ops".into(),
            slug: Some("ops".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("claude-cli".into()),
            agent: Some(jeo_bot_types::CliAgentKind::Claude),
            role: Some(jeo_bot_types::AgentRole::Chat),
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
        std::env::set_var("TEST_RACE_SLACK_TOK", "xoxb-race-tok");
        orch.channel_add(AddChannelParams {
            name: "slack-race".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_RACE_SLACK_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C777777".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = home.open_db().unwrap();
        db.set_channel_cursor("slack-race", "1700000000.000000")
            .unwrap();

        let ts = "1700000015.000100";
        let (s_url, s_rec, s_handle) = spawn_mock_server(vec![
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "messages": [{"ts": ts, "user": "U1", "text": "hello race"}]
                })
                .to_string(),
            ),
            (
                200,
                vec![],
                r#"{"ok":true,"ts":"1700000099.000100"}"#.into(),
            ),
        ]);
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url);
        let orch_bg = BotOrchestrator::new(home.clone()).with_binary_overrides(
            jeo_bot_ai::AgentBinaryOverrides::default().with_bin(
                jeo_bot_types::CliAgentKind::Claude,
                mock_claude.to_string_lossy(),
            ),
        );
        let poller = std::thread::spawn(move || {
            let opts = ChannelListenOptions {
                once: true,
                interval_secs: 5,
                max_polls: Some(1),
                dry_run: false,
                ask_opts: AskOptions::default(),
            };
            orch_bg
                .channel_listen_with_transport("slack-race", &opts, &st)
                .unwrap()
        });

        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !entered_flag.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(entered_flag.exists(), "mock LLM never started");

        // At the moment LLM is running, the Slack webhook dedup key MUST already be claimed!
        let webhook_claimed = db
            .record_channel_events_if_all_new(
                "slack-race",
                &["EvWebhook1".to_string(), format!("slack_msg:C777777:{ts}")],
                CHANNEL_EVENTS_MAX_PER_CHANNEL,
            )
            .unwrap();
        assert!(
            !webhook_claimed,
            "concurrent webhook must be rejected because poll already claimed Slack event before LLM"
        );
        std::fs::write(&proceed_flag, "go").unwrap();
        let report = poller.join().unwrap();
        s_handle.join().unwrap();
        assert_eq!(report.messages_processed, 1);
        assert_eq!(report.replies_sent, 1);
        assert_eq!(s_rec.lock().unwrap().len(), 2);

        // Also verify retryable send failure releases the claim so a later poll can retry.
        let ts2 = "1700000020.000100";
        let (s_url2, _, s_handle2) = spawn_mock_server(vec![
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "messages": [{"ts": ts2, "user": "U1", "text": "retry me"}]
                })
                .to_string(),
            ),
            (
                200,
                vec![],
                r#"{"ok":false,"error":"channel_temporarily_unavailable"}"#.into(),
            ),
        ]);
        let st2 = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url2);
        let opts2 = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            max_polls: Some(1),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        assert!(orch
            .channel_listen_with_transport("slack-race", &opts2, &st2)
            .is_err());
        s_handle2.join().unwrap();
        assert!(
            !db.has_channel_event("slack-race", ts2).unwrap(),
            "retryable failure before any chunk sent must release ts claim"
        );
        assert!(
            !db.has_channel_event("slack-race", &format!("slack_msg:C777777:{ts2}"))
                .unwrap(),
            "retryable failure before any chunk sent must release slack_msg claim"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn poll_dead_letter_persists_redacted_payload_in_db() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_DLQ_REDACT_DISC_TOK", "disc-dlq-redact-tok");
        orch.channel_add(AddChannelParams {
            name: "disc-dlq-redact".into(),
            kind: ChannelKind::Discord,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_DLQ_REDACT_DISC_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("1234567891".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("disc-dlq-redact", "10").unwrap();

        let leaked_secret = "sk-proj-secret1234567890abcdef1234567890";
        let big_note = "한글".repeat(4000);
        let messages_json = serde_json::to_string(&json!([
            {
                "id": "20",
                "author": {"id": "42", "bot": false},
                "content": format!("leak {leaked_secret}"),
                "token": "xoxb-1234567890-abcdef",
                "z_note": big_note,
            }
        ]))
        .unwrap();

        let (d_url, _, d_handle) = spawn_mock_server(vec![
            (200, vec![], messages_json.clone()),
            (400, vec![], r#"{"message":"bad1"}"#.into()),
            (200, vec![], messages_json.clone()),
            (400, vec![], r#"{"message":"bad2"}"#.into()),
            (200, vec![], messages_json),
            (400, vec![], r#"{"message":"bad3"}"#.into()),
        ]);
        let dt = ChannelTransport::for_test(d_url, "http://127.0.0.1:1".into());
        let opts = ChannelListenOptions {
            once: false,
            interval_secs: 5,
            max_polls: Some(3),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let report = orch
            .channel_listen_with_transport_stop_and_sleep(
                "disc-dlq-redact",
                &opts,
                &dt,
                Arc::new(AtomicBool::new(false)),
                |_, _| {},
                |_, _| true,
            )
            .unwrap();
        d_handle.join().unwrap();
        assert_eq!(report.cursor.as_deref(), Some("20"));

        let dlq = db
            .list_dead_letter_events(Some("disc-dlq-redact"), 10)
            .unwrap();
        assert_eq!(dlq.len(), 1);
        let rec = &dlq[0];
        assert_eq!(rec.message_id, "20");
        assert_eq!(rec.kind, "discord");
        assert_eq!(rec.attempts, 3);
        assert_eq!(rec.reason, "retry_cap_exceeded");
        assert!(rec.payload_json.len() <= MAX_DEAD_LETTER_PAYLOAD_BYTES);
        assert!(
            !rec.payload_json.contains(leaked_secret),
            "dead letter payload leaked secret: {}",
            rec.payload_json
        );
        assert!(
            !rec.payload_json.contains("xoxb-1234567890-abcdef"),
            "dead letter payload leaked token field: {}",
            rec.payload_json
        );
        assert!(
            rec.payload_json.contains(r#""id":"20""#),
            "dead letter payload should preserve structured JSON fields: {}",
            rec.payload_json
        );
        assert!(
            rec.payload_json.contains("[REDACTED]") && rec.payload_json.contains("[line left out:"),
            "dead letter payload should contain redaction markers: {}",
            rec.payload_json
        );
        assert!(db
            .list_audit_events(20)
            .unwrap()
            .iter()
            .any(|e| e.action == "poll_dead_letter"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn poll_slack_fetches_conversations_replies_for_updated_threads() {
        let (base, orch) = setup_orch();
        std::env::set_var("TEST_SLACK_REPLIES_TOK", "xoxb-test-replies-tok");
        orch.channel_add(AddChannelParams {
            name: "slack-replies".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("TEST_SLACK_REPLIES_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C888888".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: false,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("slack-replies", "99.000500").unwrap();

        let (s_url, s_rec, s_handle) = spawn_mock_server(vec![
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "messages": [
                        {"ts": "100.000100", "user": "U1", "text": "parent updated", "reply_count": 2, "latest_reply": "104.000100"},
                        {"ts": "100.000200", "user": "U1", "text": "parent stale", "reply_count": 1, "latest_reply": "99.000100"},
                        {"ts": "100.000300", "user": "U1", "text": "parent deleted thread", "reply_count": 1, "latest_reply": "105.000100"}
                    ]
                })
                .to_string(),
            ),
            // replies page 1 for 100.000100
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "has_more": true,
                    "response_metadata": {"next_cursor": "rpage2"},
                    "messages": [
                        {"ts": "100.000100", "user": "U1", "text": "parent echo"},
                        {"ts": "102.000100", "bot_id": "B9", "text": "bot reply skip"},
                        {"ts": "103.000100", "user": "U2", "thread_ts": "100.000100", "text": "reply one"}
                    ]
                })
                .to_string(),
            ),
            // replies page 2 for 100.000100
            (
                200,
                vec![],
                json!({
                    "ok": true,
                    "has_more": false,
                    "messages": [
                        {"ts": "104.000100", "user": "U3", "thread_ts": "100.000100", "text": "reply two"}
                    ]
                })
                .to_string(),
            ),
            // deleted thread for 100.000300 must not break top-level handling
            (
                200,
                vec![],
                r#"{"ok":false,"error":"thread_not_found"}"#.to_string(),
            ),
            // 5 chat.postMessage calls: 100.000100, 100.000200, 100.000300, 103.000100, 104.000100
            (200, vec![], r#"{"ok":true,"ts":"200.1"}"#.into()),
            (200, vec![], r#"{"ok":true,"ts":"200.2"}"#.into()),
            (200, vec![], r#"{"ok":true,"ts":"200.3"}"#.into()),
            (200, vec![], r#"{"ok":true,"ts":"200.4"}"#.into()),
            (200, vec![], r#"{"ok":true,"ts":"200.5"}"#.into()),
        ]);
        let st = ChannelTransport::for_test("http://127.0.0.1:1".into(), s_url);
        let opts = ChannelListenOptions {
            once: true,
            interval_secs: 5,
            max_polls: Some(1),
            dry_run: false,
            ask_opts: AskOptions {
                dry_run: true,
                ..Default::default()
            },
        };
        let report = orch
            .channel_listen_with_transport("slack-replies", &opts, &st)
            .unwrap();
        s_handle.join().unwrap();

        assert_eq!(report.messages_processed, 5);
        assert_eq!(report.replies_sent, 5);
        // Replies do not move the channel cursor; the thread has its own progress marker.
        assert_eq!(report.cursor.as_deref(), Some("100.000300"));

        let reqs = s_rec.lock().unwrap();
        let targets: Vec<&str> = reqs.iter().map(|r| r.target.as_str()).collect();
        assert!(
            targets.iter().any(|t| t.contains("/conversations.replies?")
                && t.contains("channel=C888888")
                && t.contains("ts=100.000100")
                && t.contains("limit=200")
                && t.contains("oldest=99.000500")),
            "missing first conversations.replies call: {targets:?}"
        );
        assert!(
            targets
                .iter()
                .any(|t| t.contains("ts=100.000100") && t.contains("cursor=rpage2")),
            "missing second paginated conversations.replies call: {targets:?}"
        );
        assert!(
            !targets.iter().any(|t| t.contains("ts=100.000200")),
            "stale thread must not fetch conversations.replies: {targets:?}"
        );
        assert!(
            targets.iter().any(|t| t.contains("ts=100.000300")),
            "expected fetch for deleted thread 100.000300: {targets:?}"
        );
        let post_bodies: Vec<&str> = reqs
            .iter()
            .filter(|r| r.target.contains("chat.postMessage"))
            .map(|r| r.body.as_str())
            .collect();
        assert_eq!(post_bodies.len(), 5);
        assert!(post_bodies[3].contains(r#""thread_ts":"100.000100""#));
        assert!(post_bodies[4].contains(r#""thread_ts":"100.000100""#));

        assert!(db.has_channel_event("slack-replies", "103.000100").unwrap());
        assert!(db
            .has_channel_event("slack-replies", "slack_msg:C888888:103.000100")
            .unwrap());
        assert!(!db.has_channel_event("slack-replies", "102.000100").unwrap());

        let _ = std::fs::remove_dir_all(&base);
    }
}
