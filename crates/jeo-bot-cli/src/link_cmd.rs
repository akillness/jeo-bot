//! Phase S4-C companion PC CLI (`jbs link`):
//! - `jbs link pair (--uri <jeobts://...> | --server <url> --code <code>) [--label <lbl>] [--shared-folder <dir>] [--permissions <json>] [--allow-loopback] [--json]`
//! - `jbs link daemon [--once] [--hold-secs N] [--json]`
//! - `jbs link status [--json]`
//! - `jbs link permissions [--print-url] [--no-open] [--timeout-secs N] [--port N] [--keep-alive-after-submit] [--json]`
//! - `jbs link leave [--json]`
//! - `jbs link scheme-install --dry-run [--output-dir <dir>] [--exec-path <path>] [--json]`

use crate::{flag_value, has_flag};
use jeo_bot_policy::{
    clamp_poll_hold_secs, constant_time_eq, parse_jeobts_link_uri, redact_secrets_and_pii,
    sha256_hex, validate_companion_server_url, validate_path_within_shared_root,
    validate_shared_folder_path, PcPermissions,
};
use jeo_bot_store::{random_hex, write_private_file, BotHome};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_READ_BYTES: u64 = 16 * 1024;
const MAX_DIALOG_BODY_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone)]
struct CompanionStateFile {
    server_url: String,
    allow_loopback: bool,
    device_id: String,
    device_token: String,
    label: String,
    os_kind: String,
    shared_folder: Option<String>,
    permissions: PcPermissions,
}

impl CompanionStateFile {
    fn to_json(&self) -> Value {
        json!({
            "server_url": self.server_url,
            "allow_loopback": self.allow_loopback,
            "device_id": self.device_id,
            "device_token": self.device_token,
            "label": self.label,
            "os_kind": self.os_kind,
            "shared_folder": self.shared_folder,
            "permissions": self.permissions,
        })
    }

    fn from_json(raw: &str) -> Result<Self, String> {
        let v: Value =
            serde_json::from_str(raw).map_err(|e| format!("corrupt companion state: {e}"))?;
        let perms_val = v
            .get("permissions")
            .cloned()
            .ok_or_else(|| "corrupt companion state: missing permissions".to_string())?;
        let permissions: PcPermissions =
            serde_json::from_value(perms_val).map_err(|e| format!("invalid permissions: {e}"))?;
        Ok(Self {
            server_url: v["server_url"]
                .as_str()
                .ok_or("corrupt companion state: missing server_url")?
                .to_string(),
            allow_loopback: v["allow_loopback"].as_bool().unwrap_or(false),
            device_id: v["device_id"]
                .as_str()
                .ok_or("corrupt companion state: missing device_id")?
                .to_string(),
            device_token: v["device_token"]
                .as_str()
                .ok_or("corrupt companion state: missing device_token")?
                .to_string(),
            label: v["label"].as_str().unwrap_or("companion-pc").to_string(),
            os_kind: v["os_kind"].as_str().unwrap_or("other").to_string(),
            shared_folder: v
                .get("shared_folder")
                .and_then(Value::as_str)
                .map(str::to_string),
            permissions,
        })
    }
}

fn pc_link_dir(home: &BotHome) -> PathBuf {
    home.root.join("pc-link")
}

fn state_file_path(home: &BotHome) -> PathBuf {
    pc_link_dir(home).join("state.json")
}

fn permissions_file_path(home: &BotHome) -> PathBuf {
    pc_link_dir(home).join("permissions.json")
}

fn parted_hint_path(home: &BotHome) -> PathBuf {
    pc_link_dir(home).join("parted-hint.json")
}

#[derive(Debug, Clone)]
struct PartedHintFile {
    device_id: String,
    prev_token: String,
}

impl PartedHintFile {
    fn to_json(&self) -> Value {
        json!({
            "device_id": self.device_id,
            "prev_token": self.prev_token,
        })
    }
}

