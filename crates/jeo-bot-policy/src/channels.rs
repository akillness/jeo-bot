//! Channel security policy: env-var-only secret references, SSRF host pinning,
//! Slack HMAC-SHA256 verification, Discord Ed25519 verification, UTF-8 chunking,
//! mention neutralization, and outbound secret redaction.

use crate::env_filter::redact_secrets;
use crate::policy_gate::{
    validate_bot_slug, DISCORD_MAX_MESSAGE_CHARS, SLACK_MAX_MESSAGE_CHARS,
    WEBHOOK_REPLAY_WINDOW_SECS,
};
use crate::sha256::{ct_eq, hex_decode, hex_encode, hmac_sha256};
use ed25519_dalek::{Signature, VerifyingKey};
use jeo_bot_types::ChannelKind;
use serde_json::{json, Value};
use std::net::IpAddr;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ChannelPolicyError {
    #[error("invalid channel name '{0}': must match ^[a-z0-9]+(?:-[a-z0-9]+)*$ (1..=48 chars)")]
    InvalidChannelName(String),
    #[error("raw secret or URL rejected for '{field}': pass an environment variable name instead (e.g. {hint})")]
    RawSecretNotAllowed { field: String, hint: &'static str },
    #[error("invalid env var name for '{field}': must match ^[A-Z][A-Z0-9_]{{1,63}}$ (pass an environment variable name, not a secret value)")]
    InvalidEnvVarName { field: String },
    #[error("invalid {kind} channel id '{value}'")]
    InvalidChannelId { kind: String, value: String },
    #[error("invalid cursor or timestamp: {0}")]
    InvalidCursorOrTs(String),
    #[error("SSRF policy rejected {kind} URL: {reason}")]
    SsrfRejected { kind: String, reason: String },
    #[error("missing or malformed signature timestamp")]
    InvalidTimestamp,
    #[error("signature timestamp outside ±{WEBHOOK_REPLAY_WINDOW_SECS}s replay window")]
    TimestampExpired,
    #[error("malformed signature header")]
    MalformedSignature,
    #[error("invalid Ed25519 public key")]
    InvalidPublicKey,
    #[error("signature verification failed")]
    InvalidSignature,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundPrepared {
    pub chunks: Vec<String>,
    pub redacted_lines: usize,
    pub dropped_key_blocks: usize,
    pub scrubbed_urls: usize,
}

pub fn validate_channel_name(name: &str) -> Result<(), ChannelPolicyError> {
    validate_bot_slug(name).map_err(|_| ChannelPolicyError::InvalidChannelName(name.to_string()))
}

fn env_hint_for_field(field: &str) -> &'static str {
    match field {
        "webhook_env" | "webhook-env" => "DISCORD_WEBHOOK_URL or SLACK_WEBHOOK_URL",
        "token_env" | "token-env" => "DISCORD_BOT_TOKEN or SLACK_BOT_TOKEN",
        "signing_secret_env" | "signing-secret-env" => "SLACK_SIGNING_SECRET",
        "public_key_env" | "public-key-env" => "DISCORD_PUBLIC_KEY",
        "api_key_env" | "api-key-env" => {
            "ANTHROPIC_API_KEY, OPENAI_API_KEY, GEMINI_API_KEY, or OPENROUTER_API_KEY"
        }
        _ => "MY_CHANNEL_SECRET",
    }
}

pub fn validate_env_var_name(field: &str, value: &str) -> Result<(), ChannelPolicyError> {
    let trimmed = value.trim();
    let lower = trimmed.to_ascii_lowercase();
    let hint = env_hint_for_field(field);

    // Explicitly detect raw tokens, keys, and URLs with an actionable message.
    let looks_like_url = lower.contains("://")
        || lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("hooks.slack.com")
        || lower.starts_with("discord.com");
    let looks_like_token = [
        "xoxb-", "xoxp-", "xoxa-", "xapp-", "xoxs-", "xoxe-", "sk-", "ghp_", "gho_", "ghu_",
        "ghs_", "ghr_", "bearer ", "bot ",
    ]
    .iter()
    .any(|p| lower.starts_with(p));
    let looks_like_hex_key = matches!(trimmed.len(), 32 | 64 | 128)
        && !trimmed.contains('_')
        && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    let has_secret_punct = trimmed.contains(['.', '/', ':', '@', '-', ' ', '\t', '\r', '\n']);

    if looks_like_url || looks_like_token || looks_like_hex_key || has_secret_punct {
        return Err(ChannelPolicyError::RawSecretNotAllowed {
            field: field.to_string(),
            hint,
        });
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || bytes.len() > 64 || !bytes[0].is_ascii_uppercase() {
        return Err(ChannelPolicyError::InvalidEnvVarName {
            field: field.to_string(),
        });
    }
    if !bytes[1..]
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
    {
        return Err(ChannelPolicyError::InvalidEnvVarName {
            field: field.to_string(),
        });
    }
    Ok(())
}

pub fn validate_discord_application_id(id: &str) -> Result<(), ChannelPolicyError> {
    if (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(ChannelPolicyError::InvalidChannelId {
            kind: "discord-application".to_string(),
            value: "[invalid]".to_string(),
        })
    }
}

pub fn validate_discord_interaction_token(token: &str) -> Result<(), ChannelPolicyError> {
    let valid = (1..=256).contains(&token.len())
        && !token.contains("..")
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(ChannelPolicyError::InvalidCursorOrTs(
            "invalid discord interaction token".to_string(),
        ))
    }
}

pub fn validate_channel_id(kind: ChannelKind, id: &str) -> Result<(), ChannelPolicyError> {
    let trimmed = id.trim();
    let ok = match kind {
        ChannelKind::Discord => {
            (5..=32).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_digit())
        }
        ChannelKind::Slack => {
            (4..=32).contains(&trimmed.len())
                && trimmed
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        }
    };
    if ok {
        Ok(())
    } else {
        Err(ChannelPolicyError::InvalidChannelId {
            kind: kind.as_str().to_string(),
            value: id.to_string(),
        })
    }
}

