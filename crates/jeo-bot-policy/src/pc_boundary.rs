//! Phase S4-C remote PC companion security boundary policy (1:1 mirror of
//! `rattle/crates/pc_link_fsm`):
//! - Strict `#[serde(deny_unknown_fields)]` permission schema (no empty-string
//!   variants, no implicit defaults).
//! - Companion server URL & `jeobts://` link URI validation.
//! - Crockford base32 pairing code normalization & validation.
//! - Device FSM (`pairing | online | offline | revoked`, 16 pairs) and Job FSM
//!   (`queued | leased | done | failed | cancelled`, 25 pairs).
//! - Cross-OS shared folder boundary validation blocking roots, `$HOME`,
//!   `~/Library`, `/System/Volumes/Data/.../Library`, OS dirs, `JEO_BOT_HOME`,
//!   secret dirs, UNC paths, symlinks, Finder Aliases, and Windows reparse points.

use crate::browser::is_canonical_loopback_host;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

pub const PAIR_CODE_LEN: u32 = 8;
pub const PAIR_CODE_TTL_SECS: u64 = 600;
pub const MAX_PAIR_ATTEMPTS: u32 = 5;
pub const MAX_PARTED_DEVICES: u32 = 200;
pub const POLL_HOLD_MAX_SECS: u64 = 25;
pub const MAX_PENDING_JOBS_PER_DEVICE: u32 = 16;
pub const MAX_COMPANION_URL_LEN: u32 = 120;
pub const CROCKFORD_BASE32_ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

const FINDER_BOOKMARK_MAGIC: &[u8; 16] = b"book\0\0\0\0mark\0\0\0\0";

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

/// Strict browser delegation permission (no empty-string fallback).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserPermission {
    Off,
    ReadOnly,
    AskBeforeAct,
}

impl BrowserPermission {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::ReadOnly => "read_only",
            Self::AskBeforeAct => "ask_before_act",
        }
    }
}

/// Strict owner approval delivery channel (no empty-string fallback).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalChannel {
    HereOnly,
    BothHereAndServer,
}

impl ApprovalChannel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HereOnly => "here_only",
            Self::BothHereAndServer => "both_here_and_server",
        }
    }
}

/// Strict fail-closed companion PC permissions.
/// Deliberately omits `#[serde(default)]` on every field and rejects unknown fields
/// so malformed UI/JXA-style payloads (`{"browser":""}`, missing or extra keys) fail closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PcPermissions {
    pub browser: BrowserPermission,
    pub share_folder: bool,
    pub show_status: bool,
    pub approval_channel: ApprovalChannel,
    pub autostart: bool,
}

impl PcPermissions {
    pub const fn safe_default() -> Self {
        Self {
            browser: BrowserPermission::Off,
            share_folder: false,
            show_status: true,
            approval_channel: ApprovalChannel::HereOnly,
            autostart: false,
        }
    }

    pub fn from_strict_json(raw: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(raw).map_err(|e| format!("invalid pc permissions: {e}"))
    }

    pub fn from_strict_json_bytes(raw: &[u8]) -> Result<Self, String> {
        serde_json::from_slice::<Self>(raw).map_err(|e| format!("invalid pc permissions: {e}"))
    }

    pub fn allows_folder_access(&self) -> bool {
        self.share_folder
    }

    pub fn requires_oob_receipt_for_action(&self, action_kind: &str) -> bool {
        matches!(
            action_kind.trim().to_ascii_lowercase().as_str(),
            "browser_act"
                | "browser_click"
                | "browser_submit"
                | "folder_write"
                | "shell_exec"
                | "privileged_action"
        ) || (action_kind.starts_with("browser_")
            && self.browser == BrowserPermission::AskBeforeAct)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PcDeviceState {
    Pairing,
    Online,
    Offline,
    Revoked,
}

impl PcDeviceState {
    pub const ALL: [Self; 4] = [Self::Pairing, Self::Online, Self::Offline, Self::Revoked];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pairing => "pairing",
            Self::Online => "online",
            Self::Offline => "offline",
            Self::Revoked => "revoked",
        }
    }
}

impl FromStr for PcDeviceState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pairing" => Ok(Self::Pairing),
            "online" => Ok(Self::Online),
            "offline" => Ok(Self::Offline),
            "revoked" => Ok(Self::Revoked),
            other => Err(format!("invalid pc device state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PcJobState {
    Queued,
    Leased,
    Done,
    Failed,
    Cancelled,
}

impl PcJobState {
    pub const ALL: [Self; 5] = [
        Self::Queued,
        Self::Leased,
        Self::Done,
        Self::Failed,
        Self::Cancelled,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Leased => "leased",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

impl FromStr for PcJobState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "queued" => Ok(Self::Queued),
            "leased" => Ok(Self::Leased),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(format!("invalid pc job state '{other}'")),
        }
    }
}