fn load_parted_hint(home: &BotHome) -> Option<PartedHintFile> {
    let raw = fs::read_to_string(parted_hint_path(home)).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    Some(PartedHintFile {
        device_id: v.get("device_id")?.as_str()?.to_string(),
        prev_token: v.get("prev_token")?.as_str()?.to_string(),
    })
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn current_os_kind() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

fn host_home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn emit_json(val: &Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(val).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn load_companion_state(home: &BotHome) -> Result<CompanionStateFile, String> {
    let p = state_file_path(home);
    let raw = fs::read_to_string(&p)
        .map_err(|_| "companion not paired (run `jbs link pair` first)".to_string())?;
    CompanionStateFile::from_json(&raw)
}

fn load_saved_permissions(home: &BotHome) -> Result<PcPermissions, String> {
    let p = permissions_file_path(home);
    if !p.exists() {
        return Ok(PcPermissions::safe_default());
    }
    let raw = fs::read_to_string(&p).map_err(|e| format!("read permissions: {e}"))?;
    PcPermissions::from_strict_json(&raw)
}

fn save_permissions(home: &BotHome, perms: &PcPermissions) -> Result<PathBuf, String> {
    let dir = pc_link_dir(home);
    fs::create_dir_all(&dir).map_err(|e| format!("create pc-link dir: {e}"))?;
    let p = permissions_file_path(home);
    let body = serde_json::to_string_pretty(perms).map_err(|e| e.to_string())?;
    write_private_file(&p, body.as_bytes()).map_err(|e| e.to_string())?;
    Ok(p)
}

/// Minimal HTTP/HTTPS POST client using pure `std::net::TcpStream` for loopback HTTP
/// and `curl` with config via stdin for HTTPS (never putting bearer tokens in argv).
fn post_companion_json(
    server_url: &str,
    allow_loopback: bool,
    path: &str,
    bearer_token: Option<&str>,
    body: &Value,
    timeout_secs: u64,
) -> Result<(u16, Value), String> {
    let validated = validate_companion_server_url(server_url, allow_loopback)?;
    let body_bytes = serde_json::to_vec(body).map_err(|e| e.to_string())?;

    if validated.scheme == "http" {
        let host_hdr = if validated.host.contains(':') {
            format!("[{}]:{}", validated.host, validated.port)
        } else {
            format!("{}:{}", validated.host, validated.port)
        };
        let connect_addr = if validated.host == "localhost" {
            format!("127.0.0.1:{}", validated.port)
        } else {
            host_hdr.clone()
        };
        let mut stream = TcpStream::connect(&connect_addr)
            .map_err(|e| format!("connect companion host {connect_addr}: {e}"))?;
        let to = Some(Duration::from_secs(timeout_secs.clamp(5, 60)));
        let _ = stream.set_read_timeout(to);
        let _ = stream.set_write_timeout(to);
        let mut req = format!(
            "POST {path} HTTP/1.1\r\nHost: {host_hdr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
            body_bytes.len()
        );
        if let Some(tok) = bearer_token {
            req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
        }
        req.push_str("\r\n");
        stream
            .write_all(req.as_bytes())
            .and_then(|_| stream.write_all(&body_bytes))
            .map_err(|e| format!("write request: {e}"))?;

        let mut resp = Vec::new();
        stream
            .read_to_end(&mut resp)
            .map_err(|e| format!("read response: {e}"))?;
        let resp_str = String::from_utf8_lossy(&resp);
        let (head, raw_body) = resp_str
            .split_once("\r\n\r\n")
            .ok_or_else(|| "malformed HTTP response from server".to_string())?;
        let status_line = head.lines().next().unwrap_or("");
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(500);
        let json_val: Value =
            serde_json::from_str(raw_body).unwrap_or_else(|_| json!({ "raw": raw_body.trim() }));
        return Ok((status, json_val));
    }

    // HTTPS via curl using a private temp file for the JSON body and stdin config
    // exclusively for Authorization so bearer tokens never appear in process args.
    let tmp_name = format!(
        "jeobts-link-req-{}.json",
        random_hex(6).map_err(|e| e.to_string())?
    );
    let tmp_path = env::temp_dir().join(tmp_name);
    write_private_file(&tmp_path, &body_bytes).map_err(|e| e.to_string())?;
    let _tmp_guard = TempFileGuard(tmp_path.clone());
    let data_arg = format!("@{}", tmp_path.display());

    let full_url = format!("{}{}", validated.normalized_url, path);
    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--proto",
            "=https",
            "--max-time",
            &timeout_secs.clamp(5, 60).to_string(),
            "-w",
            "\n%{http_code}",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            &data_arg,
            "-K",
            "-",
            &full_url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn curl for https companion call: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        if let Some(tok) = bearer_token {
            let escaped = tok.replace('\\', "\\\\").replace('"', "\\\"");
            let _ = writeln!(stdin, "header = \"Authorization: Bearer {escaped}\"");
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("wait curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "https companion request failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (raw_body, code_str) = text
        .rsplit_once('\n')
        .ok_or_else(|| "missing status line from curl".to_string())?;
    let status = code_str.trim().parse::<u16>().unwrap_or(500);
    let val: Value =
        serde_json::from_str(raw_body).unwrap_or_else(|_| json!({ "raw": raw_body.trim() }));
    Ok((status, val))
}

fn execute_local_job(state: &CompanionStateFile, home: &BotHome, job: &Value) -> (String, Value) {
    let action_kind = job
        .get("action_kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let req = job.get("request").cloned().unwrap_or_else(|| json!({}));

    match action_kind.as_str() {
        "status_ping" => (
            "done".to_string(),
            json!({
                "ok": true,
                "os_kind": current_os_kind(),
                "show_status": state.permissions.show_status
            }),
        ),
        "folder_list" | "folder_read" => {
            if !state.permissions.allows_folder_access() {
                return (
                    "failed".to_string(),
                    json!({ "error": "folder_sharing_disabled" }),
                );
            }
            let Some(ref root_str) = state.shared_folder else {
                return (
                    "failed".to_string(),
                    json!({ "error": "no_shared_folder_configured" }),
                );
            };
            let rel = req.get("path").and_then(Value::as_str).unwrap_or(".");
            let hh = host_home_dir();
            let resolved = match validate_path_within_shared_root(
                Path::new(root_str),
                Path::new(rel),
                hh.as_deref(),
                Some(&home.root),
            ) {
                Ok(p) => p,
                Err(e) => {
                    return (
                        "failed".to_string(),
                        json!({ "error": "folder_boundary_denied", "detail": e }),
                    );
                }
            };
            if action_kind == "folder_list" {
                let mut entries = Vec::new();
                if let Ok(rd) = fs::read_dir(&resolved) {
                    for ent in rd.flatten().take(100) {
                        if let Some(name) = ent.file_name().to_str() {
                            entries.push(name.to_string());
                        }
                    }
                }
                entries.sort();
                (
                    "done".to_string(),
                    json!({ "ok": true, "entries": entries }),
                )
            } else {
                let mut buf = Vec::new();
                let read_res = fs::File::open(&resolved)
                    .and_then(|f| f.take(MAX_READ_BYTES).read_to_end(&mut buf));
                match read_res {
                    Ok(_) => {
                        let raw = String::from_utf8_lossy(&buf);
                        let red = redact_secrets_and_pii(&raw);
                        (
                            "done".to_string(),
                            json!({
                                "ok": true,
                                "bytes": buf.len(),
                                "content": red.text
                            }),
                        )
                    }
                    Err(e) => (
                        "failed".to_string(),
                        json!({ "error": "read_failed", "detail": e.to_string() }),
                    ),
                }
            }
        }
        other => {
            let receipt = job
                .get("approval_receipt_sha256")
                .and_then(Value::as_str)
                .unwrap_or("");
            if state.permissions.requires_oob_receipt_for_action(other) && receipt.len() != 64 {
                return (
                    "failed".to_string(),
                    json!({ "error": "oob_approval_receipt_required" }),
                );
            }
            (
                "failed".to_string(),
                json!({ "error": "unsupported_companion_action", "action_kind": other }),
            )
        }
    }
}

type ParsedHttpReq = (String, String, String, BTreeMap<String, String>, Vec<u8>);

fn read_http_request(stream: &mut TcpStream) -> Result<ParsedHttpReq, String> {
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut req_line = String::new();
    let n = reader.read_line(&mut req_line).map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("empty_request".into());
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Err("malformed_request_line".into());
    }
    let method = parts[0].to_ascii_uppercase();
    let target = parts[1];
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = BTreeMap::new();
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_len = val.parse::<usize>().unwrap_or(usize::MAX);
            }
            headers.insert(key, val);
        }
    }
    if content_len > MAX_DIALOG_BODY_BYTES {
        return Err("body_too_large".into());
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    }
    Ok((method, path.to_string(), query.to_string(), headers, body))
}

fn write_http_resp(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    csp: &str,
    body: &[u8],
) {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\
         Content-Security-Policy: {csp}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn dialog_html(current: &PcPermissions, form_nonce: &str, script_nonce: &str) -> String {
    let b_off = if matches!(current.browser, jeo_bot_policy::BrowserPermission::Off) {
        " checked"
    } else {
        ""
    };
    let b_ro = if matches!(current.browser, jeo_bot_policy::BrowserPermission::ReadOnly) {
        " checked"
    } else {
        ""
    };
    let b_ask = if matches!(
        current.browser,
        jeo_bot_policy::BrowserPermission::AskBeforeAct
    ) {
        " checked"
    } else {
        ""
    };
    let ch_here = if matches!(
        current.approval_channel,
        jeo_bot_policy::ApprovalChannel::HereOnly
    ) {
        " checked"
    } else {
        ""
    };
    let ch_both = if matches!(
        current.approval_channel,
        jeo_bot_policy::ApprovalChannel::BothHereAndServer
    ) {
        " checked"
    } else {
        ""
    };
    let share_chk = if current.share_folder { " checked" } else { "" };
    let status_chk = if current.show_status { " checked" } else { "" };
    let auto_chk = if current.autostart { " checked" } else { "" };
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>JeoBts Companion Permissions</title>
<style>
body{{font-family:system-ui,-apple-system,sans-serif;max-width:460px;margin:2rem auto;padding:1rem;background:#111;color:#f3f3f3}}
fieldset{{border:1px solid #333;border-radius:10px;padding:12px;margin:12px 0}}
label{{display:block;margin:6px 0}}
button{{padding:10px 18px;border:0;border-radius:8px;background:#2f80ed;color:#fff;font-weight:600;cursor:pointer}}
</style>
</head>
<body>
<h1>JeoBts PC Permissions</h1>
<form id="perm-form" data-nonce="{form_nonce}">
<fieldset><legend>Browser access</legend>
<label><input type="radio" name="browser" value="off"{b_off}> Off</label>
<label><input type="radio" name="browser" value="read_only"{b_ro}> Read only</label>
<label><input type="radio" name="browser" value="ask_before_act"{b_ask}> Ask before act</label>
</fieldset>
<fieldset><legend>Local toggles</legend>
<label><input type="checkbox" id="share_folder"{share_chk}> Share approved folder</label>
<label><input type="checkbox" id="show_status"{status_chk}> Show status</label>
<label><input type="checkbox" id="autostart"{auto_chk}> Launch at login (KeepAlive off)</label>
</fieldset>
<fieldset><legend>Approval channel</legend>
<label><input type="radio" name="approval_channel" value="here_only"{ch_here}> Here only</label>
<label><input type="radio" name="approval_channel" value="both_here_and_server"{ch_both}> Both here and server</label>
</fieldset>
<button type="submit">Save permissions</button>
<p id="msg" role="status"></p>
</form>
<script nonce="{script_nonce}">
const form = document.getElementById('perm-form');
form.addEventListener('submit', async (ev) => {{
  ev.preventDefault();
  const browser = form.querySelector('input[name="browser"]:checked').value;
  const approval_channel = form.querySelector('input[name="approval_channel"]:checked').value;
  const payload = {{
    browser,
    share_folder: document.getElementById('share_folder').checked,
    show_status: document.getElementById('show_status').checked,
    approval_channel,
    autostart: document.getElementById('autostart').checked
  }};
  const res = await fetch('/submit', {{
    method: 'POST',
    headers: {{
      'Content-Type': 'application/json',
      'X-Jeo-Link-Nonce': form.getAttribute('data-nonce')
    }},
    body: JSON.stringify(payload)
  }});
  const data = await res.json();
  document.getElementById('msg').textContent = res.ok ? 'Saved.' : ('Rejected: ' + (data.error || res.status));
}});
</script>
</body>
</html>"#
    )
}

fn run_permissions_dialog(home: &BotHome, rest: &[String], as_json: bool) -> Result<(), String> {
    let port = flag_value(rest, "--port")
        .map(|s| s.parse::<u16>().map_err(|_| format!("invalid port '{s}'")))
        .transpose()?
        .unwrap_or(0);
    let timeout_secs = flag_value(rest, "--timeout-secs")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| format!("invalid timeout '{s}'"))
        })
        .transpose()?
        .unwrap_or(120)
        .clamp(5, 600);
    let print_url = has_flag(rest, "--print-url");
    let no_open = has_flag(rest, "--no-open");
    let keep_alive_after = has_flag(rest, "--keep-alive-after-submit");

    let current = load_saved_permissions(home).unwrap_or_else(|_| PcPermissions::safe_default());
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("bind loopback permission dialog: {e}"))?;
    let bound_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(false).map_err(|e| e.to_string())?;
    let nonce = random_hex(16).map_err(|e| e.to_string())?;
    let script_nonce = random_hex(12).map_err(|e| e.to_string())?;
    let url = format!("http://127.0.0.1:{bound_port}/?nonce={nonce}");
    let allowed_host_1 = format!("127.0.0.1:{bound_port}");
    let allowed_host_2 = format!("localhost:{bound_port}");
    let allowed_origin_1 = format!("http://127.0.0.1:{bound_port}");
    let allowed_origin_2 = format!("http://localhost:{bound_port}");
    let csp = format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'nonce-{script_nonce}'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'"
    );

    if print_url || no_open {
        println!("{url}");
        let _ = std::io::stdout().flush();
    }
    if !no_open {
        #[cfg(target_os = "macos")]
        let _ = Command::new("open").arg(&url).spawn();
        #[cfg(target_os = "linux")]
        let _ = Command::new("xdg-open").arg(&url).spawn();
        #[cfg(windows)]
        let _ = Command::new("cmd").args(["/C", "start", "", &url]).spawn();
    }

    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let mut nonce_consumed = false;
    let mut saved: Option<PcPermissions> = None;

    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                let Ok((method, path, query, headers, body)) = read_http_request(&mut stream)
                else {
                    continue;
                };
                let host = headers.get("host").map(String::as_str).unwrap_or("");
                if host != allowed_host_1 && host != allowed_host_2 {
                    write_http_resp(
                        &mut stream,
                        403,
                        "Forbidden",
                        "application/json",
                        &csp,
                        br#"{"error":"invalid_host"}"#,
                    );
                    continue;
                }
                if let Some(origin) = headers.get("origin") {
                    if origin != &allowed_origin_1 && origin != &allowed_origin_2 {
                        write_http_resp(
                            &mut stream,
                            403,
                            "Forbidden",
                            "application/json",
                            &csp,
                            br#"{"error":"invalid_origin"}"#,
                        );
                        continue;
                    }
                }
                if let Some(sfs) = headers.get("sec-fetch-site") {
                    let sfs_l = sfs.trim().to_ascii_lowercase();
                    if !matches!(sfs_l.as_str(), "same-origin" | "none") {
                        write_http_resp(
                            &mut stream,
                            403,
                            "Forbidden",
                            "application/json",
                            &csp,
                            br#"{"error":"cross_site_forbidden"}"#,
                        );
                        continue;
                    }
                }
                if method == "GET" && path == "/" {
                    let q_nonce = query
                        .split('&')
                        .find_map(|p| p.strip_prefix("nonce="))
                        .unwrap_or("");
                    if !constant_time_eq(q_nonce.as_bytes(), nonce.as_bytes()) || nonce_consumed {
                        write_http_resp(
                            &mut stream,
                            403,
                            "Forbidden",
                            "application/json",
                            &csp,
                            br#"{"error":"invalid_or_reused_nonce"}"#,
                        );
                        continue;
                    }
                    let html = dialog_html(&current, &nonce, &script_nonce);
                    write_http_resp(
                        &mut stream,
                        200,
                        "OK",
                        "text/html; charset=utf-8",
                        &csp,
                        html.as_bytes(),
                    );
                    continue;
                }
                if method == "POST" && path == "/submit" {
                    let h_nonce = headers
                        .get("x-jeo-link-nonce")
                        .map(String::as_str)
                        .unwrap_or("");
                    if nonce_consumed || !constant_time_eq(h_nonce.as_bytes(), nonce.as_bytes()) {
                        write_http_resp(
                            &mut stream,
                            403,
                            "Forbidden",
                            "application/json",
                            &csp,
                            br#"{"error":"invalid_or_reused_nonce"}"#,
                        );
                        continue;
                    }
                    let parsed = match PcPermissions::from_strict_json_bytes(&body) {
                        Ok(p) => p,
                        Err(e) => {
                            let msg = json!({ "error": "invalid_pc_permissions", "detail": e });
                            write_http_resp(
                                &mut stream,
                                400,
                                "Bad Request",
                                "application/json",
                                &csp,
                                msg.to_string().as_bytes(),
                            );
                            continue;
                        }
                    };
                    nonce_consumed = true;
                    let saved_path = save_permissions(home, &parsed)?;
                    let ok_body = json!({
                        "ok": true,
                        "permissions": parsed,
                        "path": saved_path.to_string_lossy()
                    });
                    write_http_resp(
                        &mut stream,
                        200,
                        "OK",
                        "application/json",
                        &csp,
                        ok_body.to_string().as_bytes(),
                    );
                    saved = Some(parsed);
                    if !keep_alive_after {
                        break;
                    }
                    continue;
                }
                write_http_resp(
                    &mut stream,
                    405,
                    "Method Not Allowed",
                    "application/json",
                    &csp,
                    br#"{"error":"method_not_allowed"}"#,
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("accept dialog connection: {e}")),
        }
    }

    if let Some(perms) = saved {
        if as_json {
            return emit_json(&json!({ "ok": true, "permissions": perms }));
        }
        println!("saved companion permissions");
        Ok(())
    } else {
        Err("permission dialog timed out without valid submission".into())
    }
}