pub fn validate_cursor_or_ts(kind: ChannelKind, val: &str) -> Result<(), ChannelPolicyError> {
    let trimmed = val.trim();
    let ok = match kind {
        ChannelKind::Discord => {
            (1..=32).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_digit())
        }
        ChannelKind::Slack => {
            if let Some((sec, frac)) = trimmed.split_once('.') {
                (1..=16).contains(&sec.len())
                    && sec.bytes().all(|b| b.is_ascii_digit())
                    && (1..=10).contains(&frac.len())
                    && frac.bytes().all(|b| b.is_ascii_digit())
            } else {
                (1..=16).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_digit())
            }
        }
    };
    if ok {
        Ok(())
    } else {
        Err(ChannelPolicyError::InvalidCursorOrTs(val.to_string()))
    }
}

/// Strictly parse an HTTPS URL with no userinfo, explicit port, IP literal,
/// fragment, backslash, or path traversal segments.
fn parse_pinned_https_url(kind: &str, url: &str) -> Result<(String, String), ChannelPolicyError> {
    let reject = |reason: &str| ChannelPolicyError::SsrfRejected {
        kind: kind.to_string(),
        reason: reason.to_string(),
    };
    if url.is_empty()
        || url
            .chars()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err(reject("URL is empty or contains whitespace/control chars"));
    }
    if url.contains('#') || url.contains('\\') {
        return Err(reject("URL fragments and backslashes are forbidden"));
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return Err(reject("scheme must be strictly https://"));
    };
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(reject("missing host"));
    }
    if authority.contains('@') {
        return Err(reject("userinfo (@) is forbidden"));
    }
    if authority.contains(':') || authority.contains('[') || authority.contains(']') {
        return Err(reject("explicit ports and IPv6 literals are forbidden"));
    }
    let host = authority.to_ascii_lowercase();
    if host.parse::<IpAddr>().is_ok() {
        return Err(reject("IP literal hosts are forbidden"));
    }
    let tail = &rest[authority_end..];
    let path = tail.split('?').next().unwrap_or("");
    let lower_path = path.to_ascii_lowercase();
    if lower_path.contains("%2e") || lower_path.contains("%2f") || lower_path.contains("%5c") {
        return Err(reject("percent-encoded path separators/dots are forbidden"));
    }
    for seg in path.split('/') {
        if seg == ".." || seg == "." {
            return Err(reject("path traversal segments are forbidden"));
        }
    }
    Ok((host, path.to_string()))
}