pub fn is_terminal_pc_device_state(state: PcDeviceState) -> bool {
    match state {
        PcDeviceState::Revoked => true,
        PcDeviceState::Pairing | PcDeviceState::Online | PcDeviceState::Offline => false,
    }
}

pub fn can_pc_device_transition(from: PcDeviceState, to: PcDeviceState) -> bool {
    match from {
        PcDeviceState::Pairing => match to {
            PcDeviceState::Pairing => false,
            PcDeviceState::Online => true,
            PcDeviceState::Offline => true,
            PcDeviceState::Revoked => true,
        },
        PcDeviceState::Online => match to {
            PcDeviceState::Pairing => false,
            PcDeviceState::Online => false,
            PcDeviceState::Offline => true,
            PcDeviceState::Revoked => true,
        },
        PcDeviceState::Offline => match to {
            PcDeviceState::Pairing => false,
            PcDeviceState::Online => true,
            PcDeviceState::Offline => false,
            PcDeviceState::Revoked => true,
        },
        PcDeviceState::Revoked => false,
    }
}

pub fn is_terminal_pc_job_state(state: PcJobState) -> bool {
    match state {
        PcJobState::Done | PcJobState::Failed | PcJobState::Cancelled => true,
        PcJobState::Queued | PcJobState::Leased => false,
    }
}

pub fn can_pc_job_transition(from: PcJobState, to: PcJobState) -> bool {
    match from {
        PcJobState::Queued => match to {
            PcJobState::Queued => false,
            PcJobState::Leased => true,
            PcJobState::Done => false,
            PcJobState::Failed => false,
            PcJobState::Cancelled => true,
        },
        PcJobState::Leased => match to {
            PcJobState::Queued => false,
            PcJobState::Leased => false,
            PcJobState::Done => true,
            PcJobState::Failed => true,
            PcJobState::Cancelled => true,
        },
        PcJobState::Done => false,
        PcJobState::Failed => false,
        PcJobState::Cancelled => false,
    }
}

pub fn clamp_poll_hold_secs(requested: u64) -> u64 {
    if requested > POLL_HOLD_MAX_SECS {
        POLL_HOLD_MAX_SECS
    } else {
        requested
    }
}

pub fn can_enqueue_pc_job(pending_jobs: u32) -> bool {
    pending_jobs < MAX_PENDING_JOBS_PER_DEVICE
}

pub fn is_pair_attempt_allowed(attempts: u32, max_attempts: u32) -> bool {
    attempts < max_attempts
}

/// Normalize a user-entered Crockford base32 pairing code (`-` and spaces stripped,
/// uppercased, `O`->`0`, `I`/`L`->`1`), returning `None` if length != 8 or invalid char.
pub fn normalize_crockford_pair_code(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(PAIR_CODE_LEN as usize);
    for ch in raw.chars() {
        if ch == '-' || ch == ' ' {
            continue;
        }
        let mapped = match ch.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !CROCKFORD_BASE32_ALPHABET.contains(mapped) {
            return None;
        }
        out.push(mapped);
    }
    if out.len() == PAIR_CODE_LEN as usize {
        Some(out)
    } else {
        None
    }
}

/// Strictly check that `code` is already an exact 8-character Crockford base32 string.
pub fn is_valid_crockford_pair_code(code: &str) -> bool {
    code.len() == PAIR_CODE_LEN as usize
        && code
            .chars()
            .all(|c| CROCKFORD_BASE32_ALPHABET.contains(c) && !c.is_ascii_lowercase())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedCompanionUrl {
    pub normalized_url: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub is_loopback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedJeobtsLink {
    pub server: ValidatedCompanionUrl,
    pub pair_code: String,
}

fn has_forbidden_url_char(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(
                c,
                ';' | '|' | '&' | '`' | '$' | '(' | ')' | '<' | '>' | '\\' | '"' | '\'' | '{' | '}'
            )
    })
}

