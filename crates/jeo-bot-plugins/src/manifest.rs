//! Strict Manifest v2 validation, closed 15-variant capabilities, 4-tier execution ladder,
//! SandboxedUI HTML/CSS sanitization, and 6 extension points.

use crate::PluginError;
use jeo_bot_policy::{
    is_sandboxed_ui_size_allowed, MAX_PLUGIN_CAPABILITIES, MAX_SANDBOXED_UI_BYTES,
    PLUGIN_HOOK_TIMEOUT_MS, PLUGIN_MANIFEST_VERSION,
};
use jeo_bot_types::{PluginCapability, PluginExecutionTier, PluginHookEvent, PluginHookOnError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const PLUGIN_MANIFEST_FILENAME: &str = "jeo-plugin.json";
pub const PLUGIN_API_VERSION: &str = "1.0";

const RESERVED_IDS: &[&str] = &["constructor", "prototype", "__proto__", "default", "all"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginHookSpec {
    pub event: PluginHookEvent,
    #[serde(default)]
    pub on_error: PluginHookOnError,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginWorkerSpec {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env_allow: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginExtensions {
    #[serde(default, rename = "agentHarnesses")]
    pub agent_harnesses: Vec<Value>,
    #[serde(default)]
    pub skills: Vec<Value>,
    #[serde(default, rename = "taskSources")]
    pub task_sources: Vec<Value>,
    #[serde(default)]
    pub connections: Vec<Value>,
    #[serde(default, rename = "sidebarCards")]
    pub sidebar_cards: Vec<Value>,
    #[serde(default, rename = "jevPolicies")]
    pub jev_policies: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifestV2 {
    #[serde(rename = "manifestVersion")]
    pub manifest_version: u32,
    #[serde(rename = "pluginApi")]
    pub plugin_api: String,
    pub id: String,
    pub publisher: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub execution: PluginExecutionTier,
    #[serde(default)]
    pub capabilities: Vec<PluginCapability>,
    #[serde(default)]
    pub data_files: Vec<String>,
    #[serde(default)]
    pub ui_entry: Option<String>,
    #[serde(default)]
    pub worker: Option<PluginWorkerSpec>,
    #[serde(default)]
    pub hooks: Vec<PluginHookSpec>,
    #[serde(default)]
    pub contributes: PluginExtensions,
}

impl PluginManifestV2 {
    pub fn plugin_key(&self) -> String {
        format!("{}.{}", self.publisher, self.id)
    }
}

pub fn validate_kebab_ident(label: &str, raw: &str) -> Result<(), PluginError> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return Err(PluginError::ManifestInvalid(format!(
            "{label} '{raw}' must be 1..=64 characters"
        )));
    }
    if RESERVED_IDS.contains(&raw) {
        return Err(PluginError::ManifestInvalid(format!(
            "{label} '{raw}' is reserved"
        )));
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err(PluginError::ManifestInvalid(format!(
            "{label} '{raw}' must start with lowercase ASCII letter or digit"
        )));
    }
    let mut prev_hyphen = false;
    for &b in bytes {
        if b == b'-' {
            if prev_hyphen {
                return Err(PluginError::ManifestInvalid(format!(
                    "{label} '{raw}' must not contain consecutive hyphens"
                )));
            }
            prev_hyphen = true;
        } else if b.is_ascii_lowercase() || b.is_ascii_digit() {
            prev_hyphen = false;
        } else {
            return Err(PluginError::ManifestInvalid(format!(
                "{label} '{raw}' must match canonical kebab-case [a-z0-9-]"
            )));
        }
    }
    if prev_hyphen {
        return Err(PluginError::ManifestInvalid(format!(
            "{label} '{raw}' must not end with '-'"
        )));
    }
    Ok(())
}

pub fn validate_semver(raw: &str) -> Result<(), PluginError> {
    let core = raw.split_once('-').map_or(raw, |(c, _)| c);
    let core = core.split_once('+').map_or(core, |(c, _)| c);
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(PluginError::ManifestInvalid(format!(
            "version '{raw}' must be strict semver MAJOR.MINOR.PATCH"
        )));
    }
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(PluginError::ManifestInvalid(format!(
                "version '{raw}' contains non-numeric semver component"
            )));
        }
        if p.len() > 1 && p.starts_with('0') {
            return Err(PluginError::ManifestInvalid(format!(
                "version '{raw}' must not have leading zeros"
            )));
        }
    }
    Ok(())
}

