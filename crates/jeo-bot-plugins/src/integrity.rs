//! Supply-chain integrity: deterministic whole-tree SHA-256 hashing,
//! content-addressed install directory, `0600` lockfile verification, and 6h kill-list cache.

use crate::PluginError;
use chrono::{DateTime, Utc};
use jeo_bot_policy::{is_killlist_cache_fresh, sha256_hex};
use jeo_bot_store::{ensure_private_dir, now_iso, write_private_file, BotHome};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const PLUGIN_LOCKFILE_FILENAME: &str = "plugin-lock.json";
pub const PLUGIN_KILLLIST_FILENAME: &str = "plugin-killlist.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginLockEntry {
    pub plugin_key: String,
    pub version: String,
    pub content_sha256: String,
    pub install_path: String,
    pub installed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginLockfile {
    pub version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, PluginLockEntry>,
    /// Terminal revocations mirrored outside `plugin-killlist.json` so deleting the kill-list
    /// cache can never allow reinstallation of a revoked plugin.
    #[serde(default)]
    pub revoked: BTreeMap<String, String>,
    pub updated_at: String,
}

impl Default for PluginLockfile {
    fn default() -> Self {
        Self {
            version: 1,
            entries: BTreeMap::new(),
            revoked: BTreeMap::new(),
            updated_at: now_iso(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KillListEntry {
    pub plugin_key: String,
    #[serde(default)]
    pub reason: String,
    pub revoked_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginKillListCache {
    pub version: u32,
    pub fetched_at: String,
    #[serde(default)]
    pub local_only: bool,
    #[serde(default)]
    pub revoked: BTreeMap<String, KillListEntry>,
}

impl Default for PluginKillListCache {
    fn default() -> Self {
        Self {
            version: 1,
            fetched_at: now_iso(),
            local_only: false,
            revoked: BTreeMap::new(),
        }
    }
}

impl PluginKillListCache {
    pub fn is_fresh(&self) -> bool {
        let Ok(dt) = DateTime::parse_from_rfc3339(&self.fetched_at) else {
            return false;
        };
        let elapsed = (Utc::now() - dt.with_timezone(&Utc)).num_seconds().max(0) as u64;
        is_killlist_cache_fresh(elapsed)
    }

    pub fn lookup_revoked(&self, plugin_key: &str) -> Option<&KillListEntry> {
        self.revoked.get(plugin_key)
    }
}

pub fn lockfile_path(home: &BotHome) -> PathBuf {
    home.plugins_dir().join(PLUGIN_LOCKFILE_FILENAME)
}

pub fn killlist_path(home: &BotHome) -> PathBuf {
    home.plugins_dir().join(PLUGIN_KILLLIST_FILENAME)
}

pub fn killlist_exists(home: &BotHome) -> bool {
    fs::symlink_metadata(killlist_path(home)).is_ok()
}

pub fn load_lockfile(home: &BotHome) -> Result<PluginLockfile, PluginError> {
    let path = lockfile_path(home);
    if !path.exists() {
        return Ok(PluginLockfile::default());
    }
    let meta = fs::symlink_metadata(&path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(PluginError::IntegrityMismatch(
            "plugin-lock.json must be a regular file".into(),
        ));
    }
    let raw = fs::read_to_string(&path)?;
    let parsed: PluginLockfile = serde_json::from_str(&raw)
        .map_err(|e| PluginError::IntegrityMismatch(format!("corrupt plugin-lock.json: {e}")))?;
    Ok(parsed)
}

pub fn save_lockfile(home: &BotHome, lock: &PluginLockfile) -> Result<(), PluginError> {
    ensure_private_dir(&home.plugins_dir())?;
    let bytes = serde_json::to_vec_pretty(lock)?;
    write_private_file(&lockfile_path(home), &bytes)?;
    Ok(())
}

pub fn load_killlist(home: &BotHome) -> Result<PluginKillListCache, PluginError> {
    let path = killlist_path(home);
    if !path.exists() {
        return Ok(PluginKillListCache::default());
    }
    let meta = fs::symlink_metadata(&path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(PluginError::IntegrityMismatch(
            "plugin-killlist.json must be a regular file".into(),
        ));
    }
    let raw = fs::read_to_string(&path)?;
    let parsed: PluginKillListCache = serde_json::from_str(&raw).map_err(|e| {
        PluginError::IntegrityMismatch(format!("corrupt plugin-killlist.json: {e}"))
    })?;
    Ok(parsed)
}

pub fn save_killlist(home: &BotHome, cache: &PluginKillListCache) -> Result<(), PluginError> {
    ensure_private_dir(&home.plugins_dir())?;
    let bytes = serde_json::to_vec_pretty(cache)?;
    write_private_file(&killlist_path(home), &bytes)?;
    Ok(())
}

/// Deterministic content-addressed whole-tree SHA-256 (rejects symlinks and `..`).
pub fn compute_plugin_tree_sha256(root: &Path) -> Result<String, PluginError> {
    let meta = fs::symlink_metadata(root)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(PluginError::PolicyRejected(
            "plugin directory must be a real directory (symlinks rejected)".into(),
        ));
    }
    let mut digests = BTreeMap::new();
    collect_tree(root, root, &mut digests)?;
    if digests.is_empty() {
        return Err(PluginError::ManifestInvalid(
            "plugin directory is empty".into(),
        ));
    }
    let mut payload = String::new();
    for (rel, digest) in digests {
        payload.push_str(&rel);
        payload.push(':');
        payload.push_str(&digest);
        payload.push('\n');
    }
    Ok(sha256_hex(payload.as_bytes()))
}

fn collect_tree(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), PluginError> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            return Err(PluginError::PolicyRejected(format!(
                "symlink rejected inside plugin directory: '{}'",
                path.display()
            )));
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|_| PluginError::PolicyRejected("path escaped plugin root".into()))?
            .to_string_lossy()
            .replace('\\', "/");
        if rel.split('/').any(|s| s == "..") {
            return Err(PluginError::PolicyRejected(format!(
                "traversal segment rejected in plugin tree: '{rel}'"
            )));
        }
        if meta.is_dir() {
            collect_tree(root, &path, out)?;
        } else if meta.is_file() {
            let bytes = fs::read(&path)?;
            out.insert(rel, sha256_hex(&bytes));
        }
    }
    Ok(())
}

pub fn copy_plugin_tree(src: &Path, dst: &Path) -> Result<(), PluginError> {
    if dst.exists() {
        fs::remove_dir_all(dst)?;
    }
    ensure_private_dir(dst)?;
    copy_dir_inner(src, dst)
}

fn copy_dir_inner(src: &Path, dst: &Path) -> Result<(), PluginError> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let meta = fs::symlink_metadata(&sp)?;
        if meta.file_type().is_symlink() {
            return Err(PluginError::PolicyRejected(format!(
                "symlink rejected while installing plugin: '{}'",
                sp.display()
            )));
        }
        let dp = dst.join(entry.file_name());
        if meta.is_dir() {
            ensure_private_dir(&dp)?;
            copy_dir_inner(&sp, &dp)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = meta.permissions().mode() & 0o700;
                let safe_mode = if mode & 0o100 != 0 { 0o700 } else { 0o600 };
                let _ = fs::set_permissions(&dp, fs::Permissions::from_mode(safe_mode));
            }
        }
    }
    Ok(())
}