/// Validate a companion server base URL (`https://` required unless `allow_loopback` is true
/// for canonical loopback hosts `localhost` / `127.0.0.1` / `[::1]`).
pub fn validate_companion_server_url(
    raw: &str,
    allow_loopback: bool,
) -> Result<ValidatedCompanionUrl, String> {
    if raw.is_empty() {
        return Err("companion server URL cannot be empty".to_string());
    }
    if raw.len() > MAX_COMPANION_URL_LEN as usize {
        return Err(format!(
            "companion server URL exceeds {} chars",
            MAX_COMPANION_URL_LEN
        ));
    }
    if has_forbidden_url_char(raw) {
        return Err(
            "companion server URL contains forbidden control, whitespace, or shell characters"
                .to_string(),
        );
    }
    let Some((scheme_raw, rest)) = raw.split_once("://") else {
        return Err("companion server URL must include explicit scheme".to_string());
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(format!("unsupported companion URL scheme '{scheme}'"));
    }
    if rest.contains('#') || rest.contains('?') {
        return Err("companion server URL must not contain query or fragment".to_string());
    }
    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return Err("companion server URL missing host".to_string());
    }
    if authority.contains('@') {
        return Err("companion server URL must not contain userinfo '@'".to_string());
    }

    let default_port = if scheme == "https" { 443 } else { 80 };
    let (host_l, port, is_ipv6_bracketed) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some(close_idx) = after_open.find(']') else {
            return Err("unclosed IPv6 literal in companion server URL".to_string());
        };
        let inner = after_open[..close_idx].to_ascii_lowercase();
        let tail = &after_open[close_idx + 1..];
        let parsed_port = if tail.is_empty() {
            default_port
        } else if let Some(p_str) = tail.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .ok()
                .filter(|p| *p > 0)
                .ok_or_else(|| "invalid port in companion server URL".to_string())?
        } else {
            return Err("invalid authority suffix in companion server URL".to_string());
        };
        (inner, parsed_port, true)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return Err("bare IPv6 address must be bracketed".to_string());
        }
        let parsed_port = p_str
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .ok_or_else(|| "invalid port in companion server URL".to_string())?;
        (h.to_ascii_lowercase(), parsed_port, false)
    } else {
        (authority.to_ascii_lowercase(), default_port, false)
    };

    if host_l.is_empty() {
        return Err("companion server URL host is empty".to_string());
    }
    if host_l
        .split('.')
        .any(|label| label.starts_with("xn--") || label.is_empty())
    {
        return Err("companion server URL rejects punycode or empty DNS labels".to_string());
    }

    let is_loopback = is_canonical_loopback_host(&host_l);
    if scheme == "http" && (!allow_loopback || !is_loopback) {
        return Err(
            "companion server URL requires https (http allowed only for explicit loopback opt-in)"
                .to_string(),
        );
    }

    let ip_literal = host_l.parse::<IpAddr>().ok();
    if let Some(_ip) = ip_literal {
        if !(allow_loopback && is_loopback) {
            return Err("companion server URL rejects raw IP literals (non-loopback)".to_string());
        }
    } else if !host_l
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err("companion server URL host contains invalid characters".to_string());
    }

    if path_part.contains("..") || path_part.contains("//") {
        return Err("companion server URL path contains unsafe traversal".to_string());
    }

    let host_fmt = if is_ipv6_bracketed {
        format!("[{host_l}]")
    } else {
        host_l.clone()
    };
    let port_fmt = if port == default_port {
        String::new()
    } else {
        format!(":{port}")
    };
    let clean_path = path_part.trim_end_matches('/');
    let normalized_url = format!("{scheme}://{host_fmt}{port_fmt}{clean_path}");
    if normalized_url.len() > MAX_COMPANION_URL_LEN as usize {
        return Err(format!(
            "normalized companion server URL exceeds {} chars",
            MAX_COMPANION_URL_LEN
        ));
    }

    Ok(ValidatedCompanionUrl {
        normalized_url,
        scheme,
        host: host_l,
        port,
        is_loopback,
    })
}

fn percent_decode_strict(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("truncated percent encoding".to_string());
            }
            let hi = (bytes[i + 1] as char)
                .to_digit(16)
                .ok_or_else(|| "invalid percent hex digit".to_string())?;
            let lo = (bytes[i + 2] as char)
                .to_digit(16)
                .ok_or_else(|| "invalid percent hex digit".to_string())?;
            let val = ((hi << 4) | lo) as u8;
            if val < 0x20 || val == 0x7f {
                return Err("percent-encoded control character rejected".to_string());
            }
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "invalid UTF-8 in jeobts URI".to_string())
}