fn generate_scheme_manifests(home: &BotHome, rest: &[String], as_json: bool) -> Result<(), String> {
    let out_dir = flag_value(rest, "--output-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| pc_link_dir(home).join("manifests"));
    let exec_path = flag_value(rest, "--exec-path").unwrap_or_else(|| "jbs".to_string());
    let dry_run = has_flag(rest, "--dry-run");
    if !dry_run {
        return Err(
            "refusing to mutate live host OS URL-scheme registrations without --dry-run (write manifests with --dry-run --output-dir <dir>)"
                .to_string(),
        );
    }

    fs::create_dir_all(&out_dir).map_err(|e| format!("create output dir: {e}"))?;

    // 1. macOS launchd plist (RunAtLoad: true, KeepAlive: false — zero crash loops).
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.jeobts.companion</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exec_path}</string>
    <string>link</string>
    <string>daemon</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
</dict>
</plist>
"#
    );
    let plist_path = out_dir.join("com.jeobts.companion.plist");
    fs::write(&plist_path, plist).map_err(|e| e.to_string())?;

    // 2. macOS JeoBtsCompanion.app URL scheme spec + stdin-pipe wrapper.
    let app_contents = out_dir.join("JeoBtsCompanion.app").join("Contents");
    let app_macos = app_contents.join("MacOS");
    fs::create_dir_all(&app_macos).map_err(|e| e.to_string())?;
    let info_plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key>
  <string>com.jeobts.companion</string>
  <key>CFBundleName</key>
  <string>JeoBtsCompanion</string>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key>
      <string>JeoBts Companion Pair</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>jeobts</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
