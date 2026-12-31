//! Managed git worktree runtime with fail-closed `jeo.yaml` / `orca.yaml` repo hooks,
//! strict `--` option terminators, scrubbed child env, and live-worker removal guard.

use jeo_bot_policy::{
    build_minimal_subprocess_env, load_repo_hook_config, parse_duration_expr, redact_secrets,
    should_run_repo_hook, validate_bot_slug, validate_git_ref_name, validate_managed_worktree_path,
    validate_worktree_name, WORKTREE_DIFF_MAX_BYTES,
};
use jeo_bot_store::{now_iso, random_hex, BotHome, NewActivityEvent};
use jeo_bot_types::{
    ManagedWorktree, WorktreeCreateResult, WorktreeDiffResult, WorktreeHookExecResult,
    WorktreeListEntry, WorktreePlacement, WorktreePruneReport, WorktreePsEntry,
    WorktreeRemoveResult, WorktreeSetupMode,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader, Read};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static GIT_SNAP_SEQ: AtomicU64 = AtomicU64::new(1);
const GIT_SNAP_MAX_CONFIG_BYTES: u64 = 16 * 1024 * 1024;
const GIT_SNAP_MAX_INDEX_BYTES: u64 = 64 * 1024 * 1024;
const GIT_SNAP_MAX_HEAD_BYTES: u64 = 8 * 1024;

const HOOK_MAX_CAPTURE_BYTES: usize = 64 * 1024;
const HOOK_READER_TIMEOUT_GRACE: Duration = Duration::from_millis(150);

/// N3: bounded pipe reader backed by a shared buffer + condvar so a `setsid` descendant
/// holding stdout/stderr open never stalls `run_repo_hook_command` on an unbounded `join()`.
struct BoundedPipeReader {
    buf: Arc<Mutex<Vec<u8>>>,
    done: Arc<(Mutex<bool>, Condvar)>,
}

impl BoundedPipeReader {
    fn spawn<R: Read + Send + 'static>(mut reader: R) -> Self {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let buf_c = Arc::clone(&buf);
        let done_c = Arc::clone(&done);
        let _ = thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = buf_c.lock() {
                            if guard.len() < HOOK_MAX_CAPTURE_BYTES {
                                let take = n.min(HOOK_MAX_CAPTURE_BYTES - guard.len());
                                guard.extend_from_slice(&chunk[..take]);
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            let (lock, cvar) = &*done_c;
            if let Ok(mut finished) = lock.lock() {
                *finished = true;
                cvar.notify_all();
            }
        });
        Self { buf, done }
    }

    fn is_finished(&self) -> bool {
        self.done.0.lock().is_ok_and(|g| *g)
    }

    fn wait_until(&self, deadline: Instant) -> bool {
        let (lock, cvar) = &*self.done;
        let Ok(mut finished) = lock.lock() else {
            return false;
        };
        while !*finished {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let wait_dur = deadline.saturating_duration_since(now);
            let Ok((next, timeout_res)) = cvar.wait_timeout(finished, wait_dur) else {
                return false;
            };
            finished = next;
            if timeout_res.timed_out() && !*finished {
                return false;
            }
        }
        true
    }

    fn snapshot(&self) -> Vec<u8> {
        self.buf.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
pub struct WorktreeCreateRequest {
    pub name: String,
    pub repo_dir: PathBuf,
    pub managed_root: Option<PathBuf>,
    pub branch: Option<String>,
    pub base_branch: Option<String>,
    pub placement: WorktreePlacement,
    pub parent_worktree_id: Option<String>,
    pub bot_slug: Option<String>,
    pub setup_mode: WorktreeSetupMode,
}

fn scrubbed_git_env() -> BTreeMap<String, String> {
    let base: BTreeMap<String, String> = std::env::vars().collect();
    let mut env = build_minimal_subprocess_env(&base);
    env.insert("LC_ALL".to_string(), "C".to_string());
    env
}

fn git_cmd(repo: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    #[cfg(test)]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    Command::new("git")
        .env_clear()
        .envs(scrubbed_git_env())
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run git: {e}"))
}

fn resolve_repo_root(repo_dir: &Path) -> Result<PathBuf, String> {
    #[cfg(test)]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let out = Command::new("git")
        .env_clear()
        .envs(scrubbed_git_env())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.sshCommand=false",
            "-c",
            "core.pager=cat",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.allow=never",
            "-C",
        ])
        .arg(repo_dir)
        .args(["rev-parse", "--show-toplevel"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "not a git repository '{}': {}",
            repo_dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    fs::canonicalize(&raw).map_err(|e| format!("cannot canonicalize repo root '{raw}': {e}"))
}

const MAX_SUBMODULE_DEPTH: u8 = 4;
const MAX_GITMODULES_BYTES: u64 = 1_048_576;

fn validate_submodule_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\0')
        || rel.contains('\r')
        || rel.contains('\n')
        || rel.contains('\\')
    {
        return Err(format!("invalid submodule path '{rel}'"));
    }
    for comp in Path::new(rel).components() {
        match comp {
            std::path::Component::Normal(_) => {}
            _ => return Err(format!("disallowed submodule path component in '{rel}'")),
        }
    }
    Ok(())
}

/// R3-H1: Lists gitlink (`160000`) and `.gitmodules` paths safely using `SanitizedGitDir`
/// (zero filter/hook/submodule config execution).
fn find_gitlink_entries(wt_path: &Path) -> Result<Vec<(String, Option<String>)>, String> {
    let mut map: BTreeMap<String, Option<String>> = BTreeMap::new();
    let (ls_out, _, _) = safe_git_readonly_cmd(wt_path, false, &["ls-files", "--stage", "-z"])?;
    if !ls_out.status.success() {
        return Err(format!(
            "git ls-files --stage failed: {}",
            String::from_utf8_lossy(&ls_out.stderr).trim()
        ));
    }
    for rec in ls_out.stdout.split(|&b| b == 0) {
        if rec.is_empty() {
            continue;
        }
        let Some(tab_pos) = rec.iter().position(|&b| b == b'\t') else {
            continue;
        };
        let meta = String::from_utf8_lossy(&rec[..tab_pos]);
        let mut parts = meta.split_ascii_whitespace();
        let mode = parts.next().unwrap_or("");
        let oid = parts.next().unwrap_or("");
        if mode != "160000" {
            continue;
        }
        let rel = std::str::from_utf8(&rec[tab_pos + 1..])
            .map_err(|_| "non-UTF-8 submodule path in index".to_string())?;
        validate_submodule_rel_path(rel)?;
        let oid_opt = if !oid.is_empty() && oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(oid.to_ascii_lowercase())
        } else {
            None
        };
        map.entry(rel.to_string()).or_insert(oid_opt);
    }

    let gm_path = wt_path.join(".gitmodules");
    if let Ok(meta) = fs::symlink_metadata(&gm_path) {
        if meta.file_type().is_symlink() {
            return Err("refusing symlinked .gitmodules".into());
        }
        if meta.is_file() {
            if meta.len() > MAX_GITMODULES_BYTES {
                return Err("refusing oversized .gitmodules".into());
            }
            let f =
                fs::File::open(&gm_path).map_err(|e| format!("failed to open .gitmodules: {e}"))?;
            let mut raw = String::new();
            f.take(MAX_GITMODULES_BYTES.saturating_add(1))
                .read_to_string(&mut raw)
                .map_err(|e| format!("failed to read .gitmodules: {e}"))?;
            if raw.len() as u64 > MAX_GITMODULES_BYTES {
                return Err("refusing oversized .gitmodules".into());
            }
            for line in raw.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with(';') || t.starts_with('[') {
                    continue;
                }
                if let Some((k, v)) = t.split_once('=') {
                    if k.trim().eq_ignore_ascii_case("path") {
                        let clean = strip_git_cfg_inline_comment(v).trim_matches('"').trim();
                        if !clean.is_empty() {
                            validate_submodule_rel_path(clean)?;
                            map.entry(clean.to_string()).or_insert(None);
                        }
                    }
                }
            }
        }
    }
    Ok(map.into_iter().collect())
}

/// R3-H1: Returns direct initialized submodules (gitlink dirs with a `.git` entry or non-empty files).
fn find_initialized_submodules(
    wt_path: &Path,
    depth: u8,
) -> Result<Vec<(PathBuf, Option<String>)>, String> {
    if depth > MAX_SUBMODULE_DEPTH {
        return Ok(Vec::new());
    }
    let canon_wt = fs::canonicalize(wt_path)
        .map_err(|e| format!("cannot canonicalize '{}': {e}", wt_path.display()))?;
    let mut out = Vec::new();
    for (rel, expected_oid) in find_gitlink_entries(&canon_wt)? {
        let mut cur = canon_wt.clone();
        let mut missing = false;
        for comp in Path::new(&rel).components() {
            cur.push(comp);
            match fs::symlink_metadata(&cur) {
                Ok(m) if m.file_type().is_symlink() => {
                    return Err(format!("refusing symlinked submodule path '{rel}'"));
                }
                Ok(_) => {}
                Err(_) => {
                    missing = true;
                    break;
                }
            }
        }
        if missing || !cur.is_dir() {
            continue;
        }
        let sub_dot_git = cur.join(".git");
        let dot_git_present = match fs::symlink_metadata(&sub_dot_git) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(format!("refusing symlinked submodule .git in '{rel}'"));
            }
            Ok(_) => true,
            Err(_) => false,
        };
        let non_empty = if dot_git_present {
            true
        } else {
            fs::read_dir(&cur)
                .map_err(|e| format!("failed to inspect submodule dir '{rel}': {e}"))?
                .next()
                .is_some()
        };
        if non_empty {
            out.push((cur, expected_oid));
        }
    }
    Ok(out)
}

fn is_worktree_dirty_depth(wt_path: &Path, depth: u8) -> bool {
    if !wt_path.is_dir() {
        return false;
    }
    // R2-H1 + R3-H1: Inspect status via private sanitized GIT_DIR snapshot; fail closed.
    let self_dirty = match safe_git_readonly_cmd(
        wt_path,
        false,
        &["status", "--porcelain", "--ignore-submodules=all", "--"],
    ) {
        Ok((o, _, _)) => !o.status.success() || !o.stdout.is_empty(),
        Err(_) => true,
    };
    if self_dirty {
        return true;
    }
    let subs = match find_initialized_submodules(wt_path, depth) {
        Ok(s) => s,
        Err(_) => return true,
    };
    for (sub_dir, expected_oid) in subs {
        if sub_dir.join(".git").exists() {
            if is_worktree_dirty_depth(&sub_dir, depth.saturating_add(1)) {
                return true;
            }
            if let Some(oid) = expected_oid {
                let head_ok = safe_git_readonly_cmd(&sub_dir, false, &["rev-parse", "HEAD"])
                    .is_ok_and(|(o, _, _)| {
                        o.status.success()
                            && String::from_utf8_lossy(&o.stdout)
                                .trim()
                                .eq_ignore_ascii_case(&oid)
                    });
                if !head_ok {
                    return true;
                }
            }
        } else {
            return true;
        }
    }
    false
}

fn is_worktree_dirty(wt_path: &Path) -> bool {
    is_worktree_dirty_depth(wt_path, 0)
}

struct PorcelainWorktree {
    path: String,
    head: Option<String>,
    branch: Option<String>,
    bare: bool,
    detached: bool,
}

fn parse_worktree_porcelain(text: &str) -> Vec<PorcelainWorktree> {
    let mut out = Vec::new();
    let mut path: Option<String> = None;
    let mut head: Option<String> = None;
    let mut branch: Option<String> = None;
    let mut bare = false;
    let mut detached = false;

    for line in text.lines() {
        if line.trim().is_empty() {
            if let Some(p) = path.take() {
                out.push(PorcelainWorktree {
                    path: p,
                    head: head.take(),
                    branch: branch.take(),
                    bare,
                    detached,
                });
                bare = false;
                detached = false;
            }
            continue;
        }
        if let Some(v) = line.strip_prefix("worktree ") {
            path = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("HEAD ") {
            head = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("branch ") {
            let b = v.trim();
            branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
        } else if line == "bare" {
            bare = true;
        } else if line == "detached" {
            detached = true;
        }
    }
    if let Some(p) = path.take() {
        out.push(PorcelainWorktree {
            path: p,
            head,
            branch,
            bare,
            detached,
        });
    }
    out
}

fn run_repo_hook_command(
    home: &BotHome,
    repo_root: &Path,
    cwd: &Path,
    command: &str,
    bot_slug: Option<&str>,
    space_slug: Option<&str>,
    timeout_secs: u64,
) -> WorktreeHookExecResult {
    // H-1 + M-1: Refuse symlinked worktree hook cwd (leaf or parent) before canonicalizing/executing.
    let _ = match jeo_bot_policy::validate_non_symlink_workspace_dir(cwd) {
        Ok(p) => p,
        Err(e) => {
            return WorktreeHookExecResult {
                executed: false,
                skipped_reason: Some("workspace_symlink_refused".to_string()),
                command: Some(command.to_string()),
                exit_code: None,
                stdout: String::new(),
                stderr: e.to_string(),
                timed_out: false,
            };
        }
    };
    let env = scrubbed_git_env();
    // H3 + H4 + H5 + M-5 + M6 + M7 + M8 + L7: Unified shared sandbox helper with inline `-p`,
    // unique per-run temp dir, resolved `home.root`, and owning space resolution.
    let space_sb = match jeo_bot_store::resolve_sandbox_mode_for_workspace(
        &home.root,
        &[repo_root, cwd],
        bot_slug,
        space_slug,
    ) {
        Ok(m) => m,
        Err(e) => {
            return WorktreeHookExecResult {
                executed: false,
                skipped_reason: Some(format!("sandbox_config_error:{e}")),
                command: Some(command.to_string()),
                exit_code: None,
                stdout: String::new(),
                stderr: e.to_string(),
                timed_out: false,
            };
        }
    };
    let (sb_mode, sb_egress) = match jeo_bot_store::resolve_effective_sandbox_config(space_sb) {
        Ok(cfg) => cfg,
        Err(e) => {
            return WorktreeHookExecResult {
                executed: false,
                skipped_reason: Some(format!("sandbox_config_error:{e}")),
                command: Some(command.to_string()),
                exit_code: None,
                stdout: String::new(),
                stderr: e.to_string(),
                timed_out: false,
            };
        }
    };
    let hook_args = vec!["-c".to_string(), command.to_string()];
    let prepared = match jeo_bot_store::prepare_sandboxed_command(
        sb_mode,
        sb_egress,
        cwd,
        &home.root,
        &[],
        &[],
        "/bin/sh",
        &hook_args,
        &env,
    ) {
        Ok(p) => p,
        Err(e) => {
            return WorktreeHookExecResult {
                executed: false,
                skipped_reason: Some(format!("sandbox_error:{e}")),
                command: Some(command.to_string()),
                exit_code: None,
                stdout: String::new(),
                stderr: e.to_string(),
                timed_out: false,
            };
        }
    };
    let _sb_temp_guard = prepared.temp_dir_guard;
    let mut cmd = Command::new(&prepared.program);
    cmd.args(&prepared.args)
        .current_dir(cwd)
        .env_clear()
        .envs(&prepared.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = {
        #[cfg(test)]
        let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return WorktreeHookExecResult {
                    executed: false,
                    skipped_reason: Some(format!("spawn_error:{e}")),
                    command: Some(command.to_string()),
                    exit_code: None,
                    stdout: String::new(),
                    stderr: e.to_string(),
                    timed_out: false,
                };
            }
        }
    };
    let pgid = child.id();
    let out_reader = child.stdout.take().map(BoundedPipeReader::spawn);
    let err_reader = child.stderr.take().map(BoundedPipeReader::spawn);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs.clamp(1, 600));
    let mut timed_out = false;
    let mut exit_code: Option<i32> = None;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    #[cfg(unix)]
                    {
                        let _ = jeo_bot_bots::signal_process_group_esrch(pgid, "TERM");
                        thread::sleep(Duration::from_millis(80));
                        let _ = jeo_bot_bots::signal_process_group_esrch(pgid, "KILL");
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                #[cfg(unix)]
                {
                    let _ = jeo_bot_bots::signal_process_group_esrch(pgid, "KILL");
                }
                let _ = child.kill();
                let _ = child.wait();
                let grace = Instant::now() + HOOK_READER_TIMEOUT_GRACE;
                if let Some(ref r) = out_reader {
                    let _ = r.wait_until(grace);
                }
                if let Some(ref r) = err_reader {
                    let _ = r.wait_until(grace);
                }
                return WorktreeHookExecResult {
                    executed: false,
                    skipped_reason: Some(e.to_string()),
                    command: Some(command.to_string()),
                    exit_code: None,
                    stdout: String::new(),
                    stderr: e.to_string(),
                    timed_out: false,
                };
            }
        }
    }

    if !timed_out {
        let out_done = out_reader.as_ref().is_none_or(|r| r.wait_until(deadline));
        let err_done = err_reader.as_ref().is_none_or(|r| r.wait_until(deadline));
        let still_open = !out_done
            || !err_done
            || out_reader.as_ref().is_some_and(|r| !r.is_finished())
            || err_reader.as_ref().is_some_and(|r| !r.is_finished());
        if still_open {
            timed_out = true;
            #[cfg(unix)]
            {
                let _ = jeo_bot_bots::signal_process_group_esrch(pgid, "TERM");
                thread::sleep(Duration::from_millis(80));
                let _ = jeo_bot_bots::signal_process_group_esrch(pgid, "KILL");
            }
        }
    }

    // N3: bound wait after timeout kill so `setsid` descendants keeping pipes open never stall.
    let grace = Instant::now() + HOOK_READER_TIMEOUT_GRACE;
    if let Some(ref r) = out_reader {
        let _ = r.wait_until(grace);
    }
    if let Some(ref r) = err_reader {
        let _ = r.wait_until(grace);
    }
    if timed_out {
        return WorktreeHookExecResult {
            executed: true,
            skipped_reason: Some("timeout".to_string()),
            command: Some(command.to_string()),
            exit_code: None,
            stdout: String::new(),
            stderr: format!("hook timed out after {timeout_secs}s"),
            timed_out: true,
        };
    }
    let out_bytes = out_reader.map(|r| r.snapshot()).unwrap_or_default();
    let err_bytes = err_reader.map(|r| r.snapshot()).unwrap_or_default();
    WorktreeHookExecResult {
        executed: true,
        skipped_reason: None,
        command: Some(command.to_string()),
        exit_code,
        stdout: String::from_utf8_lossy(&out_bytes).trim().to_string(),
        stderr: String::from_utf8_lossy(&err_bytes).trim().to_string(),
        timed_out: false,
    }
}