fn has_forbidden_url_char_allow_query_amp(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(
                c,
                ';' | '|' | '`' | '$' | '(' | ')' | '<' | '>' | '\\' | '"' | '\'' | '{' | '}'
            )
    })
}

/// Strictly parse `jeobts://pair?server=<url>&code=<code>`.
pub fn parse_jeobts_link_uri(raw: &str, allow_loopback: bool) -> Result<ParsedJeobtsLink, String> {
    if raw.is_empty() || raw.len() > 512 {
        return Err("jeobts URI length out of bounds".to_string());
    }
    if has_forbidden_url_char_allow_query_amp(raw) {
        return Err("jeobts URI contains forbidden control or shell characters".to_string());
    }
    let Some(rest) = raw
        .strip_prefix("jeobts://")
        .or_else(|| raw.strip_prefix("JEOBTS://"))
    else {
        return Err("URI must start with jeobts://".to_string());
    };
    let (action, query) = rest
        .split_once('?')
        .ok_or_else(|| "jeobts URI missing query string".to_string())?;
    if !action.eq_ignore_ascii_case("pair") {
        return Err(format!("unsupported jeobts URI action '{action}'"));
    }
    if query.contains('#') {
        return Err("jeobts URI must not contain fragment".to_string());
    }
    let mut server_raw: Option<String> = None;
    let mut code_raw: Option<String> = None;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            return Err("malformed query parameter in jeobts URI".to_string());
        };
        let decoded = percent_decode_strict(v)?;
        match k {
            "server" => {
                if server_raw.is_some() {
                    return Err("duplicate server parameter in jeobts URI".to_string());
                }
                server_raw = Some(decoded);
            }
            "code" => {
                if code_raw.is_some() {
                    return Err("duplicate code parameter in jeobts URI".to_string());
                }
                code_raw = Some(decoded);
            }
            other => {
                return Err(format!("unknown query parameter '{other}' in jeobts URI"));
            }
        }
    }
    let server = validate_companion_server_url(
        server_raw
            .as_deref()
            .ok_or_else(|| "jeobts URI missing server parameter".to_string())?,
        allow_loopback,
    )?;
    let pair_code = normalize_crockford_pair_code(
        code_raw
            .as_deref()
            .ok_or_else(|| "jeobts URI missing code parameter".to_string())?,
    )
    .ok_or_else(|| "jeobts URI contains invalid Crockford pairing code".to_string())?;
    Ok(ParsedJeobtsLink { server, pair_code })
}

fn strip_windows_verbatim_disk_prefix(raw: &str) -> Option<&str> {
    let rest = raw.strip_prefix(r"\\?\")?;
    let bytes = rest.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return Some(rest);
    }
    None
}

fn is_unc_path_str(raw: &str) -> bool {
    if strip_windows_verbatim_disk_prefix(raw).is_some() {
        return false;
    }
    raw.starts_with("\\\\") || raw.starts_with("//")
}

fn is_windows_drive_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Normalize path slashes and case, stripping Windows verbatim disk prefix (`\\?\C:\...`)
/// and macOS `/System/Volumes/Data` firmlink prefix.
pub fn normalize_boundary_path_str(raw: &str) -> String {
    let raw = strip_windows_verbatim_disk_prefix(raw).unwrap_or(raw);
    let mut s = raw.replace('\\', "/");
    while s.contains("//") && !s.starts_with("//") {
        s = s.replace("//", "/");
    }
    let lower = s.to_ascii_lowercase();
    const DATA_VOL: &str = "/system/volumes/data";
    if lower == DATA_VOL {
        return "/".to_string();
    }
    if lower.starts_with("/system/volumes/data/") {
        s = s[DATA_VOL.len()..].to_string();
    }
    let mut out = s.to_ascii_lowercase();
    if out.len() > 1 && out.ends_with('/') {
        let is_drive_root = out.len() == 3 && is_windows_drive_prefix(&out);
        if !is_drive_root {
            while out.len() > 1 && out.ends_with('/') {
                let keep_drive_slash = out.len() == 3 && is_windows_drive_prefix(&out);
                if keep_drive_slash {
                    break;
                }
                out.pop();
            }
        }
    }
    out
}

