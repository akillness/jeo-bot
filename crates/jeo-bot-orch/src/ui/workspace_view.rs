//! Read-only, owner-only workspace inspection endpoints for the web dashboard:
//! git info/diff/PR status and safe workspace file browsing/reading.

use super::hosting::Caller;
use super::reader::UiStream;
use super::{sanitize_and_redact_text, write_ui_json_scrub};
use jeo_bot_policy::validate_bot_slug;
use jeo_bot_store::BotHome;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) const ROUTE_INFO: &str = "/api/ui/workspace/info";
pub(super) const ROUTE_DIFF: &str = "/api/ui/workspace/diff";
pub(super) const ROUTE_PR: &str = "/api/ui/workspace/pr";
pub(super) const ROUTE_TREE: &str = "/api/ui/files/tree";
pub(super) const ROUTE_READ: &str = "/api/ui/files/read";
pub(super) const ROUTE_ORCA_SURFACES: &str = "/api/ui/orca/surfaces";

const MAX_OUTPUT_BYTES: usize = 256 * 1024;
const MAX_STDERR_BYTES: usize = 8 * 1024;
const MAX_TREE_ENTRIES: usize = 200;

const SENSITIVE_EXACT: &[&str] = &[
    ".env",
    "daemon.token",
    "credentials.json",
    ".git",
    ".jeobts",
    ".jeo-bot",
];

pub(super) fn is_route(path: &str) -> bool {
    matches!(
        path,
        ROUTE_INFO | ROUTE_DIFF | ROUTE_PR | ROUTE_TREE | ROUTE_READ | ROUTE_ORCA_SURFACES
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WsError {
    status: u16,
    reason: &'static str,
    code: &'static str,
    message: String,
}

impl WsError {
    fn new(status: u16, reason: &'static str, code: &'static str, msg: impl Into<String>) -> Self {
        Self {
            status,
            reason,
            code,
            message: msg.into(),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "ok": false,
            "error": self.code,
            "message": self.message,
        })
    }
}

pub(super) fn handle(
    home: &BotHome,
    stream: &UiStream,
    route: &str,
    query: &BTreeMap<String, String>,
    caller: &Caller,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let answer = |status: u16, reason: &str, body: &Value| {
        write_ui_json_scrub(stream, status, reason, body, &[], Some(server_token))
    };

    if !caller.is_owner() {
        let err = WsError::new(
            403,
            "Forbidden",
            "owner_session_required",
            "Workspace inspection is available only to the owner on the local computer.",
        );
        return answer(err.status, err.reason, &err.to_json());
    }

    let result = dispatch(home, route, query, server_token);
    match result {
        Ok(payload) => answer(200, "OK", &payload),
        Err(err) => answer(err.status, err.reason, &err.to_json()),
    }
}

fn dispatch(
    home: &BotHome,
    route: &str,
    query: &BTreeMap<String, String>,
    server_token: &str,
) -> Result<Value, WsError> {
    if route == ROUTE_ORCA_SURFACES {
        let surfaces = jeo_bot_ai::OrcaAccountBridge::default().probe_workspace_surfaces();
        return Ok(json!({
            "ok": true,
            "available": surfaces.available,
            "error": surfaces.error,
            "worktrees": surfaces.worktrees,
            "bots": surfaces.bots,
            "browser_tabs": surfaces.browser_tabs,
            "agent_sessions": surfaces.agent_sessions,
            "references": surfaces.references,
        }));
    }

    let bot_raw = query.get("bot").map(|s| s.trim()).unwrap_or("");
    let slug = resolve_bot_slug(bot_raw)?;
    let bot = home.load_bot(&slug).map_err(|_| {
        WsError::new(
            404,
            "Not Found",
            "bot_not_found",
            format!("bot '@{slug}' not found"),
        )
    })?;

    let root = resolve_workspace_root(&bot.workspace, bot.coding_workspace.as_deref())?;
    let active_token = (!server_token.is_empty()).then_some(server_token);

    match route {
        ROUTE_INFO => build_workspace_info(&slug, &root, active_token),
        ROUTE_DIFF => {
            let staged = matches!(
                query.get("staged").map(|s| s.trim()),
                Some("1" | "true" | "TRUE")
            );
            build_workspace_diff(&slug, &root, staged, active_token)
        }
        ROUTE_PR => build_workspace_pr(&root, active_token),
        ROUTE_TREE => {
            let rel = query.get("path").map(|s| s.as_str()).unwrap_or("");
            build_files_tree(&slug, &root, rel)
        }
        ROUTE_READ => {
            let rel = query.get("path").map(|s| s.as_str()).unwrap_or("");
            build_files_read(&slug, &root, rel, active_token)
        }
        _ => Err(WsError::new(404, "Not Found", "not_found", "unknown route")),
    }
}

fn resolve_bot_slug(raw: &str) -> Result<String, WsError> {
    if raw.is_empty() {
        return Err(WsError::new(
            400,
            "Bad Request",
            "missing_bot",
            "query parameter 'bot' is required",
        ));
    }
    validate_bot_slug(raw).map_err(|_| {
        WsError::new(
            400,
            "Bad Request",
            "invalid_bot",
            "query parameter 'bot' is not a valid bot slug",
        )
    })?;
    Ok(raw.to_string())
}

fn resolve_workspace_root(
    workspace: &str,
    coding_workspace: Option<&str>,
) -> Result<PathBuf, WsError> {
    let chosen = coding_workspace
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| workspace.trim());
    if chosen.is_empty() {
        return Err(WsError::new(
            404,
            "Not Found",
            "workspace_missing",
            "bot has no configured workspace",
        ));
    }
    let canonical = fs::canonicalize(chosen).map_err(|_| {
        WsError::new(
            404,
            "Not Found",
            "workspace_missing",
            "bot workspace directory does not exist",
        )
    })?;
    if !canonical.is_dir() {
        return Err(WsError::new(
            400,
            "Bad Request",
            "workspace_not_dir",
            "bot workspace path is not a directory",
        ));
    }
    Ok(canonical)
}

