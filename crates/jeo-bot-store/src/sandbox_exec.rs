//! Shared OS sandbox spawn helper (H3, H4, H5, M6, M7, M8, L7).
//!
//! Used uniformly by workers (`--wait` AND detached/daemon), worktree hooks, Look-Around,
//! automations, MCP stdio, plugin workers, AI CLI/ACP spawns, and headless browser:
//! - Passes macOS Seatbelt profile inline via `sandbox-exec -p <profile>` (ZERO `.sb` files on disk!).
//! - Allocates a unique per-run `0700` temp directory outside `$JEO_BOT_HOME` and sets child `TMPDIR`.
//! - Fails closed on invalid `JEO_BOT_SANDBOX_MODE`/`JEO_BOT_SANDBOX_EGRESS` typos (`M6`).
//! - Refuses workspaces equal to or containing `$JEO_BOT_HOME` (`M7`).
//! - Adds linked git worktree write roots so `git add`/`commit` work under `Enforce` (`M8`).

use crate::{ensure_private_dir, random_hex, BotHome};
use jeo_bot_policy::{
    detect_git_linked_worktree_grants, normalize_stored_canonical_path,
    parse_env_sandbox_egress_opt, parse_env_sandbox_mode, plan_sandbox_execution,
    resolve_canonical_for_sandbox, validate_and_resolve_workspace_paths, validate_bot_slug,
    SandboxError, SandboxPlan, SandboxSpec,
};
use jeo_bot_types::{SandboxDriverKind, SandboxEgressPolicy, SandboxMode};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Removes the per-run sandbox temp directory when dropped (unless transferred to a detached wrapper).
#[derive(Debug)]
pub struct SandboxTempDirGuard(Option<PathBuf>);

impl SandboxTempDirGuard {
    pub fn path(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    /// Disarms drop cleanup and returns the temp dir path so a detached wrapper can delete it on exit.
    pub fn into_path_for_detached(mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for SandboxTempDirGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_dir_all(p);
        }
    }
}

#[derive(Debug)]
pub struct PreparedSandboxCommand {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// M-1 + L-1: Canonical validated workspace path (callers MUST use this for `current_dir`).
    pub workspace: PathBuf,
    pub temp_dir: PathBuf,
    pub temp_dir_guard: SandboxTempDirGuard,
    pub plan: SandboxPlan,
}

fn sandbox_mode_rank(mode: SandboxMode) -> u8 {
    match mode {
        SandboxMode::Off => 0,
        SandboxMode::Advisory => 1,
        SandboxMode::Auto => 2,
        SandboxMode::Enforce => 3,
    }
}

fn egress_policy_rank(policy: SandboxEgressPolicy) -> u8 {
    match policy {
        SandboxEgressPolicy::Allow => 0,
        SandboxEgressPolicy::LoopbackOnly => 1,
        SandboxEgressPolicy::Deny => 2,
    }
}

/// L-7: Returns the stricter of two `SandboxEgressPolicy` values (`Deny > LoopbackOnly > Allow`).
pub fn stricter_egress(a: SandboxEgressPolicy, b: SandboxEgressPolicy) -> SandboxEgressPolicy {
    if egress_policy_rank(a) >= egress_policy_rank(b) {
        a
    } else {
        b
    }
}