fn path_is_same_or_under(candidate: &str, base: &str) -> bool {
    if candidate == base {
        return true;
    }
    if base.ends_with('/') {
        return candidate.starts_with(base);
    }
    candidate
        .strip_prefix(base)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn strip_windows_drive(norm: &str) -> &str {
    if norm.len() >= 3 && is_windows_drive_prefix(norm) && norm.as_bytes()[2] == b'/' {
        &norm[2..]
    } else {
        norm
    }
}

/// Pure cross-OS policy check against normalized path strings (testable identically on macOS/Linux/Windows).
pub fn check_normalized_path_policy(
    raw_path: &str,
    home_dir: Option<&str>,
    jeo_bot_home: Option<&str>,
) -> Result<(), String> {
    if raw_path.is_empty() || raw_path.contains('\0') {
        return Err("path is empty or contains NUL byte".to_string());
    }
    if is_unc_path_str(raw_path) {
        return Err("UNC and device paths are blocked".to_string());
    }
    let norm = normalize_boundary_path_str(raw_path);
    if norm == "/" || norm.is_empty() {
        return Err("filesystem root cannot be shared".to_string());
    }
    if is_windows_drive_prefix(&norm) && (norm.len() == 2 || norm.len() == 3) {
        return Err("drive root cannot be shared".to_string());
    }

    // Check explicit parent traversal components.
    for seg in norm.split('/') {
        if seg == ".." {
            return Err("parent directory traversal '..' is blocked".to_string());
        }
    }

    // Secret / credential / JeoBts state components anywhere in path.
    const BLOCKED_COMPONENTS: &[&str] = &[
        ".ssh",
        ".aws",
        ".gnupg",
        ".kube",
        "keychains",
        ".password-store",
        ".jeo-bot",
        "appdata",
        "programdata",
        "system32",
    ];
    for seg in norm.split('/') {
        if BLOCKED_COMPONENTS.contains(&seg) {
            return Err(format!("sensitive path component '{seg}' is blocked"));
        }
    }

    // Unix / macOS sensitive system directories.
    let no_drive = strip_windows_drive(&norm);
    const BLOCKED_ROOTS: &[&str] = &[
        "/library",
        "/system",
        "/etc",
        "/private/etc",
        "/private/var/db",
        "/private/var/root",
        "/private/var/run",
        "/var/db",
        "/var/root",
        "/var/run",
        "/usr",
        "/bin",
        "/sbin",
        "/windows",
        "/program files",
        "/program files (x86)",
        "/programdata",
    ];
    for root in BLOCKED_ROOTS {
        if path_is_same_or_under(no_drive, root) {
            return Err(format!("system directory '{root}' is blocked"));
        }
    }

    // Block /users/<name>/library even when home_dir isn't passed.
    if let Some(after_users) = no_drive.strip_prefix("/users/") {
        if let Some((_, rest)) = after_users.split_once('/') {
            if rest == "library" || rest.starts_with("library/") {
                return Err("user Library directory is blocked".to_string());
            }
        }
    }

    if let Some(home_raw) = home_dir {
        if !home_raw.is_empty() {
            let home_norm = normalize_boundary_path_str(home_raw);
            if norm == home_norm {
                return Err("home directory root cannot be shared directly".to_string());
            }
            let home_lib = format!("{}/library", home_norm.trim_end_matches('/'));
            if path_is_same_or_under(&norm, &home_lib) {
                return Err("user Library directory is blocked".to_string());
            }
            let home_appdata = format!("{}/appdata", home_norm.trim_end_matches('/'));
            if path_is_same_or_under(&norm, &home_appdata) {
                return Err("user AppData directory is blocked".to_string());
            }
        }
    }

    if let Some(jbh_raw) = jeo_bot_home {
        if !jbh_raw.is_empty() {
            let jbh_norm = normalize_boundary_path_str(jbh_raw);
            if path_is_same_or_under(&norm, &jbh_norm) {
                return Err("JEO_BOT_HOME cannot be shared".to_string());
            }
        }
    }

    Ok(())
}

/// Detect macOS Finder Alias / Bookmark binary magic header.
pub fn is_finder_alias(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 16];
    matches!(f.read_exact(&mut header), Ok(())) && &header == FINDER_BOOKMARK_MAGIC
}

#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn is_macos_system_firmlink(path: &Path) -> bool {
    matches!(path.to_str(), Some("/var") | Some("/tmp"))
}

#[cfg(not(target_os = "macos"))]
fn is_macos_system_firmlink(_path: &Path) -> bool {
    false
}