fn is_sensitive_segment(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SENSITIVE_EXACT.iter().any(|s| lower == *s) || lower.starts_with(".env.")
}

fn normalize_rel_display(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        if let Component::Normal(seg) = comp {
            parts.push(seg.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}

fn resolve_safe_path(root: &Path, raw_rel: &str) -> Result<(PathBuf, String), WsError> {
    if raw_rel.contains('\0') || raw_rel.contains('\\') || raw_rel.chars().any(|c| c.is_control()) {
        return Err(WsError::new(
            400,
            "Bad Request",
            "invalid_path",
            "path contains invalid characters",
        ));
    }
    let trimmed = raw_rel.trim();
    if trimmed.starts_with('/') {
        return Err(WsError::new(
            400,
            "Bad Request",
            "invalid_path",
            "absolute paths are not allowed",
        ));
    }

    let mut joined = root.to_path_buf();
    if !trimmed.is_empty() {
        for comp in Path::new(trimmed).components() {
            match comp {
                Component::CurDir => {}
                Component::Normal(seg) => {
                    let s = seg.to_string_lossy();
                    if is_sensitive_segment(&s) {
                        return Err(WsError::new(
                            403,
                            "Forbidden",
                            "sensitive_path",
                            "access to sensitive files or directories is blocked",
                        ));
                    }
                    joined.push(seg);
                }
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(WsError::new(
                        400,
                        "Bad Request",
                        "path_traversal",
                        "path traversal is not allowed",
                    ));
                }
            }
        }
    }

    let canonical = fs::canonicalize(&joined).map_err(|_| {
        WsError::new(
            404,
            "Not Found",
            "not_found",
            "requested path does not exist",
        )
    })?;

    if !canonical.starts_with(root) {
        return Err(WsError::new(
            403,
            "Forbidden",
            "symlink_escape",
            "path escapes the bot workspace root",
        ));
    }

    let rel_canonical = canonical.strip_prefix(root).map_err(|_| {
        WsError::new(
            403,
            "Forbidden",
            "symlink_escape",
            "path escapes the bot workspace root",
        )
    })?;

    for comp in rel_canonical.components() {
        if let Component::Normal(seg) = comp {
            let s = seg.to_string_lossy();
            if is_sensitive_segment(&s) {
                return Err(WsError::new(
                    403,
                    "Forbidden",
                    "sensitive_path",
                    "symlink resolves to a sensitive file or directory",
                ));
            }
        }
    }

    let rel_display = normalize_rel_display(rel_canonical);
    Ok((canonical, rel_display))
}

fn minimal_env() -> Vec<(String, String)> {
    let mut env = Vec::new();
    for key in [
        "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR",
    ] {
        if let Ok(val) = std::env::var(key) {
            if !val.is_empty() {
                env.push((key.to_string(), val));
            }
        }
    }
    env.push(("TERM".to_string(), "dumb".to_string()));
    env
}

struct CmdOutput {
    success: bool,
    stdout: String,
    stderr: String,
    truncated: bool,
}

fn read_capped<R: Read>(reader: Option<R>, max_bytes: usize) -> (Vec<u8>, bool) {
    let Some(mut r) = reader else {
        return (Vec::new(), false);
    };
    let mut buf = Vec::new();
    let limit = max_bytes.saturating_add(1) as u64;
    let _ = r.by_ref().take(limit).read_to_end(&mut buf);
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    (buf, truncated)
}

fn run_scrubbed_cmd(
    program: &str,
    args: &[&str],
    cwd: &Path,
    extra_env: &[(&str, &str)],
    max_stdout: usize,
) -> Result<CmdOutput, std::io::Error> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(minimal_env())
        .envs(extra_env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = cmd.spawn()?;
    let (out_bytes, truncated) = read_capped(child.stdout.take(), max_stdout);
    let (err_bytes, _) = read_capped(child.stderr.take(), MAX_STDERR_BYTES);
    let status = child.wait()?;

    Ok(CmdOutput {
        success: status.success(),
        stdout: String::from_utf8_lossy(&out_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&err_bytes).into_owned(),
        truncated,
    })
}

fn run_git(root: &Path, git_args: &[&str], max_stdout: usize) -> Result<CmdOutput, std::io::Error> {
    let mut args = vec!["-c", "core.pager=cat", "-c", "core.quotepath=false"];
    args.extend_from_slice(git_args);
    run_scrubbed_cmd(
        "git",
        &args,
        root,
        &[
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_PAGER", "cat"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
        ],
        max_stdout,
    )
}

fn is_git_repo(root: &Path) -> bool {
    run_git(root, &["rev-parse", "--is-inside-work-tree"], 64)
        .is_ok_and(|out| out.success && out.stdout.trim() == "true")
}

fn parse_worktrees(porcelain: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut path: Option<String> = None;
    let mut head: Option<String> = None;
    let mut branch: Option<String> = None;

    let flush = |out: &mut Vec<Value>,
                 path: &mut Option<String>,
                 head: &mut Option<String>,
                 branch: &mut Option<String>| {
        if let Some(p) = path.take() {
            out.push(json!({
                "path": p,
                "head": head.take().unwrap_or_default(),
                "branch": branch.take(),
            }));
        } else {
            head.take();
            branch.take();
        }
    };

    for line in porcelain.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut out, &mut path, &mut head, &mut branch);
        } else if let Some(rest) = trimmed.strip_prefix("worktree ") {
            path = Some(rest.to_string());
        } else if let Some(rest) = trimmed.strip_prefix("HEAD ") {
            head = Some(rest.to_string());
        } else if let Some(rest) = trimmed.strip_prefix("branch ") {
            let short = rest.strip_prefix("refs/heads/").unwrap_or(rest);
            branch = Some(short.to_string());
        } else if trimmed == "detached" {
            branch = None;
        }
    }
    flush(&mut out, &mut path, &mut head, &mut branch);
    out
}

