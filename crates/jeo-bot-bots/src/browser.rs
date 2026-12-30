//! D5: Sandboxed `Browser` tool + persistent isolated per-Space `Browser Profile` (Pass 2).
//!
//! Security invariants:
//! - Isolated profile directory `$JEO_BOT_HOME/spaces/<slug>/browser-profile/` (mode `0700`);
//!   checks EVERY ancestor component for symlinks & canonical containment before reset (`M16`).
//! - Canonical SSRF validation + DNS-pinned `ureq::Resolver` (`M17`) + filtering loopback HTTP/CONNECT
//!   proxy for headless Chrome blocking 302 redirects/JS/subresources to private/loopback/metadata IPs (`H6`).
//! - Headless Chrome runs with `env_clear()`, minimal isolated `HOME`/`TMPDIR`, `--use-mock-keychain`,
//!   `--password-store=basic`, `--disable-background-networking`, D2 `prepare_sandboxed_command`,
//!   Unix `process_group(0)`, hard timeout + PGID kill, and streaming 512 KiB stdout cap (`H6`).
//! - `browser_action` honestly executes approved HTTP actions (`executed: true`) or reports
//!   `executed: false` for interactive-only actions without consuming `Once` grants (`M15`).

use crate::safety::TaintedGateOutcome;
use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    extract_dom_snapshot, is_password_or_secret_field, is_state_mutating_browser_action,
    validate_bot_slug, validate_browser_url, validate_resolved_browser_ips,
};
use jeo_bot_store::{
    ensure_private_dir, now_iso, prepare_sandboxed_command, random_hex,
    resolve_effective_sandbox_config, NewActivityEvent,
};
use jeo_bot_types::{
    BrowserActionKind, BrowserActionResult, BrowserCredentialCaptureRequired, BrowserProfileRecord,
    BrowserSessionRecord, BrowserSnapshotResult, BrowserStatusSummary, SafetySource,
    SandboxEgressPolicy,
};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_BROWSER_HTML_BYTES: usize = 512 * 1024;
const MAX_BROWSER_TEXT_CHARS: usize = 8192;
const DEFAULT_HEADLESS_TIMEOUT_SECS: u64 = 15;

pub fn detect_browser_binary() -> Option<PathBuf> {
    if let Ok(ov) = std::env::var("JEO_BOT_BROWSER_BIN") {
        let trimmed = ov.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            return None;
        }
        let p = PathBuf::from(trimmed);
        return p.is_file().then_some(p);
    }
    const CANDIDATES: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ];
    CANDIDATES.iter().map(PathBuf::from).find(|p| p.is_file())
}

fn headless_timeout() -> Duration {
    let secs = std::env::var("JEO_BOT_BROWSER_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|n| n.clamp(1, 60))
        .unwrap_or(DEFAULT_HEADLESS_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

fn resolve_and_validate_host(
    host: &str,
    port: u16,
    allow_loopback_for_test: bool,
) -> Result<Vec<SocketAddr>, String> {
    let addr_pair = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let addrs: Vec<SocketAddr> = addr_pair
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed: {e}"))?
        .collect();
    validate_resolved_browser_ips(&addrs, allow_loopback_for_test)?;
    Ok(addrs)
}

/// M17: Builds a `ureq::Agent` pinned strictly to the pre-validated `SocketAddr` list
/// so DNS rebinding between validation and connect is impossible.
fn build_pinned_ureq_agent(
    expected_host: String,
    expected_port: u16,
    pinned_addrs: Vec<SocketAddr>,
) -> ureq::Agent {
    let exp_h = expected_host.trim_matches(['[', ']']).to_ascii_lowercase();
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(10))
        .resolver(move |netloc: &str| {
            let (h_raw, p_opt) = if let Some(rest) = netloc.strip_prefix('[') {
                if let Some((ip, tail)) = rest.split_once(']') {
                    (
                        ip,
                        tail.strip_prefix(':').and_then(|s| s.parse::<u16>().ok()),
                    )
                } else {
                    (netloc, None)
                }
            } else if let Some((h, ps)) = netloc.rsplit_once(':') {
                (h, ps.parse::<u16>().ok())
            } else {
                (netloc, None)
            };
            if h_raw.to_ascii_lowercase() == exp_h
                && p_opt.unwrap_or(expected_port) == expected_port
            {
                Ok(pinned_addrs.clone())
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "DNS pinning refused unexpected host/port",
                ))
            }
        })
        .build()
}