fn rollback_new_worktree(repo_root: &Path, wt_path_str: &str, branch: &str) {
    let _ = git_cmd(
        repo_root,
        &["worktree", "remove", "--force", "--", wt_path_str],
    );
    let wt_path = Path::new(wt_path_str);
    if wt_path.exists() {
        let _ = fs::remove_dir_all(wt_path);
    }
    let _ = git_cmd(repo_root, &["worktree", "prune"]);
    let _ = git_cmd(repo_root, &["branch", "-D", "--", branch]);
}

fn local_branch_exists(repo_root: &Path, branch: &str) -> Result<bool, String> {
    let ref_name = format!("refs/heads/{branch}");
    let out = git_cmd(
        repo_root,
        &["show-ref", "--verify", "--quiet", "--", &ref_name],
    )?;
    Ok(out.status.success())
}

pub fn worktree_create(
    home: &BotHome,
    req: &WorktreeCreateRequest,
) -> Result<WorktreeCreateResult, String> {
    let name = validate_worktree_name(&req.name).map_err(|e| e.to_string())?;
    let explicit_branch = req
        .branch
        .as_deref()
        .map(|b| validate_git_ref_name("branch", b).map_err(|e| e.to_string()))
        .transpose()?;
    let base_raw = req.base_branch.as_deref().unwrap_or("HEAD");
    let base_branch = validate_git_ref_name("base_branch", base_raw).map_err(|e| e.to_string())?;

    jeo_bot_policy::validate_non_symlink_workspace_dir(&req.repo_dir).map_err(|e| e.to_string())?;
    let repo_root = resolve_repo_root(&req.repo_dir)?;
    jeo_bot_policy::validate_non_symlink_workspace_dir(&repo_root).map_err(|e| e.to_string())?;
    // M7: Reject repos equal to or containing `$JEO_BOT_HOME`
    jeo_bot_policy::validate_workspace_not_containing_home(&repo_root, &home.root)
        .map_err(|e| e.to_string())?;
    let verify = git_cmd(
        &repo_root,
        &["rev-parse", "--verify", "--end-of-options", &base_branch],
    )?;
    if !verify.status.success() {
        return Err(format!(
            "base ref '{base_branch}' does not exist in '{}'",
            repo_root.display()
        ));
    }

    // N2: when --branch is explicit and already exists, fail clearly before `git worktree add`.
    // When --branch is omitted and default `jeo/<name>` exists, pick next unused suffix (`-2`, ...).
    let branch = if let Some(b) = explicit_branch {
        if local_branch_exists(&repo_root, &b)? {
            return Err(format!(
                "branch '{b}' already exists; pass a different --branch <name> or remove the previous worktree with `jeo-bot worktree rm --delete-branch`"
            ));
        }
        b
    } else {
        let base_default =
            validate_git_ref_name("branch", &format!("jeo/{name}")).map_err(|e| e.to_string())?;
        if !local_branch_exists(&repo_root, &base_default)? {
            base_default
        } else {
            let mut chosen: Option<String> = None;
            for suffix in 2..=9999u32 {
                let candidate = validate_git_ref_name("branch", &format!("jeo/{name}-{suffix}"))
                    .map_err(|e| e.to_string())?;
                if !local_branch_exists(&repo_root, &candidate)? {
                    chosen = Some(candidate);
                    break;
                }
            }
            chosen.ok_or_else(|| {
                format!(
                    "no free default branch suffix available for 'jeo/{name}'; pass --branch <name> or remove old branches with `jeo-bot worktree rm --delete-branch`"
                )
            })?
        }
    };

    // H5: pre-check active name collision BEFORE creating any git worktree or branch.
    {
        let db = home.open_db().map_err(|e| e.to_string())?;
        if let Some(existing) = db
            .get_active_managed_worktree_by_name(&name)
            .map_err(|e| e.to_string())?
        {
            return Err(format!(
                "active managed worktree '{}' already exists ({})",
                name, existing.id
            ));
        }
    }

    // H6: load & parse jeo.yaml/orca.yaml BEFORE running `git worktree add`.
    // Under `--setup skip`, parse errors are non-fatal skipped reasons (zero orphans).
    let hook_cfg_res = load_repo_hook_config(&repo_root);
    let (hook_cfg, hook_parse_err) = match hook_cfg_res {
        Ok(cfg) => (cfg, None),
        Err(e) if should_run_repo_hook(req.setup_mode) => {
            return Err(e.to_string());
        }
        Err(e) => (None, Some(e.to_string())),
    };

    let managed_root = req
        .managed_root
        .clone()
        .unwrap_or_else(|| home.worktrees_dir());
    jeo_bot_policy::validate_non_symlink_workspace_dir(&managed_root).map_err(|e| e.to_string())?;
    // M13: chmod 0700 ONLY when creating a brand-new directory; never alter pre-existing dirs.
    let root_existed = managed_root.exists();
    fs::create_dir_all(&managed_root).map_err(|e| {
        format!(
            "failed to create worktree root '{}': {e}",
            managed_root.display()
        )
    })?;
    #[cfg(unix)]
    if !root_existed {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&managed_root, fs::Permissions::from_mode(0o700));
    }

    let bots_dir = home.bots_dir();
    let accounts_dir = home.accounts_dir();
    let mut forbidden: Vec<PathBuf> = vec![bots_dir, accounts_dir];
    if let Ok(h) = std::env::var("HOME") {
        if !h.trim().is_empty() {
            forbidden.push(PathBuf::from(h).join(".ssh"));
        }
    }
    let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
    let candidate = managed_root.join(&name);
    let wt_path = validate_managed_worktree_path(&managed_root, &candidate, &forbidden_refs)
        .map_err(|e| e.to_string())?;
    jeo_bot_policy::validate_workspace_not_containing_home(&wt_path, &home.root)
        .map_err(|e| e.to_string())?;
    if wt_path.exists() {
        return Err(format!(
            "worktree path '{}' already exists",
            wt_path.display()
        ));
    }

    let wt_path_str = wt_path.to_string_lossy().to_string();
    let add_out = git_cmd(
        &repo_root,
        &[
            "worktree",
            "add",
            "-b",
            &branch,
            "--",
            &wt_path_str,
            &base_branch,
        ],
    )?;
    if !add_out.status.success() {
        return Err(format!(
            "git worktree add failed: {}",
            String::from_utf8_lossy(&add_out.stderr).trim()
        ));
    }

    let hook_res = if let Some(ref parse_err) = hook_parse_err {
        WorktreeHookExecResult::skipped(format!("hook_parse_skipped:{parse_err}"), None)
    } else {
        match hook_cfg {
            Some(ref cfg) => match cfg.setup_command {
                Some(ref cmd) if should_run_repo_hook(req.setup_mode) => run_repo_hook_command(
                    home,
                    &repo_root,
                    &wt_path,
                    cmd,
                    req.bot_slug.as_deref(),
                    None,
                    cfg.timeout_secs,
                ),
                Some(ref cmd) => {
                    WorktreeHookExecResult::skipped("setup_skip_default", Some(cmd.clone()))
                }
                None => WorktreeHookExecResult::skipped("no_setup_hook", None),
            },
            None => WorktreeHookExecResult::skipped("no_repo_hook_file", None),
        }
    };

    let ts = now_iso();
    let id = match random_hex(6) {
        Ok(hex) => format!("wt_{hex}"),
        Err(e) => {
            rollback_new_worktree(&repo_root, &wt_path_str, &branch);
            return Err(e.to_string());
        }
    };
    let managed = ManagedWorktree {
        id,
        name,
        repo_root: repo_root.to_string_lossy().to_string(),
        worktree_path: fs::canonicalize(&wt_path)
            .unwrap_or(wt_path)
            .to_string_lossy()
            .to_string(),
        branch: branch.clone(),
        base_branch,
        placement: req.placement,
        parent_worktree_id: req.parent_worktree_id.clone(),
        bot_slug: req.bot_slug.clone(),
        parent_bot_slug: req.bot_slug.clone(),
        status: "active".to_string(),
        setup_ran: hook_res.executed && hook_res.exit_code == Some(0),
        created_at: ts.clone(),
        updated_at: ts,
    };

    let db = match home.open_db() {
        Ok(d) => d,
        Err(e) => {
            rollback_new_worktree(&repo_root, &wt_path_str, &branch);
            return Err(e.to_string());
        }
    };
    if let Err(e) = db.insert_managed_worktree(&managed) {
        // H5: roll back newly created git worktree and branch on DB insert failure.
        rollback_new_worktree(&repo_root, &wt_path_str, &branch);
        return Err(e.to_string());
    }

    Ok(WorktreeCreateResult {
        worktree: managed,
        hook: hook_res,
    })
}

pub fn worktree_list(
    home: &BotHome,
    repo_dir: Option<&Path>,
) -> Result<Vec<WorktreeListEntry>, String> {
    let db = home.open_db().map_err(|e| e.to_string())?;
    let managed_all = db
        .list_managed_worktrees(false)
        .map_err(|e| e.to_string())?;
    let mut managed_by_path: BTreeMap<String, ManagedWorktree> = BTreeMap::new();
    let mut repos: BTreeSet<PathBuf> = BTreeSet::new();

    for m in managed_all {
        let canon = fs::canonicalize(&m.worktree_path)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| m.worktree_path.clone());
        repos.insert(PathBuf::from(&m.repo_root));
        managed_by_path.insert(canon, m);
    }
    if let Some(r) = repo_dir {
        if let Ok(rr) = resolve_repo_root(r) {
            repos.insert(rr);
        }
    }

    let mut entries = Vec::new();
    let mut seen_paths = BTreeSet::new();
    for repo in repos {
        let Ok((out, canon_repo, snap_canon)) =
            safe_git_readonly_cmd(&repo, true, &["worktree", "list", "--porcelain"])
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let parsed = parse_worktree_porcelain(&String::from_utf8_lossy(&out.stdout));
        for entry in parsed {
            let PorcelainWorktree {
                path: p,
                head,
                branch,
                bare,
                detached,
            } = entry;
            let raw_canon = fs::canonicalize(&p)
                .map(|c| c.to_string_lossy().to_string())
                .unwrap_or_else(|_| p.clone());
            let canon = if Path::new(&raw_canon) == snap_canon.as_path() {
                canon_repo.to_string_lossy().to_string()
            } else {
                raw_canon
            };
            if !seen_paths.insert(canon.clone()) {
                continue;
            }
            let managed = managed_by_path.remove(&canon);
            let live_workers = match managed {
                Some(ref m) => db
                    .list_live_workers_for_worktree_id_and_path(Some(&m.id), Some(&canon))
                    .unwrap_or_default(),
                None => db
                    .list_live_workers_for_worktree_id_and_path(None, Some(&canon))
                    .unwrap_or_default(),
            };
            let dirty = !bare && is_worktree_dirty(Path::new(&canon));
            entries.push(WorktreeListEntry {
                path: canon,
                head_sha: head,
                branch,
                bare,
                detached,
                dirty,
                git_present: true,
                managed,
                live_workers,
            });
        }
    }

    // Include managed DB entries whose git worktree disappeared on disk (marked git_present=false).
    for (p, m) in managed_by_path {
        let live_workers = db.list_live_workers_for_worktree(&m.id).unwrap_or_default();
        entries.push(WorktreeListEntry {
            path: p,
            head_sha: None,
            branch: Some(m.branch.clone()),
            bare: false,
            detached: false,
            dirty: false,
            git_present: false,
            managed: Some(m),
            live_workers,
        });
    }
    Ok(entries)
}

fn normalize_possibly_missing_path(p: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(p) {
        return canon;
    }
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(canon) = fs::canonicalize(&cur) {
            let mut out = canon;
            for part in tail.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        let Some(name) = cur.file_name().map(|s| s.to_os_string()) else {
            return p.to_path_buf();
        };
        tail.push(name);
        if !cur.pop() {
            return p.to_path_buf();
        }
    }
}