fn build_workspace_info(
    slug: &str,
    root: &Path,
    active_token: Option<&str>,
) -> Result<Value, WsError> {
    let ws_display = root.to_string_lossy().into_owned();
    if !is_git_repo(root) {
        return Ok(json!({
            "ok": true,
            "bot": slug,
            "workspace": ws_display,
            "is_git": false,
            "branch": Value::Null,
            "dirty": false,
            "worktrees": [],
        }));
    }

    let branch = run_git(root, &["rev-parse", "--abbrev-ref", "HEAD"], 1024)
        .ok()
        .filter(|o| o.success)
        .map(|o| sanitize_and_redact_text(o.stdout.trim(), active_token))
        .filter(|s| !s.is_empty());

    let dirty = run_git(root, &["status", "--porcelain"], 4096)
        .ok()
        .is_some_and(|o| o.success && !o.stdout.trim().is_empty());

    let worktrees = run_git(root, &["worktree", "list", "--porcelain"], 64 * 1024)
        .ok()
        .filter(|o| o.success)
        .map(|o| parse_worktrees(&o.stdout))
        .unwrap_or_default();

    Ok(json!({
        "ok": true,
        "bot": slug,
        "workspace": ws_display,
        "is_git": true,
        "branch": branch,
        "dirty": dirty,
        "worktrees": worktrees,
    }))
}