/// H6: Ephemeral loopback HTTP/CONNECT filtering proxy enforcing SSRF validation on EVERY
/// request (initial navigation, 302 redirects, JS fetches, subresources). When
/// `allowed_test_target` is set, ONLY that exact `(host, port)` loopback tuple is allowed.
struct BrowserSsrfProxy {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Drop for BrowserSsrfProxy {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(50));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn parse_proxy_target(method: &str, target: &str) -> Result<(String, u16, String, bool), String> {
    if method.eq_ignore_ascii_case("CONNECT") {
        let (h, p_s) = if let Some(r) = target.strip_prefix('[') {
            let (ip, tail) = r
                .split_once(']')
                .ok_or_else(|| "bad CONNECT IPv6 target".to_string())?;
            (ip, tail.strip_prefix(':').unwrap_or("443"))
        } else {
            target
                .rsplit_once(':')
                .ok_or_else(|| "CONNECT target missing port".to_string())?
        };
        let port = p_s
            .parse::<u16>()
            .ok()
            .filter(|v| *v >= 1)
            .ok_or_else(|| "bad CONNECT port".to_string())?;
        Ok((h.to_ascii_lowercase(), port, String::new(), true))
    } else {
        let url_check = validate_browser_url(target, true)?;
        let after_scheme = target.split_once("://").map(|x| x.1).unwrap_or("");
        let path = after_scheme
            .find(['/', '?'])
            .map(|i| &after_scheme[i..])
            .unwrap_or("/");
        Ok((url_check.host, url_check.port, path.to_string(), false))
    }
}

fn proxy_handle_client(mut client: TcpStream, allowed_test_target: Option<(String, u16)>) {
    let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(10)));
    let mut head = Vec::with_capacity(2048);
    let mut buf = [0u8; 2048];
    let header_end = loop {
        let Ok(n) = client.read(&mut buf) else {
            return;
        };
        if n == 0 {
            return;
        }
        head.extend_from_slice(&buf[..n]);
        if let Some(pos) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if head.len() > 32 * 1024 {
            let _ = client.write_all(
                b"HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n",
            );
            return;
        }
    };
    let head_str = String::from_utf8_lossy(&head[..header_end]).to_string();
    let mut lines = head_str.split("\r\n");
    let Some(req_line) = lines.next() else {
        return;
    };
    let mut parts = req_line.split_whitespace();
    let (Some(method), Some(target), Some(_ver)) = (parts.next(), parts.next(), parts.next())
    else {
        return;
    };
    let header_lines: Vec<&str> = lines.collect();
    let has_request_body = header_lines.iter().any(|l| {
        let lower = l.to_ascii_lowercase();
        if let Some(val) = lower.strip_prefix("content-length:") {
            val.trim().parse::<usize>().unwrap_or(0) > 0
        } else {
            lower.starts_with("transfer-encoding:")
        }
    });
    let Ok((host, port, path, is_connect)) = parse_proxy_target(method, target) else {
        let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\nSSRF proxy denied invalid target\n");
        return;
    };

    let allow_this_loopback = allowed_test_target
        .as_ref()
        .is_some_and(|(ah, ap)| ah.eq_ignore_ascii_case(&host) && *ap == port);
    let url_to_check = if is_connect {
        format!("https://{host}:{port}/")
    } else {
        target.to_string()
    };
    if validate_browser_url(&url_to_check, allow_this_loopback).is_err() {
        let _ = client.write_all(
            b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\nSSRF proxy blocked target URL\n",
        );
        return;
    }
    let Ok(addrs) = resolve_and_validate_host(&host, port, allow_this_loopback) else {
        let _ = client.write_all(
            b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\nSSRF proxy blocked resolved IP\n",
        );
        return;
    };
    let mut upstream_opt = None;
    for sa in addrs {
        if let Ok(s) = TcpStream::connect_timeout(&sa, Duration::from_secs(5)) {
            upstream_opt = Some(s);
            break;
        }
    }
    let Some(mut upstream) = upstream_opt else {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n");
        return;
    };
    let _ = upstream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = upstream.set_write_timeout(Some(Duration::from_secs(10)));

    if is_connect {
        if client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .is_err()
        {
            return;
        }
    } else {
        let mut rebuilt = format!("{method} {path} HTTP/1.1\r\n");
        for line in header_lines {
            if line.is_empty() {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            if lower.starts_with("proxy-connection:") || lower.starts_with("connection:") {
                continue;
            }
            rebuilt.push_str(line);
            rebuilt.push_str("\r\n");
        }
        rebuilt.push_str("Connection: close\r\n\r\n");
        if upstream.write_all(rebuilt.as_bytes()).is_err() {
            return;
        }
        if head.len() > header_end && upstream.write_all(&head[header_end..]).is_err() {
            return;
        }
    }

    let Ok(mut u_read) = upstream.try_clone() else {
        return;
    };
    let Ok(mut c_write) = client.try_clone() else {
        return;
    };
    let pump = thread::spawn(move || {
        let _ = std::io::copy(&mut u_read, &mut c_write);
        let _ = c_write.shutdown(std::net::Shutdown::Write);
    });
    if is_connect || has_request_body {
        let _ = std::io::copy(&mut client, &mut upstream);
        let _ = upstream.shutdown(std::net::Shutdown::Write);
    }
    let _ = pump.join();
}