pub fn validate_discord_webhook_url(url: &str) -> Result<(), ChannelPolicyError> {
    let (host, path) = parse_pinned_https_url("discord-webhook", url)?;
    if host != "discord.com" && host != "discordapp.com" {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "discord-webhook".to_string(),
            reason: format!("host '{host}' is not discord.com or discordapp.com"),
        });
    }
    let Some(rest) = path.strip_prefix("/api/webhooks/") else {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "discord-webhook".to_string(),
            reason: "path must start with /api/webhooks/".to_string(),
        });
    };
    let mut parts = rest.split('/');
    let id = parts.next().unwrap_or("");
    let token = parts.next().unwrap_or("");
    let extra = parts.next();
    let valid_token = !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || !valid_token || extra.is_some() {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "discord-webhook".to_string(),
            reason: "path must match /api/webhooks/<id>/<token>".to_string(),
        });
    }
    Ok(())
}

pub fn validate_discord_api_url(url: &str) -> Result<(), ChannelPolicyError> {
    let (host, path) = parse_pinned_https_url("discord-api", url)?;
    if host != "discord.com" {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "discord-api".to_string(),
            reason: format!("host '{host}' is not discord.com"),
        });
    }
    if !path.starts_with("/api/v10/") || path.len() <= "/api/v10/".len() {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "discord-api".to_string(),
            reason: "path must start with /api/v10/".to_string(),
        });
    }
    Ok(())
}

pub fn validate_slack_webhook_url(url: &str) -> Result<(), ChannelPolicyError> {
    let (host, path) = parse_pinned_https_url("slack-webhook", url)?;
    if host != "hooks.slack.com" {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "slack-webhook".to_string(),
            reason: format!("host '{host}' is not hooks.slack.com"),
        });
    }
    let Some(rest) = path.strip_prefix("/services/") else {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "slack-webhook".to_string(),
            reason: "path must start with /services/".to_string(),
        });
    };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|seg| seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "slack-webhook".to_string(),
            reason: "path must match /services/<T>/<B>/<X>".to_string(),
        });
    }
    Ok(())
}

pub fn validate_slack_api_url(url: &str) -> Result<(), ChannelPolicyError> {
    let (host, path) = parse_pinned_https_url("slack-api", url)?;
    if host != "slack.com" {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "slack-api".to_string(),
            reason: format!("host '{host}' is not slack.com"),
        });
    }
    if !path.starts_with("/api/") || path.len() <= "/api/".len() {
        return Err(ChannelPolicyError::SsrfRejected {
            kind: "slack-api".to_string(),
            reason: "path must start with /api/".to_string(),
        });
    }
    Ok(())
}

fn parse_replay_checked_timestamp(
    timestamp_header: &str,
    now_unix_secs: i64,
) -> Result<i64, ChannelPolicyError> {
    if timestamp_header.is_empty() || !timestamp_header.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ChannelPolicyError::InvalidTimestamp);
    }
    let ts: i64 = timestamp_header
        .parse()
        .map_err(|_| ChannelPolicyError::InvalidTimestamp)?;
    if now_unix_secs.abs_diff(ts) > WEBHOOK_REPLAY_WINDOW_SECS {
        return Err(ChannelPolicyError::TimestampExpired);
    }
    Ok(ts)
}