"#;
    let info_path = app_contents.join("Info.plist");
    fs::write(&info_path, info_plist).map_err(|e| e.to_string())?;
    let handler_sh = format!(
        "#!/bin/sh\nset -eu\nprintf '%s' \"${{1:-}}\" | \"{exec_path}\" link pair --stdin-uri\n"
    );
    let handler_path = app_macos.join("jeobts-url-handler.sh");
    fs::write(&handler_path, handler_sh).map_err(|e| e.to_string())?;

    // 3. Windows HKCU\Software\Classes\jeobts registry spec.
    let win_exec = exec_path.replace('\\', "\\\\").replace('"', "\\\"");
    let win_reg = format!(
        "Windows Registry Editor Version 5.00\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\jeobts]\r\n\
         @=\"URL:JeoBts Companion\"\r\n\
         \"URL Protocol\"=\"\"\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\jeobts\\shell\\open\\command]\r\n\
         @=\"\\\"{win_exec}\\\" link pair --uri \\\"%1\\\"\"\r\n"
    );
    let reg_path = out_dir.join("jeobts-url-scheme.reg");
    fs::write(&reg_path, win_reg).map_err(|e| e.to_string())?;

    // 4. Windows logon scheduled task XML + DPAPI CurrentUser helper script.
    let win_task = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries></Settings>
  <Actions><Exec><Command>{exec_path}</Command><Arguments>link daemon</Arguments></Exec></Actions>