fn reject_links_along_ancestors(path: &Path, stop_at: Option<&Path>) -> Result<(), String> {
    let mut cur = path.to_path_buf();
    loop {
        if cur.parent().is_none() {
            break;
        }
        if let Some(stop) = stop_at {
            if cur == stop {
                break;
            }
        }
        if let Ok(meta) = fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() && !is_macos_system_firmlink(&cur) {
                return Err(format!("symlink path component blocked: {}", cur.display()));
            }
            if is_reparse_point(&meta) {
                return Err(format!(
                    "reparse point / junction blocked: {}",
                    cur.display()
                ));
            }
            if is_finder_alias(&cur) {
                return Err(format!("Finder Alias blocked: {}", cur.display()));
            }
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p.to_path_buf(),
            _ => break,
        }
    }
    Ok(())
}

/// Validate a shared folder root on disk, returning its canonicalized directory path.
pub fn validate_shared_folder_path(
    raw: &Path,
    home_dir: Option<&Path>,
    jeo_bot_home: Option<&Path>,
) -> Result<PathBuf, String> {
    let raw_str = raw
        .to_str()
        .ok_or_else(|| "shared folder path is not valid UTF-8".to_string())?;
    let home_str = home_dir.and_then(|p| p.to_str());
    let jbh_str = jeo_bot_home.and_then(|p| p.to_str());
    check_normalized_path_policy(raw_str, home_str, jbh_str)?;
    reject_links_along_ancestors(raw, None)?;

    let canon = fs::canonicalize(raw)
        .map_err(|e| format!("cannot resolve shared folder '{}': {e}", raw.display()))?;
    if !canon.is_dir() {
        return Err("shared folder must be a directory".to_string());
    }
    let canon_home = home_dir.and_then(|p| fs::canonicalize(p).ok());
    let canon_jbh = jeo_bot_home.and_then(|p| fs::canonicalize(p).ok());
    let canon_str = canon
        .to_str()
        .ok_or_else(|| "canonical shared folder path is not valid UTF-8".to_string())?;
    check_normalized_path_policy(
        canon_str,
        canon_home.as_deref().and_then(|p| p.to_str()).or(home_str),
        canon_jbh.as_deref().and_then(|p| p.to_str()).or(jbh_str),
    )?;
    Ok(canon)
}