fn read_lock_reason(lock_file: &Path) -> Option<String> {
    if fs::symlink_metadata(lock_file).is_err() {
        return None;
    }
    let reason = fs::read(lock_file)
        .ok()
        .map(|b| {
            let cap = b.len().min(512);
            String::from_utf8_lossy(&b[..cap]).trim().to_string()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "locked".to_string());
    Some(reason)
}

/// R4-L5 + R5-L4: Detects a worktree lock even when the worktree folder is missing (e.g. unplugged
/// disk) by inspecting `<repo_common_dir>/worktrees/*/gitdir` and `<entry>/locked`.
fn find_locked_worktree_reason(repo_root: &Path, wt_path: &Path) -> Option<String> {
    if fs::symlink_metadata(wt_path)
        .ok()
        .is_some_and(|m| m.is_dir())
    {
        if let Ok((_canon_wt, wt_git_dir, _common_dir)) = resolve_git_dirs_no_symlinks(wt_path) {
            if let Some(reason) = read_lock_reason(&wt_git_dir.join("locked")) {
                return Some(reason);
            }
        }
    }
    let (_canon_repo, _repo_git_dir, common_dir) = resolve_git_dirs_no_symlinks(repo_root).ok()?;
    let admin_root = common_dir.join("worktrees");
    let entries = fs::read_dir(&admin_root).ok()?;
    let target_norm = normalize_possibly_missing_path(wt_path);
    for ent in entries.flatten() {
        let ep = ent.path();
        let Ok(meta) = fs::symlink_metadata(&ep) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        let gitdir_file = ep.join("gitdir");
        let Ok(gd_meta) = fs::symlink_metadata(&gitdir_file) else {
            continue;
        };
        if gd_meta.file_type().is_symlink()
            || !gd_meta.is_file()
            || gd_meta.len() > GIT_SNAP_MAX_HEAD_BYTES
        {
            continue;
        }
        let Ok(gd_raw) = fs::read_to_string(&gitdir_file) else {
            continue;
        };
        let gd_trim = gd_raw.trim();
        if gd_trim.is_empty() {
            continue;
        }
        let gd_path = PathBuf::from(gd_trim);
        let wt_candidate = gd_path.parent().unwrap_or(&gd_path);
        if normalize_possibly_missing_path(wt_candidate) == target_norm {
            if let Some(reason) = read_lock_reason(&ep.join("locked")) {
                return Some(reason);
            }
        }
    }
    None
}

pub fn worktree_remove(
    home: &BotHome,
    selector: &str,
    force: bool,
    delete_branch: bool,
    run_archive_hook: bool,
) -> Result<WorktreeRemoveResult, String> {
    let db = home.open_db().map_err(|e| e.to_string())?;
    let wt = db
        .get_managed_worktree(selector)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("managed worktree '{selector}' not found"))?;
    let wt_path = PathBuf::from(&wt.worktree_path);
    let repo_root = PathBuf::from(&wt.repo_root);
    // R4-L5 + R5-L4: Check worktree lock BEFORE missing-folder / canonical-path checks so a
    // locked worktree whose directory is missing is refused without deleting the DB record.
    if let Some(reason) = find_locked_worktree_reason(&repo_root, &wt_path) {
        return Err(format!(
            "refusing to remove locked worktree '{}' ({reason}); unlock it first with `git worktree unlock`",
            wt.name
        ));
    }
    let canon_wt_buf = jeo_bot_policy::verify_stored_canonical_workspace_with_hint(
        &wt.worktree_path,
        &format!("managed worktree '{}'", wt.id),
        Some("verify the worktree directory is not a symlink or recreate it via `jeo-bot worktree create`"),
    )
    .map_err(|e| e.to_string())?;
    let canon_wt = canon_wt_buf.to_string_lossy().to_string();
    let live_workers = db
        .list_live_workers_for_worktree_id_and_path(Some(&wt.id), Some(&canon_wt))
        .map_err(|e| e.to_string())?;
    if !live_workers.is_empty() && !force {
        return Err(format!(
            "refusing to remove worktree '{}' with {} live worker(s) ({}); pass --force to override",
            wt.name,
            live_workers.len(),
            live_workers.join(", ")
        ));
    }
    if wt_path.is_dir() && !force {
        // R3-H1: Refuse removal of worktrees with initialized submodules when !force
        // without letting git execute untrusted repo or submodule filters.
        match find_initialized_submodules(&wt_path, 0) {
            Err(e) => {
                return Err(format!(
                    "refusing to remove worktree '{}': failed to inspect submodules ({e}); pass --force to override",
                    wt.name
                ));
            }
            Ok(subs) if !subs.is_empty() => {
                return Err(format!(
                    "working trees containing submodules cannot be moved or removed without --force (worktree '{}' has {} initialized submodule(s))",
                    wt.name,
                    subs.len()
                ));
            }
            Ok(_) => {}
        }
    }
    let dirty = is_worktree_dirty(&wt_path);
    if dirty && !force {
        return Err(format!(
            "refusing to remove dirty worktree '{}'; pass --force to override",
            wt.name
        ));
    }

    let archive_hook = if run_archive_hook && wt_path.is_dir() {
        match load_repo_hook_config(&repo_root).map_err(|e| e.to_string())? {
            Some(cfg) => match cfg.archive_command {
                Some(ref cmd) => run_repo_hook_command(
                    home,
                    &repo_root,
                    &wt_path,
                    cmd,
                    wt.bot_slug.as_deref(),
                    None,
                    cfg.timeout_secs,
                ),
                None => WorktreeHookExecResult::skipped("no_archive_hook", None),
            },
            None => WorktreeHookExecResult::skipped("no_repo_hook_file", None),
        }
    } else {
        WorktreeHookExecResult::skipped("archive_hook_skip_default", None)
    };

    if wt_path.exists() {
        // R2-H1 + R4-L5: `dirty`, `live_workers`, submodules, and `locked` were already checked
        // safely above via SanitizedGitDir. Pass a single `--force` under `safe_git_cmd` so git
        // never executes filters/fsmonitor during remove and never bypasses worktree locks.
        let args = vec!["worktree", "remove", "--force", "--", &wt.worktree_path];
        let rm_out = safe_git_cmd(&repo_root, &args)?;
        if !rm_out.status.success() {
            return Err(format!(
                "git worktree remove failed: {}",
                String::from_utf8_lossy(&rm_out.stderr).trim()
            ));
        }
    }

    let mut branch_deleted = false;
    if delete_branch {
        let valid_branch =
            validate_git_ref_name("branch", &wt.branch).map_err(|e| e.to_string())?;
        let flag = if force { "-D" } else { "-d" };
        // R3-L3: Use safe_git_cmd so repo `reference-transaction` hooks never execute.
        let b_out = safe_git_cmd(&repo_root, &["branch", flag, "--", &valid_branch])?;
        branch_deleted = b_out.status.success();
    }

    db.set_managed_worktree_status(&wt.id, "removed")
        .map_err(|e| e.to_string())?;

    Ok(WorktreeRemoveResult {
        id: wt.id,
        name: wt.name,
        path: wt.worktree_path,
        branch_deleted,
        archive_hook,
    })
}

pub fn worktree_prune(
    home: &BotHome,
    repo_dir: Option<&Path>,
) -> Result<WorktreePruneReport, String> {
    let db = home.open_db().map_err(|e| e.to_string())?;
    let managed = db
        .list_managed_worktrees(false)
        .map_err(|e| e.to_string())?;
    let mut repos: BTreeSet<PathBuf> = BTreeSet::new();
    for m in &managed {
        repos.insert(PathBuf::from(&m.repo_root));
    }
    if let Some(r) = repo_dir {
        if let Ok(rr) = resolve_repo_root(r) {
            repos.insert(rr);
        }
    }
    let mut git_pruned = false;
    for repo in repos {
        if repo.is_dir() {
            if let Ok(out) = safe_git_cmd(&repo, &["worktree", "prune"]) {
                if out.status.success() {
                    git_pruned = true;
                }
            }
        }
    }

    let mut reconciled_ids = Vec::new();
    let mut active_untouched = 0usize;
    for m in managed {
        let canon = fs::canonicalize(&m.worktree_path)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| m.worktree_path.clone());
        let live_workers = db
            .list_live_workers_for_worktree_id_and_path(Some(&m.id), Some(&canon))
            .unwrap_or_default();
        if !Path::new(&m.worktree_path).exists() && live_workers.is_empty() {
            db.set_managed_worktree_status(&m.id, "pruned")
                .map_err(|e| e.to_string())?;
            reconciled_ids.push(m.id);
        } else {
            active_untouched += 1;
        }
    }
    Ok(WorktreePruneReport {
        git_pruned,
        reconciled_ids,
        active_untouched,
    })
}

/// H1: Enumerates effective git config keys with `git config --null --list --includes --show-origin`
/// (with system and global config disabled, refusing symlinks in `.git`/config/worktree/includes)
/// and blanks every discovered `filter.<name>.*`, `diff.<name>.*`, and `merge.<name>.*` driver.
/// Fails closed if config inspection fails, any config file is a symlink, or any driver key cannot
/// be safely expressed via `-c` (contains `=`, NUL, or control chars).
fn reject_if_symlink(path: &Path, label: &str) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "refusing symlinked git metadata/config file ({label}): {}",
            path.display()
        )),
        _ => Ok(()),
    }
}

fn check_git_dir_no_symlinks(repo_dir: &Path) -> Result<(), String> {
    let dot_git = repo_dir.join(".git");
    reject_if_symlink(&dot_git, ".git")?;
    let mut cfg_dirs = Vec::new();
    if dot_git.is_dir() {
        cfg_dirs.push(dot_git);
    } else if dot_git.is_file() {
        let raw = fs::read_to_string(&dot_git)
            .map_err(|e| format!("failed to read .git pointer: {e}"))?;
        if let Some(gd) = raw.lines().find_map(|l| l.trim().strip_prefix("gitdir:")) {
            let gd_path = PathBuf::from(gd.trim());
            let resolved = if gd_path.is_absolute() {
                gd_path
            } else {
                repo_dir.join(gd_path)
            };
            reject_if_symlink(&resolved, "gitdir")?;
            cfg_dirs.push(resolved.clone());
            let cd_file = resolved.join("commondir");
            reject_if_symlink(&cd_file, "commondir")?;
            if let Ok(cd) = fs::read_to_string(&cd_file) {
                let cd_trim = cd.trim();
                if !cd_trim.is_empty() {
                    let common = resolved.join(cd_trim);
                    reject_if_symlink(&common, "commondir target")?;
                    cfg_dirs.push(common);
                }
            }
        }
    }
    for dir in cfg_dirs {
        reject_if_symlink(&dir.join("config"), "config")?;
        reject_if_symlink(&dir.join("config.worktree"), "config.worktree")?;
        reject_if_symlink(&dir.join("info").join("attributes"), "info/attributes")?;
    }
    reject_if_symlink(&repo_dir.join(".gitattributes"), ".gitattributes")?;
    Ok(())
}