/// Validates a relative path strictly inside `plugin_root`, rejecting `..`, absolute paths,
/// NUL bytes, backslashes, symlinks at any component, and canonical escapes outside `plugin_root`.
pub fn validate_relative_plugin_path(
    plugin_root: &Path,
    rel: &str,
) -> Result<PathBuf, PluginError> {
    if rel.trim().is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(PluginError::PolicyRejected(format!(
            "invalid relative plugin path '{rel}'"
        )));
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(PluginError::PolicyRejected(format!(
            "absolute path forbidden in plugin manifest: '{rel}'"
        )));
    }
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) => {}
            Component::ParentDir => {
                return Err(PluginError::PolicyRejected(format!(
                    "path traversal '..' forbidden in plugin path: '{rel}'"
                )));
            }
            _ => {
                return Err(PluginError::PolicyRejected(format!(
                    "non-normalized component forbidden in plugin path: '{rel}'"
                )));
            }
        }
    }
    let root_meta = fs::symlink_metadata(plugin_root)?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(PluginError::PolicyRejected(
            "plugin root must be a real directory (symlinks rejected)".into(),
        ));
    }
    let canon_root = fs::canonicalize(plugin_root)?;
    let mut cur = canon_root.clone();
    for comp in rel_path.components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            if let Ok(meta) = fs::symlink_metadata(&cur) {
                if meta.file_type().is_symlink() {
                    return Err(PluginError::PolicyRejected(format!(
                        "symlink escape rejected in plugin path: '{rel}'"
                    )));
                }
            }
        }
    }
    if cur.exists() {
        let canon_target = fs::canonicalize(&cur)?;
        if !canon_target.starts_with(&canon_root) {
            return Err(PluginError::PolicyRejected(format!(
                "canonical path escape rejected for '{rel}'"
            )));
        }
        Ok(canon_target)
    } else {
        Ok(cur)
    }
}