/// Validate that `target` resolves strictly inside `shared_root` with zero escaping
/// symlinks, Finder Aliases, Windows junctions/reparse points, or policy-blocked paths.
pub fn validate_path_within_shared_root(
    shared_root: &Path,
    target: &Path,
    home_dir: Option<&Path>,
    jeo_bot_home: Option<&Path>,
) -> Result<PathBuf, String> {
    let canon_root = validate_shared_folder_path(shared_root, home_dir, jeo_bot_home)?;
    let target_str = target
        .to_str()
        .ok_or_else(|| "target path is not valid UTF-8".to_string())?;
    if target_str.contains('\0') {
        return Err("target path contains NUL byte".to_string());
    }
    if is_unc_path_str(target_str) {
        return Err("UNC target path blocked".to_string());
    }
    for comp in target.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("parent traversal '..' blocked in target path".to_string());
        }
    }
    let candidate = if target.is_absolute() {
        target.to_path_buf()
    } else {
        canon_root.join(target)
    };
    reject_links_along_ancestors(&candidate, Some(&canon_root))?;

    let canon_candidate = fs::canonicalize(&candidate)
        .map_err(|e| format!("cannot resolve target '{}': {e}", candidate.display()))?;
    if !canon_candidate.starts_with(&canon_root) {
        return Err("target path escapes approved shared folder root".to_string());
    }
    let cand_str = canon_candidate
        .to_str()
        .ok_or_else(|| "canonical target path is not valid UTF-8".to_string())?;
    let canon_home = home_dir.and_then(|p| fs::canonicalize(p).ok());
    let canon_jbh = jeo_bot_home.and_then(|p| fs::canonicalize(p).ok());
    check_normalized_path_policy(
        cand_str,
        canon_home
            .as_deref()
            .and_then(|p| p.to_str())
            .or_else(|| home_dir.and_then(|p| p.to_str())),
        canon_jbh
            .as_deref()
            .and_then(|p| p.to_str())
            .or_else(|| jeo_bot_home.and_then(|p| p.to_str())),
    )?;
    Ok(canon_candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard(PathBuf);

    impl std::ops::Deref for TempDirGuard {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl AsRef<Path> for TempDirGuard {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn unique_tmp_dir(tag: &str) -> TempDirGuard {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pid = std::process::id();
        let name = format!("jeobts-pc-boundary-{tag}-{pid}-{nanos}");
        let mut candidates = Vec::new();
        if let Some(rt) = std::env::var_os("RUNNER_TEMP") {
            candidates.push(PathBuf::from(rt));
        }
        candidates.push(std::env::temp_dir());
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                candidates.push(parent.to_path_buf());
            }
        }
        let base_root = candidates
            .iter()
            .find(|cand| {
                cand.to_str()
                    .is_some_and(|s| check_normalized_path_policy(s, None, None).is_ok())
            })
            .cloned()
            .unwrap_or_else(std::env::temp_dir);
        let dir = base_root.join(name);
        fs::create_dir_all(&dir).unwrap();
        TempDirGuard(dir)
    }

    #[test]
    fn strict_permissions_reject_empty_missing_and_unknown_fields() {
        let ok = PcPermissions::from_strict_json(
            r#"{"browser":"off","share_folder":false,"show_status":true,"approval_channel":"here_only","autostart":false}"#,
        )
        .unwrap();
        assert_eq!(ok, PcPermissions::safe_default());

        assert!(PcPermissions::from_strict_json(
            r#"{"browser":"","share_folder":false,"show_status":true,"approval_channel":"here_only","autostart":false}"#,
        )
        .is_err());
        assert!(PcPermissions::from_strict_json(
            r#"{"browser":"off","share_folder":false,"show_status":true,"approval_channel":"here_only"}"#,
        )
        .is_err());
        assert!(PcPermissions::from_strict_json(
            r#"{"browser":"off","share_folder":false,"show_status":true,"approval_channel":"here_only","autostart":false,"extra":1}"#,
        )
        .is_err());
        assert!(PcPermissions::from_strict_json(
            r#"{"browser":"read_only","share_folder":true,"show_status":true,"approval_channel":"both_here_and_server","autostart":true}"#,
        )
        .is_ok());
    }

    #[test]
    fn crockford_pair_code_validation_and_normalization() {
        assert_eq!(
            normalize_crockford_pair_code("ab12-cd34").as_deref(),
            Some("AB12CD34")
        );
        assert_eq!(
            normalize_crockford_pair_code("oils-2345").as_deref(),
            Some("011S2345")
        );
        assert!(is_valid_crockford_pair_code("01234567"));
        assert!(!is_valid_crockford_pair_code("0123456O"));
        assert!(!is_valid_crockford_pair_code("0123456"));
        assert!(normalize_crockford_pair_code("bad!code").is_none());
    }

    #[test]
    fn companion_url_and_jeobts_uri_validation() {
        assert!(validate_companion_server_url("https://bot.example.com", false).is_ok());
        assert!(validate_companion_server_url("http://bot.example.com", false).is_err());
        assert!(validate_companion_server_url("http://127.0.0.1:47911", false).is_err());
        assert!(validate_companion_server_url("http://127.0.0.1:47911", true).is_ok());
        assert!(validate_companion_server_url("http://localhost:8080", true).is_ok());
        assert!(validate_companion_server_url("http://[::1]:8080", true).is_ok());
        assert!(validate_companion_server_url("https://192.168.1.5:8443", false).is_err());
        assert!(validate_companion_server_url("https://192.168.1.5:8443", true).is_err());
        assert!(validate_companion_server_url("https://xn--bcher-kva.example", false).is_err());
        assert!(validate_companion_server_url("https://user@bot.example.com", false).is_err());
        assert!(validate_companion_server_url("https://bot.example.com;id", false).is_err());
        let too_long = format!("https://{}.example.com", "a".repeat(120));
        assert!(validate_companion_server_url(&too_long, false).is_err());

        let parsed = parse_jeobts_link_uri(
            "jeobts://pair?server=https%3A%2F%2Fbot.example.com&code=abcd-2345",
            false,
        )
        .unwrap();
        assert_eq!(parsed.server.normalized_url, "https://bot.example.com");
        assert_eq!(parsed.pair_code, "ABCD2345");
        assert!(parse_jeobts_link_uri(
            "jeobts://pair?server=http%3A%2F%2F127.0.0.1%3A9999&code=ABCD2345",
            false,
        )
        .is_err());
        assert!(parse_jeobts_link_uri(
            "jeobts://pair?server=http%3A%2F%2F127.0.0.1%3A9999&code=ABCD2345",
            true,
        )
        .is_ok());
    }

    #[test]
    fn normalized_folder_policy_blocks_sensitive_paths_cross_os() {
        let mac_home = "/Users/alice";
        let mac_jbh = "/Users/alice/.jeo-bot";
        for blocked in [
            "/",
            "/Users/alice",
            "/Users/alice/Library",
            "/Users/alice/Library/Application Support",
            "/System/Volumes/Data/Users/alice/Library/Keychains",
            "/System/Volumes/Data/Library/Preferences",
            "/System/Library",
            "/etc/ssh",
            "/private/etc",
            "/Users/alice/.ssh",
            "/Users/alice/.aws",
            "/Users/alice/.jeo-bot/state.db",
            "C:\\",
            "C:\\Windows\\System32",
            "C:\\Users\\alice\\AppData\\Roaming",
            "C:\\ProgramData\\Secrets",
            "\\\\server\\share\\docs",
            "\\\\?\\C:\\",
            "\\\\?\\C:\\Windows\\System32",
            "\\\\?\\UNC\\server\\share\\docs",
            "\\\\.\\PhysicalDrive0",
        ] {
            assert!(
                check_normalized_path_policy(blocked, Some(mac_home), Some(mac_jbh)).is_err(),
                "expected blocked: {blocked}"
            );
        }
        assert!(check_normalized_path_policy(
            "/Users/alice/Documents/Shared",
            Some(mac_home),
            Some(mac_jbh)
        )
        .is_ok());
        assert!(check_normalized_path_policy(
            "/System/Volumes/Data/Users/alice/Projects/demo",
            Some(mac_home),
            Some(mac_jbh)
        )
        .is_ok());
        assert!(check_normalized_path_policy(
            "C:\\Users\\alice\\Documents\\Shared",
            Some("C:\\Users\\alice"),
            Some("C:\\Users\\alice\\.jeo-bot")
        )
        .is_ok());
        assert!(check_normalized_path_policy(
            "\\\\?\\C:\\Users\\alice\\Documents\\Shared",
            Some("C:\\Users\\alice"),
            Some("C:\\Users\\alice\\.jeo-bot")
        )
        .is_ok());
    }

    #[test]
    fn fs_folder_boundary_allows_child_and_blocks_escape_and_alias() {
        let base = unique_tmp_dir("fs");
        let fake_home = base.join("home");
        let fake_jbh = base.join("jbh");
        let shared = fake_home.join("Documents").join("Shared");
        let outside = base.join("outside.txt");
        let inside = shared.join("note.txt");
        let alias_file = shared.join("fake-alias");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&fake_jbh).unwrap();
        fs::write(&outside, "secret").unwrap();
        fs::write(&inside, "hello").unwrap();
        fs::write(&alias_file, FINDER_BOOKMARK_MAGIC).unwrap();

        let ok = validate_path_within_shared_root(
            &shared,
            Path::new("note.txt"),
            Some(&fake_home),
            Some(&fake_jbh),
        )
        .unwrap();
        assert!(ok.ends_with("note.txt"));

        assert!(
            validate_shared_folder_path(&fake_home, Some(&fake_home), Some(&fake_jbh)).is_err()
        );
        assert!(validate_shared_folder_path(&fake_jbh, Some(&fake_home), Some(&fake_jbh)).is_err());
        assert!(validate_path_within_shared_root(
            &shared,
            Path::new("../outside.txt"),
            Some(&fake_home),
            Some(&fake_jbh),
        )
        .is_err());
        assert!(validate_path_within_shared_root(
            &shared,
            Path::new("fake-alias"),
            Some(&fake_home),
            Some(&fake_jbh),
        )
        .is_err());

        #[cfg(unix)]
        {
            let link = shared.join("escape-link");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(validate_path_within_shared_root(
                &shared,
                Path::new("escape-link"),
                Some(&fake_home),
                Some(&fake_jbh),
            )
            .is_err());
        }
    }

    #[test]
    fn fsm_matrices_and_helpers() {
        assert!(can_pc_device_transition(
            PcDeviceState::Pairing,
            PcDeviceState::Online
        ));
        assert!(!can_pc_device_transition(
            PcDeviceState::Revoked,
            PcDeviceState::Online
        ));
        assert!(is_terminal_pc_device_state(PcDeviceState::Revoked));
        assert!(can_pc_job_transition(
            PcJobState::Queued,
            PcJobState::Leased
        ));
        assert!(!can_pc_job_transition(PcJobState::Queued, PcJobState::Done));
        assert!(is_terminal_pc_job_state(PcJobState::Done));
        assert_eq!(clamp_poll_hold_secs(99), POLL_HOLD_MAX_SECS);
        assert!(can_enqueue_pc_job(15));
        assert!(!can_enqueue_pc_job(16));
        assert!(is_pair_attempt_allowed(4, 5));
        assert!(!is_pair_attempt_allowed(5, 5));
    }
}