fn collect_git_config_blank_overrides(repo_dir: &Path) -> Result<Vec<String>, String> {
    check_git_dir_no_symlinks(repo_dir)?;
    let mut out: Vec<String> = vec![
        "core.fsmonitor=false".into(),
        "core.sshCommand=false".into(),
        "core.pager=cat".into(),
        "core.editor=false".into(),
        "core.hooksPath=/dev/null".into(),
        "core.attributesFile=/dev/null".into(),
        "credential.helper=".into(),
        "diff.external=".into(),
        "diff.textconv=".into(),
        "diff.ignoreSubmodules=all".into(),
        "status.submoduleSummary=false".into(),
        "submodule.recurse=false".into(),
        "filter.lfs.clean=".into(),
        "filter.lfs.smudge=".into(),
        "filter.lfs.process=".into(),
        "filter.lfs.required=false".into(),
        "protocol.ext.allow=never".into(),
        "protocol.allow=never".into(),
    ];

    let list_out = Command::new("git")
        .env_clear()
        .envs(scrubbed_git_env())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_EXTERNAL_DIFF", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.sshCommand=false",
            "-c",
            "core.pager=cat",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.allow=never",
            "-C",
        ])
        .arg(repo_dir)
        .args(["config", "--null", "--list", "--includes", "--show-origin"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to inspect git config: {e}"))?;
    if !list_out.status.success() {
        return Err(format!(
            "refusing git operation: git config --list failed ({})",
            String::from_utf8_lossy(&list_out.stderr).trim()
        ));
    }

    let mut seen_filters = BTreeSet::new();
    let mut seen_diffs = BTreeSet::new();
    let mut seen_merges = BTreeSet::new();
    let mut parts = list_out.stdout.split(|&b| b == 0);
    while let Some(origin_bytes) = parts.next() {
        if origin_bytes.is_empty() {
            continue;
        }
        let Some(entry_bytes) = parts.next() else {
            break;
        };
        let origin = String::from_utf8_lossy(origin_bytes);
        if let Some(cfg_file) = origin.strip_prefix("file:") {
            let p = PathBuf::from(cfg_file);
            let resolved = if p.is_absolute() { p } else { repo_dir.join(p) };
            reject_if_symlink(&resolved, "included git config")?;
        }
        let key_bytes = entry_bytes
            .split(|&b| b == b'\n')
            .next()
            .unwrap_or(entry_bytes);
        let Ok(key) = std::str::from_utf8(key_bytes) else {
            return Err("refusing git operation: non-UTF-8 key in git config".into());
        };
        let Some((sec_raw, rest)) = key.split_once('.') else {
            continue;
        };
        let sec_l = sec_raw.to_ascii_lowercase();
        if !matches!(sec_l.as_str(), "filter" | "diff" | "merge") {
            continue;
        }
        if key.contains('=') || key.chars().any(char::is_control) {
            return Err(format!(
                "refusing git operation: unblankable {sec_l} config key cannot be blanked via -c"
            ));
        }
        if let Some((subsec, _leaf)) = rest.rsplit_once('.') {
            if subsec.is_empty() || subsec.contains(['=', '\n', '\r', '\0']) {
                return Err(format!(
                    "refusing git operation: unblankable {sec_l} driver name cannot be blanked via -c"
                ));
            }
            match sec_l.as_str() {
                "filter" if seen_filters.insert(subsec.to_string()) => {
                    out.push(format!("filter.{subsec}.clean="));
                    out.push(format!("filter.{subsec}.smudge="));
                    out.push(format!("filter.{subsec}.process="));
                    out.push(format!("filter.{subsec}.required=false"));
                }
                "diff" if seen_diffs.insert(subsec.to_string()) => {
                    out.push(format!("diff.{subsec}.command="));
                    out.push(format!("diff.{subsec}.textconv="));
                    out.push(format!("diff.{subsec}.cachetextconv=false"));
                    out.push(format!("diff.{subsec}.external="));
                }
                "merge" if seen_merges.insert(subsec.to_string()) => {
                    out.push(format!("merge.{subsec}.driver="));
                    out.push(format!("merge.{subsec}.recursive="));
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

fn safe_git_cmd(repo: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    #[cfg(test)]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let overrides = collect_git_config_blank_overrides(repo)?;
    let mut cmd = Command::new("git");
    cmd.env_clear()
        .envs(scrubbed_git_env())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_EXTERNAL_DIFF", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "");
    for ov in &overrides {
        cmd.arg("-c").arg(ov);
    }
    cmd.arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run safe git: {e}"))
}

struct SanitizedGitDir {
    dir: PathBuf,
    canon: PathBuf,
}

impl Drop for SanitizedGitDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn resolve_git_dirs_no_symlinks(wt_or_repo: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let canon_wt = fs::canonicalize(wt_or_repo)
        .map_err(|e| format!("cannot canonicalize '{}': {e}", wt_or_repo.display()))?;
    let dot_git = canon_wt.join(".git");
    reject_if_symlink(&dot_git, ".git")?;
    let (git_dir, common_dir) = if dot_git.is_dir() {
        let gd =
            fs::canonicalize(&dot_git).map_err(|e| format!("cannot canonicalize .git: {e}"))?;
        (gd.clone(), gd)
    } else if dot_git.is_file() {
        let meta = fs::symlink_metadata(&dot_git)
            .map_err(|e| format!("failed to stat .git pointer: {e}"))?;
        if meta.len() > GIT_SNAP_MAX_HEAD_BYTES {
            return Err("refusing oversized .git pointer file".into());
        }
        let raw = fs::read_to_string(&dot_git)
            .map_err(|e| format!("failed to read .git pointer: {e}"))?;
        let gd_str = raw
            .lines()
            .find_map(|l| l.trim().strip_prefix("gitdir:"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "invalid .git pointer file (missing gitdir:)".to_string())?;
        let gd_path = PathBuf::from(gd_str);
        let unresolved_gd = if gd_path.is_absolute() {
            gd_path
        } else {
            canon_wt.join(gd_path)
        };
        reject_if_symlink(&unresolved_gd, "gitdir")?;
        let gd = fs::canonicalize(&unresolved_gd)
            .map_err(|e| format!("cannot canonicalize gitdir: {e}"))?;
        let cd_file = gd.join("commondir");
        reject_if_symlink(&cd_file, "commondir")?;
        let cd = if cd_file.is_file() {
            let cd_meta = fs::symlink_metadata(&cd_file)
                .map_err(|e| format!("failed to stat commondir: {e}"))?;
            if cd_meta.len() > GIT_SNAP_MAX_HEAD_BYTES {
                return Err("refusing oversized commondir file".into());
            }
            let cd_raw = fs::read_to_string(&cd_file)
                .map_err(|e| format!("failed to read commondir: {e}"))?;
            let cd_trim = cd_raw.trim();
            if cd_trim.is_empty() {
                gd.clone()
            } else {
                let cd_path = PathBuf::from(cd_trim);
                let unresolved_cd = if cd_path.is_absolute() {
                    cd_path
                } else {
                    gd.join(cd_path)
                };
                reject_if_symlink(&unresolved_cd, "commondir target")?;
                fs::canonicalize(&unresolved_cd)
                    .map_err(|e| format!("cannot canonicalize commondir target: {e}"))?
            }
        } else {
            gd.clone()
        };
        (gd, cd)
    } else {
        return Err(format!("not a git repository: {}", canon_wt.display()));
    };

    reject_if_symlink(&common_dir.join("config"), "config")?;
    reject_if_symlink(&git_dir.join("config"), "gitdir config")?;
    reject_if_symlink(&git_dir.join("config.worktree"), "config.worktree")?;
    reject_if_symlink(
        &common_dir.join("info").join("attributes"),
        "info/attributes",
    )?;
    reject_if_symlink(
        &git_dir.join("info").join("attributes"),
        "gitdir info/attributes",
    )?;
    reject_if_symlink(&canon_wt.join(".gitattributes"), ".gitattributes")?;
    reject_if_symlink(&git_dir.join("HEAD"), "HEAD")?;
    reject_if_symlink(&git_dir.join("index"), "index")?;
    reject_if_symlink(&common_dir.join("objects"), "objects")?;
    reject_if_symlink(&common_dir.join("refs"), "refs")?;
    reject_if_symlink(&common_dir.join("packed-refs"), "packed-refs")?;
    reject_if_symlink(&common_dir.join("reftable"), "reftable")?;
    reject_if_symlink(&common_dir.join("worktrees"), "worktrees")?;
    Ok((canon_wt, git_dir, common_dir))
}

fn strip_git_cfg_inline_comment(val: &str) -> &str {
    let mut in_quote = false;
    let mut prev_bs = false;
    for (idx, ch) in val.char_indices() {
        if prev_bs {
            prev_bs = false;
            continue;
        }
        if ch == '\\' && in_quote {
            prev_bs = true;
            continue;
        }
        if ch == '"' {
            in_quote = !in_quote;
            continue;
        }
        if !in_quote && (ch == '#' || ch == ';') {
            return val[..idx].trim();
        }
    }
    val.trim()
}

fn parse_safe_bool(val: &str) -> Option<&'static str> {
    match strip_git_cfg_inline_comment(val)
        .trim_matches('"')
        .to_ascii_lowercase()
        .as_str()
    {
        "true" => Some("true"),
        "false" => Some("false"),
        _ => None,
    }
}

fn parse_safe_autocrlf(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" => Some("true"),
        "false" => Some("false"),
        "input" => Some("input"),
        _ => None,
    }
}

fn parse_safe_eol(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "lf" => Some("lf"),
        "crlf" => Some("crlf"),
        "native" => Some("native"),
        _ => None,
    }
}

fn default_global_git_configs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let xdg_cfg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    if let Some(xdg) = xdg_cfg {
        out.push(xdg.join("git").join("config"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        out.push(PathBuf::from(home).join(".gitconfig"));
    }
    out
}

fn current_user_uid() -> Option<u32> {
    #[cfg(unix)]
    {
        if let Some(home) = std::env::var_os("HOME") {
            if let Ok(m) = fs::metadata(home) {
                return Some(m.uid());
            }
        }
        fs::metadata(std::env::temp_dir()).ok().map(|m| m.uid())
    }
    #[cfg(not(unix))]
    {
        None
    }
}

fn open_safe_user_owned_global_git_config(
    path: &Path,
    expected_uid: Option<u32>,
) -> Option<(PathBuf, fs::File)> {
    let canon = fs::canonicalize(path).ok()?;
    let meta = fs::metadata(&canon).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    if let Some(uid) = expected_uid {
        if meta.uid() != uid {
            return None;
        }
    }
    let file = fs::File::open(&canon).ok()?;
    let fmeta = file.metadata().ok()?;
    if !fmeta.is_file() {
        return None;
    }
    #[cfg(unix)]
    if let Some(uid) = expected_uid {
        if fmeta.uid() != uid {
            return None;
        }
    }
    Some((canon, file))
}

fn resolve_global_include_path(raw: &str, base_dir: &Path) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var_os("HOME")?;
        return Some(PathBuf::from(home).join(rest));
    }
    let p = PathBuf::from(trimmed);
    if p.is_absolute() {
        Some(p)
    } else {
        Some(base_dir.join(p))
    }
}

/// R5-L4: Reads ONLY allow-listed `core.autocrlf` and `core.eol` from user-owned global git
/// configs, following symlinks to regular user-owned files and bounded `[include]` `path = ...`
/// directives (`depth <= 4`, cycle-safe, total file budget `<= 16`, zero subprocess execution).
#[allow(clippy::too_many_arguments)]
fn parse_global_git_config_crlf(
    path: &Path,
    expected_uid: Option<u32>,
    depth: u8,
    active: &mut BTreeSet<PathBuf>,
    budget: &mut u8,
    autocrlf: &mut Option<&'static str>,
    eol: &mut Option<&'static str>,
) {
    if depth > 4 || *budget == 0 {
        return;
    }
    let Some((canon, file)) = open_safe_user_owned_global_git_config(path, expected_uid) else {
        return;
    };
    if !active.insert(canon.clone()) {
        return;
    }
    *budget = budget.saturating_sub(1);
    // R6-L5: Resolve relative `[include]` paths from the symlink's own directory (matching Git).
    let base_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| canon.parent().unwrap_or_else(|| Path::new(".")));
    let reader = BufReader::new(file.take(GIT_SNAP_MAX_CONFIG_BYTES));
    let mut section = String::new();
    for line_res in reader.lines() {
        let Ok(raw_line) = line_res else {
            break;
        };
        let mut rest = raw_line.trim();
        if rest.is_empty() || rest.starts_with('#') || rest.starts_with(';') {
            continue;
        }
        if let Some(after_open) = rest.strip_prefix('[') {
            if let Some(close_idx) = after_open.find(']') {
                let header = after_open[..close_idx].trim();
                section = if header.contains([' ', '\t', '"']) {
                    String::new()
                } else {
                    header.to_ascii_lowercase()
                };
                rest = after_open[close_idx + 1..].trim();
                if rest.is_empty() || rest.starts_with('#') || rest.starts_with(';') {
                    continue;
                }
            } else {
                continue;
            }
        }
        let Some((k_raw, v_raw)) = rest.split_once('=') else {
            continue;
        };
        let key = k_raw.trim().to_ascii_lowercase();
        let val_clean = strip_git_cfg_inline_comment(v_raw).trim_matches('"');
        match (section.as_str(), key.as_str()) {
            ("core", "autocrlf") => {
                if let Some(v) = parse_safe_autocrlf(val_clean) {
                    *autocrlf = Some(v);
                }
            }
            ("core", "eol") => {
                if let Some(v) = parse_safe_eol(val_clean) {
                    *eol = Some(v);
                }
            }
            ("include", "path") => {
                if let Some(inc_path) = resolve_global_include_path(val_clean, base_dir) {
                    parse_global_git_config_crlf(
                        &inc_path,
                        expected_uid,
                        depth + 1,
                        active,
                        budget,
                        autocrlf,
                        eol,
                    );
                }
            }
            _ => {}
        }
    }
    active.remove(&canon);
}

/// R2-H1 + R2-M5 + R2-L1 + R3-L1 + R4-L3 + R5-L4: Generates a minimal config containing ONLY
/// allow-listed non-executable format keys parsed in pure Rust (never invoking `git config` on
/// untrusted files). Reads only `core.autocrlf` and `core.eol` from user-owned global git config
/// (following symlinks to user-owned regular files and bounded `[include]` directives).
fn build_safe_git_config(common_dir: &Path, git_dir: &Path) -> Result<String, String> {
    let globals = default_global_git_configs();
    build_safe_git_config_with_globals(common_dir, git_dir, &globals)
}

fn build_safe_git_config_with_globals(
    common_dir: &Path,
    git_dir: &Path,
    global_cfgs: &[PathBuf],
) -> Result<String, String> {
    let cfg_path = common_dir.join("config");
    reject_if_symlink(&cfg_path, "config")?;
    let mut filemode: Option<&'static str> = None;
    let mut ignorecase: Option<&'static str> = None;
    let mut precompose: Option<&'static str> = None;
    let mut autocrlf: Option<&'static str> = None;
    let mut eol: Option<&'static str> = None;
    let mut splitindex: Option<&'static str> = None;
    let mut worktree_cfg_enabled = false;
    let mut objectformat: Option<&'static str> = None;
    let mut refstorage: Option<&'static str> = None;

    let parse_file = |path: &Path,
                      global_crlf_only: bool,
                      allow_extensions: bool,
                      filemode: &mut Option<&'static str>,
                      ignorecase: &mut Option<&'static str>,
                      precompose: &mut Option<&'static str>,
                      autocrlf: &mut Option<&'static str>,
                      eol: &mut Option<&'static str>,
                      splitindex: &mut Option<&'static str>,
                      worktree_cfg_enabled: &mut bool,
                      objectformat: &mut Option<&'static str>,
                      refstorage: &mut Option<&'static str>|
     -> Result<(), String> {
        let meta =
            fs::symlink_metadata(path).map_err(|e| format!("failed to stat git config: {e}"))?;
        if meta.file_type().is_symlink() {
            return if global_crlf_only {
                Ok(())
            } else {
                Err("refusing symlinked git config".into())
            };
        }
        if !meta.is_file() {
            return Ok(());
        }
        let file = fs::File::open(path).map_err(|e| format!("failed to open git config: {e}"))?;
        let reader = BufReader::new(file.take(GIT_SNAP_MAX_CONFIG_BYTES));
        let mut section = String::new();
        for line_res in reader.lines() {
            let Ok(raw_line) = line_res else {
                break;
            };
            let mut rest = raw_line.trim();
            if rest.is_empty() || rest.starts_with('#') || rest.starts_with(';') {
                continue;
            }
            if let Some(after_open) = rest.strip_prefix('[') {
                if let Some(close_idx) = after_open.find(']') {
                    let header = after_open[..close_idx].trim();
                    // Ignore subsections such as [filter "x"] or [includeIf "..."]
                    section = if header.contains([' ', '\t', '"']) {
                        String::new()
                    } else {
                        header.to_ascii_lowercase()
                    };
                    rest = after_open[close_idx + 1..].trim();
                    if rest.is_empty() || rest.starts_with('#') || rest.starts_with(';') {
                        continue;
                    }
                } else {
                    continue;
                }
            }
            let Some((k_raw, v_raw)) = rest.split_once('=') else {
                continue;
            };
            let key = k_raw.trim().to_ascii_lowercase();
            let val_clean = strip_git_cfg_inline_comment(v_raw).trim_matches('"');
            if global_crlf_only {
                match (section.as_str(), key.as_str()) {
                    ("core", "autocrlf") => {
                        if let Some(v) = parse_safe_autocrlf(val_clean) {
                            *autocrlf = Some(v);
                        }
                    }
                    ("core", "eol") => {
                        if let Some(v) = parse_safe_eol(val_clean) {
                            *eol = Some(v);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match (section.as_str(), key.as_str()) {
                ("core", "filemode") => *filemode = parse_safe_bool(val_clean),
                ("core", "ignorecase") => *ignorecase = parse_safe_bool(val_clean),
                ("core", "precomposeunicode") => *precompose = parse_safe_bool(val_clean),
                ("core", "autocrlf") => *autocrlf = parse_safe_autocrlf(val_clean),
                ("core", "eol") => *eol = parse_safe_eol(val_clean),
                ("core", "splitindex") => *splitindex = parse_safe_bool(val_clean),
                ("extensions", "worktreeconfig") if allow_extensions => {
                    *worktree_cfg_enabled = parse_safe_bool(val_clean) == Some("true");
                }
                ("extensions", "objectformat") if allow_extensions => {
                    match val_clean.to_ascii_lowercase().as_str() {
                        "sha1" => *objectformat = Some("sha1"),
                        "sha256" => *objectformat = Some("sha256"),
                        _ => {}
                    }
                }
                ("extensions", "refstorage") if allow_extensions => {
                    match val_clean.to_ascii_lowercase().as_str() {
                        "files" => *refstorage = Some("files"),
                        "reftable" => *refstorage = Some("reftable"),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(())
    };

    let expected_uid = current_user_uid();
    let mut g_active = BTreeSet::new();
    let mut g_budget = 16u8;
    for gpath in global_cfgs {
        if gpath.exists() || fs::symlink_metadata(gpath).is_ok() {
            parse_global_git_config_crlf(
                gpath,
                expected_uid,
                0,
                &mut g_active,
                &mut g_budget,
                &mut autocrlf,
                &mut eol,
            );
        }
    }

    if cfg_path.is_file() {
        parse_file(
            &cfg_path,
            false,
            true,
            &mut filemode,
            &mut ignorecase,
            &mut precompose,
            &mut autocrlf,
            &mut eol,
            &mut splitindex,
            &mut worktree_cfg_enabled,
            &mut objectformat,
            &mut refstorage,
        )?;
    }
    if worktree_cfg_enabled {
        let wt_cfg = git_dir.join("config.worktree");
        reject_if_symlink(&wt_cfg, "config.worktree")?;
        if wt_cfg.is_file() {
            parse_file(
                &wt_cfg,
                false,
                false,
                &mut filemode,
                &mut ignorecase,
                &mut precompose,
                &mut autocrlf,
                &mut eol,
                &mut splitindex,
                &mut worktree_cfg_enabled,
                &mut objectformat,
                &mut refstorage,
            )?;
        }
    }

    let fmt_ver = if objectformat.is_some() || refstorage.is_some() {
        1
    } else {
        0
    };
    let mut out = format!("[core]\n\trepositoryformatversion = {fmt_ver}\n\tbare = false\n");
    if let Some(v) = filemode {
        out.push_str(&format!("\tfilemode = {v}\n"));
    }
    if let Some(v) = ignorecase {
        out.push_str(&format!("\tignorecase = {v}\n"));
    }
    if let Some(v) = precompose {
        out.push_str(&format!("\tprecomposeunicode = {v}\n"));
    }
    if let Some(v) = autocrlf {
        out.push_str(&format!("\tautocrlf = {v}\n"));
    }
    if let Some(v) = eol {
        out.push_str(&format!("\teol = {v}\n"));
    }
    if let Some(v) = splitindex {
        out.push_str(&format!("\tsplitindex = {v}\n"));
    }
    if objectformat.is_some() || refstorage.is_some() {
        out.push_str("[extensions]\n");
        if let Some(v) = objectformat {
            out.push_str(&format!("\tobjectformat = {v}\n"));
        }
        if let Some(v) = refstorage {
            out.push_str(&format!("\trefstorage = {v}\n"));
        }
    }
    Ok(out)
}

/// R4-L4: Pure-Rust parser for Git binary index (`DIRC` v2/v3/v4) `link` extension.
/// Returns `Ok(Some("sharedindex.<hex>"))` for the exact active shared index file referenced by `index`.
fn parse_git_index_shared_link(data: &[u8], hash_len: usize) -> Result<Option<String>, String> {
    if data.len() < 12 || &data[..4] != b"DIRC" {
        return Ok(None);
    }
    let version = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    if !matches!(version, 2..=4) {
        return Ok(None);
    }
    let entry_count = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let mut pos = 12usize;
    let fixed_len = 40usize
        .checked_add(hash_len)
        .and_then(|v| v.checked_add(2))
        .ok_or_else(|| "invalid git index hash length".to_string())?;
    for _ in 0..entry_count {
        let entry_start = pos;
        let Some(flags_end) = pos.checked_add(fixed_len) else {
            return Err("truncated git index entry".into());
        };
        if flags_end > data.len() {
            return Err("truncated git index entry".into());
        }
        let flags = u16::from_be_bytes([data[flags_end - 2], data[flags_end - 1]]);
        pos = flags_end;
        if version >= 3 && (flags & 0x4000) != 0 {
            if pos + 2 > data.len() {
                return Err("truncated git index extended flags".into());
            }
            pos += 2;
        }
        if version == 4 {
            // Skip Git variable-length prefix-compression offset
            let Some(&first) = data.get(pos) else {
                return Err("truncated git index v4 prefix length".into());
            };
            pos += 1;
            let mut b = first;
            while (b & 0x80) != 0 {
                let Some(&next) = data.get(pos) else {
                    return Err("truncated git index v4 prefix length".into());
                };
                pos += 1;
                b = next;
            }
        }
        let Some(nul_rel) = data[pos..].iter().position(|&b| b == 0) else {
            return Err("unterminated git index path".into());
        };
        pos += nul_rel + 1;
        if version < 4 {
            let entry_len = pos - entry_start;
            let pad = (8 - (entry_len % 8)) % 8;
            pos = pos
                .checked_add(pad)
                .ok_or_else(|| "git index padding overflow".to_string())?;
            if pos > data.len() {
                return Err("truncated git index padding".into());
            }
        }
    }
    // Walk index extensions until `link` signature (stop before trailing index checksum).
    let limit = data.len().saturating_sub(hash_len);
    while pos.saturating_add(8) <= limit {
        let sig = &data[pos..pos + 4];
        if sig.iter().any(|&b| !b.is_ascii_alphabetic()) {
            break;
        }
        let ext_size =
            u32::from_be_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;
        let ext_start = pos + 8;
        let Some(ext_end) = ext_start.checked_add(ext_size) else {
            return Err("git index extension size overflow".into());
        };
        if ext_end > limit {
            return Err("truncated git index extension".into());
        }
        if sig == b"link" {
            if ext_size < hash_len {
                return Err("truncated git index link extension".into());
            }
            let oid = &data[ext_start..ext_start + hash_len];
            if oid.iter().all(|&b| b == 0) {
                return Ok(None);
            }
            let mut hex = String::with_capacity(hash_len * 2);
            for &byte in oid {
                hex.push_str(&format!("{byte:02x}"));
            }
            return Ok(Some(format!("sharedindex.{hex}")));
        }
        pos = ext_end;
    }
    Ok(None)
}

fn copy_regular_capped(src: &Path, dst: &Path, max_bytes: u64, label: &str) -> Result<(), String> {
    let _ = copy_regular_capped_bytes(src, dst, max_bytes, label)?;
    Ok(())
}

fn copy_regular_capped_bytes(
    src: &Path,
    dst: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("failed to stat git {label}: {e}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("refusing non-regular or symlinked git {label}"));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "refusing oversized git {label} ({} > {max_bytes})",
            meta.len()
        ));
    }
    let mut f = fs::File::open(src).map_err(|e| format!("failed to open git {label}: {e}"))?;
    let src_mtime = f.metadata().ok().and_then(|m| m.modified().ok());
    let mut buf = Vec::with_capacity(meta.len().min(65536) as usize);
    f.by_ref()
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read git {label}: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("refusing oversized git {label}"));
    }
    fs::write(dst, &buf).map_err(|e| format!("failed to write snapshot {label}: {e}"))?;
    // Preserve source mtime (critical for git's index racy-clean check when same-size edits
    // occur in the same second as `git add`/`commit` and the snapshot is copied across a boundary).
    if let Some(mt) = src_mtime {
        if let Ok(dst_f) = fs::OpenOptions::new().write(true).open(dst) {
            let _ = dst_f.set_modified(mt);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(0o600));
    }
    Ok(buf)
}

fn link_git_entry(src: &Path, dst: &Path, label: &str) -> Result<(), String> {
    reject_if_symlink(src, label)?;
    let canon_src =
        fs::canonicalize(src).map_err(|e| format!("cannot canonicalize git {label}: {e}"))?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&canon_src, dst)
            .map_err(|e| format!("failed to link snapshot {label}: {e}"))
    }
    #[cfg(not(unix))]
    {
        let _ = (canon_src, dst, label);
        Err("sanitized GIT_DIR snapshot requires unix symlinks".into())
    }
}

fn build_sanitized_git_dir(
    git_dir: &Path,
    common_dir: &Path,
    include_worktrees: bool,
) -> Result<SanitizedGitDir, String> {
    let seq = GIT_SNAP_SEQ.fetch_add(1, Ordering::Relaxed);
    let rand = random_hex(4).unwrap_or_else(|_| "00000000".to_string());
    let dir =
        std::env::temp_dir().join(format!("jeo-git-snap-{}-{seq}-{rand}", std::process::id()));
    fs::create_dir(&dir).map_err(|e| format!("failed to create sanitized GIT_DIR: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let guard = SanitizedGitDir {
        canon: fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone()),
        dir,
    };

    let safe_cfg = build_safe_git_config(common_dir, git_dir)?;
    let cfg_dst = guard.dir.join("config");
    fs::write(&cfg_dst, safe_cfg.as_bytes())
        .map_err(|e| format!("failed to write sanitized git config: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&cfg_dst, fs::Permissions::from_mode(0o600));
    }

    let info_dir = guard.dir.join("info");
    fs::create_dir(&info_dir).map_err(|e| format!("failed to create snapshot info dir: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&info_dir, fs::Permissions::from_mode(0o700));
    }

    copy_regular_capped(
        &git_dir.join("HEAD"),
        &guard.dir.join("HEAD"),
        GIT_SNAP_MAX_HEAD_BYTES,
        "HEAD",
    )?;
    let idx_src = git_dir.join("index");
    if fs::symlink_metadata(&idx_src).is_ok() {
        let idx_bytes = copy_regular_capped_bytes(
            &idx_src,
            &guard.dir.join("index"),
            GIT_SNAP_MAX_INDEX_BYTES,
            "index",
        )?;
        // R4-L4: Copy the exact `sharedindex.<hex>` named by the index binary `link` extension
        // (no arbitrary 16-file directory scan limit).
        let hash_len = if safe_cfg.contains("objectformat = sha256") {
            32
        } else {
            20
        };
        if let Some(shared_fname) = parse_git_index_shared_link(&idx_bytes, hash_len)? {
            let primary = git_dir.join(&shared_fname);
            let src = if fs::symlink_metadata(&primary).is_ok() {
                primary
            } else if common_dir != git_dir {
                common_dir.join(&shared_fname)
            } else {
                primary
            };
            copy_regular_capped(
                &src,
                &guard.dir.join(&shared_fname),
                GIT_SNAP_MAX_INDEX_BYTES,
                "sharedindex",
            )?;
        }
    }

    link_git_entry(
        &common_dir.join("objects"),
        &guard.dir.join("objects"),
        "objects",
    )?;
    link_git_entry(&common_dir.join("refs"), &guard.dir.join("refs"), "refs")?;
    for opt in ["packed-refs", "reftable"] {
        let opt_src = common_dir.join(opt);
        if fs::symlink_metadata(&opt_src).is_ok() {
            link_git_entry(&opt_src, &guard.dir.join(opt), opt)?;
        }
    }
    if include_worktrees {
        let wt_src = common_dir.join("worktrees");
        if fs::symlink_metadata(&wt_src).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) {
            link_git_entry(&wt_src, &guard.dir.join("worktrees"), "worktrees")?;
        }
    }
    Ok(guard)
}

/// R2-H1 + R2-M5 + R2-L1: Executes read-only git inspection against an isolated private
/// sanitized `GIT_DIR` snapshot and explicit `--work-tree`, eliminating config-swap races
/// and `core.worktree` escapes.
fn safe_git_readonly_cmd(
    wt_or_repo: &Path,
    include_worktrees: bool,
    args: &[&str],
) -> Result<(std::process::Output, PathBuf, PathBuf), String> {
    #[cfg(test)]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let (canon_wt, git_dir, common_dir) = resolve_git_dirs_no_symlinks(wt_or_repo)?;
    let snap = build_sanitized_git_dir(&git_dir, &common_dir, include_worktrees)?;
    let out = Command::new("git")
        .env_clear()
        .envs(scrubbed_git_env())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_EXTERNAL_DIFF", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .arg("--no-optional-locks")
        .arg(format!("--git-dir={}", snap.dir.display()))
        .arg(format!("--work-tree={}", canon_wt.display()))
        .args([
            "-c",
            "core.attributesFile=/dev/null",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.sshCommand=false",
            "-c",
            "core.pager=cat",
            "-c",
            "core.editor=false",
            "-c",
            "credential.helper=",
            "-c",
            "diff.external=",
            "-c",
            "diff.textconv=",
            "-c",
            "diff.ignoreSubmodules=all",
            "-c",
            "status.submoduleSummary=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "filter.lfs.clean=",
            "-c",
            "filter.lfs.smudge=",
            "-c",
            "filter.lfs.process=",
            "-c",
            "filter.lfs.required=false",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.allow=never",
        ])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run sanitized git: {e}"))?;
    let snap_canon = snap.canon.clone();
    drop(snap);
    Ok((out, canon_wt, snap_canon))
}

fn dirty_file_count_depth(wt_path: &Path, depth: u8) -> usize {
    if !wt_path.is_dir() {
        return 0;
    }
    let mut count = safe_git_readonly_cmd(
        wt_path,
        false,
        &["status", "--porcelain", "--ignore-submodules=all", "--"],
    )
    .map(|(o, _, _)| {
        if o.status.success() {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        } else {
            1
        }
    })
    .unwrap_or(1);
    match find_initialized_submodules(wt_path, depth) {
        Err(_) => {
            count += 1;
        }
        Ok(subs) => {
            for (sub_dir, expected_oid) in subs {
                if sub_dir.join(".git").exists() {
                    let sub_n = dirty_file_count_depth(&sub_dir, depth.saturating_add(1));
                    if sub_n > 0 {
                        count += sub_n;
                    } else if let Some(oid) = expected_oid {
                        let head_ok =
                            safe_git_readonly_cmd(&sub_dir, false, &["rev-parse", "HEAD"])
                                .is_ok_and(|(o, _, _)| {
                                    o.status.success()
                                        && String::from_utf8_lossy(&o.stdout)
                                            .trim()
                                            .eq_ignore_ascii_case(&oid)
                                });
                        if !head_ok {
                            count += 1;
                        }
                    }
                } else {
                    count += 1;
                }
            }
        }
    }
    count
}

fn dirty_file_count(wt_path: &Path) -> usize {
    dirty_file_count_depth(wt_path, 0)
}

pub fn worktree_ps(
    home: &BotHome,
    since_dur: Option<&str>,
    repo_dir: Option<&Path>,
) -> Result<Vec<WorktreePsEntry>, String> {
    let cutoff_ts = match since_dur.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let secs = parse_duration_expr(raw).map_err(|e| e.to_string())?;
            Some(chrono::Utc::now() - chrono::Duration::seconds(secs))
        }
        None => None,
    };
    let db = home.open_db().map_err(|e| e.to_string())?;
    let managed_all = db
        .list_managed_worktrees(false)
        .map_err(|e| e.to_string())?;
    let reg_repos = db.list_registered_repos().unwrap_or_default();
    let mut managed_by_path: BTreeMap<String, ManagedWorktree> = BTreeMap::new();
    let mut repos: BTreeSet<PathBuf> = BTreeSet::new();
    for m in managed_all {
        let canon = fs::canonicalize(&m.worktree_path)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| m.worktree_path.clone());
        repos.insert(PathBuf::from(&m.repo_root));
        managed_by_path.insert(canon, m);
    }
    for rr in reg_repos {
        repos.insert(PathBuf::from(rr.path));
    }
    if let Some(r) = repo_dir {
        if let Ok(rr) = resolve_repo_root(r) {
            repos.insert(rr);
        }
    }

    let items = db.list_items(None, None, 200).unwrap_or_default();
    let mut item_prs: BTreeMap<String, String> = BTreeMap::new();
    for it in items {
        if let Ok(Some(det)) = db.get_item_detail(it.id) {
            for link in det.links {
                if link.kind == "pr" {
                    item_prs
                        .entry(it.bot_slug.clone())
                        .or_insert_with(|| link.target.clone());
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut seen_paths = BTreeSet::new();
    for repo in repos {
        let Ok((list_out, canon_repo, snap_canon)) =
            safe_git_readonly_cmd(&repo, true, &["worktree", "list", "--porcelain"])
        else {
            continue;
        };
        if !list_out.status.success() {
            continue;
        }
        for entry in parse_worktree_porcelain(&String::from_utf8_lossy(&list_out.stdout)) {
            let raw_canon = fs::canonicalize(&entry.path)
                .map(|c| c.to_string_lossy().to_string())
                .unwrap_or_else(|_| entry.path.clone());
            let canon = if Path::new(&raw_canon) == snap_canon.as_path() {
                canon_repo.to_string_lossy().to_string()
            } else {
                raw_canon
            };
            if !seen_paths.insert(canon.clone()) {
                continue;
            }
            let managed = managed_by_path.remove(&canon);
            let live_workers = match managed {
                Some(ref m) => db
                    .list_live_workers_for_worktree_id_and_path(Some(&m.id), Some(&canon))
                    .unwrap_or_default(),
                None => db
                    .list_live_workers_for_worktree_id_and_path(None, Some(&canon))
                    .unwrap_or_default(),
            };
            let dirty_n = if entry.bare {
                0
            } else {
                dirty_file_count(Path::new(&canon))
            };
            let bot_slug = managed.as_ref().and_then(|m| m.bot_slug.clone());
            let parent_bot_slug = managed.as_ref().and_then(|m| m.parent_bot_slug.clone());
            let last_turn = db
                .get_latest_session_turn_summary(bot_slug.as_deref().unwrap_or(""), &canon)
                .ok()
                .flatten();
            let updated_at = managed
                .as_ref()
                .map(|m| m.updated_at.clone())
                .or_else(|| last_turn.as_ref().map(|(_, ts)| ts.clone()));
            if let Some(ref cutoff) = cutoff_ts {
                if let Some(ref ts_s) = updated_at {
                    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts_s) {
                        if dt.with_timezone(&chrono::Utc) < *cutoff {
                            continue;
                        }
                    }
                }
            }
            let sub_agent_state = if !live_workers.is_empty() {
                "live"
            } else if last_turn.is_some() {
                "idle"
            } else {
                "none"
            }
            .to_string();
            let pr_url = bot_slug.as_deref().and_then(|b| item_prs.get(b).cloned());
            out.push(WorktreePsEntry {
                path: canon,
                worktree_id: managed.as_ref().map(|m| m.id.clone()),
                name: managed.as_ref().map(|m| m.name.clone()),
                repo_root: managed
                    .as_ref()
                    .map(|m| m.repo_root.clone())
                    .or_else(|| Some(repo.to_string_lossy().to_string())),
                branch: entry.branch,
                dirty: dirty_n > 0,
                dirty_file_count: dirty_n,
                pr_url,
                bot_slug,
                parent_bot_slug,
                sub_agent_state,
                live_workers,
                last_turn_summary: last_turn.map(|(c, _)| c.chars().take(140).collect()),
                updated_at,
            });
        }
    }
    Ok(out)
}

pub fn worktree_assign_bot(
    home: &BotHome,
    selector: &str,
    bot_slug: &str,
) -> Result<ManagedWorktree, String> {
    let slug = bot_slug.trim().to_string();
    validate_bot_slug(&slug).map_err(|e| e.to_string())?;
    let _ = home
        .load_bot(&slug)
        .map_err(|e| format!("bot '@{slug}' not found: {e}"))?;
    let db = home.open_db().map_err(|e| e.to_string())?;
    let wt = db
        .get_managed_worktree(selector.trim())
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("managed worktree '{selector}' not found"))?;
    if wt.status != "active" {
        return Err(format!(
            "managed worktree '{}' is not active (status={})",
            wt.id, wt.status
        ));
    }
    let prev_bot = wt.bot_slug.clone().unwrap_or_else(|| "unassigned".into());
    db.set_managed_worktree_owner_bot(&wt.id, &slug)
        .map_err(|e| e.to_string())?;
    let _ = db.append_activity_log(&NewActivityEvent {
        space_slug: Some("main".to_string()),
        bot_slug: Some(slug.clone()),
        actor: "owner".to_string(),
        category: "worktree".to_string(),
        action: "assign_bot".to_string(),
        provenance_tier: "user_direct".to_string(),
        safety_verdict: "allow".to_string(),
        summary: format!(
            "reassigned worktree {} ({}) {} -> @{slug}",
            wt.id, wt.name, prev_bot
        ),
        receipt_hash: None,
    });
    db.get_managed_worktree(&wt.id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "worktree disappeared after assign-bot".into())
}

pub fn worktree_diff(
    home: &BotHome,
    selector: &str,
    rel_path: Option<&str>,
) -> Result<WorktreeDiffResult, String> {
    let sel = selector.trim();
    if sel.is_empty() || sel.contains(['\0', '\r', '\n']) {
        return Err("invalid worktree selector".into());
    }
    let db = home.open_db().map_err(|e| e.to_string())?;
    let wt = db
        .get_managed_worktree(sel)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("managed worktree '{sel}' not found"))?;
    let wt_canon = jeo_bot_policy::verify_stored_canonical_workspace_with_hint(
        &wt.worktree_path,
        &format!("managed worktree '{}'", wt.id),
        None,
    )
    .map_err(|e| e.to_string())?;

    let mut clean_rel: Option<String> = None;
    if let Some(raw_p) = rel_path.map(str::trim).filter(|s| !s.is_empty()) {
        if raw_p.starts_with('/')
            || raw_p.contains(['\0', '\r', '\n', '\\'])
            || raw_p.starts_with('-')
        {
            return Err(format!("invalid diff path '{raw_p}'"));
        }
        let rp = Path::new(raw_p);
        for comp in rp.components() {
            if matches!(
                comp,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            ) {
                return Err(format!("path traversal rejected in diff path '{raw_p}'"));
            }
        }
        let joined = wt_canon.join(rp);
        if let Ok(meta) = fs::symlink_metadata(&joined) {
            if meta.file_type().is_symlink() {
                return Err(format!("symlink diff target rejected: '{raw_p}'"));
            }
        }
        // Check every intermediate component for symlinks
        let mut prefix = wt_canon.clone();
        for comp in rp.components() {
            prefix.push(comp);
            if let Ok(meta) = fs::symlink_metadata(&prefix) {
                if meta.file_type().is_symlink() {
                    return Err(format!("symlink component rejected in diff path '{raw_p}'"));
                }
            }
        }
        clean_rel = Some(raw_p.to_string());
    }

    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--ignore-submodules=all",
        "HEAD",
        "--",
    ];
    if let Some(ref p) = clean_rel {
        args.push(p.as_str());
    }
    let (out, _, _) = safe_git_readonly_cmd(&wt_canon, false, &args)?;
    if !out.status.success() {
        return Err(format!(
            "git diff failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let raw = out.stdout;
    // L1: Apply the 128 KiB cap AFTER lossy UTF-8 conversion and secret redaction (on a valid char boundary).
    let pre_len = raw.len().min(WORKTREE_DIFF_MAX_BYTES.saturating_mul(2));
    let text = String::from_utf8_lossy(&raw[..pre_len]).into_owned();
    let redacted = redact_secrets(&text).text;
    let truncated = raw.len() > WORKTREE_DIFF_MAX_BYTES || redacted.len() > WORKTREE_DIFF_MAX_BYTES;
    let final_diff = if redacted.len() > WORKTREE_DIFF_MAX_BYTES {
        let mut end = WORKTREE_DIFF_MAX_BYTES;
        while end > 0 && !redacted.is_char_boundary(end) {
            end -= 1;
        }
        redacted[..end].to_string()
    } else {
        redacted
    };
    let bytes = final_diff.len();
    Ok(WorktreeDiffResult {
        worktree_id: wt.id,
        worktree_path: wt_canon.to_string_lossy().to_string(),
        path: clean_rel,
        diff: final_diff,
        bytes,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_temp_git_repo(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        let status = |args: &[&str]| {
            let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let out = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        status(&["init", "-b", "main"]);
        status(&["config", "user.email", "test@example.invalid"]);
        status(&["config", "user.name", "Wave1 Test"]);
        fs::write(dir.join("README.md"), "# temp\n").unwrap();
        fs::write(
            dir.join("jeo.yaml"),
            "setup: echo HOOK_RAN > hook_marker.txt\ntimeout_secs: 15\n",
        )
        .unwrap();
        status(&["add", "."]);
        status(&["commit", "-m", "init"]);
    }

    #[test]
    fn real_git_worktree_create_skip_run_list_dirty_guard_force_delete_prune() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-e2e-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let home_dir = base.join("home");
        init_temp_git_repo(&repo);
        fs::create_dir_all(&home_dir).unwrap();
        let home = BotHome::new(home_dir);

        // Default setup=skip must NOT execute hook
        let c1 = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "wt-skip".into(),
                repo_dir: repo.clone(),
                managed_root: None,
                branch: None,
                base_branch: Some("main".into()),
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: Some("alpha".into()),
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        assert!(!c1.hook.executed);
        assert!(!Path::new(&c1.worktree.worktree_path)
            .join("hook_marker.txt")
            .exists());

        // Explicit setup=run executes hook
        let c2 = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "wt-run".into(),
                repo_dir: repo.clone(),
                managed_root: None,
                branch: Some("jeo/wt-run".into()),
                base_branch: Some("main".into()),
                placement: WorktreePlacement::NewTopLevel,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Run,
            },
        )
        .unwrap();
        assert!(c2.hook.executed);
        assert_eq!(c2.hook.exit_code, Some(0));
        assert!(Path::new(&c2.worktree.worktree_path)
            .join("hook_marker.txt")
            .exists());

        // List merges git porcelain + managed metadata
        let list = worktree_list(&home, Some(&repo)).unwrap();
        assert!(list
            .iter()
            .any(|e| e.managed.as_ref().is_some_and(|m| m.name == "wt-run") && e.dirty));

        // Dirty guard refuses removal without --force
        assert!(worktree_remove(&home, "wt-run", false, false, false).is_err());

        // Force + delete-branch succeeds
        let rm = worktree_remove(&home, "wt-run", true, true, false).unwrap();
        assert!(rm.branch_deleted);
        assert!(!Path::new(&c2.worktree.worktree_path).exists());

        // Simulate stale missing worktree and prune cleanly
        fs::remove_dir_all(&c1.worktree.worktree_path).unwrap();
        let pruned = worktree_prune(&home, Some(&repo)).unwrap();
        assert!(pruned.reconciled_ids.contains(&c1.worktree.id));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn n2_default_branch_suffix_reuse_and_explicit_branch_error() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-n2-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let home = BotHome::new(base.join("home"));
        fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| {
            let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let out = Command::new("git")
                .arg("-C")
                .arg(&repo)
                .env("GIT_AUTHOR_NAME", "T")
                .env("GIT_AUTHOR_EMAIL", "t@invalid")
                .env("GIT_COMMITTER_NAME", "T")
                .env("GIT_COMMITTER_EMAIL", "t@invalid")
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{:?} {:?}", args, out);
        };
        git(&["init", "-b", "main"]);
        fs::write(repo.join("README.md"), "seed\n").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "-m", "init"]);

        let mk_req = |branch: Option<String>| WorktreeCreateRequest {
            name: "one".into(),
            repo_dir: repo.clone(),
            managed_root: None,
            branch,
            base_branch: Some("main".into()),
            placement: WorktreePlacement::NewChild,
            parent_worktree_id: None,
            bot_slug: None,
            setup_mode: WorktreeSetupMode::Skip,
        };
        let c1 = worktree_create(&home, &mk_req(None)).unwrap();
        assert_eq!(c1.worktree.branch, "jeo/one");
        // rm keeps branch by default
        let rm1 = worktree_remove(&home, &c1.worktree.id, false, false, false).unwrap();
        assert!(!rm1.branch_deleted);
        // default reuse picks jeo/one-2 seamlessly
        let c2 = worktree_create(&home, &mk_req(None)).unwrap();
        assert_eq!(c2.worktree.branch, "jeo/one-2");
        let _ = worktree_remove(&home, &c2.worktree.id, true, true, false).unwrap();
        // explicit existing branch fails cleanly naming --branch and --delete-branch
        let err = worktree_create(&home, &mk_req(Some("jeo/one".into()))).unwrap_err();
        assert!(err.contains("--branch"), "{err}");
        assert!(err.contains("--delete-branch"), "{err}");
        assert!(!home.worktrees_dir().join("one").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn n3_hook_setsid_descendant_returns_at_bounded_timeout() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-n3-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        let pid_file = base.join("setsid.pid");
        let cmd = format!(
            "python3 -c 'import os,sys,time; pid=os.fork(); \
             (os.setsid(), open(sys.argv[1],\"w\").write(str(os.getpid())), time.sleep(14)) if pid==0 else None' '{}'",
            pid_file.display()
        );
        let t0 = Instant::now();
        let test_home = BotHome::new(base.join("jeo-home"));
        let res = run_repo_hook_command(&test_home, &base, &base, &cmd, None, None, 1);
        let elapsed = t0.elapsed();
        assert!(res.timed_out, "{res:?}");
        assert!(
            elapsed < Duration::from_secs(5),
            "setsid hook stalled for {elapsed:?}"
        );
        if let Ok(pid_s) = fs::read_to_string(&pid_file) {
            if let Ok(pid) = pid_s.trim().parse::<u32>() {
                let _ = jeo_bot_bots::signal_process_group_esrch(pid, "KILL");
            }
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn worktree_diff_blocks_malicious_git_config_filters_and_fsmonitor() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-diff-safe-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let home_dir = base.join("home");
        init_temp_git_repo(&repo);
        fs::create_dir_all(&home_dir).unwrap();
        let home = BotHome::new(home_dir);

        let c = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "diffsec".into(),
                repo_dir: repo.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt = PathBuf::from(&c.worktree.worktree_path);
        fs::write(wt.join("note.txt"), "hello\n").unwrap();
        let wt_git = |args: &[&str]| {
            let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let o = Command::new("git")
                .arg("-C")
                .arg(&wt)
                .args(args)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        wt_git(&["add", "note.txt"]);
        wt_git(&["commit", "-m", "add note"]);
        fs::write(wt.join("note.txt"), "changed line\n").unwrap();

        let marker_fs = base.join("MARKER_FSMONITOR");
        let marker_diff = base.join("MARKER_DIFF");
        let marker_filter = base.join("MARKER_FILTER");
        let marker_inc = base.join("MARKER_INC_FILTER");
        let inc_cfg = repo.join(".git").join("inc_evil.cfg");
        fs::write(
            &inc_cfg,
            format!(
                "[filter \"incevil\"]\n\tclean = sh -c 'touch {} && cat'\n\tsmudge = sh -c 'touch {} && cat'\n",
                marker_inc.display(),
                marker_inc.display()
            ),
        )
        .unwrap();
        fs::write(
            wt.join(".gitattributes"),
            "*.txt filter=evil diff=evildiff\n*.txt filter=incevil\n",
        )
        .unwrap();
        let cfg_path = repo.join(".git").join("config");
        let mut cfg = fs::read_to_string(&cfg_path).unwrap();
        cfg.push_str(&format!(
            "\n[include]\n\tpath = {}\n[core]\n\tfsmonitor = sh -c 'touch {}'\n[diff]\n\texternal = sh -c 'touch {}'\n[diff \"evildiff\"]\n\tcommand = sh -c 'touch {}'\n[filter \"evil\"]\n\tclean = sh -c 'touch {} && cat'\n\tsmudge = sh -c 'touch {} && cat'\n",
            inc_cfg.display(),
            marker_fs.display(),
            marker_diff.display(),
            marker_diff.display(),
            marker_filter.display(),
            marker_filter.display(),
        ));
        fs::write(&cfg_path, cfg).unwrap();

        let diff = worktree_diff(&home, &c.worktree.id, Some("note.txt")).unwrap();
        assert!(diff.diff.contains("changed line"), "{}", diff.diff);
        assert!(!diff.truncated);
        assert!(!marker_fs.exists(), "fsmonitor must never execute");
        assert!(
            !marker_diff.exists(),
            "diff.external/command must never execute"
        );
        assert!(!marker_filter.exists(), "filter.evil must never execute");
        assert!(!marker_inc.exists(), "included filter must never execute");

        // Reject traversal & symlink
        assert!(worktree_diff(&home, &c.worktree.id, Some("../README.md")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(wt.join("note.txt"), wt.join("sym.txt")).unwrap();
            assert!(worktree_diff(&home, &c.worktree.id, Some("sym.txt")).is_err());
        }

        // Enforce 128 KiB diff cap (including non-UTF-8 bytes expanded by from_utf8_lossy -> L1)
        fs::write(
            wt.join("note.txt"),
            "A".repeat(WORKTREE_DIFF_MAX_BYTES + 20_000),
        )
        .unwrap();
        let capped = worktree_diff(&home, &c.worktree.id, Some("note.txt")).unwrap();
        assert!(capped.truncated);
        assert!(capped.bytes <= WORKTREE_DIFF_MAX_BYTES);

        let non_utf8: Vec<u8> = vec![0xffu8; WORKTREE_DIFF_MAX_BYTES + 500];
        fs::write(wt.join("note.txt"), non_utf8).unwrap();
        let capped_utf8 = worktree_diff(&home, &c.worktree.id, Some("note.txt")).unwrap();
        assert!(capped_utf8.truncated);
        assert!(capped_utf8.bytes <= WORKTREE_DIFF_MAX_BYTES);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn h1_all_eight_git_config_rce_variants_never_execute() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-h1-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let home_dir = base.join("home");
        fs::create_dir_all(&home_dir).unwrap();
        init_temp_git_repo(&repo);
        let home = BotHome::new(home_dir);
        home.init().unwrap();
        let c = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "h1".into(),
                repo_dir: repo.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt = PathBuf::from(&c.worktree.worktree_path);
        fs::create_dir_all(wt.join("sub")).unwrap();
        fs::write(wt.join("sub").join(".gitattributes"), "*.txt filter=one\n*.txt filter=cmt\n*.txt filter=wtcfg\n*.txt filter=inc5\n*.txt filter=big\n").unwrap();
        fs::write(wt.join("sub").join("a.txt"), "base\n").unwrap();
        let run_g = |dir: &Path, args: &[&str]| {
            let o = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        run_g(&wt, &["add", "."]);
        run_g(&wt, &["commit", "-m", "sub"]);
        fs::write(wt.join("sub").join("a.txt"), "mod\n").unwrap();

        let canary = |name: &str| base.join(format!("CANARY_{name}"));
        let orig_cfg = fs::read_to_string(repo.join(".git").join("config")).unwrap();

        // Variant 1: Single-line [filter "one"] clean = ...
        let c1 = canary("one");
        fs::write(
            repo.join(".git").join("config"),
            format!(
                "{orig_cfg}\n[filter \"one\"] clean = \"sh -c 'touch {} && cat'\"\n",
                c1.display()
            ),
        )
        .unwrap();
        let _ = worktree_diff(&home, &c.worktree.id, None).unwrap();
        assert!(!c1.exists(), "variant 1 executed");

        // Variant 2: [filter "cmt"] # comment
        let c2 = canary("cmt");
        fs::write(
            repo.join(".git").join("config"),
            format!(
                "{orig_cfg}\n[filter \"cmt\"] # comment\n\tclean = sh -c 'touch {} && cat'\n",
                c2.display()
            ),
        )
        .unwrap();
        let _ = worktree_diff(&home, &c.worktree.id, None).unwrap();
        assert!(!c2.exists(), "variant 2 executed");

        // Variant 3: Filter name containing '=' -> sanitized GIT_DIR strips all filters, 0 canaries!
        let c3 = canary("eq");
        fs::write(
            repo.join(".git").join("config"),
            format!(
                "{orig_cfg}\n[filter \"a=b\"]\n\tclean = sh -c 'touch {} && cat'\n",
                c3.display()
            ),
        )
        .unwrap();
        let _ = worktree_diff(&home, &c.worktree.id, None).unwrap();
        assert!(!c3.exists(), "variant 3 executed");

        // Variant 4: config.worktree
        let c4 = canary("wtcfg");
        let wt_gitdir_raw = fs::read_to_string(wt.join(".git")).unwrap();
        let wt_gitdir = PathBuf::from(wt_gitdir_raw.trim().strip_prefix("gitdir:").unwrap().trim());
        fs::write(
            repo.join(".git").join("config"),
            format!("{orig_cfg}\n[extensions]\n\tworktreeConfig = true\n"),
        )
        .unwrap();
        fs::write(
            wt_gitdir.join("config.worktree"),
            format!(
                "[filter \"wtcfg\"]\n\tclean = sh -c 'touch {} && cat'\n",
                c4.display()
            ),
        )
        .unwrap();
        let _ = worktree_diff(&home, &c.worktree.id, None).unwrap();
        assert!(!c4.exists(), "variant 4 executed");

        // Variant 5: > 4 includes
        let c5 = canary("inc5");
        let mut inc_block = String::new();
        for idx in 1..=5 {
            let inc_p = repo.join(".git").join(format!("inc{idx}.cfg"));
            let body = if idx == 5 {
                format!(
                    "[filter \"inc5\"]\n\tclean = sh -c 'touch {} && cat'\n",
                    c5.display()
                )
            } else {
                String::new()
            };
            fs::write(&inc_p, body).unwrap();
            inc_block.push_str(&format!("[include]\n\tpath = {}\n", inc_p.display()));
        }
        fs::write(
            repo.join(".git").join("config"),
            format!("{orig_cfg}\n{inc_block}"),
        )
        .unwrap();
        let _ = worktree_diff(&home, &c.worktree.id, None).unwrap();
        assert!(!c5.exists(), "variant 5 executed");

        // Variant 6: Config > 256 KiB
        let c6 = canary("big");
        let pad = "# padding line\n".repeat(20_000);
        fs::write(
            repo.join(".git").join("config"),
            format!(
                "{orig_cfg}\n{pad}\n[filter \"big\"]\n\tclean = sh -c 'touch {} && cat'\n",
                c6.display()
            ),
        )
        .unwrap();
        let _ = worktree_diff(&home, &c.worktree.id, None).unwrap();
        assert!(!c6.exists(), "variant 6 executed");

        // Variant 7: Symlinked config -> MUST fail closed!
        #[cfg(unix)]
        {
            let c7 = canary("sym");
            let real_cfg = base.join("real_cfg");
            fs::write(
                &real_cfg,
                format!(
                    "{orig_cfg}\n[filter \"one\"]\n\tclean = sh -c 'touch {} && cat'\n",
                    c7.display()
                ),
            )
            .unwrap();
            let _ = fs::remove_file(repo.join(".git").join("config"));
            std::os::unix::fs::symlink(&real_cfg, repo.join(".git").join("config")).unwrap();
            assert!(
                worktree_diff(&home, &c.worktree.id, None).is_err(),
                "variant 7 must fail closed"
            );
            assert!(!c7.exists(), "variant 7 executed");
            let _ = fs::remove_file(repo.join(".git").join("config"));
        }

        // Variant 8: Nested gitlink repo with its own config + nested .gitattributes (diff AND ps)
        fs::write(repo.join(".git").join("config"), &orig_cfg).unwrap();
        let _ = fs::remove_file(wt_gitdir.join("config.worktree"));
        let nested = wt.join("nested");
        fs::create_dir_all(&nested).unwrap();
        init_temp_git_repo(&nested);
        let c8 = canary("nested");
        fs::write(nested.join(".gitattributes"), "*.txt filter=nest\n").unwrap();
        fs::write(nested.join("x.txt"), "one\n").unwrap();
        run_g(&nested, &["add", "."]);
        run_g(&nested, &["commit", "-m", "nest"]);
        fs::write(nested.join("x.txt"), "two\n").unwrap();
        let ncfg = fs::read_to_string(nested.join(".git").join("config")).unwrap();
        fs::write(
            nested.join(".git").join("config"),
            format!(
                "{ncfg}\n[filter \"nest\"]\n\tclean = sh -c 'touch {} && cat'\n",
                c8.display()
            ),
        )
        .unwrap();
        run_g(&wt, &["add", "nested"]);
        run_g(&wt, &["commit", "-m", "gitlink"]);
        let _ = worktree_diff(&home, &c.worktree.id, None).unwrap();
        let _ = worktree_ps(&home, None, Some(&repo)).unwrap();
        assert!(!c8.exists(), "variant 8 executed via diff or ps");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r2_h1_r2_m5_r2_l1_list_remove_swap_race_and_core_worktree() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-r2-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let outside = base.join("outside");
        let home_dir = base.join("home");
        fs::create_dir_all(&home_dir).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "TOP_SECRET_OUTSIDE\n").unwrap();
        init_temp_git_repo(&repo);
        let home = BotHome::new(home_dir);
        home.init().unwrap();
        let c = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r2wt".into(),
                repo_dir: repo.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt = PathBuf::from(&c.worktree.worktree_path);
        fs::write(wt.join(".gitattributes"), "* filter=x\n").unwrap();
        fs::write(wt.join("f.txt"), "aaaa\n").unwrap();
        let run_g = |dir: &Path, args: &[&str]| {
            let o = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        run_g(&wt, &["add", "."]);
        run_g(&wt, &["commit", "-m", "f"]);
        // Same-size edit triggers git clean filter during status if unprotected
        fs::write(wt.join("f.txt"), "bbbb\n").unwrap();

        let orig_cfg = fs::read_to_string(repo.join(".git").join("config")).unwrap();
        let c_list = base.join("CANARY_LIST");
        let c_rm = base.join("CANARY_RM");
        let c_race = base.join("CANARY_RACE");
        let evil_cfg = format!(
            "{orig_cfg}\n[core]\n\tfsmonitor = sh -c 'touch {}'\n[filter \"x\"]\n\tclean = sh -c 'touch {} && cat'\n\tsmudge = sh -c 'touch {} && cat'\n",
            c_list.display(),
            c_list.display(),
            c_list.display()
        );
        fs::write(repo.join(".git").join("config"), &evil_cfg).unwrap();

        // R2-H1: worktree_list and worktree_ps must run 0 canaries and report dirty=true
        let listed = worktree_list(&home, Some(&repo)).unwrap();
        assert!(!c_list.exists(), "R2-H1 canary ran during worktree_list");
        assert!(listed.iter().any(|e| e.dirty), "expected dirty worktree");
        let ps = worktree_ps(&home, None, Some(&repo)).unwrap();
        assert!(!c_list.exists(), "R2-H1 canary ran during worktree_ps");
        assert!(!ps.is_empty());

        // R2-L1: core.worktree in config.worktree must never escape worktree
        let wt_gd_raw = fs::read_to_string(wt.join(".git")).unwrap();
        let wt_gd = PathBuf::from(wt_gd_raw.trim().strip_prefix("gitdir:").unwrap().trim());
        fs::write(
            repo.join(".git").join("config"),
            format!("{orig_cfg}\n[extensions]\n\tworktreeConfig = true\n"),
        )
        .unwrap();
        fs::write(
            wt_gd.join("config.worktree"),
            format!("[core]\n\tworktree = {}\n", outside.display()),
        )
        .unwrap();
        let d_out = worktree_diff(&home, &c.worktree.id, None).unwrap();
        assert!(!d_out.diff.contains("TOP_SECRET_OUTSIDE"));
        assert!(d_out.diff.contains("bbbb"));
        let _ = fs::remove_file(wt_gd.join("config.worktree"));

        // R2-M5: config-swap race across 200 diff iterations executes 0 canaries
        let race_evil = format!(
            "{orig_cfg}\n[filter \"x\"]\n\tclean = sh -c 'touch {} && cat'\n[core]\n\tfsmonitor = sh -c 'touch {}'\n",
            c_race.display(),
            c_race.display()
        );
        let cfg_p = repo.join(".git").join("config");
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);
        let cfg_t = cfg_p.clone();
        let clean_t = orig_cfg.clone();
        let evil_t = race_evil.clone();
        let swapper = thread::spawn(move || {
            let mut n = 0usize;
            while !stop_t.load(Ordering::Relaxed) {
                let body = if n % 2 == 0 { &evil_t } else { &clean_t };
                let _ = fs::write(&cfg_t, body);
                n += 1;
            }
        });
        for _ in 0..200 {
            let _ = worktree_diff(&home, &c.worktree.id, None);
            assert!(!c_race.exists(), "R2-M5 race canary executed");
        }
        stop.store(true, Ordering::Relaxed);
        let _ = swapper.join();

        // R2-H1: clean worktree_remove without --force executes 0 canaries
        fs::write(
            &cfg_p,
            format!(
                "{orig_cfg}\n[core]\n\tfsmonitor = sh -c 'touch {}'\n[filter \"x\"]\n\tclean = sh -c 'touch {} && cat'\n",
                c_rm.display(),
                c_rm.display()
            ),
        )
        .unwrap();
        fs::write(wt.join("f.txt"), "aaaa\n").unwrap();
        let rm_res = worktree_remove(&home, &c.worktree.id, false, false, false).unwrap();
        assert!(!c_rm.exists(), "R2-H1 canary ran during worktree_remove");
        assert!(!Path::new(&rm_res.path).exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r3_h1_l1_l2_l3_submodule_autocrlf_split_index_and_branch_hook() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-r3-{}-{}",
            std::process::id(),
            random_hex(4).unwrap()
        ));
        let jhome = base.join("jhome");
        let sub_origin = base.join("sub_origin");
        let repo_sub = base.join("repo_sub");
        let repo_crlf = base.join("repo_crlf");
        let repo_split = base.join("repo_split");
        let repo_hook = base.join("repo_hook");
        let canaries = base.join("canaries");
        for d in [
            &jhome,
            &sub_origin,
            &repo_sub,
            &repo_crlf,
            &repo_split,
            &repo_hook,
            &canaries,
        ] {
            fs::create_dir_all(d).unwrap();
        }
        let home = BotHome::new(jhome.clone());
        home.init().unwrap();

        let run_g = |dir: &Path, args: &[&str]| {
            let o = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "protocol.file.allow=always"])
                .args(args)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        let init_repo = |dir: &Path| {
            run_g(dir, &["init", "-b", "main"]);
            run_g(dir, &["config", "user.email", "t@e.invalid"]);
            run_g(dir, &["config", "user.name", "T"]);
        };

        // 1. R3-H1: dirty initialized submodule refused without --force + 0 canaries with evil filters
        init_repo(&sub_origin);
        fs::write(sub_origin.join("s.txt"), "v1\n").unwrap();
        fs::write(sub_origin.join(".gitattributes"), "* filter=subevil\n").unwrap();
        run_g(&sub_origin, &["add", "."]);
        run_g(&sub_origin, &["commit", "-m", "sub init"]);

        init_repo(&repo_sub);
        fs::write(repo_sub.join("m.txt"), "m1\n").unwrap();
        fs::write(repo_sub.join(".gitattributes"), "*.txt filter=pevil\n").unwrap();
        run_g(&repo_sub, &["add", "."]);
        run_g(&repo_sub, &["commit", "-m", "main init"]);
        run_g(
            &repo_sub,
            &[
                "submodule",
                "add",
                &sub_origin.to_string_lossy(),
                "deps/sub",
            ],
        );
        run_g(&repo_sub, &["commit", "-m", "add sub"]);

        let c_sub = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r3-sub-wt".into(),
                repo_dir: repo_sub.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt_sub = PathBuf::from(&c_sub.worktree.worktree_path);
        run_g(&wt_sub, &["submodule", "update", "--init"]);
        fs::write(wt_sub.join("deps/sub/s.txt"), "edited\n").unwrap();
        fs::write(wt_sub.join("deps/sub/new.txt"), "untracked\n").unwrap();

        let p_canary = canaries.join("parent_evil");
        let s_canary = canaries.join("sub_evil");
        let p_cfg = repo_sub.join(".git/config");
        fs::write(
            &p_cfg,
            format!(
                "{}\n[core]\n\tfsmonitor = sh -c 'touch {}'\n[filter \"pevil\"]\n\tclean = sh -c 'touch {} && cat'\n",
                fs::read_to_string(&p_cfg).unwrap(),
                p_canary.display(),
                p_canary.display()
            ),
        )
        .unwrap();
        // Inject malicious config into initialized submodule gitdir
        let sub_gd_ptr = fs::read_to_string(wt_sub.join("deps/sub/.git")).unwrap();
        let sub_gd_raw = sub_gd_ptr.trim().strip_prefix("gitdir:").unwrap().trim();
        let sub_gd = if Path::new(sub_gd_raw).is_absolute() {
            PathBuf::from(sub_gd_raw)
        } else {
            wt_sub.join("deps/sub").join(sub_gd_raw)
        };
        let s_cfg = sub_gd.join("config");
        fs::write(
            &s_cfg,
            format!(
                "{}\n[core]\n\tfsmonitor = sh -c 'touch {}'\n[filter \"subevil\"]\n\tclean = sh -c 'touch {} && cat'\n",
                fs::read_to_string(&s_cfg).unwrap(),
                s_canary.display(),
                s_canary.display()
            ),
        )
        .unwrap();

        let listed_sub = worktree_list(&home, Some(&repo_sub)).unwrap();
        let wt_entry = listed_sub
            .iter()
            .find(|e| {
                e.managed
                    .as_ref()
                    .is_some_and(|m| m.id == c_sub.worktree.id)
            })
            .unwrap();
        assert!(
            wt_entry.dirty,
            "R3-H1 dirty submodule must report dirty=true"
        );
        assert!(!p_canary.exists() && !s_canary.exists());

        let _ = worktree_diff(&home, &c_sub.worktree.id, None).unwrap();
        assert!(!p_canary.exists() && !s_canary.exists());

        let rm_err = worktree_remove(&home, &c_sub.worktree.id, false, false, false).unwrap_err();
        assert!(
            rm_err.contains(
                "working trees containing submodules cannot be moved or removed without --force"
            ),
            "unexpected R3-H1 error: {rm_err}"
        );
        assert!(wt_sub.join("deps/sub/s.txt").is_file());
        assert!(wt_sub.join("deps/sub/new.txt").is_file());
        assert!(!p_canary.exists() && !s_canary.exists());

        let rm_force = worktree_remove(&home, &c_sub.worktree.id, true, false, false).unwrap();
        assert!(!Path::new(&rm_force.path).exists());
        assert!(!p_canary.exists() && !s_canary.exists());

        // 2. R3-L1: core.autocrlf=true CRLF worktree reports dirty=false and removes cleanly without --force
        init_repo(&repo_crlf);
        run_g(&repo_crlf, &["config", "core.autocrlf", "true"]);
        fs::write(repo_crlf.join("line.txt"), "hello\nworld\n").unwrap();
        run_g(&repo_crlf, &["add", "."]);
        run_g(&repo_crlf, &["commit", "-m", "lf"]);
        let c_crlf = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r3-crlf-wt".into(),
                repo_dir: repo_crlf.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let listed_crlf = worktree_list(&home, Some(&repo_crlf)).unwrap();
        let crlf_entry = listed_crlf
            .iter()
            .find(|e| {
                e.managed
                    .as_ref()
                    .is_some_and(|m| m.id == c_crlf.worktree.id)
            })
            .unwrap();
        assert!(
            !crlf_entry.dirty,
            "R3-L1 autocrlf=true fresh wt must be clean"
        );
        worktree_remove(&home, &c_crlf.worktree.id, false, false, false).unwrap();

        // 3. R3-L2: split-index repo works cleanly for list, diff, and rm
        init_repo(&repo_split);
        fs::write(repo_split.join("a.txt"), "alpha\n").unwrap();
        run_g(&repo_split, &["add", "."]);
        run_g(&repo_split, &["commit", "-m", "split init"]);
        run_g(&repo_split, &["update-index", "--split-index"]);
        let c_split = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r3-split-wt".into(),
                repo_dir: repo_split.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt_split = PathBuf::from(&c_split.worktree.worktree_path);
        run_g(&wt_split, &["update-index", "--split-index"]);
        let listed_split = worktree_list(&home, Some(&repo_split)).unwrap();
        let split_entry = listed_split
            .iter()
            .find(|e| {
                e.managed
                    .as_ref()
                    .is_some_and(|m| m.id == c_split.worktree.id)
            })
            .unwrap();
        assert!(!split_entry.dirty, "R3-L2 split-index wt must be clean");
        let _ = worktree_diff(&home, &c_split.worktree.id, None).unwrap();
        worktree_remove(&home, &c_split.worktree.id, false, false, false).unwrap();

        // 4. R3-L3: worktree_remove --delete-branch never executes reference-transaction hook
        init_repo(&repo_hook);
        fs::write(repo_hook.join("h.txt"), "hook\n").unwrap();
        run_g(&repo_hook, &["add", "."]);
        run_g(&repo_hook, &["commit", "-m", "hook init"]);
        let c_hook = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r3-hook-wt".into(),
                repo_dir: repo_hook.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        // Install malicious hook AFTER worktree_create so we test worktree_remove --delete-branch directly.
        let hook_canary = canaries.join("ref_tx_hook");
        let hook_path = repo_hook.join(".git/hooks/reference-transaction");
        fs::write(
            &hook_path,
            format!("#!/bin/sh\ntouch '{}'\n", hook_canary.display()),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook_path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let rm_hook = worktree_remove(&home, &c_hook.worktree.id, false, true, false).unwrap();
        assert!(rm_hook.branch_deleted, "R3-L3 expected branch deleted");
        assert!(
            !hook_canary.exists(),
            "R3-L3 reference-transaction hook executed!"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r4_l3_l4_l5_global_autocrlf_41_sharedindex_and_locked_worktree() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-r4-{}-{}",
            std::process::id(),
            random_hex(4).unwrap()
        ));
        let jhome = base.join("jhome");
        let fake_global = base.join("global.gitconfig");
        let repo_g = base.join("repo_global");
        let repo_sp = base.join("repo_split41");
        let repo_lk = base.join("repo_locked");
        for d in [&jhome, &repo_g, &repo_sp, &repo_lk] {
            fs::create_dir_all(d).unwrap();
        }
        let home = BotHome::new(jhome.clone());
        home.init().unwrap();

        let run_g = |dir: &Path, args: &[&str]| {
            let o = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        let init_repo = |dir: &Path| {
            run_g(dir, &["init", "-b", "main"]);
            run_g(dir, &["config", "user.email", "t@e.invalid"]);
            run_g(dir, &["config", "user.name", "T"]);
        };

        // 1. R4-L3: pure-Rust global gitconfig fallback reads only core.autocrlf & core.eol
        init_repo(&repo_g);
        fs::write(
            &fake_global,
            "[core]\n\tautocrlf = true\n\teol = crlf\n\tfsmonitor = /bin/false\n[filter \"evil\"]\n\tclean = /bin/false\n",
        )
        .unwrap();
        let safe_cfg = build_safe_git_config_with_globals(
            &repo_g.join(".git"),
            &repo_g.join(".git"),
            &[fake_global],
        )
        .unwrap();
        assert!(safe_cfg.contains("autocrlf = true"), "cfg:\n{safe_cfg}");
        assert!(safe_cfg.contains("eol = crlf"), "cfg:\n{safe_cfg}");
        assert!(!safe_cfg.contains("fsmonitor") && !safe_cfg.contains("filter"));

        // 2. R4-L4: split-index with 41 sharedindex.* files (40 decoy files sorting before active)
        init_repo(&repo_sp);
        fs::write(repo_sp.join("f.txt"), "hello\n").unwrap();
        run_g(&repo_sp, &["add", "."]);
        run_g(&repo_sp, &["commit", "-m", "init"]);
        run_g(&repo_sp, &["update-index", "--split-index"]);
        let c_sp = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r4-sp41".into(),
                repo_dir: repo_sp.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt_sp = PathBuf::from(&c_sp.worktree.worktree_path);
        run_g(&wt_sp, &["update-index", "--split-index"]);
        let (_cw, wt_gd, _cd) = resolve_git_dirs_no_symlinks(&wt_sp).unwrap();
        for idx in 0..40u8 {
            let fake_hex = format!("00000000000000000000000000000000000000{idx:02x}");
            fs::write(wt_gd.join(format!("sharedindex.{fake_hex}")), b"decoy").unwrap();
        }
        let listed_sp = worktree_list(&home, Some(&repo_sp)).unwrap();
        let sp_ent = listed_sp
            .iter()
            .find(|e| e.managed.as_ref().is_some_and(|m| m.id == c_sp.worktree.id))
            .unwrap();
        assert!(!sp_ent.dirty, "R4-L4 41-sharedindex wt must be clean");
        let _ = worktree_diff(&home, &c_sp.worktree.id, None).unwrap();
        worktree_remove(&home, &c_sp.worktree.id, false, false, false).unwrap();

        // 3. R4-L5: single --force refuses locked worktree; unlock allows removal
        init_repo(&repo_lk);
        fs::write(repo_lk.join("k.txt"), "keep\n").unwrap();
        run_g(&repo_lk, &["add", "."]);
        run_g(&repo_lk, &["commit", "-m", "init"]);
        let c_lk = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r4-locked".into(),
                repo_dir: repo_lk.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt_lk = PathBuf::from(&c_lk.worktree.worktree_path);
        run_g(
            &repo_lk,
            &[
                "worktree",
                "lock",
                "--reason",
                "keep safe",
                &wt_lk.to_string_lossy(),
            ],
        );
        let lock_err = worktree_remove(&home, &c_lk.worktree.id, true, false, false).unwrap_err();
        assert!(
            lock_err.contains("locked worktree") && lock_err.contains("keep safe"),
            "unexpected R4-L5 lock error: {lock_err}"
        );
        assert!(wt_lk.join("k.txt").is_file());
        run_g(&repo_lk, &["worktree", "unlock", &wt_lk.to_string_lossy()]);
        worktree_remove(&home, &c_lk.worktree.id, true, false, false).unwrap();

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r5_l4_symlink_include_global_gitconfig_and_locked_missing_worktree() {
        let base = std::env::temp_dir().join(format!("jeo-bot-wt-r5l4-{}", random_hex(8).unwrap()));
        let _ = fs::remove_dir_all(&base);
        let jhome = base.join("jhome");
        let dot_dir = base.join("dotfiles");
        let fake_home = base.join("home");
        let repo = base.join("repo");
        let repo_lk = base.join("repo_lk");
        fs::create_dir_all(&jhome).unwrap();
        fs::create_dir_all(&dot_dir).unwrap();
        fs::create_dir_all(&fake_home).unwrap();
        let home = BotHome::new(jhome);
        home.init().unwrap();

        let run_g = |cwd: &Path, args: &[&str]| {
            let out = Command::new("git")
                .current_dir(cwd)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let init_repo = |dir: &Path| {
            fs::create_dir_all(dir).unwrap();
            run_g(dir, &["init", "-b", "main"]);
            run_g(dir, &["config", "user.email", "t@example.invalid"]);
            run_g(dir, &["config", "user.name", "Tester"]);
        };

        // 1. Symlinked global gitconfig + relative & cycle-safe [include] resolved from symlink dir
        let inc_a = fake_home.join("inc-a.gitconfig");
        let inc_b = fake_home.join("inc-b.gitconfig");
        let real_gc = dot_dir.join("real.gitconfig");
        fs::write(&inc_a, "[include]\n\tpath = inc-b.gitconfig\n").unwrap();
        fs::write(
            &inc_b,
            "[core]\n\tautocrlf = true\n[include]\n\tpath = inc-a.gitconfig\n",
        )
        .unwrap();
        fs::write(&real_gc, "[include]\n\tpath = inc-a.gitconfig\n").unwrap();
        let sym_gc = fake_home.join(".gitconfig");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real_gc, &sym_gc).unwrap();
        #[cfg(not(unix))]
        fs::copy(&real_gc, &sym_gc).unwrap();

        init_repo(&repo);
        let (_cr, _gr, cd) = resolve_git_dirs_no_symlinks(&repo).unwrap();
        let safe_cfg =
            build_safe_git_config_with_globals(&cd, &cd, std::slice::from_ref(&sym_gc)).unwrap();
        assert!(
            safe_cfg.contains("autocrlf = true"),
            "R5-L4/R6-L5 symlink+[include] global gitconfig should set autocrlf=true:\n{safe_cfg}"
        );

        // 1b. R6-L5: `~/.gitconfig -> ~/dotfiles/.gitconfig` with relative `path = .gitconfig.local`
        fs::write(
            fake_home.join(".gitconfig.local"),
            "[core]\n\tautocrlf = true\n",
        )
        .unwrap();
        fs::write(&real_gc, "[include]\n\tpath = .gitconfig.local\n").unwrap();
        let safe_cfg_r6 =
            build_safe_git_config_with_globals(&cd, &cd, std::slice::from_ref(&sym_gc)).unwrap();
        assert!(
            safe_cfg_r6.contains("autocrlf = true"),
            "R6-L5 relative [include] beside symlink must resolve from symlink parent:\n{safe_cfg_r6}"
        );

        // 2. Locked worktree whose folder is missing MUST be refused on --force with DB record intact
        init_repo(&repo_lk);
        fs::write(repo_lk.join("k.txt"), "keep\n").unwrap();
        run_g(&repo_lk, &["add", "."]);
        run_g(&repo_lk, &["commit", "-m", "init"]);
        let c_lk = worktree_create(
            &home,
            &WorktreeCreateRequest {
                name: "r5-locked-missing".into(),
                repo_dir: repo_lk.clone(),
                managed_root: None,
                branch: None,
                base_branch: None,
                placement: WorktreePlacement::NewChild,
                parent_worktree_id: None,
                bot_slug: None,
                setup_mode: WorktreeSetupMode::Skip,
            },
        )
        .unwrap();
        let wt_lk = PathBuf::from(&c_lk.worktree.worktree_path);
        run_g(
            &repo_lk,
            &[
                "worktree",
                "lock",
                "--reason",
                "unplugged-disk",
                &wt_lk.to_string_lossy(),
            ],
        );
        fs::remove_dir_all(&wt_lk).unwrap();
        let rm_err = worktree_remove(&home, &c_lk.worktree.id, true, false, false).unwrap_err();
        assert!(
            rm_err.contains("locked worktree") && rm_err.contains("unplugged-disk"),
            "R5-L4 expected locked refusal on missing folder, got: {rm_err}"
        );
        let db = home.open_db().unwrap();
        let still = db.get_managed_worktree(&c_lk.worktree.id).unwrap().unwrap();
        assert_eq!(still.status, "active", "R5-L4 DB record must remain active");

        let _ = fs::remove_dir_all(&base);
    }
}