fn build_workspace_diff(
    slug: &str,
    root: &Path,
    staged: bool,
    active_token: Option<&str>,
) -> Result<Value, WsError> {
    if !is_git_repo(root) {
        return Ok(json!({
            "ok": true,
            "bot": slug,
            "staged": staged,
            "status": "",
            "stat": "",
            "diff": "",
            "truncated": false,
        }));
    }

    let status_raw = run_git(root, &["status", "--short"], 32 * 1024)
        .ok()
        .filter(|o| o.success)
        .map(|o| o.stdout)
        .unwrap_or_default();

    let mut stat_args = vec!["diff", "--no-color", "--no-ext-diff"];
    let mut diff_args = vec!["diff", "--no-color", "--no-ext-diff"];
    if staged {
        stat_args.push("--cached");
        diff_args.push("--cached");
    }
    stat_args.push("--stat");

    let stat_raw = run_git(root, &stat_args, 32 * 1024)
        .ok()
        .filter(|o| o.success)
        .map(|o| o.stdout)
        .unwrap_or_default();

    let (diff_raw, truncated) = match run_git(root, &diff_args, MAX_OUTPUT_BYTES) {
        Ok(out) if out.success => (out.stdout, out.truncated),
        _ => (String::new(), false),
    };

    Ok(json!({
        "ok": true,
        "bot": slug,
        "staged": staged,
        "status": sanitize_and_redact_text(&status_raw, active_token),
        "stat": sanitize_and_redact_text(&stat_raw, active_token),
        "diff": sanitize_and_redact_text(&diff_raw, active_token),
        "truncated": truncated,
    }))
}

fn build_workspace_pr(root: &Path, active_token: Option<&str>) -> Result<Value, WsError> {
    if !is_git_repo(root) {
        return Ok(json!({
            "ok": true,
            "available": false,
            "pr": Value::Null,
            "message": "not a git repository",
        }));
    }

    let output = run_scrubbed_cmd(
        "gh",
        &[
            "pr",
            "view",
            "--json",
            "number,title,state,url,headRefName,baseRefName,statusCheckRollup",
        ],
        root,
        &[
            ("GH_PROMPT_DISABLED", "1"),
            ("GH_NO_UPDATE_NOTIFIER", "1"),
            ("NO_COLOR", "1"),
            ("PAGER", "cat"),
        ],
        MAX_OUTPUT_BYTES,
    );

    let out = match output {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({
                "ok": true,
                "available": false,
                "pr": Value::Null,
                "message": "gh CLI is not installed",
            }));
        }
        Err(_) => {
            return Ok(json!({
                "ok": true,
                "available": false,
                "pr": Value::Null,
                "message": "failed to run gh CLI",
            }));
        }
    };

    if !out.success {
        let msg = if out.stderr.trim().is_empty() {
            "no pull request available for current branch".to_string()
        } else {
            sanitize_and_redact_text(out.stderr.trim(), active_token)
        };
        return Ok(json!({
            "ok": true,
            "available": false,
            "pr": Value::Null,
            "message": msg,
        }));
    }

    match serde_json::from_str::<Value>(&out.stdout) {
        Ok(pr) if pr.is_object() => Ok(json!({
            "ok": true,
            "available": true,
            "pr": pr,
            "message": Value::Null,
        })),
        _ => Ok(json!({
            "ok": true,
            "available": false,
            "pr": Value::Null,
            "message": "unexpected output from gh CLI",
        })),
    }
}

