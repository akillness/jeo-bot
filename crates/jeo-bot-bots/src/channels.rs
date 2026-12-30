//! Discord & Slack outbound delivery, local polling bridge (`channel listen`),
//! and shared dispatch helpers for signed HTTP ingress and scheduled rules.

use crate::{AskOptions, BotOrchestrator, BotsError};
use jeo_bot_ai::{execute_raw_http_with_deadline, AiError, AiRouter, HttpRequestSpec};
use jeo_bot_policy::{
    discord_message_payload, is_quiet_reply, prepare_outbound_chunks, redact_secrets,
    slack_message_payload, validate_channel_id, validate_channel_name, validate_cursor_or_ts,
    validate_discord_api_url, validate_discord_application_id, validate_discord_interaction_token,
    validate_discord_webhook_url, validate_env_var_name, validate_slack_api_url,
    validate_slack_webhook_url, CHANNEL_POLL_MIN_INTERVAL_SECS,
};
#[cfg(any(test, feature = "test-loopback"))]
use jeo_bot_policy::{is_exact_loopback_host, parse_http_url_host};
use jeo_bot_store::{now_iso, CHANNEL_EVENTS_MAX_PER_CHANNEL};
use jeo_bot_types::{
    ChannelConfig, ChannelEnvStatus, ChannelKind, ChannelListenReport, ChannelSendResult,
    ChannelSummary, HandoffStatus,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::Duration;

pub const DISCORD_API_BASE: &str = "https://discord.com/api/v10";
pub const SLACK_API_BASE: &str = "https://slack.com/api";
const MAX_RATE_RETRIES: usize = 2;
const MAX_RETRY_WAIT_SECS: u64 = 5;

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
}