fn stricter_mode(a: Option<SandboxMode>, b: Option<SandboxMode>) -> Option<SandboxMode> {
    match (a, b) {
        (Some(x), Some(y)) => {
            if sandbox_mode_rank(x) >= sandbox_mode_rank(y) {
                Some(x)
            } else {
                Some(y)
            }
        }
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

/// M-6 + L-7: Fail-closed Space sandbox resolver shared across all spawn paths.
/// - Checks explicit `space_slug` or `JEO_BOT_SPACE`: validates slug, opens DB (propagates errors),
///   fails closed if the space does not exist, and preserves `Enforce` even on archived spaces.
/// - ALSO checks explicit `bot_slug` or `JEO_BOT_TURN_SLUG` against ALL spaces (including
///   archived ones!) and returns the STRICTER mode (`Enforce > Auto > Advisory > Off`) so a weaker
///   `--space weak` (`off`) can NEVER downgrade an `enforce` bot space (`L-7`).
pub fn resolve_sandbox_mode_for_home(
    home_root: &Path,
    bot_slug: Option<&str>,
    space_slug: Option<&str>,
) -> Result<Option<SandboxMode>, SandboxError> {
    let env_space = std::env::var("JEO_BOT_SPACE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let eff_space = space_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(env_space);

    let env_bot = std::env::var("JEO_BOT_TURN_SLUG")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let eff_bot = bot_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(env_bot);

    let mut explicit_space_mode: Option<SandboxMode> = None;
    if let Some(sp_raw) = eff_space {
        let sp_lower = sp_raw.to_ascii_lowercase();
        validate_bot_slug(&sp_lower)
            .map_err(|e| SandboxError::InvalidConfig(format!("invalid space '{sp_raw}': {e}")))?;
        let db = BotHome::new(home_root.to_path_buf())
            .open_db()
            .map_err(|e| {
                SandboxError::InvalidConfig(format!(
                    "failed to open state DB for space '{sp_lower}': {e}"
                ))
            })?;
        let rec = db
            .get_space(&sp_lower)
            .map_err(|e| {
                SandboxError::InvalidConfig(format!("failed to query space '{sp_lower}': {e}"))
            })?
            .ok_or_else(|| SandboxError::InvalidConfig(format!("unknown space '{sp_lower}'")))?;
        explicit_space_mode = Some(rec.sandbox_mode);
    }

    let mut bot_space_mode: Option<SandboxMode> = None;
    if let Some(bot_raw) = eff_bot {
        if home_root.join("state.db").exists() {
            let bot_lower = bot_raw.to_ascii_lowercase();
            let db = BotHome::new(home_root.to_path_buf())
                .open_db()
                .map_err(|e| {
                    SandboxError::InvalidConfig(format!(
                        "failed to open state DB for bot '{bot_lower}': {e}"
                    ))
                })?;
            // Include archived spaces so archiving an `enforce` space NEVER downgrades its bot!
            let spaces = db.list_spaces(true).map_err(|e| {
                SandboxError::InvalidConfig(format!(
                    "failed to list spaces for bot '{bot_lower}': {e}"
                ))
            })?;
            bot_space_mode = spaces
                .into_iter()
                .filter(|s| {
                    s.default_bot
                        .as_deref()
                        .is_some_and(|b| b.eq_ignore_ascii_case(&bot_lower))
                })
                .map(|s| s.sandbox_mode)
                .max_by_key(|m| sandbox_mode_rank(*m));
        }
    }

    Ok(stricter_mode(explicit_space_mode, bot_space_mode))
}

/// M-5 + L-7: Resolves sandbox mode across explicit `space_slug`, `bot_slug`, AND any space
/// (including archived) whose workspace owns any path in `paths`, keeping the strictest mode.
pub fn resolve_sandbox_mode_for_workspace(
    home_root: &Path,
    paths: &[&Path],
    bot_slug: Option<&str>,
    space_slug: Option<&str>,
) -> Result<Option<SandboxMode>, SandboxError> {
    let mut best = resolve_sandbox_mode_for_home(home_root, bot_slug, space_slug)?;
    if !home_root.join("state.db").exists() {
        return Ok(best);
    }
    let db = BotHome::new(home_root.to_path_buf())
        .open_db()
        .map_err(|e| SandboxError::InvalidConfig(format!("failed to open state DB: {e}")))?;
    let spaces = db
        .list_spaces(true)
        .map_err(|e| SandboxError::InvalidConfig(format!("failed to list spaces: {e}")))?;
    let mut canon_paths: Vec<PathBuf> = paths
        .iter()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| resolve_canonical_for_sandbox(p))
        .collect();
    // L-2: Always include the bot's saved workspace (and coding_workspace) so daemons/prechecks/MCP
    // launched from an unrelated cwd still enforce any space owning the bot's workspace!
    let env_bot = std::env::var("JEO_BOT_TURN_SLUG")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let eff_bot = bot_slug
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(env_bot);
    if let Some(ref bot_raw) = eff_bot {
        if let Ok(bot_cfg) =
            BotHome::new(home_root.to_path_buf()).load_bot(&bot_raw.to_ascii_lowercase())
        {
            for raw_ws in [
                Some(bot_cfg.workspace.as_str()),
                bot_cfg.coding_workspace.as_deref(),
            ] {
                if let Some(s) = raw_ws.map(str::trim).filter(|s| !s.is_empty()) {
                    let p = Path::new(s);
                    if p.is_absolute() && p != Path::new("/") {
                        let norm = normalize_stored_canonical_path(s);
                        if !canon_paths.contains(&norm) {
                            canon_paths.push(norm);
                        }
                    }
                }
            }
        }
    }
    for sp in spaces {
        let sp_ws = normalize_stored_canonical_path(&sp.workspace_path);
        let owns_path = canon_paths
            .iter()
            .any(|cp| cp == &sp_ws || cp.starts_with(&sp_ws));
        let default_enforce = best.is_none()
            && bot_slug.is_none()
            && space_slug.is_none()
            && sp.slug == "default"
            && sp.sandbox_mode == SandboxMode::Enforce;
        if owns_path || default_enforce {
            best = stricter_mode(best, Some(sp.sandbox_mode));
        }
    }
    Ok(best)
}

/// M-5: Resolves effective `(mode, egress)` with a caller-specified default egress policy
/// (used by AI provider CLIs & ACP adapters which default to `Allow` when env var is unset,
/// while coding/shell/worktree/plugin/MCP subprocesses default to `LoopbackOnly`).
pub fn resolve_effective_sandbox_config_with_default_egress(
    space_override: Option<SandboxMode>,
    default_egress: SandboxEgressPolicy,
) -> Result<(SandboxMode, SandboxEgressPolicy), SandboxError> {
    let env_mode = parse_env_sandbox_mode()?;
    let egress = parse_env_sandbox_egress_opt()?.unwrap_or(default_egress);
    let mode = env_mode.or(space_override).unwrap_or(SandboxMode::Off);
    Ok((mode, egress))
}

/// Resolves effective `(mode, egress)` strictly:
/// - Env var typo ALWAYS returns `Err(SandboxError::InvalidConfig)` (never fails open to `Off`!).
/// - Unset env var falls back to `space_override.unwrap_or(SandboxMode::Off)` and `LoopbackOnly` egress.
pub fn resolve_effective_sandbox_config(
    space_override: Option<SandboxMode>,
) -> Result<(SandboxMode, SandboxEgressPolicy), SandboxError> {
    resolve_effective_sandbox_config_with_default_egress(
        space_override,
        SandboxEgressPolicy::LoopbackOnly,
    )
}

/// Creates a unique private `0700` per-run sandbox temp directory outside `$JEO_BOT_HOME`.
pub fn create_per_run_sandbox_temp_dir() -> Result<PathBuf, SandboxError> {
    let id = random_hex(8).map_err(|e| SandboxError::InvalidPath {
        path: "tmp".to_string(),
        reason: format!("rng failed for per-run sandbox temp dir: {e}"),
    })?;
    let base = std::env::temp_dir();
    let dir = base.join(format!("jeo-sb-{id}"));
    ensure_private_dir(&dir).map_err(|e| SandboxError::InvalidPath {
        path: dir.to_string_lossy().to_string(),
        reason: e.to_string(),
    })?;
    Ok(dir)
}

/// Prepares a child command wrapped in the active OS sandbox driver (`sandbox-exec -p` on macOS,
/// `bwrap` on Linux). Safe no-op (still strictly honoring `InvalidPath` if `mode != Off`) when `Off`.
#[allow(clippy::too_many_arguments)]
pub fn prepare_sandboxed_command(
    mode: SandboxMode,
    egress: SandboxEgressPolicy,
    workspace: &Path,
    jeo_bot_home: &Path,
    extra_write_allow: &[PathBuf],
    extra_write_literal_files: &[PathBuf],
    program: &str,
    args: &[String],
    base_child_env: &BTreeMap<String, String>,
) -> Result<PreparedSandboxCommand, SandboxError> {
    prepare_sandboxed_command_with_uds(
        mode,
        egress,
        workspace,
        jeo_bot_home,
        extra_write_allow,
        extra_write_literal_files,
        None,
        program,
        args,
        base_child_env,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_sandboxed_command_with_uds(
    mode: SandboxMode,
    egress: SandboxEgressPolicy,
    workspace: &Path,
    jeo_bot_home: &Path,
    extra_write_allow: &[PathBuf],
    extra_write_literal_files: &[PathBuf],
    uds_socket_allow: Option<&Path>,
    program: &str,
    args: &[String],
    base_child_env: &BTreeMap<String, String>,
) -> Result<PreparedSandboxCommand, SandboxError> {
    if mode == SandboxMode::Off {
        let mut env = base_child_env.clone();
        let temp_dir = std::env::temp_dir();
        if !env.contains_key("TMPDIR") {
            env.insert("TMPDIR".to_string(), temp_dir.to_string_lossy().to_string());
        }
        return Ok(PreparedSandboxCommand {
            program: program.to_string(),
            args: args.to_vec(),
            env,
            workspace: workspace.to_path_buf(),
            temp_dir,
            temp_dir_guard: SandboxTempDirGuard(None),
            plan: SandboxPlan {
                driver: SandboxDriverKind::None,
                binary: None,
                profile_content: None,
                args_prefix: Vec::new(),
                enforced: false,
                warning: Some("sandbox mode is off".to_string()),
            },
        });
    }

    // M-1 + L-1 + M7 + L-10: Validate & resolve canonical paths ONCE (rejects pre-collapse `..`
    // symlinks and workspaces containing `$JEO_BOT_HOME` / `$HOME`). Reuse these exact paths everywhere!
    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    let validated =
        validate_and_resolve_workspace_paths(workspace, jeo_bot_home, user_home.as_deref())?;

    let temp_dir = create_per_run_sandbox_temp_dir()?;
    let temp_guard = SandboxTempDirGuard(Some(temp_dir.clone()));
    let canon_tmp = resolve_canonical_for_sandbox(&temp_dir);

    // M-1: Keep pre-validated canonical linked git worktree paths separate so renderers
    // emit them verbatim without re-canonicalizing (`refs` TOCTOU eliminated!).
    let validated_git_paths = detect_git_linked_worktree_grants(
        &validated.workspace,
        &validated.jeo_bot_home,
        validated.user_home.as_deref(),
    );

    let spec = SandboxSpec {
        mode,
        egress,
        workspace: validated.workspace.clone(),
        temp_dir: canon_tmp.clone(),
        jeo_bot_home: validated.jeo_bot_home.clone(),
        user_home: validated.user_home.clone(),
        extra_write_allow: extra_write_allow.to_vec(),
        extra_write_literal_files: extra_write_literal_files.to_vec(),
        validated_git_paths,
        uds_socket_allow: uds_socket_allow.map(Path::to_path_buf),
    };
    let plan = plan_sandbox_execution(&spec, None)?;

    let mut env = base_child_env.clone();
    // M8: Point child `TMPDIR` strictly to the per-run sandbox temp directory.
    env.insert(
        "TMPDIR".to_string(),
        canon_tmp.to_string_lossy().to_string(),
    );

    let (eff_prog, eff_args) = match (plan.driver, plan.binary.as_ref()) {
        // H4 + L7: Inline `-p` profile (ZERO `.sb` files written anywhere on disk!).
        (SandboxDriverKind::Seatbelt, Some(bin)) if plan.enforced => {
            let profile = plan.profile_content.clone().unwrap_or_default();
            let mut argv = Vec::with_capacity(3 + args.len());
            argv.push("-p".to_string());
            argv.push(profile);
            argv.push(program.to_string());
            argv.extend_from_slice(args);
            (bin.to_string_lossy().to_string(), argv)
        }
        (SandboxDriverKind::Bubblewrap, Some(bin)) if plan.enforced => {
            let mut argv = Vec::with_capacity(plan.args_prefix.len() + 1 + args.len());
            argv.extend_from_slice(&plan.args_prefix);
            argv.push(program.to_string());
            argv.extend_from_slice(args);
            (bin.to_string_lossy().to_string(), argv)
        }
        _ => (program.to_string(), args.to_vec()),
    };

    Ok(PreparedSandboxCommand {
        program: eff_prog,
        args: eff_args,
        env,
        workspace: validated.workspace,
        temp_dir: canon_tmp,
        temp_dir_guard: temp_guard,
        plan,
    })
}