fn build_files_tree(slug: &str, root: &Path, raw_rel: &str) -> Result<Value, WsError> {
    let (dir, rel_display) = resolve_safe_path(root, raw_rel)?;
    if !dir.is_dir() {
        return Err(WsError::new(
            400,
            "Bad Request",
            "not_a_directory",
            "requested path is not a directory",
        ));
    }

    let read_dir = fs::read_dir(&dir).map_err(|_| {
        WsError::new(
            500,
            "Internal Server Error",
            "read_dir_failed",
            "failed to read directory",
        )
    })?;

    let mut entries: Vec<(bool, String, String, u64)> = Vec::new();
    for item in read_dir.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if is_sensitive_segment(&name) {
            continue;
        }
        let child_path = item.path();
        let Ok(canonical) = fs::canonicalize(&child_path) else {
            continue;
        };
        if !canonical.starts_with(root) {
            continue;
        }
        let Ok(rel_c) = canonical.strip_prefix(root) else {
            continue;
        };
        if rel_c.components().any(|c| match c {
            Component::Normal(seg) => is_sensitive_segment(&seg.to_string_lossy()),
            _ => false,
        }) {
            continue;
        }
        let Ok(meta) = fs::metadata(&canonical) else {
            continue;
        };
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        let entry_rel = if rel_display.is_empty() {
            name.clone()
        } else {
            format!("{rel_display}/{name}")
        };
        entries.push((is_dir, name, entry_rel, size));
    }

    entries.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()))
            .then_with(|| a.1.cmp(&b.1))
    });
    entries.truncate(MAX_TREE_ENTRIES);

    let json_entries: Vec<Value> = entries
        .into_iter()
        .map(|(is_dir, name, path, size)| {
            json!({
                "name": name,
                "path": path,
                "is_dir": is_dir,
                "size": size,
            })
        })
        .collect();

    Ok(json!({
        "ok": true,
        "bot": slug,
        "path": rel_display,
        "entries": json_entries,
    }))
}

