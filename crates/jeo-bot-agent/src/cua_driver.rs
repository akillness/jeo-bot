//! Cross-OS real browser CDP CUA driver (`CuaDriver` trait + `BrowserCdpDriver`).
//!
//! Zero external crates and zero `unsafe`:
//! - Launches an isolated headless Chromium/Chrome/Edge process with loopback CDP.
//! - Speaks HTTP/1.1 `/json/list` + RFC 6455 client WebSocket over `std::net::TcpStream`.
//! - Enforces invariant: EVERY `execute()` call requires a fresh `CuaActionVerdict`
//!   with `allowed == true`, `needs_confirm == false`, and a 64-hex `receipt_sha256`.
//! - Enforces pre-flight + post-redirect SSRF checks, live DOM password field checks
//!   before `type_text`, secret redaction on extracted DOM text, and artifact containment.

use crate::cua::CuaActionVerdict;
use jeo_bot_jev::serde_json::{self, json, Value};
use jeo_bot_policy::{
    extract_dom_snapshot, is_password_or_secret_field, is_reserved_bot_slug, redact_secrets,
    redact_secrets_and_pii, validate_bot_slug, validate_browser_url,
    validate_resolved_browser_addrs,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_DOM_EXTRACT_CHARS: usize = 8192;
const CDP_IO_TIMEOUT: Duration = Duration::from_secs(10);
const CDP_BOOT_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_WS_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserBinaryInfo {
    pub path: String,
    pub name: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuaDriverStatus {
    pub available: bool,
    pub driver_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_path: Option<String>,
    pub policy_guardrails: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CuaDriverAction {
    Navigate {
        url: String,
    },
    ExtractText {
        url: String,
        #[serde(default)]
        selector: Option<String>,
    },
    ReadDom {
        url: String,
    },
    Click {
        url: String,
        selector: String,
    },
    TypeText {
        url: String,
        selector: String,
        text: String,
        #[serde(default)]
        field_type: Option<String>,
    },
    Screenshot {
        url: String,
        #[serde(default)]
        filename: Option<String>,
    },
}

impl CuaDriverAction {
    pub const fn action_kind(&self) -> &'static str {
        match self {
            Self::Navigate { .. } => "navigate",
            Self::ExtractText { .. } => "extract_text",
            Self::ReadDom { .. } => "read_dom",
            Self::Click { .. } => "click",
            Self::TypeText { .. } => "type_text",
            Self::Screenshot { .. } => "screenshot",
        }
    }

    /// Maps driver actions to the canonical `CuaConfigFile::allowed_actions` policy name.
    pub const fn policy_action_name(&self) -> &'static str {
        match self {
            Self::Navigate { .. } | Self::ExtractText { .. } | Self::ReadDom { .. } => "navigate",
            Self::Click { .. } => "click",
            Self::TypeText { .. } => "type",
            Self::Screenshot { .. } => "screenshot",
        }
    }

    pub fn url(&self) -> &str {
        match self {
            Self::Navigate { url }
            | Self::ExtractText { url, .. }
            | Self::ReadDom { url }
            | Self::Click { url, .. }
            | Self::TypeText { url, .. }
            | Self::Screenshot { url, .. } => url.as_str(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuaDriverResult {
    pub ok: bool,
    pub action: String,
    pub final_url: String,
    pub title: String,
    pub text_redacted: String,
    pub password_field_detected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_path: Option<String>,
    pub receipt_sha256: String,
    pub secret_leaked: bool,
    pub details: String,
}

pub trait CuaDriver: Send + Sync {
    fn status(&self) -> CuaDriverStatus;
    fn execute(
        &self,
        action: &CuaDriverAction,
        verdict: &CuaActionVerdict,
        artifact_dir: &Path,
        allow_loopback: bool,
    ) -> Result<CuaDriverResult, String>;
}

pub fn default_policy_guardrails() -> Vec<String> {
    vec![
        "ssrf_block_private_metadata".to_string(),
        "scheme_http_https_only".to_string(),
        "password_and_secret_refusal".to_string(),
        "jev_p0_enforce_receipt_v2".to_string(),
        "oauth_payment_hitl".to_string(),
    ]
}

fn friendly_browser_name(path: &str) -> String {
    let norm = path.replace('\\', "/");
    let file = norm.rsplit('/').next().unwrap_or(&norm);
    file.trim_end_matches(".exe").to_string()
}

/// Platform-agnostic browser binary selector tested on macOS for Windows/Linux/macOS paths.
pub fn select_browser_candidate<F>(
    os_name: &str,
    env_vars: &BTreeMap<String, String>,
    exists: F,
) -> Option<BrowserBinaryInfo>
where
    F: Fn(&str) -> bool,
{
    if let Some(custom) = env_vars
        .get("JEO_BROWSER_BIN")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        if exists(custom) {
            return Some(BrowserBinaryInfo {
                name: friendly_browser_name(custom),
                path: custom.to_string(),
                source: "env:JEO_BROWSER_BIN".to_string(),
            });
        }
    }

    let mut candidates: Vec<(String, &'static str)> = Vec::new();
    match os_name {
        "macos" => {
            for (p, src) in [
                (
                    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                    "macos_app",
                ),
                (
                    "/Applications/Chromium.app/Contents/MacOS/Chromium",
                    "macos_app",
                ),
                (
                    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
                    "macos_app",
                ),
                (
                    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
                    "macos_app",
                ),
            ] {
                candidates.push((p.to_string(), src));
            }
        }
        "windows" => {
            let roots = [
                env_vars.get("ProgramFiles").map(String::as_str),
                env_vars.get("ProgramFiles(x86)").map(String::as_str),
                env_vars.get("LOCALAPPDATA").map(String::as_str),
            ];
            let suffixes = [
                "Google\\Chrome\\Application\\chrome.exe",
                "Microsoft\\Edge\\Application\\msedge.exe",
                "BraveSoftware\\Brave-Browser\\Application\\brave.exe",
                "Chromium\\Application\\chrome.exe",
            ];
            for root in roots.into_iter().flatten() {
                let base = root.trim_end_matches(['\\', '/']);
                if base.is_empty() {
                    continue;
                }
                for sfx in suffixes {
                    candidates.push((format!("{base}\\{sfx}"), "windows_install"));
                }
            }
        }
        _ => {
            for name in [
                "/usr/bin/chromium",
                "/usr/bin/chromium-browser",
                "/usr/bin/google-chrome",
                "/usr/bin/google-chrome-stable",
                "/usr/bin/microsoft-edge",
                "/usr/bin/brave-browser",
                "/snap/bin/chromium",
            ] {
                candidates.push((name.to_string(), "linux_system"));
            }
        }
    }

    for (path, source) in candidates {
        if exists(&path) {
            return Some(BrowserBinaryInfo {
                name: friendly_browser_name(&path),
                path,
                source: source.to_string(),
            });
        }
    }

    if let Some(path_val) = env_vars.get("PATH") {
        let sep = if os_name == "windows" { ';' } else { ':' };
        let bins: &[&str] = if os_name == "windows" {
            &["chrome.exe", "msedge.exe", "chromium.exe", "brave.exe"]
        } else {
            &[
                "chromium",
                "chromium-browser",
                "google-chrome",
                "google-chrome-stable",
                "microsoft-edge",
                "brave-browser",
            ]
        };
        let join_sep = if os_name == "windows" { "\\" } else { "/" };
        for dir in path_val.split(sep).filter(|d| !d.trim().is_empty()) {
            let trimmed = dir.trim_end_matches(['/', '\\']);
            for bin in bins {
                let full = format!("{trimmed}{join_sep}{bin}");
                if exists(&full) {
                    return Some(BrowserBinaryInfo {
                        name: friendly_browser_name(&full),
                        path: full,
                        source: "PATH".to_string(),
                    });
                }
            }
        }
    }

    None
}

fn find_playwright_chromium_fallback() -> Option<BrowserBinaryInfo> {
    let home = env::var_os("HOME").map(PathBuf::from)?;
    #[cfg(target_os = "macos")]
    let cache = home.join("Library/Caches/ms-playwright");
    #[cfg(not(target_os = "macos"))]
    let cache = home.join(".cache/ms-playwright");
    let entries = fs::read_dir(cache).ok()?;
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|s| s.starts_with("chromium-"))
        })
        .collect();
    dirs.sort();
    dirs.reverse();
    for dir in dirs {
        for rel in [
            "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
            "chrome-mac/Chromium.app/Contents/MacOS/Chromium",
            "chrome-linux/chrome",
            "chrome-win/chrome.exe",
        ] {
            let cand = dir.join(rel);
            if cand.is_file() {
                let p = cand.to_string_lossy().to_string();
                return Some(BrowserBinaryInfo {
                    name: friendly_browser_name(&p),
                    path: p,
                    source: "playwright_cache".to_string(),
                });
            }
        }
    }
    None
}

pub fn discover_browser_binary() -> Option<BrowserBinaryInfo> {
    let os_name = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let mut vars = BTreeMap::new();
    for key in [
        "JEO_BROWSER_BIN",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "LOCALAPPDATA",
        "PATH",
    ] {
        if let Ok(val) = env::var(key) {
            vars.insert(key.to_string(), val);
        }
    }
    select_browser_candidate(os_name, &vars, |p| Path::new(p).is_file())
        .or_else(find_playwright_chromium_fallback)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum BrowserProfileMode {
    #[default]
    Ephemeral,
    Persistent {
        jeo_bot_home: PathBuf,
        bot_slug: String,
    },
}

/// Resolve an isolated per-bot persistent Chrome profile directory under
/// `$JEO_BOT_HOME/browser-profiles/<bot_slug>/`, strictly separated from the user's
/// default OS Chrome profile and rejecting traversal or reserved slugs.
pub fn resolve_bot_browser_profile_dir(
    jeo_bot_home: &Path,
    bot_slug: &str,
) -> Result<PathBuf, String> {
    validate_bot_slug(bot_slug).map_err(|e| format!("invalid browser profile bot slug: {e}"))?;
    if is_reserved_bot_slug(bot_slug) {
        return Err(format!(
            "reserved bot slug '{bot_slug}' cannot own a browser profile"
        ));
    }
    let dir = jeo_bot_home.join("browser-profiles").join(bot_slug);
    Ok(dir)
}

pub fn cdp_deny_downloads_command() -> (&'static str, Value) {
    ("Browser.setDownloadBehavior", json!({ "behavior": "deny" }))
}

pub fn cdp_fetch_enable_command() -> (&'static str, Value) {
    (
        "Fetch.enable",
        json!({
            "patterns": [{ "urlPattern": "*", "requestStage": "Request" }]
        }),
    )
}

pub fn cdp_create_isolated_world_command(frame_id: &str) -> (&'static str, Value) {
    (
        "Page.createIsolatedWorld",
        json!({
            "frameId": frame_id,
            "worldName": "jeobts_isolated",
            "grantUniversalAccess": false
        }),
    )
}

/// Evaluate a CDP `Fetch.requestPaused` event fail-closed against redirect/target SSRF.
/// Returns `Some((method, params))` with either `Fetch.continueRequest` or `Fetch.failRequest`.
pub fn evaluate_cdp_fetch_paused_event(
    event: &Value,
    allow_loopback: bool,
) -> Option<(&'static str, Value)> {
    if event.get("method").and_then(Value::as_str) != Some("Fetch.requestPaused") {
        return None;
    }
    let params = event.get("params")?;
    let request_id = params.get("requestId")?.as_str()?;
    let url = params
        .get("request")
        .and_then(|r| r.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let allowed = if url == "about:blank" {
        true
    } else {
        validate_url_and_dns(url, allow_loopback).is_ok()
    };
    if allowed {
        Some(("Fetch.continueRequest", json!({ "requestId": request_id })))
    } else {
        Some((
            "Fetch.failRequest",
            json!({ "requestId": request_id, "errorReason": "BlockedByClient" }),
        ))
    }
}

#[derive(Debug, Default, Clone)]
pub struct BrowserCdpDriver {
    explicit_binary: Option<PathBuf>,
    profile_mode: BrowserProfileMode,
}

impl BrowserCdpDriver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_binary(path: PathBuf) -> Self {
        Self {
            explicit_binary: Some(path),
            profile_mode: BrowserProfileMode::Ephemeral,
        }
    }

    pub fn with_persistent_profile(jeo_bot_home: PathBuf, bot_slug: String) -> Self {
        Self {
            explicit_binary: None,
            profile_mode: BrowserProfileMode::Persistent {
                jeo_bot_home,
                bot_slug,
            },
        }
    }

    pub fn with_profile_mode(mut self, mode: BrowserProfileMode) -> Self {
        self.profile_mode = mode;
        self
    }

    pub fn detect_status() -> CuaDriverStatus {
        Self::new().status()
    }

    fn resolve_binary(&self) -> Option<BrowserBinaryInfo> {
        if let Some(ref p) = self.explicit_binary {
            if p.is_file() {
                let s = p.to_string_lossy().to_string();
                return Some(BrowserBinaryInfo {
                    name: friendly_browser_name(&s),
                    path: s,
                    source: "explicit".to_string(),
                });
            }
            return None;
        }
        discover_browser_binary()
    }
}

/// Validates a `CuaActionVerdict` strictly before any browser execution.
pub fn ensure_permitted_verdict(verdict: &CuaActionVerdict) -> Result<(), String> {
    if !verdict.allowed || verdict.needs_confirm {
        return Err(format!(
            "BrowserCdpDriver refused action without permitted verdict (allowed={}, needs_confirm={}, stage={})",
            verdict.allowed,
            verdict.needs_confirm,
            verdict.stage.as_str()
        ));
    }
    if verdict.receipt_sha256.len() != 64
        || !verdict
            .receipt_sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    {
        return Err("BrowserCdpDriver refused action with invalid Receipt v2 digest".into());
    }
    Ok(())
}

struct ChildGuard {
    child: Child,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let pid = self.child.id().to_string();
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &pid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn validate_url_and_dns(raw_url: &str, allow_loopback: bool) -> Result<String, String> {
    let validated = validate_browser_url(raw_url, allow_loopback)?;
    let addr_str = format!("{}:{}", validated.host, validated.port);
    let resolved: Vec<_> = addr_str
        .to_socket_addrs()
        .map_err(|e| format!("failed to resolve browser host '{}': {e}", validated.host))?
        .collect();
    validate_resolved_browser_addrs(&validated.host, &resolved, allow_loopback)?;
    Ok(validated.url)
}

fn sanitize_screenshot_filename(raw: Option<&str>) -> String {
    let fallback = "cua-shot.png";
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback.to_string();
    };
    let clean: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if clean.is_empty() || clean.contains("..") || clean.starts_with('.') {
        return fallback.to_string();
    }
    if clean.ends_with(".png") {
        clean
    } else {
        format!("{clean}.png")
    }
}

impl CuaDriver for BrowserCdpDriver {
    fn status(&self) -> CuaDriverStatus {
        let bin = self.resolve_binary();
        CuaDriverStatus {
            available: bin.is_some(),
            driver_name: "BrowserCdpDriver".to_string(),
            binary_name: bin.as_ref().map(|b| b.name.clone()),
            binary_path: bin.as_ref().map(|b| b.path.clone()),
            policy_guardrails: default_policy_guardrails(),
        }
    }

    fn execute(
        &self,
        action: &CuaDriverAction,
        verdict: &CuaActionVerdict,
        artifact_dir: &Path,
        allow_loopback: bool,
    ) -> Result<CuaDriverResult, String> {
        ensure_permitted_verdict(verdict)?;

        // Never type into password/secret fields or type secret-shaped strings.
        if let CuaDriverAction::TypeText {
            selector,
            text,
            field_type,
            ..
        } = action
        {
            if is_password_or_secret_field("type_text", selector, field_type.as_deref()) {
                return Err(
                    "BrowserCdpDriver refused typing into password or secret field".to_string(),
                );
            }
            if redact_secrets(text).redacted_lines > 0 {
                return Err(
                    "BrowserCdpDriver refused typing secret-shaped text into browser".to_string(),
                );
            }
        }

        let target_url = validate_url_and_dns(action.url(), allow_loopback)?;
        let Some(bin) = self.resolve_binary() else {
            return Err("no supported headless Chromium/Chrome/Edge binary detected".to_string());
        };

        fs::create_dir_all(artifact_dir).map_err(|e| format!("create artifact_dir: {e}"))?;
        let (profile_dir, remove_profile_on_exit) = match &self.profile_mode {
            BrowserProfileMode::Ephemeral => {
                let nonce = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                (artifact_dir.join(format!("cdp-profile-{nonce}")), true)
            }
            BrowserProfileMode::Persistent {
                jeo_bot_home,
                bot_slug,
            } => (
                resolve_bot_browser_profile_dir(jeo_bot_home, bot_slug)?,
                false,
            ),
        };
        fs::create_dir_all(&profile_dir).map_err(|e| format!("create cdp profile: {e}"))?;
        #[cfg(unix)]
        if !remove_profile_on_exit {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&profile_dir, fs::Permissions::from_mode(0o700));
        }

        let mut cmd = Command::new(&bin.path);
        cmd.args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--remote-allow-origins=*",
            &format!("--user-data-dir={}", profile_dir.display()),
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-gpu",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-component-update",
            "--use-mock-keychain",
            "--mute-audio",
            "--window-size=1280,800",
            "about:blank",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        #[cfg(target_os = "linux")]
        cmd.arg("--no-sandbox");

        let child = cmd
            .spawn()
            .map_err(|e| format!("failed to launch headless browser '{}': {e}", bin.name))?;
        let _guard = ChildGuard { child };

        let result = (|| -> Result<CuaDriverResult, String> {
            let port = wait_for_devtools_port(&profile_dir, CDP_BOOT_TIMEOUT)?;
            let ws_path = fetch_page_ws_path(port)?;
            let mut ws = CdpWsClient::connect(port, &ws_path)?;

            let _ = ws.call("Page.enable", json!({}))?;
            let _ = ws.call("Runtime.enable", json!({}))?;
            let (dl_method, dl_params) = cdp_deny_downloads_command();
            let _ = ws.call(dl_method, dl_params)?;
            let (fetch_method, fetch_params) = cdp_fetch_enable_command();
            let _ = ws.call(fetch_method, fetch_params)?;
            if let Ok(tree) = ws.call("Page.getFrameTree", json!({})) {
                if let Some(frame_id) = tree
                    .get("frameTree")
                    .and_then(|t| t.get("frame"))
                    .and_then(|f| f.get("id"))
                    .and_then(Value::as_str)
                {
                    let (iso_method, iso_params) = cdp_create_isolated_world_command(frame_id);
                    let _ = ws.call(iso_method, iso_params);
                }
            }
            ws.set_fetch_guard(Some(allow_loopback));
            let _ = ws.call("Page.navigate", json!({ "url": target_url }))?;
            wait_for_page_ready(&mut ws, Duration::from_secs(8))?;

            let final_url = ws
                .eval_string("String(window.location.href || '')")
                .unwrap_or_else(|_| target_url.clone());
            // Post-navigation redirect SSRF check!
            validate_url_and_dns(&final_url, allow_loopback)
                .map_err(|e| format!("post-navigation redirect blocked: {e}"))?;

            let raw_html = ws
                .eval_string("document.documentElement ? document.documentElement.outerHTML : ''")
                .unwrap_or_default();
            let snap = extract_dom_snapshot(&raw_html, MAX_DOM_EXTRACT_CHARS);
            let mut text_redacted = snap.text.clone();
            let mut screenshot_path: Option<String> = None;
            let mut details = format!("navigated via {}", bin.name);

            match action {
                CuaDriverAction::Navigate { .. } | CuaDriverAction::ReadDom { .. } => {
                    details = format!("read DOM via {} ({} chars)", bin.name, text_redacted.len());
                }
                CuaDriverAction::ExtractText { selector, .. } => {
                    if let Some(sel) = selector.as_deref().filter(|s| !s.trim().is_empty()) {
                        let sel_json = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into());
                        let expr = format!(
                            "(() => {{ const el = document.querySelector({sel_json}); return el ? (el.innerText || el.textContent || '') : ''; }})()"
                        );
                        if let Ok(sel_text) = ws.eval_string(&expr) {
                            text_redacted = redact_secrets_and_pii(&sel_text).text;
                            details = format!("extracted selector '{sel}' via {}", bin.name);
                        }
                    } else {
                        details = format!("extracted text via {}", bin.name);
                    }
                }
                CuaDriverAction::Click { selector, .. } => {
                    let sel_json =
                        serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into());
                    let expr = format!(
                        "(() => {{ const el = document.querySelector({sel_json}); if (!el) return 'NOT_FOUND'; const t = (el.getAttribute('type') || '').toLowerCase(); if (t === 'password') return 'PASSWORD_BLOCKED'; el.click(); return 'CLICKED'; }})()"
                    );
                    let status = ws.eval_string(&expr)?;
                    if status == "NOT_FOUND" {
                        return Err(format!("element not found for click selector '{selector}'"));
                    }
                    if status == "PASSWORD_BLOCKED" {
                        return Err(
                            "BrowserCdpDriver refused clicking password input element".to_string()
                        );
                    }
                    details = format!("clicked '{selector}' via {}", bin.name);
                }
                CuaDriverAction::TypeText { selector, text, .. } => {
                    let sel_json =
                        serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into());
                    let probe_expr = format!(
                        "(() => {{ const el = document.querySelector({sel_json}); if (!el) return 'NOT_FOUND'; const t = (el.getAttribute('type') || '').toLowerCase(); const ac = (el.getAttribute('autocomplete') || '').toLowerCase(); const nm = ((el.getAttribute('name') || '') + ' ' + (el.getAttribute('id') || '')).toLowerCase(); if (t === 'password' || ac.includes('password') || ac.includes('cc-') || nm.includes('password') || nm.includes('passwd') || nm.includes('secret')) return 'SECRET_FIELD'; return 'OK'; }})()"
                    );
                    match ws.eval_string(&probe_expr)?.as_str() {
                        "NOT_FOUND" => {
                            return Err(format!(
                                "element not found for type_text selector '{selector}'"
                            ));
                        }
                        "SECRET_FIELD" => {
                            return Err(
                                "BrowserCdpDriver refused typing into live DOM password/secret field"
                                    .to_string(),
                            );
                        }
                        _ => {}
                    }
                    let txt_json = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
                    let set_expr = format!(
                        "(() => {{ const el = document.querySelector({sel_json}); if (!el) return 'NOT_FOUND'; el.focus(); el.value = {txt_json}; el.dispatchEvent(new Event('input', {{ bubbles: true }})); el.dispatchEvent(new Event('change', {{ bubbles: true }})); return 'TYPED'; }})()"
                    );
                    let res = ws.eval_string(&set_expr)?;
                    if res != "TYPED" {
                        return Err(format!("type_text failed for selector '{selector}'"));
                    }
                    details = format!("typed into '{selector}' via {}", bin.name);
                }
                CuaDriverAction::Screenshot { filename, .. } => {
                    let resp = ws.call("Page.captureScreenshot", json!({ "format": "png" }))?;
                    let b64 = resp
                        .get("data")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "CDP Page.captureScreenshot returned no data".to_string())?;
                    let png = decode_base64(b64)?;
                    let safe_name = sanitize_screenshot_filename(filename.as_deref());
                    let out_path = artifact_dir.join(safe_name);
                    fs::write(&out_path, &png).map_err(|e| format!("write screenshot: {e}"))?;
                    screenshot_path = Some(out_path.to_string_lossy().to_string());
                    details = format!("saved screenshot ({} bytes) via {}", png.len(), bin.name);
                }
            }

            let secret_leaked = redact_secrets(&text_redacted).redacted_lines > 0;
            if secret_leaked {
                text_redacted = redact_secrets_and_pii(&text_redacted).text;
            }
            let final_leaked = redact_secrets(&text_redacted).redacted_lines > 0;

            Ok(CuaDriverResult {
                ok: true,
                action: action.action_kind().to_string(),
                final_url,
                title: snap.title,
                text_redacted,
                password_field_detected: snap.password_field_detected,
                screenshot_path,
                receipt_sha256: verdict.receipt_sha256.clone(),
                secret_leaked: final_leaked,
                details,
            })
        })();

        if remove_profile_on_exit {
            let _ = fs::remove_dir_all(&profile_dir);
        }
        result
    }
}