impl ChannelTransport {
    pub(crate) fn production() -> Self {
        Self {
            discord_api_base: DISCORD_API_BASE.to_string(),
            slack_api_base: SLACK_API_BASE.to_string(),
            #[cfg(any(test, feature = "test-loopback"))]
            allow_test_loopback: false,
        }
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn for_test(discord_api_base: String, slack_api_base: String) -> Self {
        Self {
            discord_api_base,
            slack_api_base,
            allow_test_loopback: true,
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

    /// Execute channel HTTP calls with a true 15s total wall-clock deadline (N10)
    /// via `jeo_bot_ai::execute_raw_http_with_deadline` (also eliminating Darwin `ureq` EINVAL, N8).
    fn request_with_retry(
        &self,
        method: &'static str,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        body_bytes: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<String, BotsError> {
        const CHANNEL_TOTAL_TIMEOUT: Duration = Duration::from_secs(15);
        const CHANNEL_MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
        let deadline = std::time::Instant::now() + CHANNEL_TOTAL_TIMEOUT;
        let mut attempts = 0usize;
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Err(BotsError::Channel(
                    "channel HTTP request timed out (15s total deadline)".to_string(),
                ));
            }
            let mut headers = Vec::new();
            if let Some(ct) = content_type {
                headers.push(("content-type".to_string(), ct.to_string()));
            }
            if let Some(auth) = auth_header {
                headers.push(("authorization".to_string(), auth.to_string()));
            }
            let spec = HttpRequestSpec {
                method,
                url: url.to_string(),
                headers,
                body: body_bytes.clone(),
            };
            let resp = execute_raw_http_with_deadline(
                "channel",
                remaining,
                CHANNEL_MAX_BODY_BYTES,
                secret_to_scrub,
                spec,
            )
            .map_err(|e| BotsError::Channel(scrub_err(&e.to_string(), secret_to_scrub)))?;
            let text = String::from_utf8_lossy(&resp.body).into_owned();
            if (200..300).contains(&resp.status) {
                return Ok(text);
            }
            if resp.status == 429 && attempts < MAX_RATE_RETRIES {
                attempts += 1;
                let wait = parse_retry_after_secs(resp.retry_after.as_deref(), &text);
                let sleep_rem = deadline.saturating_duration_since(std::time::Instant::now());
                if sleep_rem.is_zero() {
                    return Err(BotsError::Channel(scrub_err(
                        &format!("HTTP 429: {text}"),
                        secret_to_scrub,
                    )));
                }
                if wait > 0 {
                    std::thread::sleep(Duration::from_secs(wait).min(sleep_rem));
                }
                continue;
            }
            return Err(BotsError::Channel(scrub_err(
                &format!("HTTP {}: {text}", resp.status),
                secret_to_scrub,
            )));
        }
    }

    fn post_json_with_retry(
        &self,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        payload: &Value,
    ) -> Result<String, BotsError> {
        self.send_json_with_retry("POST", url, auth_header, secret_to_scrub, payload)
    }

    fn patch_json_with_retry(
        &self,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        payload: &Value,
    ) -> Result<String, BotsError> {
        self.send_json_with_retry("PATCH", url, auth_header, secret_to_scrub, payload)
    }

    fn send_json_with_retry(
        &self,
        method: &'static str,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
        payload: &Value,
    ) -> Result<String, BotsError> {
        let body = serde_json::to_vec(payload)
            .map_err(|e| BotsError::Channel(format!("channel JSON encode failed: {e}")))?;
        self.request_with_retry(
            method,
            url,
            auth_header,
            secret_to_scrub,
            Some(body),
            Some("application/json"),
        )
    }

    fn delete_with_retry(
        &self,
        url: &str,
        auth_header: Option<&str>,
        secret_to_scrub: Option<&str>,
    ) -> Result<String, BotsError> {
        self.request_with_retry("DELETE", url, auth_header, secret_to_scrub, None, None)
    }

    fn get_with_retry(
        &self,
        url: &str,
        auth_header: &str,
        secret_to_scrub: &str,
    ) -> Result<String, BotsError> {
        self.request_with_retry(
            "GET",
            url,
            Some(auth_header),
            Some(secret_to_scrub),
            None,
            None,
        )
    }
}

fn parse_retry_after_secs(header: Option<&str>, body: &str) -> u64 {
    if let Some(raw) = header {
        if let Ok(secs) = raw.trim().parse::<f64>() {
            if secs.is_finite() && secs >= 0.0 {
                return (secs.ceil() as u64).min(MAX_RETRY_WAIT_SECS);
            }
        }
    }
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        if let Some(secs) = val.get("retry_after").and_then(Value::as_f64) {
            if secs.is_finite() && secs >= 0.0 {
                return (secs.ceil() as u64).min(MAX_RETRY_WAIT_SECS);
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

fn parse_slack_ts_key(ts: &str) -> (u64, u64) {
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
pub fn dispatch_channel_prompt(
    orch: &BotOrchestrator,
    channel: &ChannelConfig,
    sender: &str,
    prompt: &str,
    ask_opts: &AskOptions,
) -> Result<String, BotsError> {
    let _turn_guard = orch.enter_interactive_turn_guard();
    // H2-R: Remote channel messages (Discord/Slack) must never bypass HITL confirmation
    // on write-capable coding bots.
    let mut remote_opts = ask_opts.clone();
    remote_opts.http_origin = true;
    remote_opts.confirm_owner = false;
    if let Some(ref room_id) = channel.room_id {
        let needle = format!("@{}", channel.bot_slug.to_ascii_lowercase());
        let routed_prompt = if prompt.to_ascii_lowercase().contains(&needle) {
            prompt.to_string()
        } else {
            format!("@{} {prompt}", channel.bot_slug)
        };
        let out = orch.room_post(room_id, sender, &routed_prompt, &remote_opts)?;
        // Propagate dead-mail handoff failures rather than disguising them as quiet replies.
        let primary_dead = out
            .handoffs
            .iter()
            .find(|h| h.to_bot == channel.bot_slug && h.status == HandoffStatus::DeadMail);
        if let Some(failed) = primary_dead {
            let reason = failed.error.as_deref().unwrap_or("room_handoff_failed");
            return Err(BotsError::Channel(format!(
                "room handoff to '{}' failed: {reason}",
                failed.to_bot
            )));
        }
        if out.bot_messages.is_empty() {
            if let Some(failed) = out
                .handoffs
                .iter()
                .find(|h| h.status == HandoffStatus::DeadMail)
            {
                let reason = failed.error.as_deref().unwrap_or("room_handoff_failed");
                return Err(BotsError::Channel(format!(
                    "room handoff to '{}' failed: {reason}",
                    failed.to_bot
                )));
            }
        }
        let reply = out
            .bot_messages
            .iter()
            .map(|m| format!("[{}] {}", m.sender, m.text))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(reply)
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
    let use_bot_api =
        if reply_to_message_id.is_some() && cfg.token_env.is_some() && cfg.channel_id.is_some() {
            true
        } else if cfg.webhook_env.is_some() {
            false
        } else if cfg.token_env.is_some() && cfg.channel_id.is_some() {
            true
        } else {
            return Err(BotsError::Channel(format!(
                "discord channel '{}' requires either webhook_env or (token_env + channel_id)",
                cfg.name
            )));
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
            );
        }
        let webhook_url = resolve_required_env("webhook_env", webhook_env)?;
        return send_webhook_chunks(
            ChannelKind::Discord,
            &webhook_url,
            message,
            &cfg.name,
            false,
            transport,
        );
    }

    let channel_id = cfg
        .channel_id
        .as_deref()
        .ok_or_else(|| BotsError::Channel("discord Bot API requires channel_id".to_string()))?;
    validate_channel_id(ChannelKind::Discord, channel_id)?;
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
    let token_env = cfg
        .token_env
        .as_deref()
        .ok_or_else(|| BotsError::Channel("discord Bot API requires token_env".to_string()))?;
    let token = resolve_required_env("token_env", token_env)?;
    let url = format!(
        "{}/channels/{}/messages",
        transport.discord_api_base.trim_end_matches('/'),
        channel_id
    );
    transport.verify_api_url(ChannelKind::Discord, &url)?;
    let auth = format!("Bot {token}");
    let mut message_ids = Vec::new();
    for payload in &payloads {
        let body = transport.post_json_with_retry(&url, Some(&auth), Some(&token), payload)?;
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
        return Err(BotsError::Channel(format!(
            "slack channel '{}' requires either webhook_env or (token_env + channel_id)",
            cfg.name
        )));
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
            );
        }
        let webhook_url = resolve_required_env("webhook_env", webhook_env)?;
        return send_webhook_chunks(
            ChannelKind::Slack,
            &webhook_url,
            message,
            &cfg.name,
            false,
            transport,
        );
    }

    let channel_id = target_channel
        .ok_or_else(|| BotsError::Channel("slack Web API requires channel_id".to_string()))?;
    validate_channel_id(ChannelKind::Slack, channel_id)?;
    if let Some(ts) = thread_ts {
        validate_cursor_or_ts(ChannelKind::Slack, ts)?;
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
    let token_env = cfg
        .token_env
        .as_deref()
        .ok_or_else(|| BotsError::Channel("slack Web API requires token_env".to_string()))?;
    let token = resolve_required_env("token_env", token_env)?;
    let url = format!(
        "{}/chat.postMessage",
        transport.slack_api_base.trim_end_matches('/')
    );
    transport.verify_api_url(ChannelKind::Slack, &url)?;
    let auth = format!("Bearer {token}");
    let mut message_ids = Vec::new();
    for payload in &payloads {
        let body = transport.post_json_with_retry(&url, Some(&auth), Some(&token), payload)?;
        let val: Value = serde_json::from_str(&body).map_err(|e| {
            BotsError::Channel(format!("slack chat.postMessage returned invalid JSON: {e}"))
        })?;
        if val.get("ok").and_then(Value::as_bool) != Some(true) {
            let err_code = val
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown_error");
            return Err(BotsError::Channel(format!(
                "slack chat.postMessage failed: {err_code}"
            )));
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum CachedWorkspaceLookup {
    Unknown,
    Resolved(String),
    DefiniteNone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WorkspaceLookupResult {
    Resolved(String),
    DefiniteNone,
    TransientError(String),
}

fn resolve_discord_channel_guild(
    transport: &ChannelTransport,
    channel_id: &str,
    token: &str,
) -> WorkspaceLookupResult {
    let url = format!(
        "{}/channels/{channel_id}",
        transport.discord_api_base.trim_end_matches('/')
    );
    if let Err(e) = transport.verify_api_url(ChannelKind::Discord, &url) {
        return WorkspaceLookupResult::TransientError(format!(
            "discord channel lookup rejected: {e}"
        ));
    }
    let auth = format!("Bot {token}");
    let raw = match transport.get_with_retry(&url, &auth, token) {
        Ok(r) => r,
        Err(e) => return WorkspaceLookupResult::TransientError(e.to_string()),
    };
    let val: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            return WorkspaceLookupResult::TransientError(format!(
                "discord channel lookup returned invalid JSON: {e}"
            ))
        }
    };
    match val
        .get("guild_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(g) => WorkspaceLookupResult::Resolved(g.to_string()),
        None => WorkspaceLookupResult::DefiniteNone,
    }
}

fn resolve_slack_auth_team(transport: &ChannelTransport, token: &str) -> WorkspaceLookupResult {
    let url = format!(
        "{}/auth.test",
        transport.slack_api_base.trim_end_matches('/')
    );
    if let Err(e) = transport.verify_api_url(ChannelKind::Slack, &url) {
        return WorkspaceLookupResult::TransientError(format!("slack auth.test rejected: {e}"));
    }
    let auth = format!("Bearer {token}");
    let raw = match transport.get_with_retry(&url, &auth, token) {
        Ok(r) => r,
        Err(e) => return WorkspaceLookupResult::TransientError(e.to_string()),
    };
    let val: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            return WorkspaceLookupResult::TransientError(format!(
                "slack auth.test returned invalid JSON: {e}"
            ))
        }
    };
    if val.get("ok").and_then(Value::as_bool) != Some(true) {
        let err_code = val
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown_error");
        return WorkspaceLookupResult::TransientError(format!(
            "slack auth.test failed: {err_code}"
        ));
    }
    match val
        .get("team_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(t) => WorkspaceLookupResult::Resolved(t.to_string()),
        None => WorkspaceLookupResult::DefiniteNone,
    }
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
        let mut out = Vec::with_capacity(channels.len());
        for ch in channels {
            let cursor = db.get_channel_cursor(&ch.name)?;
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

    pub fn channel_test(
        &self,
        name: &str,
        message: Option<&str>,
        dry_run: bool,
    ) -> Result<ChannelSendResult, BotsError> {
        let text = message.unwrap_or("jeo-bot channel connectivity test");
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
            return Err(BotsError::Ai(AiError::NoProviderConfigured(bot.slug)));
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
        let transport = ChannelTransport::production();
        self.channel_listen_with_transport(name, opts, &transport)
    }

    pub(crate) fn channel_listen_with_transport(
        &self,
        name: &str,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
    ) -> Result<ChannelListenReport, BotsError> {
        if opts.interval_secs < CHANNEL_POLL_MIN_INTERVAL_SECS {
            return Err(BotsError::InvalidArg(format!(
                "--interval-secs must be >= {CHANNEL_POLL_MIN_INTERVAL_SECS}"
            )));
        }
        if opts.max_polls == Some(0) {
            return Err(BotsError::InvalidArg(
                "--max-polls must be >= 1".to_string(),
            ));
        }
        let db = self.home.open_db()?;
        let cfg = db.get_channel(name)?;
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

        let total_polls = if opts.once { Some(1) } else { opts.max_polls };
        let mut cursor = db.get_channel_cursor(&cfg.name)?;
        let mut cached_workspace_id = CachedWorkspaceLookup::Unknown;
        let mut dry_run_seen = BTreeSet::<String>::new();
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
        };

        loop {
            report.polls += 1;
            let poll_res = match cfg.kind {
                ChannelKind::Discord => self.poll_discord_once(
                    &db,
                    &cfg,
                    channel_id,
                    &token,
                    &mut cursor,
                    &mut cached_workspace_id,
                    &mut dry_run_seen,
                    opts,
                    transport,
                    &mut report,
                ),
                ChannelKind::Slack => self.poll_slack_once(
                    &db,
                    &cfg,
                    channel_id,
                    &token,
                    &mut cursor,
                    &mut cached_workspace_id,
                    &mut dry_run_seen,
                    opts,
                    transport,
                    &mut report,
                ),
            };
            if let Err(err) = poll_res {
                if opts.once {
                    return Err(err);
                }
                report.poll_errors += 1;
                eprintln!(
                    "warning: channel '{}' poll #{} failed (retrying): {}",
                    cfg.name,
                    report.polls,
                    redact_secrets(&err.to_string()).text
                );
            }
            report.cursor = cursor.clone();
            if let Some(limit) = total_polls {
                if report.polls >= limit {
                    break;
                }
            }
            std::thread::sleep(Duration::from_secs(opts.interval_secs));
        }

        Ok(report)
    }

    #[allow(clippy::too_many_arguments)]
    fn poll_discord_once(
        &self,
        db: &jeo_bot_store::StateDb,
        cfg: &ChannelConfig,
        channel_id: &str,
        token: &str,
        cursor: &mut Option<String>,
        cached_workspace_id: &mut CachedWorkspaceLookup,
        dry_run_seen: &mut BTreeSet<String>,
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
        let raw = transport.get_with_retry(&url, &auth, token)?;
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
            let has_mentions = msg
                .get("mentions")
                .and_then(Value::as_array)
                .is_some_and(|arr| !arr.is_empty());

            if is_bot
                || content.trim().is_empty()
                || (!cfg.allowed_users.is_empty()
                    && !cfg.allowed_users.iter().any(|u| u == author_id))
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
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }

            // M-N12: When connector bindings exist for Discord, enforce fail-closed Who can ask + mute/unmute.
            let is_mention = text_has_mention(content, &cfg.bot_slug, has_mentions);
            let ext_thread = format!("{channel_id}:{id}");
            let has_dc_binding = db
                .list_connector_bindings(
                    Some(&cfg.bot_slug),
                    Some(jeo_bot_types::ConnectorKind::Discord),
                )
                .map(|b| !b.is_empty())
                .unwrap_or(false);
            if has_dc_binding {
                // M-P3 + L-Q3: Discord `GET /channels/{id}/messages` omits `guild_id`; resolve once via
                // `GET /channels/{id}` and cache both `Resolved` and definite `DefiniteNone` results.
                // On transient lookup failure, abort this poll pass without advancing the cursor.
                let guild_id = if let Some(g) = msg
                    .get("guild_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(g.to_string())
                } else {
                    match cached_workspace_id {
                        CachedWorkspaceLookup::Resolved(ref g) => Some(g.clone()),
                        CachedWorkspaceLookup::DefiniteNone => None,
                        CachedWorkspaceLookup::Unknown => {
                            match resolve_discord_channel_guild(transport, channel_id, token) {
                                WorkspaceLookupResult::Resolved(g) => {
                                    *cached_workspace_id =
                                        CachedWorkspaceLookup::Resolved(g.clone());
                                    Some(g)
                                }
                                WorkspaceLookupResult::DefiniteNone => {
                                    *cached_workspace_id = CachedWorkspaceLookup::DefiniteNone;
                                    None
                                }
                                WorkspaceLookupResult::TransientError(err) => {
                                    return Err(BotsError::Channel(err));
                                }
                            }
                        }
                    }
                };
                let allowed = match self.enforce_who_can_ask(
                    &cfg.bot_slug,
                    jeo_bot_types::ConnectorKind::Discord,
                    guild_id.as_deref(),
                    author_id,
                    &[],
                    content,
                ) {
                    Ok(d) => d.is_allowed(),
                    Err(_) => false,
                };
                if !allowed {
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
                    *cursor = Some(monotonic_cursor);
                    report.messages_skipped += 1;
                    continue;
                }
                let _ = self.unmute_thread_on_mention("discord", &ext_thread, is_mention, false);
                let norm_ext = jeo_bot_policy::normalize_external_thread_id("discord", &ext_thread);
                if db
                    .get_external_conversation_link("discord", &norm_ext)
                    .ok()
                    .flatten()
                    .is_some_and(|l| l.muted)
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
                    *cursor = Some(monotonic_cursor);
                    report.messages_skipped += 1;
                    continue;
                }
            }

            if cfg.require_mention && !is_mention {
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
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }

            let reply = dispatch_channel_prompt(
                self,
                cfg,
                &format!("discord:{author_id}"),
                content,
                &opts.ask_opts,
            )?;
            let mut sent_chunks = 0usize;
            if !reply.trim().is_empty() && !is_quiet_reply(&reply) {
                let res =
                    send_discord_with_transport(cfg, &reply, Some(id), opts.dry_run, transport)?;
                if !opts.dry_run {
                    sent_chunks = res.chunks_sent;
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
        cfg: &ChannelConfig,
        channel_id: &str,
        token: &str,
        cursor: &mut Option<String>,
        cached_workspace_id: &mut CachedWorkspaceLookup,
        dry_run_seen: &mut BTreeSet<String>,
        opts: &ChannelListenOptions,
        transport: &ChannelTransport,
        report: &mut ChannelListenReport,
    ) -> Result<(), BotsError> {
        let seeding = cursor.is_none();
        let mut url = format!(
            "{}/conversations.history?channel={}&limit=20&inclusive=false",
            transport.slack_api_base.trim_end_matches('/'),
            channel_id
        );
        if let Some(ref cur) = cursor {
            validate_cursor_or_ts(ChannelKind::Slack, cur)?;
            url.push_str(&format!("&oldest={cur}"));
        }
        transport.verify_api_url(ChannelKind::Slack, &url)?;
        let auth = format!("Bearer {token}");
        let raw = transport.get_with_retry(&url, &auth, token)?;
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
        let mut items = val
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        items.sort_by_key(|m| {
            let ts = m.get("ts").and_then(Value::as_str).unwrap_or("");
            parse_slack_ts_key(ts)
        });

        // First poll with no saved cursor seeds cursor to the latest ts (or "0.0" on an empty channel)
        // without replying to historical messages.
        if seeding {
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

        for msg in items {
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
                Some(cur) if parse_slack_ts_key(cur) > parse_slack_ts_key(ts) => cur.to_string(),
                _ => ts.to_string(),
            };
            let already =
                db.has_channel_event(&cfg.name, ts)? || (opts.dry_run && dry_run_seen.contains(ts));
            if already {
                if !opts.dry_run {
                    db.set_channel_cursor(&cfg.name, &monotonic_cursor)?;
                }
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

            if is_bot
                || text.trim().is_empty()
                || (!cfg.allowed_users.is_empty()
                    && !cfg.allowed_users.iter().any(|u| u == author_id))
            {
                if opts.dry_run {
                    dry_run_seen.insert(ts.to_string());
                } else {
                    db.record_event_and_advance_cursor(
                        &cfg.name,
                        ts,
                        &monotonic_cursor,
                        CHANNEL_EVENTS_MAX_PER_CHANNEL,
                    )?;
                }
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }

            let reply_thread_ts = msg
                .get("thread_ts")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(ts);
            let is_mention = text_has_mention(text, &cfg.bot_slug, false);
            let has_sl_binding = db
                .list_connector_bindings(
                    Some(&cfg.bot_slug),
                    Some(jeo_bot_types::ConnectorKind::Slack),
                )
                .map(|b| !b.is_empty())
                .unwrap_or(false);
            if has_sl_binding {
                // M-P3 + L-Q3: Slack `conversations.history` may omit `team`; resolve once via `auth.test`
                // and cache both `Resolved` and definite `DefiniteNone` results.
                // On transient lookup failure, abort this poll pass without advancing the cursor.
                let team_id = if let Some(t) = msg
                    .get("team")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(t.to_string())
                } else {
                    match cached_workspace_id {
                        CachedWorkspaceLookup::Resolved(ref t) => Some(t.clone()),
                        CachedWorkspaceLookup::DefiniteNone => None,
                        CachedWorkspaceLookup::Unknown => {
                            match resolve_slack_auth_team(transport, token) {
                                WorkspaceLookupResult::Resolved(t) => {
                                    *cached_workspace_id =
                                        CachedWorkspaceLookup::Resolved(t.clone());
                                    Some(t)
                                }
                                WorkspaceLookupResult::DefiniteNone => {
                                    *cached_workspace_id = CachedWorkspaceLookup::DefiniteNone;
                                    None
                                }
                                WorkspaceLookupResult::TransientError(err) => {
                                    return Err(BotsError::Channel(err));
                                }
                            }
                        }
                    }
                };
                let allowed = match self.enforce_who_can_ask(
                    &cfg.bot_slug,
                    jeo_bot_types::ConnectorKind::Slack,
                    team_id.as_deref(),
                    author_id,
                    &[],
                    text,
                ) {
                    Ok(d) => d.is_allowed(),
                    Err(_) => false,
                };
                if !allowed {
                    if opts.dry_run {
                        dry_run_seen.insert(ts.to_string());
                    } else {
                        db.record_event_and_advance_cursor(
                            &cfg.name,
                            ts,
                            &monotonic_cursor,
                            CHANNEL_EVENTS_MAX_PER_CHANNEL,
                        )?;
                    }
                    *cursor = Some(monotonic_cursor);
                    report.messages_skipped += 1;
                    continue;
                }
                let ext_thread = format!("{channel_id}:{reply_thread_ts}");
                let _ = self.unmute_thread_on_mention("slack", &ext_thread, is_mention, false);
                let norm_ext = jeo_bot_policy::normalize_external_thread_id("slack", &ext_thread);
                if db
                    .get_external_conversation_link("slack", &norm_ext)
                    .ok()
                    .flatten()
                    .is_some_and(|l| l.muted)
                {
                    if opts.dry_run {
                        dry_run_seen.insert(ts.to_string());
                    } else {
                        db.record_event_and_advance_cursor(
                            &cfg.name,
                            ts,
                            &monotonic_cursor,
                            CHANNEL_EVENTS_MAX_PER_CHANNEL,
                        )?;
                    }
                    *cursor = Some(monotonic_cursor);
                    report.messages_skipped += 1;
                    continue;
                }
            }

            if cfg.require_mention && !is_mention {
                if opts.dry_run {
                    dry_run_seen.insert(ts.to_string());
                } else {
                    db.record_event_and_advance_cursor(
                        &cfg.name,
                        ts,
                        &monotonic_cursor,
                        CHANNEL_EVENTS_MAX_PER_CHANNEL,
                    )?;
                }
                *cursor = Some(monotonic_cursor);
                report.messages_skipped += 1;
                continue;
            }
            let reply = dispatch_channel_prompt(
                self,
                cfg,
                &format!("slack:{author_id}"),
                text,
                &opts.ask_opts,
            )?;
            let mut sent_chunks = 0usize;
            if !reply.trim().is_empty() && !is_quiet_reply(&reply) {
                let res = send_slack_with_transport(
                    cfg,
                    Some(channel_id),
                    &reply,
                    Some(reply_thread_ts),
                    opts.dry_run,
                    transport,
                )?;
                if !opts.dry_run {
                    sent_chunks = res.chunks_sent;
                }
            }
            // Only record event and advance cursor after the turn and outbound reply succeed.
            if opts.dry_run {
                dry_run_seen.insert(ts.to_string());
            } else {
                db.record_event_and_advance_cursor(
                    &cfg.name,
                    ts,
                    &monotonic_cursor,
                    CHANNEL_EVENTS_MAX_PER_CHANNEL,
                )?;
            }
            *cursor = Some(monotonic_cursor);
            report.messages_processed += 1;
            report.replies_sent += sent_chunks;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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

    struct RecordedReq {
        _method: String,
        target: String,
        auth: Option<String>,
        body: String,
    }

    fn spawn_mock_server(responses: Vec<MockResponse>) -> MockServerHandle {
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
                                    | std::io::ErrorKind::WouldBlock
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
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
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

    fn setup_orch() -> (std::path::PathBuf, BotOrchestrator) {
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
            (500, vec![], r#"{"error":"transient"}"#.into()),
            // Multi-poll retries after transient 500 error and succeeds on poll #2
            (500, vec![], r#"{"error":"transient"}"#.into()),
            (200, vec![], json!([]).to_string()),
        ]);
        let seed_transport = ChannelTransport::for_test(seed_url, "http://127.0.0.1:1".into());
        let seed_r = orch
            .channel_listen_with_transport("disc-seed", &opts, &seed_transport)
            .unwrap();
        assert_eq!(seed_r.messages_seen, 2);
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
        assert_eq!(dry_r.replies_sent, 0);
        let db = orch.home.open_db().unwrap();
        assert_eq!(
            db.get_channel_cursor("disc-seed").unwrap().as_deref(),
            Some("2002")
        );
        assert!(!db.has_channel_event("disc-seed", "2003").unwrap());

        // --once returns error on HTTP 500
        let once_err = orch
            .channel_listen_with_transport("disc-seed", &opts, &seed_transport)
            .unwrap_err();
        assert!(
            once_err.to_string().contains("HTTP 500"),
            "expected HTTP 500 on --once poll, got: {once_err}"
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

        // C1: dry-run schedule_tick is strictly non-mutating and does not deliver externally.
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
        assert!(report
            .runs
            .iter()
            .all(|r| !r.delivered && r.delivery_status.as_deref() == Some("dry_run")));
        assert!(orch
            .schedule_list(Some("ops"))
            .unwrap()
            .iter()
            .all(|r| r.last_run_at.is_none()));
        assert!(orch
            .deliver_scheduled_channel(
                ChannelKind::Discord,
                "sched-disc",
                "dry disc",
                true,
                &ChannelTransport::production(),
            )
            .is_ok());
        assert!(orch
            .deliver_scheduled_channel(
                ChannelKind::Slack,
                "TEST_SCHED_SLACK_HOOK",
                "dry slack",
                true,
                &ChannelTransport::production(),
            )
            .is_ok());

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

        // Pause bot so dispatch_channel_prompt fails.
        let mut bot = orch.home.load_bot("ops").unwrap();
        bot.paused = true;
        orch.home.save_bot(&bot).unwrap();

        let (d_url, _, d_handle) = spawn_mock_server(vec![
            (
                200,
                vec![],
                r#"[{"id":"20","author":{"id":"42","bot":false},"content":"retry disc"}]"#.into(),
            ),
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

        // Unpause bot -> next poll retries and advances cursor.
        bot.paused = false;
        orch.home.save_bot(&bot).unwrap();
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
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'codex 1.0'; exit 0; fi\nif [ \"$1\" = \"login\" ]; then echo 'Logged in using ChatGPT'; exit 0; fi\nif [ \"$1\" = \"models\" ]; then exit 1; fi\necho RAN > '{}'\necho '{{\"type\":\"item.completed\",\"item\":{{\"type\":\"agent_message\",\"text\":\"ran\"}}}}'\n",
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
            jeo_bot_ai::AgentBinaryOverrides::all_missing(
                base.join("missing-bin").to_string_lossy(),
            )
            .with_bin(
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
    fn mp3_discord_and_slack_polling_resolve_workspace_and_fail_closed() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        fn spawn_mock(
            guild_id: &'static str,
            team_id: &'static str,
        ) -> (
            String,
            Arc<std::sync::atomic::AtomicBool>,
            std::thread::JoinHandle<()>,
        ) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let url = format!("http://{addr}");
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stop_c = Arc::clone(&stop);
            listener.set_nonblocking(true).unwrap();
            let handle = std::thread::spawn(move || {
                while !stop_c.load(std::sync::atomic::Ordering::Relaxed) {
                    let Ok((mut s, _)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    let _ = s.set_nonblocking(false);
                    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
                    let mut req_buf = Vec::with_capacity(1024);
                    let mut tmp = [0u8; 1024];
                    while req_buf.len() < 16_384 {
                        match s.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(n) => {
                                req_buf.extend_from_slice(&tmp[..n]);
                                if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                    let req = String::from_utf8_lossy(&req_buf);
                    let first = req.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("");
                    let body = if path.starts_with("/channels/") && path.contains("/messages") {
                        // Realistic Discord payload: NO `guild_id` field!
                        json!([
                            {"id": "101", "content": "@pbot hello", "author": {"id": "alice", "bot": false}, "mentions": [{"id": "b1"}]},
                            {"id": "102", "content": "@pbot hack", "author": {"id": "mallory", "bot": false}, "mentions": [{"id": "b1"}]}
                        ])
                        .to_string()
                    } else if path.starts_with("/channels/") {
                        json!({"id": "123456789012345678", "guild_id": guild_id}).to_string()
                    } else if path.starts_with("/conversations.history") {
                        // Realistic Slack payload: NO `team` field!
                        json!({
                            "ok": true,
                            "messages": [
                                {"ts": "1700000001.000100", "user": "alice", "text": "@pbot hello"},
                                {"ts": "1700000002.000100", "user": "mallory", "text": "@pbot hack"}
                            ]
                        })
                        .to_string()
                    } else if path.starts_with("/auth.test") {
                        json!({"ok": true, "team_id": team_id}).to_string()
                    } else {
                        json!({"ok": true, "ts": "1700000003.000100"}).to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
            });
            (url, stop, handle)
        }

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-mp3-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(jeo_bot_store::BotHome::new(base.join("home")));
        orch.create_bot(CreateBotParams {
            name: "pbot".into(),
            slug: Some("pbot".into()),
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
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();
        orch.connector_add(&crate::ConnectorAddRequest {
            bot_slug: "pbot".into(),
            kind: jeo_bot_types::ConnectorKind::Discord,
            workspace_id: "G_MATCH".into(),
            display_name: None,
            token_env: None,
            auth_mode: None,
            members: vec!["alice".into()],
            allowed_role_ids: vec![],
            google_enabled: false,
            mentions_known: true,
            config_json: None,
        })
        .unwrap();
        orch.connector_add(&crate::ConnectorAddRequest {
            bot_slug: "pbot".into(),
            kind: jeo_bot_types::ConnectorKind::Slack,
            workspace_id: "T_MATCH".into(),
            display_name: None,
            token_env: None,
            auth_mode: None,
            members: vec!["alice".into()],
            allowed_role_ids: vec![],
            google_enabled: false,
            mentions_known: true,
            config_json: None,
        })
        .unwrap();
        std::env::set_var("JEO_MP3_TOK", "tok_test");
        orch.channel_add(AddChannelParams {
            name: "dc-poll".into(),
            kind: ChannelKind::Discord,
            bot_slug: "pbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("JEO_MP3_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("123456789012345678".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();
        orch.channel_add(AddChannelParams {
            name: "sl-poll".into(),
            kind: ChannelKind::Slack,
            bot_slug: "pbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("JEO_MP3_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C12345678".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("dc-poll", "100").unwrap();
        db.set_channel_cursor("sl-poll", "1700000000.000100")
            .unwrap();
        drop(db);

        let opts = ChannelListenOptions {
            once: true,
            dry_run: true,
            interval_secs: CHANNEL_POLL_MIN_INTERVAL_SECS,
            max_polls: Some(1),
            ask_opts: AskOptions {
                dry_run: true,
                ..AskOptions::default()
            },
        };

        // 1. Matching guild/team: alice processed (1), mallory declined/skipped (1)
        let (match_url, s1, h1) = spawn_mock("G_MATCH", "T_MATCH");
        let t_match = ChannelTransport::for_test(match_url.clone(), match_url);
        let dc_ok = orch
            .channel_listen_with_transport("dc-poll", &opts, &t_match)
            .unwrap();
        let sl_ok = orch
            .channel_listen_with_transport("sl-poll", &opts, &t_match)
            .unwrap();
        s1.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = h1.join();
        assert_eq!(dc_ok.messages_processed, 1);
        assert_eq!(dc_ok.messages_skipped, 1);
        assert_eq!(sl_ok.messages_processed, 1);
        assert_eq!(sl_ok.messages_skipped, 1);

        // 2. Non-matching guild/team: both alice and mallory declined/skipped (0 processed, 2 skipped)
        let (other_url, s2, h2) = spawn_mock("G_OTHER", "T_OTHER");
        let t_other = ChannelTransport::for_test(other_url.clone(), other_url);
        let dc_no = orch
            .channel_listen_with_transport("dc-poll", &opts, &t_other)
            .unwrap();
        let sl_no = orch
            .channel_listen_with_transport("sl-poll", &opts, &t_other)
            .unwrap();
        s2.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = h2.join();
        assert_eq!(dc_no.messages_processed, 0);
        assert_eq!(dc_no.messages_skipped, 2);
        assert_eq!(sl_no.messages_processed, 0);
        assert_eq!(sl_no.messages_skipped, 2);

        let _ = Arc::<Mutex<()>>::default();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn lq3_workspace_lookup_transient_error_preserves_cursor_and_caches_definite_none() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        struct ServerGuard {
            stop: Arc<AtomicBool>,
            handle: Option<std::thread::JoinHandle<()>>,
        }
        impl Drop for ServerGuard {
            fn drop(&mut self) {
                self.stop.store(true, Ordering::Relaxed);
                if let Some(h) = self.handle.take() {
                    let _ = h.join();
                }
            }
        }

        let spawn_custom = |mode: Arc<AtomicUsize>, hits: Arc<AtomicUsize>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_c = Arc::clone(&stop);
            let h = std::thread::spawn(move || {
                while !stop_c.load(Ordering::Relaxed) {
                    let Ok((mut s, _)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    let _ = s.set_nonblocking(false);
                    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
                    let mut req_buf = Vec::with_capacity(1024);
                    let mut tmp = [0u8; 1024];
                    while req_buf.len() < 16_384 {
                        match s.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(n) => {
                                req_buf.extend_from_slice(&tmp[..n]);
                                if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                    let req = String::from_utf8_lossy(&req_buf);
                    let line = req.lines().next().unwrap_or("");
                    let cur_mode = mode.load(Ordering::Relaxed);
                    let (status, body) = if line.contains("/messages") {
                        (
                            "200 OK",
                            serde_json::json!([
                                {"id":"101","author":{"id":"alice","bot":false},"content":"@pbot hi 1","mentions":[{"id":"bot"}]},
                                {"id":"102","author":{"id":"alice","bot":false},"content":"@pbot hi 2","mentions":[{"id":"bot"}]}
                            ])
                            .to_string(),
                        )
                    } else if line.contains("/channels/") {
                        hits.fetch_add(1, Ordering::Relaxed);
                        match cur_mode {
                            0 => ("500 Internal Server Error", "{\"error\":\"boom\"}".into()),
                            1 => ("200 OK", "{\"id\":\"123456789012345678\"}".into()),
                            _ => (
                                "200 OK",
                                "{\"id\":\"123456789012345678\",\"guild_id\":\"G_OK\"}".into(),
                            ),
                        }
                    } else {
                        ("404 Not Found", "{}".into())
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
            });
            (format!("http://127.0.0.1:{port}"), stop, h)
        };

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-w45-lq3-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let _base_guard = TempDirGuard(base.clone());
        let ws = base.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(jeo_bot_store::BotHome::new(base.join("home")));
        orch.create_bot(CreateBotParams {
            name: "pbot".into(),
            slug: Some("pbot".into()),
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
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();
        orch.connector_add(&crate::ConnectorAddRequest {
            bot_slug: "pbot".into(),
            kind: jeo_bot_types::ConnectorKind::Discord,
            workspace_id: "G_OK".into(),
            display_name: None,
            token_env: None,
            auth_mode: None,
            members: vec!["alice".into()],
            allowed_role_ids: vec![],
            google_enabled: false,
            mentions_known: true,
            config_json: None,
        })
        .unwrap();
        std::env::set_var("JEO_LQ3_TOK", "tok_lq3");
        orch.channel_add(AddChannelParams {
            name: "dc-lq3".into(),
            kind: ChannelKind::Discord,
            bot_slug: "pbot".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("JEO_LQ3_TOK".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("123456789012345678".into()),
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
        })
        .unwrap();
        let db = orch.home.open_db().unwrap();
        db.set_channel_cursor("dc-lq3", "100").unwrap();
        drop(db);

        let mode = Arc::new(AtomicUsize::new(0));
        let hits = Arc::new(AtomicUsize::new(0));
        let (url, stop, h) = spawn_custom(Arc::clone(&mode), Arc::clone(&hits));
        let _srv_guard = ServerGuard {
            stop,
            handle: Some(h),
        };
        let t = ChannelTransport::for_test(url.clone(), url);
        let opts = ChannelListenOptions {
            once: true,
            dry_run: true,
            interval_secs: CHANNEL_POLL_MIN_INTERVAL_SECS,
            max_polls: Some(1),
            ask_opts: AskOptions {
                dry_run: true,
                ..AskOptions::default()
            },
        };

        // 1. Transient 500 error aborts poll and keeps cursor at "100"
        assert!(orch
            .channel_listen_with_transport("dc-lq3", &opts, &t)
            .is_err());
        assert_eq!(
            orch.home
                .open_db()
                .unwrap()
                .get_channel_cursor("dc-lq3")
                .unwrap()
                .as_deref(),
            Some("100")
        );

        // 2. Definite no-guild response caches DefiniteNone (1 lookup across 2 messages) & fails closed
        mode.store(1, Ordering::Relaxed);
        hits.store(0, Ordering::Relaxed);
        let rep_none = orch
            .channel_listen_with_transport("dc-lq3", &opts, &t)
            .unwrap();
        assert_eq!(rep_none.messages_processed, 0);
        assert_eq!(rep_none.messages_skipped, 2);
        assert_eq!(hits.load(Ordering::Relaxed), 1);

        // 3. Recovery resolves guild and processes both messages cleanly
        mode.store(2, Ordering::Relaxed);
        let rep_ok = orch
            .channel_listen_with_transport("dc-lq3", &opts, &t)
            .unwrap();
        assert_eq!(rep_ok.messages_processed, 2);
    }
}