</Task>
"#
    );
    let task_path = out_dir.join("JeoBtsCompanion-LogonTask.xml");
    fs::write(&task_path, win_task).map_err(|e| e.to_string())?;

    let dpapi_ps1 = r#"param([Parameter(Mandatory=$true)][string]$Path, [Parameter(Mandatory=$true)][string]$Value)
Add-Type -AssemblyName System.Security
$bytes = [Text.Encoding]::UTF8.GetBytes($Value)
$enc = [Security.Cryptography.ProtectedData]::Protect($bytes, $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
[IO.File]::WriteAllBytes($Path, $enc)
"#;
    let dpapi_path = out_dir.join("dpapi-store-helper.ps1");
    fs::write(&dpapi_path, dpapi_ps1).map_err(|e| e.to_string())?;

    let files = json!({
        "dry_run": true,
        "output_dir": out_dir.to_string_lossy(),
        "macos_launchd_plist": plist_path.to_string_lossy(),
        "macos_app_info_plist": info_path.to_string_lossy(),
        "macos_stdin_handler": handler_path.to_string_lossy(),
        "windows_url_scheme_reg": reg_path.to_string_lossy(),
        "windows_logon_task_xml": task_path.to_string_lossy(),
        "windows_dpapi_helper_ps1": dpapi_path.to_string_lossy()
    });
    if as_json {
        return emit_json(&files);
    }
    println!("wrote dry-run companion manifests to {}", out_dir.display());
    Ok(())
}