/// Validates SandboxedUI HTML/CSS asset:
/// - size strictly `< 128 KiB` (131072 bytes)
/// - rejects `<script`, inline `on*=` event attributes, `javascript:`, `vbscript:`,
///   `data:text/html`, `<iframe>`, `<object>`, `<embed>`, and external URLs (`http://`, `https://`, `//`).
pub fn validate_sandboxed_ui_html(raw: &str) -> Result<(), PluginError> {
    let bytes = raw.len();
    if bytes > u32::MAX as usize || !is_sandboxed_ui_size_allowed(bytes as u32) {
        return Err(PluginError::PolicyRejected(format!(
            "sandboxed UI payload size {bytes} must be strictly < {MAX_SANDBOXED_UI_BYTES} bytes"
        )));
    }
    let lower = raw.to_ascii_lowercase();
    for forbidden in [
        "<script",
        "</script",
        "javascript:",
        "vbscript:",
        "data:text/html",
        "<iframe",
        "<object",
        "<embed",
        "http://",
        "https://",
        "@import",
    ] {
        if lower.contains(forbidden) {
            return Err(PluginError::PolicyRejected(format!(
                "sandboxed UI contains forbidden construct '{forbidden}'"
            )));
        }
    }
    // Reject protocol-relative URLs in src/href/url(...)
    if lower.contains("src=\"//")
        || lower.contains("src='//")
        || lower.contains("href=\"//")
        || lower.contains("href='//")
        || lower.contains("url(//")
        || lower.contains("url(\"//")
        || lower.contains("url('//")
    {
        return Err(PluginError::PolicyRejected(
            "sandboxed UI contains forbidden protocol-relative external URL".into(),
        ));
    }
    // Reject inline `on*=` event handlers inside HTML tags
    let b = lower.as_bytes();
    let mut in_tag = false;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'<' => in_tag = true,
            b'>' => in_tag = false,
            _ if in_tag
                && i + 3 < b.len()
                && b[i] == b'o'
                && b[i + 1] == b'n'
                && (i == 0
                    || b[i - 1].is_ascii_whitespace()
                    || b[i - 1] == b'"'
                    || b[i - 1] == b'\'') =>
            {
                let mut j = i + 2;
                while j < b.len() && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                if j > i + 2 {
                    let mut k = j;
                    while k < b.len() && b[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if k < b.len() && b[k] == b'=' {
                        let attr = String::from_utf8_lossy(&b[i..j]);
                        return Err(PluginError::PolicyRejected(format!(
                            "sandboxed UI contains forbidden inline event attribute '{attr}='"
                        )));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    Ok(())
}

pub fn validate_manifest_v2(
    manifest: &PluginManifestV2,
    plugin_root: &Path,
) -> Result<(), PluginError> {
    if manifest.manifest_version != PLUGIN_MANIFEST_VERSION {
        return Err(PluginError::ManifestInvalid(format!(
            "unsupported manifestVersion {} (expected {PLUGIN_MANIFEST_VERSION})",
            manifest.manifest_version
        )));
    }
    if manifest.plugin_api != PLUGIN_API_VERSION {
        return Err(PluginError::ManifestInvalid(format!(
            "unsupported pluginApi '{}' (expected '{PLUGIN_API_VERSION}')",
            manifest.plugin_api
        )));
    }
    validate_kebab_ident("id", &manifest.id)?;
    validate_kebab_ident("publisher", &manifest.publisher)?;
    validate_semver(&manifest.version)?;
    if manifest.name.trim().is_empty() || manifest.name.len() > 80 {
        return Err(PluginError::ManifestInvalid(
            "name must be 1..=80 characters".into(),
        ));
    }
    if manifest.capabilities.len() > MAX_PLUGIN_CAPABILITIES as usize {
        return Err(PluginError::ManifestInvalid(format!(
            "capability count exceeds {MAX_PLUGIN_CAPABILITIES}"
        )));
    }
    let cap_set: BTreeSet<PluginCapability> = manifest.capabilities.iter().copied().collect();
    if cap_set.len() != manifest.capabilities.len() {
        return Err(PluginError::ManifestInvalid(
            "duplicate capabilities in manifest".into(),
        ));
    }
    if cap_set.contains(&PluginCapability::TerminalSend)
        && manifest.execution != PluginExecutionTier::TrustedWorker
    {
        return Err(PluginError::PolicyRejected(
            "capability 'terminal:send' requires execution tier 'trusted-worker'".into(),
        ));
    }

    for rel in &manifest.data_files {
        let _ = validate_relative_plugin_path(plugin_root, rel)?;
    }

    match manifest.execution {
        PluginExecutionTier::Data => {
            if manifest.worker.is_some()
                || manifest.ui_entry.is_some()
                || !manifest.hooks.is_empty()
            {
                return Err(PluginError::PolicyRejected(
                    "data-tier plugin cannot declare ui_entry, worker, or hooks".into(),
                ));
            }
        }
        PluginExecutionTier::Declarative => {
            if manifest.worker.is_some()
                || manifest.ui_entry.is_some()
                || !manifest.hooks.is_empty()
            {
                return Err(PluginError::PolicyRejected(
                    "declarative-tier plugin cannot declare ui_entry, worker, or hooks".into(),
                ));
            }
        }
        PluginExecutionTier::SandboxedUi => {
            if manifest.worker.is_some() || !manifest.hooks.is_empty() {
                return Err(PluginError::PolicyRejected(
                    "sandboxed-ui plugin cannot declare worker or hooks".into(),
                ));
            }
            let entry = manifest.ui_entry.as_deref().ok_or_else(|| {
                PluginError::ManifestInvalid("sandboxed-ui plugin requires ui_entry".into())
            })?;
            let path = validate_relative_plugin_path(plugin_root, entry)?;
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(PluginError::PolicyRejected(format!(
                    "ui_entry '{entry}' must be a regular file"
                )));
            }
            let html = fs::read_to_string(&path)?;
            validate_sandboxed_ui_html(&html)?;
        }
        PluginExecutionTier::TrustedWorker => {
            let worker = manifest.worker.as_ref().ok_or_else(|| {
                PluginError::ManifestInvalid("trusted-worker plugin requires worker spec".into())
            })?;
            if worker.command.trim().is_empty() {
                return Err(PluginError::ManifestInvalid(
                    "worker.command must not be empty".into(),
                ));
            }
            // If command is a relative script path or exists inside plugin_root, validate containment.
            if worker.command.contains('/')
                || worker.command.starts_with('.')
                || plugin_root.join(&worker.command).exists()
            {
                let _ = validate_relative_plugin_path(plugin_root, &worker.command)?;
            }
            if let Some(entry) = manifest.ui_entry.as_deref() {
                let path = validate_relative_plugin_path(plugin_root, entry)?;
                let html = fs::read_to_string(&path)?;
                validate_sandboxed_ui_html(&html)?;
            }
            for env_key in &worker.env_allow {
                if env_key.is_empty()
                    || env_key.contains('=')
                    || jeo_bot_policy::is_forbidden_env_key(env_key)
                {
                    return Err(PluginError::PolicyRejected(format!(
                        "forbidden worker env_allow key '{env_key}'"
                    )));
                }
            }
        }
    }

    for hook in &manifest.hooks {
        if let Some(ms) = hook.timeout_ms {
            if ms == 0 || ms > PLUGIN_HOOK_TIMEOUT_MS {
                return Err(PluginError::ManifestInvalid(format!(
                    "hook timeout_ms {ms} must be in 1..={PLUGIN_HOOK_TIMEOUT_MS}"
                )));
            }
        }
    }

    Ok(())
}

pub fn load_and_validate_manifest(plugin_root: &Path) -> Result<PluginManifestV2, PluginError> {
    let manifest_path = validate_relative_plugin_path(plugin_root, PLUGIN_MANIFEST_FILENAME)?;
    let meta = fs::symlink_metadata(&manifest_path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(PluginError::PolicyRejected(format!(
            "{PLUGIN_MANIFEST_FILENAME} must be a regular file"
        )));
    }
    let raw = fs::read_to_string(&manifest_path)?;
    let manifest: PluginManifestV2 =
        serde_json::from_str(&raw).map_err(|e| PluginError::ManifestInvalid(e.to_string()))?;
    validate_manifest_v2(&manifest, plugin_root)?;
    Ok(manifest)
}