pub fn compute_slack_signature(signing_secret: &str, timestamp: &str, raw_body: &[u8]) -> String {
    let mut basestring = Vec::with_capacity(4 + timestamp.len() + raw_body.len());
    basestring.extend_from_slice(b"v0:");
    basestring.extend_from_slice(timestamp.as_bytes());
    basestring.push(b':');
    basestring.extend_from_slice(raw_body);
    let mac = hmac_sha256(signing_secret.as_bytes(), &basestring);
    format!("v0={}", hex_encode(&mac))
}

pub fn verify_slack_signature(
    signing_secret: &str,
    timestamp_header: &str,
    signature_header: &str,
    raw_body: &[u8],
    now_unix_secs: i64,
) -> Result<(), ChannelPolicyError> {
    if signing_secret.is_empty() {
        return Err(ChannelPolicyError::InvalidSignature);
    }
    let _ = parse_replay_checked_timestamp(timestamp_header, now_unix_secs)?;
    let Some(hex_part) = signature_header.strip_prefix("v0=") else {
        return Err(ChannelPolicyError::MalformedSignature);
    };
    if hex_part.len() != 64
        || !hex_part
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(ChannelPolicyError::MalformedSignature);
    }
    let expected = compute_slack_signature(signing_secret, timestamp_header, raw_body);
    if ct_eq(expected.as_bytes(), signature_header.as_bytes()) {
        Ok(())
    } else {
        Err(ChannelPolicyError::InvalidSignature)
    }
}

pub fn verify_ed25519_raw(
    public_key_hex: &str,
    signature_hex: &str,
    message: &[u8],
) -> Result<(), ChannelPolicyError> {
    let pk_bytes = hex_decode(public_key_hex).ok_or(ChannelPolicyError::InvalidPublicKey)?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| ChannelPolicyError::InvalidPublicKey)?;
    let vk = VerifyingKey::from_bytes(&pk_arr).map_err(|_| ChannelPolicyError::InvalidPublicKey)?;

    if signature_hex.len() != 128 {
        return Err(ChannelPolicyError::MalformedSignature);
    }
    let sig_bytes = hex_decode(signature_hex).ok_or(ChannelPolicyError::MalformedSignature)?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| ChannelPolicyError::MalformedSignature)?;
    let sig = Signature::from_bytes(&sig_arr);

    vk.verify_strict(message, &sig)
        .map_err(|_| ChannelPolicyError::InvalidSignature)
}

pub fn verify_discord_signature(
    public_key_hex: &str,
    timestamp_header: &str,
    signature_hex: &str,
    raw_body: &[u8],
    now_unix_secs: i64,
) -> Result<(), ChannelPolicyError> {
    let _ = parse_replay_checked_timestamp(timestamp_header, now_unix_secs)?;
    let mut message = Vec::with_capacity(timestamp_header.len() + raw_body.len());
    message.extend_from_slice(timestamp_header.as_bytes());
    message.extend_from_slice(raw_body);
    verify_ed25519_raw(public_key_hex, signature_hex, &message)
}

/// Neutralize Slack broadcast and user-group mentions (`<!everyone>`, `<!channel>`,
/// `<!here>`, `<!subteam^...>`, `<!group>`, including labeled forms like `<!here|here>`
/// or `<!subteam^S123|@oncall>`) using HTML entity escaping without introducing
/// invisible zero-width unicode characters.
pub fn neutralize_slack_mentions(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let bytes = text.as_bytes();
    while let Some(rel) = text[cursor..].find("<!") {
        let start = cursor + rel;
        out.push_str(&text[cursor..start]);
        let after_bang = start + 2;
        if let Some(gt_rel) = text[after_bang..].find('>') {
            let inner = &text[after_bang..after_bang + gt_rel];
            let token = inner.split('|').next().unwrap_or("").to_ascii_lowercase();
            if matches!(token.as_str(), "everyone" | "channel" | "here" | "group")
                || token.starts_with("subteam^")
            {
                out.push_str("&lt;!");
                out.push_str(inner);
                out.push_str("&gt;");
                cursor = after_bang + gt_rel + 1;
                continue;
            }
        }
        out.push_str("<!");
        cursor = after_bang;
        if cursor >= bytes.len() {
            break;
        }
    }
    out.push_str(&text[cursor..]);
    out
}