fn wait_for_devtools_port(profile_dir: &Path, timeout: Duration) -> Result<u16, String> {
    let port_file = profile_dir.join("DevToolsActivePort");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(contents) = fs::read_to_string(&port_file) {
            if let Some(first_line) = contents.lines().next() {
                if let Ok(port) = first_line.trim().parse::<u16>() {
                    if port > 0 {
                        return Ok(port);
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("timed out waiting for headless browser DevToolsActivePort".to_string())
}

fn http_loopback_request(port: u16, method: &str, path: &str) -> Result<String, String> {
    const MAX_HEADER_BYTES: usize = 32 * 1024;
    const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

    let addr = format!("127.0.0.1:{port}");
    let mut stream = TcpStream::connect_timeout(
        &addr.parse().map_err(|e| format!("addr: {e}"))?,
        CDP_IO_TIMEOUT,
    )
    .map_err(|e| format!("connect CDP HTTP: {e}"))?;
    let _ = stream.set_read_timeout(Some(CDP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CDP_IO_TIMEOUT));
    let req =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write CDP HTTP: {e}"))?;

    // Read headers until `\r\n\r\n` so keep-alive DevTools servers do not block `read_to_end`.
    let mut header_buf = Vec::new();
    let mut byte = [0u8; 1];
    while header_buf.len() < MAX_HEADER_BYTES {
        let n = stream
            .read(&mut byte)
            .map_err(|e| format!("read CDP HTTP: {e}"))?;
        if n == 0 {
            break;
        }
        header_buf.push(byte[0]);
        if header_buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    if !header_buf.ends_with(b"\r\n\r\n") {
        return Err("malformed CDP HTTP response".to_string());
    }
    let header_str = String::from_utf8_lossy(&header_buf);
    let content_len = header_str.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("content-length") {
            v.trim().parse::<usize>().ok()
        } else {
            None
        }
    });
    if let Some(len) = content_len {
        if len > MAX_BODY_BYTES {
            return Err("CDP HTTP response exceeds size cap".to_string());
        }
        let mut body = vec![0u8; len];
        if len > 0 {
            stream
                .read_exact(&mut body)
                .map_err(|e| format!("read CDP HTTP body: {e}"))?;
        }
        return Ok(String::from_utf8_lossy(&body).to_string());
    }
    let mut body = Vec::new();
    stream
        .take(MAX_BODY_BYTES as u64)
        .read_to_end(&mut body)
        .map_err(|e| format!("read CDP HTTP: {e}"))?;
    Ok(String::from_utf8_lossy(&body).to_string())
}

fn fetch_page_ws_path(port: u16) -> Result<String, String> {
    let list_body = http_loopback_request(port, "GET", "/json/list")?;
    if let Ok(targets) = serde_json::from_str::<Vec<Value>>(&list_body) {
        if let Some(ws_url) = targets
            .iter()
            .find(|t| t.get("type").and_then(Value::as_str) == Some("page"))
            .and_then(|t| t.get("webSocketDebuggerUrl").and_then(Value::as_str))
        {
            return extract_ws_path(ws_url);
        }
    }
    let new_body = http_loopback_request(port, "PUT", "/json/new?about:blank")?;
    let target: Value =
        serde_json::from_str(&new_body).map_err(|e| format!("parse /json/new: {e}"))?;
    let ws_url = target
        .get("webSocketDebuggerUrl")
        .and_then(Value::as_str)
        .ok_or_else(|| "no webSocketDebuggerUrl returned by CDP".to_string())?;
    extract_ws_path(ws_url)
}

fn extract_ws_path(ws_url: &str) -> Result<String, String> {
    let rest = ws_url
        .strip_prefix("ws://")
        .ok_or_else(|| format!("unexpected CDP WebSocket scheme: {ws_url}"))?;
    let idx = rest
        .find('/')
        .ok_or_else(|| format!("missing path in CDP WebSocket URL: {ws_url}"))?;
    Ok(rest[idx..].to_string())
}

struct CdpWsClient {
    stream: TcpStream,
    next_id: u64,
    mask_seed: u32,
    fetch_guard_allow_loopback: Option<bool>,
}

impl CdpWsClient {
    fn set_fetch_guard(&mut self, allow_loopback: Option<bool>) {
        self.fetch_guard_allow_loopback = allow_loopback;
    }

    fn connect(port: u16, ws_path: &str) -> Result<Self, String> {
        let addr = format!("127.0.0.1:{port}");
        let mut stream = TcpStream::connect_timeout(
            &addr.parse().map_err(|e| format!("addr: {e}"))?,
            CDP_IO_TIMEOUT,
        )
        .map_err(|e| format!("connect CDP WS: {e}"))?;
        let _ = stream.set_read_timeout(Some(CDP_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(CDP_IO_TIMEOUT));
        let _ = stream.set_nodelay(true);

        let key_bytes = pseudo_nonce_16();
        let ws_key = encode_base64(&key_bytes);
        let req = format!(
            "GET {ws_path} HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(req.as_bytes())
            .map_err(|e| format!("WS handshake write: {e}"))?;

        let mut header_buf = Vec::new();
        let mut byte = [0u8; 1];
        while header_buf.len() < 8192 {
            stream
                .read_exact(&mut byte)
                .map_err(|e| format!("WS handshake read: {e}"))?;
            header_buf.push(byte[0]);
            if header_buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let header_str = String::from_utf8_lossy(&header_buf);
        let status_line = header_str.lines().next().unwrap_or("");
        if !status_line.contains(" 101") {
            return Err(format!("CDP WebSocket upgrade failed: {status_line}"));
        }
        let seed = u32::from_le_bytes([key_bytes[0], key_bytes[1], key_bytes[2], key_bytes[3]]);
        Ok(Self {
            stream,
            next_id: 1,
            mask_seed: seed | 1,
            fetch_guard_allow_loopback: None,
        })
    }

    fn next_mask(&mut self) -> [u8; 4] {
        // Simple xorshift32 for RFC 6455 client masking over loopback.
        let mut x = self.mask_seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.mask_seed = x;
        x.to_le_bytes()
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let mask = self.next_mask();
        let frame = encode_ws_client_frame(opcode, payload, mask);
        self.stream
            .write_all(&frame)
            .map_err(|e| format!("WS write frame: {e}"))
    }

    fn read_message(&mut self) -> Result<(u8, Vec<u8>), String> {
        let mut frag_opcode = 0u8;
        let mut acc = Vec::new();
        loop {
            let mut hdr = [0u8; 2];
            self.stream
                .read_exact(&mut hdr)
                .map_err(|e| format!("WS read hdr: {e}"))?;
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0f;
            let masked = (hdr[1] & 0x80) != 0;
            let len7 = (hdr[1] & 0x7f) as usize;
            let payload_len = if len7 == 126 {
                let mut b = [0u8; 2];
                self.stream
                    .read_exact(&mut b)
                    .map_err(|e| format!("WS read len16: {e}"))?;
                u16::from_be_bytes(b) as usize
            } else if len7 == 127 {
                let mut b = [0u8; 8];
                self.stream
                    .read_exact(&mut b)
                    .map_err(|e| format!("WS read len64: {e}"))?;
                u64::from_be_bytes(b) as usize
            } else {
                len7
            };
            if payload_len > MAX_WS_FRAME_BYTES {
                return Err("CDP WebSocket frame exceeds size cap".to_string());
            }
            let mask_key = if masked {
                let mut mk = [0u8; 4];
                self.stream
                    .read_exact(&mut mk)
                    .map_err(|e| format!("WS read mask: {e}"))?;
                Some(mk)
            } else {
                None
            };
            let mut data = vec![0u8; payload_len];
            if payload_len > 0 {
                self.stream
                    .read_exact(&mut data)
                    .map_err(|e| format!("WS read body: {e}"))?;
            }
            if let Some(mk) = mask_key {
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= mk[i & 3];
                }
            }
            if opcode == 0x9 {
                // Ping -> Pong
                let _ = self.send_frame(0xA, &data);
                continue;
            }
            if opcode == 0xA {
                continue;
            }
            if opcode == 0x8 {
                return Err("CDP WebSocket closed by browser".to_string());
            }
            if opcode != 0 {
                frag_opcode = opcode;
            }
            acc.extend_from_slice(&data);
            if fin {
                return Ok((frag_opcode, acc));
            }
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        self.send_frame(0x1, msg.as_bytes())?;
        let deadline = Instant::now() + CDP_IO_TIMEOUT;
        while Instant::now() < deadline {
            let (opcode, data) = self.read_message()?;
            if opcode != 0x1 {
                continue;
            }
            let Ok(val) = serde_json::from_slice::<Value>(&data) else {
                continue;
            };
            if let Some(allow_loopback) = self.fetch_guard_allow_loopback {
                if let Some((f_method, f_params)) =
                    evaluate_cdp_fetch_paused_event(&val, allow_loopback)
                {
                    let fid = self.next_id;
                    self.next_id += 1;
                    let fmsg =
                        json!({ "id": fid, "method": f_method, "params": f_params }).to_string();
                    let _ = self.send_frame(0x1, fmsg.as_bytes());
                    continue;
                }
            }
            if val.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = val.get("error") {
                    return Err(format!("CDP {method} error: {err}"));
                }
                return Ok(val.get("result").cloned().unwrap_or(Value::Null));
            }
        }
        Err(format!("CDP call '{method}' timed out"))
    }

    fn eval_string(&mut self, expression: &str) -> Result<String, String> {
        let res = self.call(
            "Runtime.evaluate",
            json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": false,
            }),
        )?;
        Ok(res
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }
}

fn wait_for_page_ready(ws: &mut CdpWsClient, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(info) = ws.eval_string(
            "String(window.location.href || '') + '\\n' + String(document.readyState || '')",
        ) {
            if let Some((href, state)) = info.split_once('\n') {
                if !href.is_empty()
                    && href != "about:blank"
                    && (state == "complete" || state == "interactive")
                {
                    return Ok(());
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub fn encode_ws_client_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len <= 125 {
        out.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() {
        out.push(b ^ mask[i & 3]);
    }
    out
}

fn pseudo_nonce_16() -> [u8; 16] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(42);
    let pid = u128::from(std::process::id());
    let mixed = nanos ^ (pid << 48) ^ 0x9e37_79b9_7f4a_7c15_u128;
    mixed.to_le_bytes()
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some(u32::from(b - b'A')),
            b'a'..=b'z' => Some(u32::from(b - b'a' + 26)),
            b'0'..=b'9' => Some(u32::from(b - b'0' + 52)),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 4 != 0 {
        return Err("invalid base64 length".to_string());
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let a = val(chunk[0]).ok_or_else(|| "invalid base64 char".to_string())?;
        let b = val(chunk[1]).ok_or_else(|| "invalid base64 char".to_string())?;
        let c = if chunk[2] == b'=' {
            None
        } else {
            Some(val(chunk[2]).ok_or_else(|| "invalid base64 char".to_string())?)
        };
        let d = if chunk[3] == b'=' {
            None
        } else {
            Some(val(chunk[3]).ok_or_else(|| "invalid base64 char".to_string())?)
        };
        let n = (a << 18) | (b << 12) | (c.unwrap_or(0) << 6) | d.unwrap_or(0);
        out.push(((n >> 16) & 0xff) as u8);
        if c.is_some() {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if d.is_some() {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cua::CuaGateStage;
    use jeo_bot_types::{CuaRiskTier, JevGateVerdict};

    fn fake_verdict(allowed: bool, needs_confirm: bool, receipt: &str) -> CuaActionVerdict {
        CuaActionVerdict {
            action: "navigate".into(),
            allowed,
            needs_confirm,
            tier: CuaRiskTier::Safe,
            stage: if allowed {
                CuaGateStage::Allowed
            } else {
                CuaGateStage::JevP0Enforce
            },
            reason: None,
            jev_verdict: if allowed {
                JevGateVerdict::Permit
            } else {
                JevGateVerdict::Reject
            },
            receipt_sha256: receipt.into(),
            backend: "test".into(),
            model: "test".into(),
            attestation_tier: "test".into(),
            shed: false,
            fallback_used: false,
            latency_ms: 1,
            redacted_summary: String::new(),
        }
    }

    #[test]
    fn browser_discovery_supports_windows_macos_linux_and_env_override() {
        let mut win_env = BTreeMap::new();
        win_env.insert("ProgramFiles".into(), "C:\\Program Files".into());
        win_env.insert(
            "LOCALAPPDATA".into(),
            "C:\\Users\\dev\\AppData\\Local".into(),
        );
        let picked = select_browser_candidate("windows", &win_env, |p| {
            p.replace('\\', "/").eq_ignore_ascii_case(
                "C:/Users/dev/AppData/Local/Microsoft/Edge/Application/msedge.exe",
            )
        })
        .expect("should find Windows Edge");
        assert_eq!(picked.name, "msedge");
        assert_eq!(picked.source, "windows_install");

        let mut env_override = win_env.clone();
        env_override.insert("JEO_BROWSER_BIN".into(), "D:\\Custom\\chrome.exe".into());
        let ov = select_browser_candidate("windows", &env_override, |p| {
            p.replace('\\', "/") == "D:/Custom/chrome.exe"
        })
        .expect("env override");
        assert_eq!(ov.source, "env:JEO_BROWSER_BIN");
        assert_eq!(ov.name, "chrome");

        let mac = select_browser_candidate("macos", &BTreeMap::new(), |p| {
            p == "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"
        })
        .expect("macos edge");
        assert_eq!(mac.name, "Microsoft Edge");
    }

    #[test]
    fn ws_frame_and_base64_roundtrip() {
        let raw = b"hello CDP websocket!";
        let b64 = encode_base64(raw);
        assert_eq!(b64, "aGVsbG8gQ0RQIHdlYnNvY2tldCE=");
        assert_eq!(decode_base64(&b64).unwrap(), raw);

        let mask = [0x11, 0x22, 0x33, 0x44];
        let frame = encode_ws_client_frame(0x1, b"abc", mask);
        assert_eq!(frame[0], 0x81);
        assert_eq!(frame[1], 0x83);
        assert_eq!(&frame[2..6], &mask);
        assert_eq!(frame[6], b'a' ^ 0x11);
        assert_eq!(frame[7], b'b' ^ 0x22);
        assert_eq!(frame[8], b'c' ^ 0x33);

        let big = vec![b'x'; 300];
        let big_frame = encode_ws_client_frame(0x1, &big, mask);
        assert_eq!(big_frame[1], 0x80 | 126);
        assert_eq!(u16::from_be_bytes([big_frame[2], big_frame[3]]), 300);
    }

    #[test]
    fn driver_rejects_unpermitted_verdict_bad_receipt_ssrf_and_password_typing() {
        let driver = BrowserCdpDriver::new();
        let art = std::env::temp_dir().join("jeo-cua-driver-unit");

        let bad_verdict = fake_verdict(false, false, &"a".repeat(64));
        assert!(driver
            .execute(
                &CuaDriverAction::Navigate {
                    url: "https://example.com".into()
                },
                &bad_verdict,
                &art,
                false
            )
            .is_err());

        let confirm_verdict = fake_verdict(true, true, &"a".repeat(64));
        assert!(driver
            .execute(
                &CuaDriverAction::Navigate {
                    url: "https://example.com".into()
                },
                &confirm_verdict,
                &art,
                false
            )
            .is_err());

        let short_receipt = fake_verdict(true, false, "abc");
        assert!(driver
            .execute(
                &CuaDriverAction::Navigate {
                    url: "https://example.com".into()
                },
                &short_receipt,
                &art,
                false
            )
            .is_err());

        let ok_verdict = fake_verdict(true, false, &"f".repeat(64));
        for blocked_url in [
            "chrome://settings",
            "file:///etc/passwd",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            assert!(driver
                .execute(
                    &CuaDriverAction::Navigate {
                        url: blocked_url.into()
                    },
                    &ok_verdict,
                    &art,
                    true
                )
                .is_err());
        }

        assert!(driver
            .execute(
                &CuaDriverAction::TypeText {
                    url: "http://127.0.0.1:8080/login".into(),
                    selector: "input[type=password]".into(),
                    text: "hunter2".into(),
                    field_type: Some("password".into()),
                },
                &ok_verdict,
                &art,
                true
            )
            .is_err());

        assert!(driver
            .execute(
                &CuaDriverAction::TypeText {
                    url: "http://127.0.0.1:8080/note".into(),
                    selector: "#note".into(),
                    text: "sk-ant-api03-SUPERSECRET1234567890".into(),
                    field_type: Some("text".into()),
                },
                &ok_verdict,
                &art,
                true
            )
            .is_err());
    }

    #[test]
    fn http_loopback_request_handles_keep_alive_content_length() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("addr").port();
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf);
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]")
                .expect("write response");
            sock.flush().expect("flush");
            // Intentionally keep the socket open like Chrome DevTools HTTP/1.1.
            thread::sleep(Duration::from_millis(1200));
        });

        let t0 = Instant::now();
        let body = http_loopback_request(port, "GET", "/json/list").expect("keep-alive response");
        let elapsed = t0.elapsed();
        assert_eq!(body, "[]");
        assert!(
            elapsed < Duration::from_millis(500),
            "http_loopback_request blocked on keep-alive socket: {elapsed:?}"
        );
        let _ = server.join();
    }

    #[test]
    fn persistent_profile_isolation_and_cdp_ssrf_download_deny_shapes() {
        let jbh = PathBuf::from("fake-jbh");
        let dir = resolve_bot_browser_profile_dir(&jbh, "alpha-bot").unwrap();
        assert_eq!(dir, jbh.join("browser-profiles").join("alpha-bot"));
        assert!(resolve_bot_browser_profile_dir(&jbh, "__central__").is_err());
        assert!(resolve_bot_browser_profile_dir(&jbh, "../escape").is_err());
        assert!(resolve_bot_browser_profile_dir(&jbh, "bad/slug").is_err());

        let (dl_m, dl_p) = cdp_deny_downloads_command();
        assert_eq!(dl_m, "Browser.setDownloadBehavior");
        assert_eq!(dl_p["behavior"], "deny");

        let (fm, fp) = cdp_fetch_enable_command();
        assert_eq!(fm, "Fetch.enable");
        assert_eq!(fp["patterns"][0]["requestStage"], "Request");

        let (im, ip) = cdp_create_isolated_world_command("frame-1");
        assert_eq!(im, "Page.createIsolatedWorld");
        assert_eq!(ip["frameId"], "frame-1");
        assert_eq!(ip["grantUniversalAccess"], false);

        for blocked in [
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.1/secret",
            "file:///etc/passwd",
            "http://127.0.0.1:47911/v1/status",
        ] {
            let ev = json!({
                "method": "Fetch.requestPaused",
                "params": {
                    "requestId": "req-1",
                    "request": { "url": blocked }
                }
            });
            let (m, p) = evaluate_cdp_fetch_paused_event(&ev, false).unwrap();
            assert_eq!(m, "Fetch.failRequest", "expected failRequest for {blocked}");
            assert_eq!(p["errorReason"], "BlockedByClient");
        }

        let loopback_ev = json!({
            "method": "Fetch.requestPaused",
            "params": {
                "requestId": "req-2",
                "request": { "url": "http://127.0.0.1:8080/ok" }
            }
        });
        let (m, _) = evaluate_cdp_fetch_paused_event(&loopback_ev, true).unwrap();
        assert_eq!(m, "Fetch.continueRequest");
    }
}