pub(crate) fn run_link(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");

    match sub {
        "pair" => {
            let allow_loopback = has_flag(rest, "--allow-loopback");
            let stdin_uri = if has_flag(rest, "--stdin-uri") {
                let mut buf = String::new();
                std::io::stdin()
                    .read_to_string(&mut buf)
                    .map_err(|e| e.to_string())?;
                Some(buf.trim().to_string())
            } else {
                None
            };
            let (server_url, pair_code) = if let Some(uri) =
                flag_value(rest, "--uri").or(stdin_uri)
            {
                let parsed = parse_jeobts_link_uri(&uri, allow_loopback)?;
                (parsed.server.normalized_url, parsed.pair_code)
            } else {
                let srv = flag_value(rest, "--server")
                    .ok_or("usage: jbs link pair (--uri <jeobts://...> | --server <url> --code <code>)")?;
                let code = flag_value(rest, "--code")
                    .ok_or("usage: jbs link pair --server <url> --code <code>")?;
                let validated = validate_companion_server_url(&srv, allow_loopback)?;
                (validated.normalized_url, code)
            };
            let perms = if let Some(raw_p) = flag_value(rest, "--permissions") {
                PcPermissions::from_strict_json(&raw_p)?
            } else {
                load_saved_permissions(home)?
            };
            let shared_folder = if let Some(raw_dir) = flag_value(rest, "--shared-folder") {
                let hh = host_home_dir();
                let canon = validate_shared_folder_path(
                    Path::new(&raw_dir),
                    hh.as_deref(),
                    Some(&home.root),
                )?;
                Some(canon.to_string_lossy().to_string())
            } else {
                None
            };
            let shared_folder_hash = shared_folder
                .as_deref()
                .map(|s| sha256_hex(s.as_bytes()));
            let label = flag_value(rest, "--label").unwrap_or_else(|| "companion-pc".to_string());
            let prev_state = load_companion_state(home).ok();
            let parted_hint = if prev_state.is_none() {
                load_parted_hint(home)
            } else {
                None
            };
            let explicit_dev_id = flag_value(rest, "--device-id");
            let explicit_prev_tok = flag_value(rest, "--prev-token");
            let dev_id_opt = explicit_dev_id
                .as_deref()
                .or_else(|| prev_state.as_ref().map(|s| s.device_id.as_str()))
                .or_else(|| parted_hint.as_ref().map(|h| h.device_id.as_str()));
            let prev_tok_opt = explicit_prev_tok
                .as_deref()
                .or_else(|| prev_state.as_ref().map(|s| s.device_token.as_str()))
                .or_else(|| parted_hint.as_ref().map(|h| h.prev_token.as_str()));
            let req = json!({
                "code": pair_code,
                "label": label,
                "os_kind": current_os_kind(),
                "permissions": perms,
                "shared_folder_hash": shared_folder_hash,
                "device_id": dev_id_opt,
                "prev_token": prev_tok_opt
            });
            let (status, resp) =
                post_companion_json(&server_url, allow_loopback, "/api/pc-link/pair", None, &req, 15)?;
            if status != 200 {
                return Err(format!("pair rejected (HTTP {status}): {resp}"));
            }
            let device_id = resp["device_id"]
                .as_str()
                .ok_or("missing device_id in pair response")?
                .to_string();
            let device_token = resp["device_token"]
                .as_str()
                .ok_or("missing device_token in pair response")?
                .to_string();
            let saved = CompanionStateFile {
                server_url: server_url.clone(),
                allow_loopback,
                device_id: device_id.clone(),
                device_token,
                label: label.clone(),
                os_kind: current_os_kind().to_string(),
                shared_folder,
                permissions: perms,
            };
            let dir = pc_link_dir(home);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            write_private_file(
                &state_file_path(home),
                serde_json::to_string_pretty(&saved.to_json())
                    .map_err(|e| e.to_string())?
                    .as_bytes(),
            )
            .map_err(|e| e.to_string())?;
            let _ = fs::remove_file(parted_hint_path(home));
            let out = json!({
                "ok": true,
                "device_id": device_id,
                "server_url": server_url,
                "label": label,
                "reconnected_from_parted": resp["reconnected_from_parted"],
                "permissions": perms
            });
            if as_json {
                return emit_json(&out);
            }
            println!("paired companion {device_id} -> {server_url}");
            Ok(())
        }
        "status" => {
            let perms = load_saved_permissions(home).unwrap_or_else(|_| PcPermissions::safe_default());
            match load_companion_state(home) {
                Ok(st) => {
                    let fp = sha256_hex(st.device_token.as_bytes());
                    let out = json!({
                        "paired": true,
                        "device_id": st.device_id,
                        "server_url": st.server_url,
                        "label": st.label,
                        "os_kind": st.os_kind,
                        "shared_folder": st.shared_folder,
                        "permissions": st.permissions,
                        "token_fingerprint": &fp[..12]
                    });
                    if as_json {
                        return emit_json(&out);
                    }
                    println!("paired {} -> {}", st.device_id, st.server_url);
                    Ok(())
                }
                Err(_) => {
                    let out = json!({ "paired": false, "permissions": perms });
                    if as_json {
                        return emit_json(&out);
                    }
                    println!("not paired");
                    Ok(())
                }
            }
        }
        "permissions" => run_permissions_dialog(home, rest, as_json),
        "daemon" => {
            let state = load_companion_state(home)?;
            let once = has_flag(rest, "--once");
            let hold_secs = clamp_poll_hold_secs(
                flag_value(rest, "--hold-secs")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(if once { 0 } else { 20 }),
            );
            let (rs, rbody) = post_companion_json(
                &state.server_url,
                state.allow_loopback,
                "/api/pc-link/ready",
                Some(&state.device_token),
                &json!({}),
                15,
            )?;
            if rs != 200 {
                return Err(format!("ready rejected (HTTP {rs}): {rbody}"));
            }
            loop {
                let (ps, pbody) = post_companion_json(
                    &state.server_url,
                    state.allow_loopback,
                    "/api/pc-link/poll",
                    Some(&state.device_token),
                    &json!({ "hold_secs": hold_secs }),
                    hold_secs + 15,
                )?;
                if ps != 200 {
                    return Err(format!("poll rejected (HTTP {ps}): {pbody}"));
                }
                let mut result_summary = Value::Null;
                if let Some(job) = pbody.get("job").filter(|v| !v.is_null()) {
                    let job_id = job["job_id"].as_str().unwrap_or("");
                    let (final_state, res_val) = execute_local_job(&state, home, job);
                    let receipt = job.get("approval_receipt_sha256").and_then(Value::as_str);
                    let (cs, cbody) = post_companion_json(
                        &state.server_url,
                        state.allow_loopback,
                        "/api/pc-link/result",
                        Some(&state.device_token),
                        &json!({
                            "job_id": job_id,
                            "state": final_state,
                            "result": res_val,
                            "approval_receipt_sha256": receipt
                        }),
                        15,
                    )?;
                    result_summary = json!({ "job_id": job_id, "http_status": cs, "response": cbody });
                }
                if once {
                    if as_json {
                        return emit_json(&json!({ "ok": true, "ready": rbody, "result": result_summary }));
                    }
                    println!("daemon once finished");
                    return Ok(());
                }
            }
        }
        "leave" => {
            let state = load_companion_state(home)?;
            let (st, resp) = post_companion_json(
                &state.server_url,
                state.allow_loopback,
                "/api/pc-link/leave",
                Some(&state.device_token),
                &json!({}),
                15,
            )?;
            if st != 200 {
                return Err(format!("leave rejected (HTTP {st}): {resp}"));
            }
            let hint = PartedHintFile {
                device_id: state.device_id.clone(),
                prev_token: state.device_token.clone(),
            };
            let _ = fs::create_dir_all(pc_link_dir(home));
            let _ = write_private_file(
                &parted_hint_path(home),
                serde_json::to_string_pretty(&hint.to_json())
                    .map_err(|e| e.to_string())?
                    .as_bytes(),
            );
            let _ = fs::remove_file(state_file_path(home));
            if as_json {
                return emit_json(&json!({ "ok": true, "response": resp }));
            }
            println!("left companion pairing");
            Ok(())
        }
        "scheme-install" => generate_scheme_manifests(home, rest, as_json),
        other => Err(format!(
            "unknown `jbs link` subcommand '{other}' (expected pair|daemon|status|permissions|leave|scheme-install)"
        )),
    }
}