/// Split `text` strictly on UTF-8 char boundaries so every chunk has at most
/// `max_chars` Unicode scalar values.
pub fn chunk_utf8_chars(text: &str, max_chars: usize) -> Vec<String> {
    if text.is_empty() || max_chars == 0 {
        return Vec::new();
    }
    let indices: Vec<(usize, char)> = text.char_indices().collect();
    if indices.len() <= max_chars {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut start_ci = 0usize;
    while start_ci < indices.len() {
        let remaining = indices.len() - start_ci;
        if remaining <= max_chars {
            chunks.push(text[indices[start_ci].0..].to_string());
            break;
        }
        let hard_end_ci = start_ci + max_chars;
        let search_floor = start_ci + max_chars.saturating_sub((max_chars / 4).min(200));
        let mut split_ci = hard_end_ci;
        let mut found_nl = false;
        for ci in (search_floor..hard_end_ci).rev() {
            let ch = indices[ci].1;
            if ch == '\n' {
                split_ci = ci + 1;
                found_nl = true;
                break;
            }
        }
        if !found_nl {
            for ci in (search_floor..hard_end_ci).rev() {
                let ch = indices[ci].1;
                if ch.is_ascii_whitespace() {
                    split_ci = ci + 1;
                    break;
                }
            }
        }
        let byte_start = indices[start_ci].0;
        let byte_end = indices[split_ci].0;
        let slice = &text[byte_start..byte_end];
        if !slice.is_empty() {
            chunks.push(slice.to_string());
        }
        start_ci = split_ci;
    }
    chunks
}

pub fn prepare_outbound_chunks(kind: ChannelKind, raw_text: &str) -> OutboundPrepared {
    let report = redact_secrets(raw_text);
    let safe_text = match kind {
        ChannelKind::Discord => report.text,
        ChannelKind::Slack => neutralize_slack_mentions(&report.text),
    };
    let max_chars = match kind {
        ChannelKind::Discord => DISCORD_MAX_MESSAGE_CHARS as usize,
        ChannelKind::Slack => SLACK_MAX_MESSAGE_CHARS as usize,
    };
    let chunks = chunk_utf8_chars(&safe_text, max_chars);
    OutboundPrepared {
        chunks,
        redacted_lines: report.redacted_lines,
        dropped_key_blocks: report.dropped_key_blocks,
        scrubbed_urls: report.scrubbed_urls,
    }
}

pub fn discord_message_payload(content: &str, reply_to_message_id: Option<&str>) -> Value {
    let mut payload = json!({
        "content": content,
        "allowed_mentions": { "parse": [] },
    });
    if let Some(msg_id) = reply_to_message_id.filter(|s| !s.trim().is_empty()) {
        payload["message_reference"] = json!({ "message_id": msg_id.trim() });
    }
    payload
}

pub fn slack_message_payload(
    text: &str,
    channel_id: Option<&str>,
    thread_ts: Option<&str>,
) -> Value {
    let mut payload = json!({
        "text": text,
    });
    if let Some(ch) = channel_id.filter(|s| !s.trim().is_empty()) {
        payload["channel"] = json!(ch.trim());
    }
    if let Some(ts) = thread_ts.filter(|s| !s.trim().is_empty()) {
        payload["thread_ts"] = json!(ts.trim());
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn slack_official_vector_and_negative_cases() {
        let secret = "8f742231b10e8888abcd99yyyzzz85a5";
        let ts = "1531420618";
        let now = 1531420618i64;
        let body = b"token=xyzz0WbapA4vBCDEFasx0q6G&team_id=T1DC2JH3J&team_domain=testteamnow&channel_id=G8PSS9T3V&channel_name=foobar&user_id=U2CERLKJA&user_name=roadrunner&command=%2Fwebhook-collect&text=&response_url=https%3A%2F%2Fhooks.slack.com%2Fcommands%2FT1DC2JH3J%2F397700885554%2F96rGlfmibIGlgcZRskXaIFfN&trigger_id=398738663015.47445629121.803a0bc887a14d10d2c447fce8b6703c";
        let expected_sig = "v0=a2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503";

        assert!(verify_slack_signature(secret, ts, expected_sig, body, now).is_ok());
        assert!(verify_slack_signature(secret, ts, expected_sig, body, now + 300).is_ok());
        assert!(verify_slack_signature(secret, ts, expected_sig, body, now - 300).is_ok());

        // Expired replay window
        assert_eq!(
            verify_slack_signature(secret, ts, expected_sig, body, now + 301),
            Err(ChannelPolicyError::TimestampExpired)
        );
        assert_eq!(
            verify_slack_signature(secret, ts, expected_sig, body, now - 301),
            Err(ChannelPolicyError::TimestampExpired)
        );
        // Tampered body
        assert_eq!(
            verify_slack_signature(secret, ts, expected_sig, b"tampered", now),
            Err(ChannelPolicyError::InvalidSignature)
        );
        // Tampered timestamp
        assert_eq!(
            verify_slack_signature(secret, "1531420619", expected_sig, body, now),
            Err(ChannelPolicyError::InvalidSignature)
        );
        // Uppercase / malformed signature
        assert_eq!(
            verify_slack_signature(secret, ts, &expected_sig.to_ascii_uppercase(), body, now),
            Err(ChannelPolicyError::MalformedSignature)
        );
        assert_eq!(
            verify_slack_signature(secret, ts, "v1=deadbeef", body, now),
            Err(ChannelPolicyError::MalformedSignature)
        );
        assert_eq!(
            verify_slack_signature(secret, "-1", expected_sig, body, now),
            Err(ChannelPolicyError::InvalidTimestamp)
        );
    }

    #[test]
    fn discord_ed25519_rfc8032_and_replay_window() {
        // RFC 8032 Section 7.1 Test 1
        assert!(verify_ed25519_raw(
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
            b"",
        )
        .is_ok());
        // RFC 8032 Section 7.1 Test 2
        assert!(verify_ed25519_raw(
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
            &[0x72],
        )
        .is_ok());
        // RFC 8032 Section 7.1 Test 3
        assert!(verify_ed25519_raw(
            "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
            &[0xaf, 0x82],
        )
        .is_ok());

        // Generated keypair Discord timestamp + raw_body verification
        let seed = [0x42u8; 32];
        let sk = SigningKey::from_bytes(&seed);
        let pk_hex = hex_encode(sk.verifying_key().as_bytes());
        let ts = "1700000000";
        let body = br#"{"type":1}"#;
        let mut msg = Vec::new();
        msg.extend_from_slice(ts.as_bytes());
        msg.extend_from_slice(body);
        let sig_hex = hex_encode(&sk.sign(&msg).to_bytes());

        assert!(verify_discord_signature(&pk_hex, ts, &sig_hex, body, 1700000000).is_ok());
        assert_eq!(
            verify_discord_signature(&pk_hex, ts, &sig_hex, br#"{"type":2}"#, 1700000000),
            Err(ChannelPolicyError::InvalidSignature)
        );
        assert_eq!(
            verify_discord_signature(&pk_hex, "1700000001", &sig_hex, body, 1700000000),
            Err(ChannelPolicyError::InvalidSignature)
        );
        assert_eq!(
            verify_discord_signature(&pk_hex, ts, &sig_hex, body, 1700000301),
            Err(ChannelPolicyError::TimestampExpired)
        );
        assert_eq!(
            verify_discord_signature(&pk_hex, ts, "not-hex", body, 1700000000),
            Err(ChannelPolicyError::MalformedSignature)
        );
        assert_eq!(
            verify_discord_signature("bad", ts, &sig_hex, body, 1700000000),
            Err(ChannelPolicyError::InvalidPublicKey)
        );
    }

    #[test]
    fn ssrf_host_pinning_accepts_official_and_rejects_bypasses() {
        assert!(validate_discord_webhook_url(
            "https://discord.com/api/webhooks/123456789/abc_DEF-123"
        )
        .is_ok());
        assert!(validate_discord_webhook_url(
            "https://discordapp.com/api/webhooks/123456789/token?wait=true"
        )
        .is_ok());
        assert!(validate_discord_api_url(
            "https://discord.com/api/v10/channels/123456789/messages"
        )
        .is_ok());
        assert!(validate_slack_webhook_url(
            "https://hooks.slack.com/services/T0001/B0002/XXXXXXXX"
        )
        .is_ok());
        assert!(validate_slack_api_url("https://slack.com/api/chat.postMessage").is_ok());

        for bad in [
            "http://discord.com/api/webhooks/123/abc",
            "https://user:pass@discord.com/api/webhooks/123/abc",
            "https://127.0.0.1/api/webhooks/123/abc",
            "https://[::1]/api/webhooks/123/abc",
            "https://169.254.169.254/latest/meta-data/",
            "https://10.0.0.1/api/webhooks/123/abc",
            "https://discord.com.attacker.com/api/webhooks/123/abc",
            "https://discord.com:8443/api/webhooks/123/abc",
            "https://discord.com/api/webhooks/123/../456",
            "https://discord.com/api/v10/channels/123",
            "https://evil.example/api/webhooks/123/abc",
        ] {
            assert!(
                validate_discord_webhook_url(bad).is_err(),
                "expected reject for discord webhook: {bad}"
            );
        }
        for bad in [
            "http://hooks.slack.com/services/T1/B1/X1",
            "https://user@hooks.slack.com/services/T1/B1/X1",
            "https://hooks.slack.com.evil.test/services/T1/B1/X1",
            "https://hooks.slack.com:443/services/T1/B1/X1",
            "https://hooks.slack.com/services/T1/B1/../X1",
            "https://slack.com/api/chat.postMessage",
        ] {
            assert!(
                validate_slack_webhook_url(bad).is_err(),
                "expected reject for slack webhook: {bad}"
            );
        }
        assert!(validate_discord_api_url("https://discordapp.com/api/v10/channels/1").is_err());
        assert!(validate_slack_api_url("https://hooks.slack.com/api/chat.postMessage").is_err());
    }

    #[test]
    fn env_var_validation_rejects_raw_tokens_and_urls() {
        assert!(validate_env_var_name("webhook_env", "DISCORD_WEBHOOK_URL").is_ok());
        assert!(validate_env_var_name("signing_secret_env", "SLACK_SIGNING_SECRET").is_ok());
        assert!(validate_env_var_name("token_env", "A1").is_ok());

        for raw in [
            "xoxb-123456-abcdef",
            "https://discord.com/api/webhooks/123/token",
            "https://hooks.slack.com/services/T1/B1/X1",
            "MTIzNDU2Nzg5.abcdef.ghijkl",
            "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
            "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789",
        ] {
            assert!(
                matches!(
                    validate_env_var_name("token_env", raw),
                    Err(ChannelPolicyError::RawSecretNotAllowed { .. })
                ),
                "expected RawSecretNotAllowed for {raw}"
            );
        }
        for bad in ["", "A", "lowercase", "1ABC", "HAS SPACE", &"A".repeat(65)] {
            assert!(
                validate_env_var_name("token_env", bad).is_err(),
                "expected error for {bad}"
            );
        }

        // R2-L9: rejected alphanumeric secret must NEVER be echoed back in error output
        let alpha_secret = "MyRawAlphanumericSecret987654321";
        let err = validate_env_var_name("token_env", alpha_secret).unwrap_err();
        assert!(!err.to_string().contains(alpha_secret));

        // R2-M2: Discord application_id and interaction token validation
        assert!(validate_discord_application_id("123456789012345678").is_ok());
        assert!(validate_discord_application_id("").is_err());
        assert!(validate_discord_application_id("123abc").is_err());
        assert!(validate_discord_application_id(&"1".repeat(33)).is_err());
        assert!(validate_discord_interaction_token("abc_DEF-123.xyz").is_ok());
        assert!(validate_discord_interaction_token("").is_err());
        assert!(validate_discord_interaction_token("abc..def").is_err());
        assert!(validate_discord_interaction_token("abc/def").is_err());
        assert!(validate_discord_interaction_token(&"a".repeat(257)).is_err());
        assert!(validate_discord_api_url(
            "https://discord.com/api/v10/webhooks/12345/tok_1/messages/@original"
        )
        .is_ok());
    }

    #[test]
    fn redaction_utf8_chunking_and_mention_neutralization() {
        // Redaction before outbound send
        let prepared = prepare_outbound_chunks(
            ChannelKind::Discord,
            "ok line\napi_key: super-secret-value\nsk-ant-api03-1234567890abcdef\nxoxb-1234567890abcdef",
        );
        assert!(prepared.redacted_lines >= 3);
        let joined = prepared.chunks.join("");
        assert!(joined.contains("ok line"));
        assert!(!joined.contains("super-secret-value"));
        assert!(!joined.contains("sk-ant-api03-1234567890abcdef"));
        assert!(!joined.contains("xoxb-1234567890abcdef"));

        // Discord mention neutralization
        let payload = discord_message_payload("hello @everyone", Some("999"));
        assert_eq!(payload["allowed_mentions"]["parse"], json!([]));
        assert_eq!(payload["message_reference"]["message_id"], json!("999"));

        // Slack mention neutralization (case-insensitive + labeled + subteam/group forms)
        let slack_prep = prepare_outbound_chunks(
            ChannelKind::Slack,
            "ping <!everyone> and <!channel> and <!here> and <!HERE|here> and <!subteam^S123456> and <!subteam^S999|@oncall> and <!group> and <@U123>",
        );
        let s = &slack_prep.chunks[0];
        assert!(!s.contains("<!everyone>"));
        assert!(!s.contains("<!channel>"));
        assert!(!s.contains("<!here>"));
        assert!(!s.contains("<!HERE|here>"));
        assert!(!s.contains("<!subteam^S123456>"));
        assert!(!s.contains("<!subteam^S999|@oncall>"));
        assert!(!s.contains("<!group>"));
        assert!(s.contains("&lt;!everyone&gt;"));
        assert!(s.contains("&lt;!channel&gt;"));
        assert!(s.contains("&lt;!here&gt;"));
        assert!(s.contains("&lt;!HERE|here&gt;"));
        assert!(s.contains("&lt;!subteam^S123456&gt;"));
        assert!(s.contains("&lt;!subteam^S999|@oncall&gt;"));
        assert!(s.contains("&lt;!group&gt;"));
        assert!(s.contains("<@U123>"));

        // Korean Hangul + 4-byte emoji UTF-8 chunking for Discord (2000) and Slack (3500)
        let unit = "한글테스트🚀🔥";
        let long_text = unit.repeat(700); // 7 * 700 = 4900 chars
        let d_chunks = chunk_utf8_chars(&long_text, DISCORD_MAX_MESSAGE_CHARS as usize);
        assert!(d_chunks.len() >= 3);
        assert_eq!(d_chunks.concat(), long_text);
        for c in &d_chunks {
            assert!(c.chars().count() <= DISCORD_MAX_MESSAGE_CHARS as usize);
        }

        let s_chunks = chunk_utf8_chars(&long_text, SLACK_MAX_MESSAGE_CHARS as usize);
        assert!(s_chunks.len() >= 2);
        assert_eq!(s_chunks.concat(), long_text);
        for c in &s_chunks {
            assert!(c.chars().count() <= SLACK_MAX_MESSAGE_CHARS as usize);
        }
    }
}