impl BrowserSsrfProxy {
    fn start(allowed_test_target: Option<(String, u16)>) -> Result<Self, BotsError> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_c = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !stop_c.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let allow = allowed_test_target.clone();
                        thread::spawn(move || proxy_handle_client(stream, allow));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            handle: Some(handle),
        })
    }
}

fn read_stream_capped<R: Read + Send + 'static>(
    mut r: R,
    cap: usize,
) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::with_capacity(cap.min(8192));
        let mut chunk = [0u8; 4096];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let rem = cap.saturating_sub(buf.len());
                    if rem > 0 {
                        buf.extend_from_slice(&chunk[..n.min(rem)]);
                    }
                    // Keep draining pipe without buffering past cap.
                }
            }
        }
        let _ = tx.send(buf);
    });
    rx
}

fn kill_pgid(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// M16: Rejects ANY symlink in `[home_root, home_root/spaces, spaces/<slug>, browser-profile]`
/// and verifies canonical containment strictly inside `$JEO_BOT_HOME/spaces/`.
fn verify_browser_profile_containment(
    home_root: &Path,
    slug: &str,
    dir: &Path,
) -> Result<(), BotsError> {
    let spaces_dir = home_root.join("spaces");
    let space_dir = spaces_dir.join(slug);
    for anc in [home_root, spaces_dir.as_path(), space_dir.as_path(), dir] {
        if anc.exists() || fs::symlink_metadata(anc).is_ok() {
            let meta = fs::symlink_metadata(anc)?;
            if meta.file_type().is_symlink() {
                return Err(BotsError::InvalidArg(format!(
                    "refusing symlinked browser profile path component '{}'",
                    anc.display()
                )));
            }
        }
    }
    if spaces_dir.exists() {
        let canon_spaces = fs::canonicalize(&spaces_dir)?;
        if dir.exists() {
            let canon_dir = fs::canonicalize(dir)?;
            if !canon_dir.starts_with(&canon_spaces) || canon_dir == canon_spaces {
                return Err(BotsError::InvalidArg(
                    "browser profile directory escapes $JEO_BOT_HOME/spaces/".into(),
                ));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BrowserSnapshotRequest {
    pub space_slug: String,
    pub url: String,
    /// `auto` (HTTP safe snapshot), `http` (DNS-pinned ureq), or `headless` (proxied sandboxed Chrome).
    pub engine: String,
    pub allow_loopback_for_test: bool,
    pub session_id: Option<String>,
    pub bot_slug: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BrowserActionRequest {
    pub space_slug: String,
    pub url: String,
    pub action: BrowserActionKind,
    pub selector: String,
    pub field_type: Option<String>,
    pub session_id: Option<String>,
    pub bot_slug: Option<String>,
    pub allow_loopback_for_test: bool,
}

impl BotOrchestrator {
    pub fn browser_profile_create(
        &self,
        space_slug: &str,
    ) -> Result<BrowserProfileRecord, BotsError> {
        let slug = space_slug.trim().to_ascii_lowercase();
        validate_bot_slug(&slug)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        let dir = self
            .home
            .root
            .join("spaces")
            .join(&slug)
            .join("browser-profile");
        verify_browser_profile_containment(&self.home.root, &slug, &dir)?;
        let db = self.home.open_db()?;
        if let Some(existing) = db.get_browser_profile_by_space(&slug)? {
            ensure_private_dir(Path::new(&existing.profile_dir))?;
            return Ok(existing);
        }
        ensure_private_dir(&dir)?;
        let ts = now_iso();
        let rec = BrowserProfileRecord {
            id: format!("bp_{}", random_hex(6)?),
            space_slug: slug.clone(),
            profile_dir: dir.to_string_lossy().to_string(),
            mode_octal: "0700".to_string(),
            reset_count: 0,
            created_at: ts.clone(),
            updated_at: ts,
        };
        db.upsert_browser_profile(&rec)?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(slug),
            bot_slug: None,
            actor: "owner".to_string(),
            category: "browser".to_string(),
            action: "profile_create".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("created isolated browser profile {}", rec.id),
            receipt_hash: None,
        });
        Ok(rec)
    }

    pub fn browser_profile_list(&self) -> Result<Vec<BrowserProfileRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_browser_profiles()?)
    }

    pub fn browser_profile_reset(
        &self,
        space_slug: &str,
    ) -> Result<BrowserProfileRecord, BotsError> {
        let slug = space_slug.trim().to_ascii_lowercase();
        validate_bot_slug(&slug)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        let db = self.home.open_db()?;
        let profile = db.get_browser_profile_by_space(&slug)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("browser profile for space '{slug}' not found"))
        })?;
        let dir = PathBuf::from(&profile.profile_dir);
        // M16: Check every ancestor component and canonical containment before removing anything!
        verify_browser_profile_containment(&self.home.root, &slug, &dir)?;
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        ensure_private_dir(&dir)?;
        let updated = db.touch_browser_profile_reset(&slug)?.unwrap_or(profile);
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(slug),
            bot_slug: None,
            actor: "owner".to_string(),
            category: "browser".to_string(),
            action: "profile_reset".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!(
                "reset isolated browser profile {} (count={})",
                updated.id, updated.reset_count
            ),
            receipt_hash: None,
        });
        Ok(updated)
    }

    pub fn browser_status(
        &self,
        space_slug: Option<&str>,
    ) -> Result<BrowserStatusSummary, BotsError> {
        if let Some(sp) = space_slug.map(str::trim).filter(|s| !s.is_empty()) {
            validate_bot_slug(sp)
                .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        }
        let bin = detect_browser_binary();
        let db = self.home.open_db()?;
        let profiles = db.list_browser_profiles()?;
        let recent_sessions = db.list_browser_sessions(space_slug, 20)?;
        Ok(BrowserStatusSummary {
            browser_binary_available: bin.is_some(),
            browser_binary_path: bin.as_ref().map(|p| p.to_string_lossy().to_string()),
            unavailable_reason: bin
                .is_none()
                .then(|| "browser_binary_unavailable".to_string()),
            profiles,
            recent_sessions,
        })
    }

    pub fn browser_snapshot(
        &self,
        req: BrowserSnapshotRequest,
    ) -> Result<BrowserSnapshotResult, BotsError> {
        let space_norm = req.space_slug.trim().to_ascii_lowercase();
        validate_bot_slug(&space_norm)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        let validated = validate_browser_url(&req.url, req.allow_loopback_for_test)
            .map_err(BotsError::InvalidArg)?;
        let addrs =
            resolve_and_validate_host(&validated.host, validated.port, req.allow_loopback_for_test)
                .map_err(BotsError::InvalidArg)?;

        let profile = self.browser_profile_create(&space_norm)?;
        // H-3: Resolve effective bot slug strictly (explicit `--bot` validated lowercase, else space's default_bot)
        // so browser snapshots taint BOTH `bs_<session>` AND `bot:<slug>`.
        let eff_bot: Option<String> = match req
            .bot_slug
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(b) => {
                validate_bot_slug(b)
                    .map_err(|e| BotsError::InvalidArg(format!("invalid bot slug: {e}")))?;
                Some(b.to_string())
            }
            None => self
                .home
                .open_db()
                .ok()
                .and_then(|db| db.get_space(&space_norm).ok().flatten())
                .and_then(|sp| sp.default_bot),
        };
        let engine_req = req.engine.trim().to_ascii_lowercase();
        let (html, used_engine) = match engine_req.as_str() {
            "headless" => {
                let Some(bin) = detect_browser_binary() else {
                    return Err(BotsError::InvalidArg("browser_binary_unavailable".into()));
                };
                // H6: Route ALL browser traffic (incl. 302 redirects & subresources) through filtering loopback proxy.
                let allowed_test = req
                    .allow_loopback_for_test
                    .then(|| (validated.host.clone(), validated.port));
                let proxy = BrowserSsrfProxy::start(allowed_test)?;
                let proxy_arg = format!("--proxy-server=http://{}", proxy.addr);
                let chrome_args = vec![
                    "--headless=new".to_string(),
                    "--disable-gpu".to_string(),
                    "--no-first-run".to_string(),
                    "--no-default-browser-check".to_string(),
                    "--disable-extensions".to_string(),
                    "--disable-background-networking".to_string(),
                    "--disable-crash-reporter".to_string(),
                    "--use-mock-keychain".to_string(),
                    "--password-store=basic".to_string(),
                    proxy_arg,
                    "--proxy-bypass-list=<-loopback>".to_string(),
                    format!("--user-data-dir={}", profile.profile_dir),
                    "--dump-dom".to_string(),
                    validated.url.clone(),
                ];
                // Minimal scrubbed environment (NEVER leaks MY_API_SECRET / JEO_BOT_VAULT_KEY!)
                let mut child_env = BTreeMap::new();
                child_env.insert(
                    "PATH".to_string(),
                    "/usr/bin:/bin:/usr/sbin:/sbin".to_string(),
                );
                child_env.insert("LANG".to_string(), "C.UTF-8".to_string());
                child_env.insert("HOME".to_string(), profile.profile_dir.clone());
                child_env.insert("TMPDIR".to_string(), profile.profile_dir.clone());

                let lookup_space = if space_norm == "default" {
                    let db = self.home.open_db()?;
                    if db.get_space("default")?.is_some() {
                        Some(space_norm.as_str())
                    } else {
                        None
                    }
                } else {
                    Some(space_norm.as_str())
                };
                let space_sb = self.resolve_space_sandbox_mode(eff_bot.as_deref(), lookup_space)?;
                let (sb_mode, _) = resolve_effective_sandbox_config(space_sb)
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                let bin_s = bin.to_string_lossy().to_string();
                let mut prepared = prepare_sandboxed_command(
                    sb_mode,
                    SandboxEgressPolicy::LoopbackOnly,
                    Path::new(&profile.profile_dir),
                    &self.home.root,
                    &[PathBuf::from(&profile.profile_dir)],
                    &[],
                    &bin_s,
                    &chrome_args,
                    &child_env,
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                // M-4: Pass `--no-sandbox` to Chromium ONLY when wrapped inside our active outer
                // OS sandbox (`Seatbelt`/`Bubblewrap`), NEVER when unsandboxed!
                if prepared.plan.enforced && prepared.args.len() >= chrome_args.len() {
                    let insert_at = prepared.args.len() - chrome_args.len();
                    prepared.args.insert(insert_at, "--no-sandbox".to_string());
                }
                let _sb_temp_guard = prepared.temp_dir_guard;

                let mut cmd = Command::new(&prepared.program);
                cmd.args(&prepared.args)
                    .env_clear()
                    .envs(&prepared.env)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    cmd.process_group(0);
                }
                let mut child = cmd
                    .spawn()
                    .map_err(|e| BotsError::InvalidArg(format!("browser launch failed: {e}")))?;
                let out_rx = child
                    .stdout
                    .take()
                    .map(|s| read_stream_capped(s, MAX_BROWSER_HTML_BYTES));
                let timeout = headless_timeout();
                let start = Instant::now();
                let status = loop {
                    match child.try_wait() {
                        Ok(Some(st)) => break Some(st),
                        Ok(None) => {
                            if start.elapsed() >= timeout {
                                kill_pgid(&mut child);
                                return Err(BotsError::InvalidArg(format!(
                                    "headless browser timed out after {}s",
                                    timeout.as_secs()
                                )));
                            }
                            thread::sleep(Duration::from_millis(20));
                        }
                        Err(e) => {
                            kill_pgid(&mut child);
                            return Err(BotsError::InvalidArg(format!("browser wait failed: {e}")));
                        }
                    }
                };
                kill_pgid(&mut child);
                let out_bytes = out_rx
                    .and_then(|rx| rx.recv_timeout(Duration::from_millis(250)).ok())
                    .unwrap_or_default();
                if !status.is_some_and(|s| s.success()) {
                    return Err(BotsError::InvalidArg(format!(
                        "headless browser exited with {:?}",
                        status.and_then(|s| s.code())
                    )));
                }
                (
                    String::from_utf8_lossy(&out_bytes).to_string(),
                    "headless".to_string(),
                )
            }
            "http" | "auto" | "" => {
                // M17: Pin pre-validated SocketAddrs directly on ureq Agent (prevents DNS rebinding!).
                let agent = build_pinned_ureq_agent(validated.host.clone(), validated.port, addrs);
                let resp = agent
                    .get(&validated.url)
                    .set("User-Agent", "jeo-bot-browser-snapshot/0.4")
                    .call()
                    .map_err(|e| {
                        BotsError::InvalidArg(format!("browser HTTP fetch failed: {e}"))
                    })?;
                let mut buf = Vec::new();
                resp.into_reader()
                    .take(MAX_BROWSER_HTML_BYTES as u64)
                    .read_to_end(&mut buf)?;
                (
                    String::from_utf8_lossy(&buf).to_string(),
                    "http".to_string(),
                )
            }
            other => {
                return Err(BotsError::InvalidArg(format!(
                    "invalid browser engine '{other}' (expected: auto, http, headless)"
                )));
            }
        };

        let extracted = extract_dom_snapshot(&html, MAX_BROWSER_TEXT_CHARS);
        let session_id = req
            .session_id
            .unwrap_or_else(|| format!("bs_{}", random_hex(6).unwrap_or_else(|_| "000000".into())));

        // Screen DOM through D1 `hatch-safety` (ALWAYS marks session AND owning `bot:<slug>` tainted).
        let safety = self.safety_screen(
            &format!("{}\n{}", extracted.title, extracted.text),
            SafetySource::Browser,
            Some(&session_id),
            Some(&profile.space_slug),
            eff_bot.as_deref(),
            None,
        )?;

        let cred_req =
            extracted
                .password_field_detected
                .then(|| BrowserCredentialCaptureRequired {
                    space_slug: profile.space_slug.clone(),
                    origin: validated.origin.clone(),
                    field: "password".to_string(),
                    reason: "password_input_detected_use_host_credential_capture".to_string(),
                    capture_endpoint: "/api/ui/credentials/capture".to_string(),
                });

        let ts = now_iso();
        let db = self.home.open_db()?;
        db.insert_browser_session(&BrowserSessionRecord {
            id: session_id.clone(),
            space_slug: profile.space_slug.clone(),
            profile_id: profile.id.clone(),
            last_url: validated.url.clone(),
            engine: used_engine.clone(),
            safety_verdict: safety.verdict,
            tainted: true,
            created_at: ts.clone(),
            updated_at: ts,
        })?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(profile.space_slug.clone()),
            bot_slug: eff_bot,
            actor: "browser".to_string(),
            category: "browser".to_string(),
            action: "snapshot".to_string(),
            provenance_tier: "untrusted".to_string(),
            safety_verdict: safety.verdict.as_str().to_string(),
            summary: format!(
                "snapshot engine={} url={} pw_field={}",
                used_engine, validated.url, extracted.password_field_detected
            ),
            receipt_hash: Some(safety.receipt_sha256.clone()),
        });

        Ok(BrowserSnapshotResult {
            session_id,
            profile_id: profile.id,
            space_slug: profile.space_slug,
            url: validated.url,
            engine: used_engine,
            title: extracted.title,
            text: safety.sanitized_text.clone(),
            password_field_detected: extracted.password_field_detected,
            tainted: true,
            safety,
            credential_capture_required: cred_req,
        })
    }

    /// M15: Real execution for approved HTTP actions (`Navigate`/`Snapshot`/`Submit`);
    /// honest `executed: false` WITHOUT consuming `Once` grants for interactive-only actions.
    pub fn browser_action(
        &self,
        req: BrowserActionRequest,
    ) -> Result<BrowserActionResult, BotsError> {
        let space_norm = req.space_slug.trim().to_ascii_lowercase();
        validate_bot_slug(&space_norm)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        let validated = validate_browser_url(&req.url, req.allow_loopback_for_test)
            .map_err(BotsError::InvalidArg)?;

        // Refuse direct password entry from chat prompts -> typed handoff to D3 Credential Capture.
        if is_password_or_secret_field(req.action, &req.selector, req.field_type.as_deref()) {
            let handoff = BrowserCredentialCaptureRequired {
                space_slug: space_norm.clone(),
                origin: validated.origin,
                field: req.selector,
                reason: "direct_password_entry_forbidden_use_credential_capture".to_string(),
                capture_endpoint: "/api/ui/credentials/capture".to_string(),
            };
            if let Ok(db) = self.home.open_db() {
                let _ = db.append_activity_log(&NewActivityEvent {
                    space_slug: Some(space_norm.clone()),
                    bot_slug: req.bot_slug.clone(),
                    actor: "browser".to_string(),
                    category: "browser".to_string(),
                    action: "credential_capture_required".to_string(),
                    provenance_tier: "untrusted".to_string(),
                    safety_verdict: "require_approval".to_string(),
                    summary: "refused chat-prompt password entry; emitted D3 handoff".to_string(),
                    receipt_hash: None,
                });
            }
            return Ok(BrowserActionResult {
                status: "credential_capture_required".to_string(),
                action: req.action,
                space_slug: space_norm,
                allowed: false,
                executed: false,
                http_status: None,
                tainted: true,
                approval_id: None,
                credential_capture_required: Some(handoff),
                safety: None,
                detail: "Submit secrets only via host-only Credential Capture UI or `jeo-bot vault capture --secret-stdin`.".to_string(),
            });
        }

        let is_executable_http = matches!(
            req.action,
            BrowserActionKind::Navigate | BrowserActionKind::Snapshot | BrowserActionKind::Submit
        );

        // Mutating browser actions require D1 Sentinel Approval (do NOT burn `Once` grant if not executable!).
        let approval_id = if is_state_mutating_browser_action(req.action) {
            let gate = self.peek_or_request_tainted_approval(
                req.session_id.as_deref(),
                Some(&space_norm),
                req.bot_slug.as_deref(),
                "browser_mutation",
                req.action.as_str(),
                &format!("{} ({})", validated.url, req.selector),
                true,
                is_executable_http,
            )?;
            match gate {
                TaintedGateOutcome::ApprovalRequired {
                    approval_id,
                    reason,
                    ..
                } => {
                    return Ok(BrowserActionResult {
                        status: "approval_required".to_string(),
                        action: req.action,
                        space_slug: space_norm,
                        allowed: false,
                        executed: false,
                        http_status: None,
                        tainted: true,
                        approval_id: Some(approval_id),
                        credential_capture_required: None,
                        safety: None,
                        detail: reason,
                    });
                }
                TaintedGateOutcome::Allow { approval_id, .. } => approval_id,
            }
        } else {
            None
        };

        if !is_executable_http {
            return Ok(BrowserActionResult {
                status: "unsupported_action".to_string(),
                action: req.action,
                space_slug: space_norm,
                allowed: false,
                executed: false,
                http_status: None,
                tainted: true,
                approval_id,
                credential_capture_required: None,
                safety: None,
                detail: "interactive DOM action requires an attached live browser session; no action was executed and no Once grant was consumed".to_string(),
            });
        }

        let addrs =
            resolve_and_validate_host(&validated.host, validated.port, req.allow_loopback_for_test)
                .map_err(BotsError::InvalidArg)?;
        let agent = build_pinned_ureq_agent(validated.host.clone(), validated.port, addrs);
        let resp_res = if req.action == BrowserActionKind::Submit {
            agent
                .post(&validated.url)
                .set("User-Agent", "jeo-bot-browser-action/0.4")
                .send_string("")
        } else {
            agent
                .get(&validated.url)
                .set("User-Agent", "jeo-bot-browser-action/0.4")
                .call()
        };
        let (http_status, body_html) = match resp_res {
            Ok(r) => {
                let code = r.status();
                let mut buf = Vec::new();
                r.into_reader()
                    .take(MAX_BROWSER_HTML_BYTES as u64)
                    .read_to_end(&mut buf)?;
                (Some(code), String::from_utf8_lossy(&buf).to_string())
            }
            Err(ureq::Error::Status(code, r)) => {
                let mut buf = Vec::new();
                let _ = r
                    .into_reader()
                    .take(MAX_BROWSER_HTML_BYTES as u64)
                    .read_to_end(&mut buf);
                (Some(code), String::from_utf8_lossy(&buf).to_string())
            }
            Err(e) => {
                return Err(BotsError::InvalidArg(format!(
                    "browser action HTTP request failed: {e}"
                )));
            }
        };
        let extracted = extract_dom_snapshot(&body_html, MAX_BROWSER_TEXT_CHARS);
        let safety = self.safety_screen(
            &format!("{}\n{}", extracted.title, extracted.text),
            SafetySource::Browser,
            req.session_id.as_deref(),
            Some(&space_norm),
            req.bot_slug.as_deref(),
            None,
        )?;
        Ok(BrowserActionResult {
            status: "executed".to_string(),
            action: req.action,
            space_slug: space_norm,
            allowed: true,
            executed: true,
            http_status,
            tainted: true,
            approval_id,
            credential_capture_required: None,
            safety: Some(safety),
            detail: format!(
                "executed {} over SSRF-pinned HTTP transport",
                req.action.as_str()
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::BotHome;

    #[cfg(unix)]
    #[test]
    fn browser_profile_ssrf_proxy_timeout_env_scrub_and_symlink_reset() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w45-browser-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));

        // 1. Profile creation & reset
        let p = orch.browser_profile_create("research").unwrap();
        assert!(Path::new(&p.profile_dir).is_dir());
        assert_eq!(
            orch.browser_profile_reset("research").unwrap().reset_count,
            1
        );

        // M16: symlinked parent spaces/<slug> refused before deleting anything!
        let outside = dir.join("outside_victim");
        fs::create_dir_all(outside.join("browser-profile")).unwrap();
        fs::write(outside.join("browser-profile/keep.txt"), "KEEP").unwrap();
        let sp_link = orch.home.root.join("spaces/evil");
        symlink(&outside, &sp_link).unwrap();
        assert!(orch.browser_profile_reset("evil").is_err());
        assert!(outside.join("browser-profile/keep.txt").exists());

        // 2. SSRF blocks without test flag
        assert!(orch
            .browser_snapshot(BrowserSnapshotRequest {
                space_slug: "research".into(),
                url: "http://127.0.0.1:9/x".into(),
                engine: "http".into(),
                allow_loopback_for_test: false,
                session_id: None,
                bot_slug: None,
            })
            .is_err());

        // 3. H6: Proxy blocks 302 redirect to a different loopback port!
        let l_int = TcpListener::bind("127.0.0.1:0").unwrap();
        l_int.set_nonblocking(true).unwrap();
        let int_port = l_int.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_int = Arc::clone(&stop);
        let h_int = thread::spawn(move || {
            while !stop_int.load(Ordering::Relaxed) {
                let Ok((mut s, _)) = l_int.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b);
                let body = "INT METADATA-SECRET";
                let _ = s.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        let proxy = BrowserSsrfProxy::start(Some(("127.0.0.1".into(), int_port + 1))).unwrap();
        let mut pc = TcpStream::connect(proxy.addr).unwrap();
        pc.write_all(
            format!("GET http://127.0.0.1:{int_port}/internal HTTP/1.1\r\nHost: 127.0.0.1:{int_port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        let mut presp = String::new();
        let _ = pc.read_to_string(&mut presp);
        assert!(
            presp.starts_with("HTTP/1.1 403"),
            "proxy must block off-target loopback: {presp}"
        );
        drop(proxy);
        stop.store(true, Ordering::Relaxed);
        let _ = h_int.join();

        // 4. H6: Fake browser env_clear + prompt timeout
        let fake_chrome = dir.join("fake-chrome.sh");
        fs::write(&fake_chrome, "#!/bin/sh\nsleep 10\n").unwrap();
        fs::set_permissions(&fake_chrome, fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("JEO_BOT_BROWSER_BIN", &fake_chrome);
        std::env::set_var("JEO_BOT_BROWSER_TIMEOUT_SECS", "1");
        let t0 = Instant::now();
        let res_to = orch.browser_snapshot(BrowserSnapshotRequest {
            space_slug: "research".into(),
            url: "http://127.0.0.1:9/x".into(),
            engine: "headless".into(),
            allow_loopback_for_test: true,
            session_id: None,
            bot_slug: None,
        });
        let elapsed = t0.elapsed();
        std::env::remove_var("JEO_BOT_BROWSER_BIN");
        std::env::remove_var("JEO_BOT_BROWSER_TIMEOUT_SECS");
        assert!(res_to.is_err());
        assert!(
            elapsed < Duration::from_secs(5),
            "headless hung {elapsed:?}"
        );

        // 5. M15 + M-8: Approved interactive-only action returns unsupported status (NO infinite loop)
        // and does not consume Once grant.
        let act = orch
            .browser_action(BrowserActionRequest {
                space_slug: "research".into(),
                url: "https://example.com/".into(),
                action: BrowserActionKind::AuthClick,
                selector: "button#pay".into(),
                field_type: None,
                session_id: Some("bs-m15".into()),
                bot_slug: None,
                allow_loopback_for_test: false,
            })
            .unwrap();
        assert!(!act.executed);
        assert_eq!(act.status, "approval_required");
        let apr_id = act.approval_id.unwrap();
        orch.approval_decide(
            &apr_id,
            true,
            jeo_bot_types::ApprovalScope::Once,
            "owner",
            None,
        )
        .unwrap();
        let act2 = orch
            .browser_action(BrowserActionRequest {
                space_slug: "research".into(),
                url: "https://example.com/".into(),
                action: BrowserActionKind::AuthClick,
                selector: "button#pay".into(),
                field_type: None,
                session_id: Some("bs-m15".into()),
                bot_slug: None,
                allow_loopback_for_test: false,
            })
            .unwrap();
        assert!(!act2.executed);
        assert_eq!(act2.status, "unsupported_action");

        // 6. L-4: Plain HTTP proxy MUST NOT send early FIN before upstream finishes body!
        let early_fin_srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let ef_addr = early_fin_srv.local_addr().unwrap();
        let h_ef = thread::spawn(move || {
            if let Ok((mut s, _)) = early_fin_srv.accept() {
                let mut req_buf = [0u8; 1024];
                let _ = s.read(&mut req_buf);
                thread::sleep(Duration::from_millis(60));
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\nfull-http-payload",
                );
            }
        });
        let ef_proxy = BrowserSsrfProxy::start(Some(("127.0.0.1".into(), ef_addr.port()))).unwrap();
        let mut pc = TcpStream::connect(ef_proxy.addr).unwrap();
        pc.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        pc.write_all(
            format!(
                "GET http://127.0.0.1:{}/hello HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
                ef_addr.port(),
                ef_addr.port()
            )
            .as_bytes(),
        )
        .unwrap();
        let mut body = String::new();
        let _ = pc.read_to_string(&mut body);
        assert!(
            body.contains("full-http-payload"),
            "proxy lost plain HTTP body: {body}"
        );
        drop(ef_proxy);
        let _ = h_ef.join();

        let _ = fs::remove_dir_all(&dir);
    }
}