fn build_files_read(
    slug: &str,
    root: &Path,
    raw_rel: &str,
    active_token: Option<&str>,
) -> Result<Value, WsError> {
    if raw_rel.trim().is_empty() {
        return Err(WsError::new(
            400,
            "Bad Request",
            "missing_path",
            "query parameter 'path' is required",
        ));
    }
    let (file_path, rel_display) = resolve_safe_path(root, raw_rel)?;
    let meta = fs::metadata(&file_path).map_err(|_| {
        WsError::new(
            404,
            "Not Found",
            "not_found",
            "requested file does not exist",
        )
    })?;
    if !meta.is_file() {
        return Err(WsError::new(
            400,
            "Bad Request",
            "not_a_file",
            "requested path is not a regular file",
        ));
    }

    let file = File::open(&file_path).map_err(|_| {
        WsError::new(
            500,
            "Internal Server Error",
            "read_failed",
            "failed to open file",
        )
    })?;
    let (bytes, read_truncated) = read_capped(Some(file), MAX_OUTPUT_BYTES);
    let sample_len = bytes.len().min(8192);
    if bytes[..sample_len].contains(&0) {
        return Err(WsError::new(
            415,
            "Unsupported Media Type",
            "binary_file",
            "binary files cannot be previewed as text",
        ));
    }

    let total_size = meta.len();
    let truncated = read_truncated || total_size > MAX_OUTPUT_BYTES as u64;
    let raw_text = String::from_utf8_lossy(&bytes);
    let content = sanitize_and_redact_text(&raw_text, active_token);

    Ok(json!({
        "ok": true,
        "bot": slug,
        "path": rel_display,
        "content": content,
        "size": total_size,
        "truncated": truncated,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "jeo_ws_view_{label}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap()
    }

    fn init_git_repo(dir: &Path) {
        let out = run_git(dir, &["init"], 4096).unwrap();
        assert!(out.success, "git init failed: {}", out.stderr);
        let _ = run_git(dir, &["config", "user.email", "test@example.com"], 4096).unwrap();
        let _ = run_git(dir, &["config", "user.name", "Test User"], 4096).unwrap();
        let _ = run_git(dir, &["checkout", "-b", "main"], 4096).unwrap();
    }

    #[test]
    fn rejects_path_traversal_and_absolute_paths() {
        let root = make_temp_dir("traversal");
        let _ = fs::write(root.join("ok.txt"), "hello");

        assert!(resolve_safe_path(&root, "../etc/passwd").is_err());
        assert!(resolve_safe_path(&root, "sub/../../etc/passwd").is_err());
        assert!(resolve_safe_path(&root, "/etc/passwd").is_err());
        assert!(resolve_safe_path(&root, "foo\\bar").is_err());
        assert!(resolve_safe_path(&root, "ok.txt\0.jpg").is_err());

        let (resolved, rel) = resolve_safe_path(&root, "./ok.txt").unwrap();
        assert_eq!(resolved, root.join("ok.txt"));
        assert_eq!(rel, "ok.txt");

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_and_symlink_to_sensitive_file() {
        use std::os::unix::fs::symlink;

        let root = make_temp_dir("symlink_root");
        let outside = make_temp_dir("symlink_outside");
        let outside_file = outside.join("secret.txt");
        fs::write(&outside_file, "outside-secret").unwrap();
        fs::write(root.join(".env"), "API_KEY=123").unwrap();

        symlink(&outside_file, root.join("escape_link.txt")).unwrap();
        symlink(root.join(".env"), root.join("innocent_name.txt")).unwrap();

        let err = resolve_safe_path(&root, "escape_link.txt").unwrap_err();
        assert_eq!(err.code, "symlink_escape");

        let err2 = resolve_safe_path(&root, "innocent_name.txt").unwrap_err();
        assert_eq!(err2.code, "sensitive_path");

        let tree = build_files_tree("demo", &root, "").unwrap();
        let entries = tree["entries"].as_array().unwrap();
        assert!(
            entries.is_empty(),
            "expected sensitive/escaping links hidden, got {entries:?}"
        );

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn blocks_sensitive_files_and_dirs() {
        let root = make_temp_dir("sensitive");
        for name in [
            ".env",
            ".env.local",
            ".env.production",
            "daemon.token",
            "credentials.json",
        ] {
            fs::write(root.join(name), "secret").unwrap();
            let err = build_files_read("demo", &root, name, None).unwrap_err();
            assert_eq!(err.code, "sensitive_path", "expected {name} blocked");
        }
        for dir in [".git", ".jeobts", ".jeo-bot"] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("config"), "secret").unwrap();
            let err = resolve_safe_path(&root, &format!("{dir}/config")).unwrap_err();
            assert_eq!(err.code, "sensitive_path", "expected {dir} blocked");
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn redacts_secrets_in_file_read() {
        let root = make_temp_dir("redact_read");
        let fake_key = [
            "sk",
            "-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ]
        .concat();
        let body = format!("hello world\nANTHROPIC_API_KEY={fake_key}\ndone\n");
        fs::write(root.join("notes.txt"), body).unwrap();

        let res = build_files_read("demo", &root, "notes.txt", None).unwrap();
        assert_eq!(res["ok"], true);
        let content = res["content"].as_str().unwrap();
        assert!(content.contains("hello world"));
        assert!(
            !content.contains(&fake_key),
            "secret leaked in read: {content}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn git_info_diff_and_secret_redaction_on_temp_repo() {
        let root = make_temp_dir("git_repo");
        init_git_repo(&root);

        let fake_gh = ["ghp", "_1234567890abcdefghijklmnopqrstuvwxyz1234"].concat();
        fs::write(root.join("app.txt"), "line1\n").unwrap();
        assert!(run_git(&root, &["add", "app.txt"], 4096).unwrap().success);
        assert!(
            run_git(&root, &["commit", "-m", "init"], 4096)
                .unwrap()
                .success
        );

        let info_clean = build_workspace_info("demo", &root, None).unwrap();
        assert_eq!(info_clean["ok"], true);
        assert_eq!(info_clean["is_git"], true);
        assert_eq!(info_clean["branch"], "main");
        assert_eq!(info_clean["dirty"], false);
        assert!(!info_clean["worktrees"].as_array().unwrap().is_empty());

        fs::write(root.join("app.txt"), format!("line1\ntoken={fake_gh}\n")).unwrap();

        let info_dirty = build_workspace_info("demo", &root, None).unwrap();
        assert_eq!(info_dirty["dirty"], true);

        let diff_unstaged = build_workspace_diff("demo", &root, false, None).unwrap();
        assert_eq!(diff_unstaged["ok"], true);
        assert_eq!(diff_unstaged["staged"], false);
        let diff_text = diff_unstaged["diff"].as_str().unwrap();
        assert!(diff_text.contains("app.txt"));
        assert!(
            !diff_text.contains(&fake_gh),
            "secret leaked in diff: {diff_text}"
        );

        assert!(run_git(&root, &["add", "app.txt"], 4096).unwrap().success);
        let diff_staged = build_workspace_diff("demo", &root, true, None).unwrap();
        assert_eq!(diff_staged["staged"], true);
        let staged_text = diff_staged["diff"].as_str().unwrap();
        assert!(staged_text.contains("app.txt"));
        assert!(
            !staged_text.contains(&fake_gh),
            "secret leaked in staged diff: {staged_text}"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
