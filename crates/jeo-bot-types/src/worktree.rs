use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorktreePlacement {
    #[default]
    NewChild,
    NewTopLevel,
}

impl WorktreePlacement {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NewChild => "new-child",
            Self::NewTopLevel => "new-top-level",
        }
    }
}

impl fmt::Display for WorktreePlacement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WorktreePlacement {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "new-child" | "new_child" | "child" => Ok(Self::NewChild),
            "new-top-level" | "new_top_level" | "top-level" | "top" => Ok(Self::NewTopLevel),
            other => Err(format!(
                "invalid worktree placement '{other}' (expected: new-child, new-top-level)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorktreeSetupMode {
    #[default]
    Skip,
    Run,
}

impl WorktreeSetupMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Run => "run",
        }
    }
}

impl fmt::Display for WorktreeSetupMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WorktreeSetupMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "skip" => Ok(Self::Skip),
            "run" => Ok(Self::Run),
            other => Err(format!(
                "invalid worktree setup mode '{other}' (expected: skip, run)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoHookConfig {
    pub source_file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_command: Option<String>,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedWorktree {
    pub id: String,
    pub name: String,
    pub repo_root: String,
    pub worktree_path: String,
    pub branch: String,
    pub base_branch: String,
    pub placement: WorktreePlacement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_worktree_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_bot_slug: Option<String>,
    pub status: String,
    pub setup_ran: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeHookExecResult {
    pub executed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    #[serde(default)]
    pub timed_out: bool,
}

impl WorktreeHookExecResult {
    pub fn skipped(reason: impl Into<String>, command: Option<String>) -> Self {
        Self {
            executed: false,
            skipped_reason: Some(reason.into()),
            command,
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeCreateResult {
    pub worktree: ManagedWorktree,
    pub hook: WorktreeHookExecResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeListEntry {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub bare: bool,
    pub detached: bool,
    pub dirty: bool,
    pub git_present: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed: Option<ManagedWorktree>,
    #[serde(default)]
    pub live_workers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRemoveResult {
    pub id: String,
    pub name: String,
    pub path: String,
    pub branch_deleted: bool,
    pub archive_hook: WorktreeHookExecResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreePruneReport {
    pub git_pruned: bool,
    pub reconciled_ids: Vec<String>,
    pub active_untouched: usize,
}
