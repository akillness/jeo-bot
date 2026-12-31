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
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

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
    let out = git_cmd(repo_dir, &["rev-parse", "--show-toplevel"])?;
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

fn is_worktree_dirty(wt_path: &Path) -> bool {
    if !wt_path.is_dir() {
        return false;
    }
    git_cmd(wt_path, &["status", "--porcelain", "--"])
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false)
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
        let Ok(out) = git_cmd(&repo, &["worktree", "list", "--porcelain"]) else {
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
            let canon = fs::canonicalize(&p)
                .map(|c| c.to_string_lossy().to_string())
                .unwrap_or_else(|_| p.clone());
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
    let dirty = is_worktree_dirty(&wt_path);
    if dirty && !force {
        return Err(format!(
            "refusing to remove dirty worktree '{}'; pass --force to override",
            wt.name
        ));
    }

    let repo_root = PathBuf::from(&wt.repo_root);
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
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push("--");
        args.push(&wt.worktree_path);
        let rm_out = git_cmd(&repo_root, &args)?;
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
        let b_out = git_cmd(&repo_root, &["branch", flag, "--", &valid_branch])?;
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
            if let Ok(out) = git_cmd(&repo, &["worktree", "prune"]) {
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

/// Discovers `[filter "<name>"]` and `[diff "<name>"]` sections directly from a repo's
/// `.git/config` in pure Rust so we can explicitly blank every custom clean/smudge/process/
/// command/textconv hook before running `git`.
fn collect_git_config_blank_overrides(repo_dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = vec![
        "core.fsmonitor=false".into(),
        "core.sshCommand=false".into(),
        "core.pager=cat".into(),
        "core.hooksPath=/dev/null".into(),
        "core.attributesFile=/dev/null".into(),
        "core.autocrlf=false".into(),
        "diff.external=".into(),
        "diff.textconv=".into(),
        "filter.lfs.clean=".into(),
        "filter.lfs.smudge=".into(),
        "filter.lfs.process=".into(),
        "protocol.ext.allow=never".into(),
        "protocol.allow=never".into(),
    ];
    let mut cfg_paths = Vec::new();
    let mut attr_paths = vec![repo_dir.join(".gitattributes")];
    let dot_git = repo_dir.join(".git");
    if dot_git.is_dir() {
        cfg_paths.push(dot_git.join("config"));
        attr_paths.push(dot_git.join("info").join("attributes"));
    } else if dot_git.is_file() {
        if let Ok(raw) = fs::read_to_string(&dot_git) {
            if let Some(gd) = raw.lines().find_map(|l| l.trim().strip_prefix("gitdir:")) {
                let gd_path = PathBuf::from(gd.trim());
                let resolved = if gd_path.is_absolute() {
                    gd_path
                } else {
                    repo_dir.join(gd_path)
                };
                cfg_paths.push(resolved.join("config"));
                attr_paths.push(resolved.join("info").join("attributes"));
                if let Ok(cd) = fs::read_to_string(resolved.join("commondir")) {
                    let cd_trim = cd.trim();
                    if !cd_trim.is_empty() {
                        let common = resolved.join(cd_trim);
                        cfg_paths.push(common.join("config"));
                        attr_paths.push(common.join("info").join("attributes"));
                    }
                }
            }
        }
    }
    let mut seen_filters = BTreeSet::new();
    let mut seen_diffs = BTreeSet::new();
    let mut included_count = 0usize;
    let mut cfg_idx = 0usize;
    while cfg_idx < cfg_paths.len() {
        let cfg = cfg_paths[cfg_idx].clone();
        cfg_idx += 1;
        let Ok(meta) = fs::symlink_metadata(&cfg) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 256 * 1024 {
            continue;
        }
        let Ok(text) = fs::read_to_string(&cfg) else {
            continue;
        };
        let mut in_include_section = false;
        let cfg_parent = cfg.parent().map(Path::to_path_buf);
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with('[') && t.ends_with(']') {
                let inner = &t[1..t.len() - 1];
                let sec_head = inner.split_whitespace().next().unwrap_or("");
                in_include_section = sec_head.eq_ignore_ascii_case("include")
                    || sec_head.eq_ignore_ascii_case("includeif");
                let Some((section, rest)) = inner.split_once(char::is_whitespace) else {
                    continue;
                };
                let sec_l = section.trim().to_ascii_lowercase();
                let name = rest.trim().trim_matches('"').trim();
                if name.is_empty() || name.contains(['=', '\n', '\r', '\0']) {
                    continue;
                }
                if sec_l == "filter" && seen_filters.insert(name.to_string()) {
                    out.push(format!("filter.{name}.clean="));
                    out.push(format!("filter.{name}.smudge="));
                    out.push(format!("filter.{name}.process="));
                    out.push(format!("filter.{name}.required=false"));
                } else if sec_l == "diff" && seen_diffs.insert(name.to_string()) {
                    out.push(format!("diff.{name}.command="));
                    out.push(format!("diff.{name}.textconv="));
                }
                continue;
            }
            if in_include_section && included_count < 4 {
                if let Some((k, v)) = t.split_once('=') {
                    if k.trim().eq_ignore_ascii_case("path") {
                        let raw_inc = v.trim().trim_matches('"').trim();
                        if !raw_inc.is_empty() && !raw_inc.starts_with('~') {
                            let inc_p = PathBuf::from(raw_inc);
                            let resolved_inc = if inc_p.is_absolute() {
                                inc_p
                            } else if let Some(ref parent) = cfg_parent {
                                parent.join(inc_p)
                            } else {
                                repo_dir.join(inc_p)
                            };
                            if !cfg_paths.contains(&resolved_inc) {
                                cfg_paths.push(resolved_inc);
                                included_count += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    // Also scan .gitattributes and .git/info/attributes for filter=<name> and diff=<name>
    for attr in attr_paths {
        let Ok(meta) = fs::symlink_metadata(&attr) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 256 * 1024 {
            continue;
        }
        let Ok(text) = fs::read_to_string(&attr) else {
            continue;
        };
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            for tok in t.split_whitespace().skip(1) {
                if let Some(name) = tok.strip_prefix("filter=") {
                    let clean = name.trim();
                    if !clean.is_empty()
                        && !clean.contains(['=', '\n', '\r', '\0'])
                        && seen_filters.insert(clean.to_string())
                    {
                        out.push(format!("filter.{clean}.clean="));
                        out.push(format!("filter.{clean}.smudge="));
                        out.push(format!("filter.{clean}.process="));
                        out.push(format!("filter.{clean}.required=false"));
                    }
                } else if let Some(name) = tok.strip_prefix("diff=") {
                    let clean = name.trim();
                    if !clean.is_empty()
                        && !clean.contains(['=', '\n', '\r', '\0'])
                        && seen_diffs.insert(clean.to_string())
                    {
                        out.push(format!("diff.{clean}.command="));
                        out.push(format!("diff.{clean}.textconv="));
                    }
                }
            }
        }
    }
    out
}

fn safe_git_cmd(repo: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    #[cfg(test)]
    let _io_write = jeo_bot_ai::test_http_spawn_rwlock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let overrides = collect_git_config_blank_overrides(repo);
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

fn dirty_file_count(wt_path: &Path) -> usize {
    if !wt_path.is_dir() {
        return 0;
    }
    safe_git_cmd(wt_path, &["status", "--porcelain", "--"])
        .map(|o| {
            if o.status.success() {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count()
            } else {
                0
            }
        })
        .unwrap_or(0)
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
        let Ok(list_out) = safe_git_cmd(&repo, &["worktree", "list", "--porcelain"]) else {
            continue;
        };
        if !list_out.status.success() {
            continue;
        }
        for entry in parse_worktree_porcelain(&String::from_utf8_lossy(&list_out.stdout)) {
            let canon = fs::canonicalize(&entry.path)
                .map(|c| c.to_string_lossy().to_string())
                .unwrap_or_else(|_| entry.path.clone());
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
        "HEAD",
        "--",
    ];
    if let Some(ref p) = clean_rel {
        args.push(p.as_str());
    }
    let out = safe_git_cmd(&wt_canon, &args)?;
    if !out.status.success() {
        return Err(format!(
            "git diff failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let raw = out.stdout;
    let truncated = raw.len() > WORKTREE_DIFF_MAX_BYTES;
    let slice = if truncated {
        &raw[..WORKTREE_DIFF_MAX_BYTES]
    } else {
        &raw[..]
    };
    let text = String::from_utf8_lossy(slice).to_string();
    let redacted = redact_secrets(&text).text;
    let bytes = redacted.len();
    Ok(WorktreeDiffResult {
        worktree_id: wt.id,
        worktree_path: wt_canon.to_string_lossy().to_string(),
        path: clean_rel,
        diff: redacted,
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

        // Enforce 128 KiB diff cap
        fs::write(
            wt.join("note.txt"),
            "A".repeat(WORKTREE_DIFF_MAX_BYTES + 20_000),
        )
        .unwrap();
        let capped = worktree_diff(&home, &c.worktree.id, Some("note.txt")).unwrap();
        assert!(capped.truncated);
        assert!(capped.bytes <= WORKTREE_DIFF_MAX_BYTES);

        let _ = fs::remove_dir_all(&base);
    }
}
