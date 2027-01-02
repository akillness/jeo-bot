//! Deterministic SHA-256 pinning for plugin folders and manifests.
//! Strictly rejects symlinks (files and dirs), enforces file count and per-file size caps,
//! and normalizes relative paths with `/` for cross-OS consistency.

use crate::PluginError;
use jeo_bot_policy::{
    is_plugin_file_count_allowed, sha256_hex, MAX_PLUGIN_FILES, MAX_PLUGIN_FILE_BYTES,
};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDirDigest {
    pub tree_sha256: String,
    pub file_count: usize,
    pub files: Vec<(String, String)>,
}

fn collect_files(
    root: &Path,
    cur: &Path,
    out: &mut Vec<(String, String)>,
) -> Result<(), PluginError> {
    let mut entries = Vec::new();
    for ent in fs::read_dir(cur)? {
        entries.push(ent?.path());
    }
    entries.sort();

    for path in entries {
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            return Err(PluginError::IntegrityMismatch(format!(
                "symlink rejected inside plugin directory: {}",
                path.display()
            )));
        }
        if meta.file_type().is_dir() {
            collect_files(root, &path, out)?;
        } else if meta.file_type().is_file() {
            if meta.len() > u64::from(MAX_PLUGIN_FILE_BYTES) {
                return Err(PluginError::IntegrityMismatch(format!(
                    "plugin file exceeds {MAX_PLUGIN_FILE_BYTES} bytes: {}",
                    path.display()
                )));
            }
            if out.len() >= MAX_PLUGIN_FILES as usize {
                return Err(PluginError::IntegrityMismatch(format!(
                    "plugin exceeds max file count ({MAX_PLUGIN_FILES})"
                )));
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|e| PluginError::IntegrityMismatch(format!("path strip error: {e}")))?;
            // Normalize path separators across Windows and Unix so pinned digests match everywhere.
            let rel_norm = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if rel_norm.is_empty()
                || rel_norm.contains('\0')
                || rel_norm.split('/').any(|s| s == ".." || s == ".")
            {
                return Err(PluginError::IntegrityMismatch(format!(
                    "unsafe relative path in plugin directory: '{rel_norm}'"
                )));
            }
            let bytes = fs::read(&path)?;
            let file_sha = sha256_hex(&bytes);
            out.push((rel_norm, file_sha));
        }
    }
    Ok(())
}

pub fn compute_plugin_dir_sha256(dir: &Path) -> Result<PluginDirDigest, PluginError> {
    let meta = fs::symlink_metadata(dir).map_err(|e| {
        PluginError::IntegrityMismatch(format!(
            "cannot inspect plugin dir '{}': {e}",
            dir.display()
        ))
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(PluginError::IntegrityMismatch(format!(
            "plugin directory '{}' must be a real non-symlink directory",
            dir.display()
        )));
    }
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files)?;
    let count_u32 = u32::try_from(files.len()).unwrap_or(u32::MAX);
    if !is_plugin_file_count_allowed(count_u32) {
        return Err(PluginError::IntegrityMismatch(format!(
            "plugin file count {} outside 1..={MAX_PLUGIN_FILES}",
            files.len()
        )));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut transcript = String::new();
    for (rel, sha) in &files {
        transcript.push_str(rel);
        transcript.push(':');
        transcript.push_str(sha);
        transcript.push('\n');
    }
    let tree_sha256 = sha256_hex(transcript.as_bytes());
    Ok(PluginDirDigest {
        tree_sha256,
        file_count: files.len(),
        files,
    })
}

pub fn compute_plugin_manifest_sha256(canonical_json: &str) -> String {
    sha256_hex(canonical_json.as_bytes())
}
