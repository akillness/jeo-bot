//! Shared OS sandbox spawn helper (H3, H4, H5, M6, M7, M8, L7).
//!
//! Used uniformly by workers (`--wait` AND detached/daemon), worktree hooks, Look-Around,
//! automations, MCP stdio, plugin workers, AI CLI/ACP spawns, and headless browser:
//! - Passes macOS Seatbelt profile inline via `sandbox-exec -p <profile>` (ZERO `.sb` files on disk!).
//! - Allocates a unique per-run `0700` temp directory outside `$JEO_BOT_HOME` and sets child `TMPDIR`.
//! - Fails closed on invalid `JEO_BOT_SANDBOX_MODE`/`JEO_BOT_SANDBOX_EGRESS` typos (`M6`).
//! - Refuses workspaces equal to or containing `$JEO_BOT_HOME` (`M7`).
//! - Adds linked git worktree write roots so `git add`/`commit` work under `Enforce` (`M8`).

use crate::{ensure_private_dir, random_hex};
use jeo_bot_policy::{
    detect_git_linked_worktree_write_paths, parse_env_sandbox_egress, parse_env_sandbox_mode,
    plan_sandbox_execution, resolve_canonical_for_sandbox, validate_workspace_not_containing_home,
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
    pub temp_dir: PathBuf,
    pub temp_dir_guard: SandboxTempDirGuard,
    pub plan: SandboxPlan,
}

/// Resolves effective `(mode, egress)` strictly:
/// - Env var typo ALWAYS returns `Err(SandboxError::InvalidConfig)` (never fails open to `Off`!).
/// - Unset env var falls back to `space_override.unwrap_or(SandboxMode::Off)`.
pub fn resolve_effective_sandbox_config(
    space_override: Option<SandboxMode>,
) -> Result<(SandboxMode, SandboxEgressPolicy), SandboxError> {
    let env_mode = parse_env_sandbox_mode()?;
    let egress = parse_env_sandbox_egress()?;
    let mode = env_mode.or(space_override).unwrap_or(SandboxMode::Off);
    Ok((mode, egress))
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

    // M7: Reject any workspace equal to or containing `$JEO_BOT_HOME`
    validate_workspace_not_containing_home(workspace, jeo_bot_home)?;

    let temp_dir = create_per_run_sandbox_temp_dir()?;
    let temp_guard = SandboxTempDirGuard(Some(temp_dir.clone()));

    let mut extra_dirs = extra_write_allow.to_vec();
    // M8: Allow linked git worktree metadata so `git add`/`commit` work inside `Enforce`.
    for git_p in detect_git_linked_worktree_write_paths(workspace, jeo_bot_home) {
        if !extra_dirs.contains(&git_p) {
            extra_dirs.push(git_p);
        }
    }

    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    let spec = SandboxSpec {
        mode,
        egress,
        workspace: workspace.to_path_buf(),
        temp_dir: temp_dir.clone(),
        jeo_bot_home: jeo_bot_home.to_path_buf(),
        user_home,
        extra_write_allow: extra_dirs,
        extra_write_literal_files: extra_write_literal_files.to_vec(),
    };
    let plan = plan_sandbox_execution(&spec, None)?;

    let mut env = base_child_env.clone();
    // M8: Point child `TMPDIR` strictly to the per-run sandbox temp directory.
    let canon_tmp = resolve_canonical_for_sandbox(&temp_dir);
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
        temp_dir,
        temp_dir_guard: temp_guard,
        plan,
    })
}
