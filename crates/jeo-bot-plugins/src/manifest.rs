//! Strict plugin manifest v2 schema, slug/semver/entrypoint validators,
//! closed 4-capability allowlist, and sandbox binding metadata.

use crate::PluginError;
use jeo_bot_policy::{
    is_plugin_manifest_size_allowed, SandboxPolicyMode, MAX_PLUGIN_CAPABILITIES,
    MAX_PLUGIN_MANIFEST_BYTES, PLUGIN_MANIFEST_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::path::Path;
use std::str::FromStr;

pub const PLUGIN_MANIFEST_FILENAME: &str = "jeo-plugin.json";
const RESERVED_SLUGS: &[&str] = &["constructor", "prototype", "__proto__", "default", "all"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCapabilityKind {
    ReadOnly,
    Tool,
    Connector,
    UiWidget,
}

impl PluginCapabilityKind {
    pub const ALL: [Self; 4] = [Self::ReadOnly, Self::Tool, Self::Connector, Self::UiWidget];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Tool => "tool",
            Self::Connector => "connector",
            Self::UiWidget => "ui_widget",
        }
    }
}

impl fmt::Display for PluginCapabilityKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluginCapabilityKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "read_only" | "readonly" => Ok(Self::ReadOnly),
            "tool" => Ok(Self::Tool),
            "connector" => Ok(Self::Connector),
            "ui_widget" => Ok(Self::UiWidget),
            other => Err(format!(
                "unsupported plugin capability '{other}' (expected read_only|tool|connector|ui_widget)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSandboxBinding {
    #[serde(default = "default_sandbox_mode")]
    pub mode: SandboxPolicyMode,
    #[serde(default = "default_egress")]
    pub egress: String,
    #[serde(default = "default_true")]
    pub readonly_workspace: bool,
}

fn default_sandbox_mode() -> SandboxPolicyMode {
    SandboxPolicyMode::Enforce
}

fn default_egress() -> String {
    "deny".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for PluginSandboxBinding {
    fn default() -> Self {
        Self {
            mode: default_sandbox_mode(),
            egress: default_egress(),
            readonly_workspace: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub manifest_version: u32,
    pub slug: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub capabilities: Vec<PluginCapabilityKind>,
    pub entrypoint: String,
    #[serde(default)]
    pub sandbox: PluginSandboxBinding,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub script_preview: Option<String>,
}

pub fn validate_plugin_slug(slug: &str) -> Result<(), PluginError> {
    if slug.is_empty() || slug.len() > 48 {
        return Err(PluginError::ManifestInvalid(
            "slug must be 1..=48 characters".to_string(),
        ));
    }
    if RESERVED_SLUGS.contains(&slug) {
        return Err(PluginError::ManifestInvalid(format!(
            "slug '{slug}' is reserved"
        )));
    }
    let mut chars = slug.bytes();
    let Some(first) = chars.next() else {
        return Err(PluginError::ManifestInvalid("slug is empty".to_string()));
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(PluginError::ManifestInvalid(
            "slug must start with [a-z0-9]".to_string(),
        ));
    }
    if !chars.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') {
        return Err(PluginError::ManifestInvalid(
            "slug may contain only [a-z0-9_-]".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_strict_semver(version: &str) -> Result<(), PluginError> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return Err(PluginError::ManifestInvalid(format!(
            "version '{version}' must be strict X.Y.Z semver"
        )));
    }
    for part in parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(PluginError::ManifestInvalid(format!(
                "version '{version}' contains non-numeric segment"
            )));
        }
        if part.len() > 1 && part.starts_with('0') {
            return Err(PluginError::ManifestInvalid(format!(
                "version '{version}' must not contain leading zeros"
            )));
        }
        let _: u64 = part.parse().map_err(|_| {
            PluginError::ManifestInvalid(format!("version '{version}' segment overflows u64"))
        })?;
    }
    Ok(())
}

pub fn validate_plugin_entrypoint(entrypoint: &str) -> Result<(), PluginError> {
    if entrypoint.is_empty() || entrypoint.len() > 200 {
        return Err(PluginError::ManifestInvalid(
            "entrypoint must be 1..=200 characters".to_string(),
        ));
    }
    if entrypoint.contains('\0')
        || entrypoint.bytes().any(|b| b < 0x20 || b == 0x7f)
        || entrypoint.contains('\\')
    {
        return Err(PluginError::ManifestInvalid(
            "entrypoint contains forbidden control char or backslash".to_string(),
        ));
    }
    if entrypoint.starts_with('/') || entrypoint.starts_with('~') {
        return Err(PluginError::ManifestInvalid(
            "entrypoint must be a relative path".to_string(),
        ));
    }
    // Reject Windows drive-letter prefix such as `C:...`.
    let bytes = entrypoint.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PluginError::ManifestInvalid(
            "entrypoint must not specify a drive letter".to_string(),
        ));
    }
    for seg in entrypoint.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(PluginError::ManifestInvalid(
                "entrypoint must not contain empty, '.', or '..' segments".to_string(),
            ));
        }
    }
    Ok(())
}

pub fn validate_manifest(m: &PluginManifest) -> Result<(), PluginError> {
    if m.manifest_version != PLUGIN_MANIFEST_VERSION {
        return Err(PluginError::ManifestInvalid(format!(
            "manifest_version must be {PLUGIN_MANIFEST_VERSION}, got {}",
            m.manifest_version
        )));
    }
    validate_plugin_slug(&m.slug)?;
    if m.name.trim().is_empty() || m.name.chars().count() > 80 {
        return Err(PluginError::ManifestInvalid(
            "name must be 1..=80 characters".to_string(),
        ));
    }
    validate_strict_semver(&m.version)?;
    if m.description.chars().count() > 500 {
        return Err(PluginError::ManifestInvalid(
            "description must be <= 500 characters".to_string(),
        ));
    }
    if m.capabilities.is_empty() || m.capabilities.len() > MAX_PLUGIN_CAPABILITIES as usize {
        return Err(PluginError::ManifestInvalid(format!(
            "capabilities must contain 1..={MAX_PLUGIN_CAPABILITIES} items"
        )));
    }
    let unique: BTreeSet<PluginCapabilityKind> = m.capabilities.iter().copied().collect();
    if unique.len() != m.capabilities.len() {
        return Err(PluginError::ManifestInvalid(
            "capabilities must not contain duplicates".to_string(),
        ));
    }
    validate_plugin_entrypoint(&m.entrypoint)?;
    match m.sandbox.egress.as_str() {
        "deny" | "loopback_only" | "allow" => {}
        other => {
            return Err(PluginError::ManifestInvalid(format!(
                "invalid sandbox.egress '{other}' (expected deny|loopback_only|allow)"
            )));
        }
    }
    Ok(())
}

pub fn parse_and_validate_manifest(raw_json: &str) -> Result<PluginManifest, PluginError> {
    let bytes_len = u32::try_from(raw_json.len()).unwrap_or(u32::MAX);
    if !is_plugin_manifest_size_allowed(bytes_len) {
        return Err(PluginError::ManifestInvalid(format!(
            "manifest size {} bytes outside 1..={MAX_PLUGIN_MANIFEST_BYTES}",
            raw_json.len()
        )));
    }
    let manifest: PluginManifest = serde_json::from_str(raw_json)?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

pub fn load_and_validate_manifest_file(
    dir: &Path,
) -> Result<(PluginManifest, String), PluginError> {
    let path = dir.join(PLUGIN_MANIFEST_FILENAME);
    let meta = fs::symlink_metadata(&path).map_err(|e| {
        PluginError::ManifestInvalid(format!("missing {PLUGIN_MANIFEST_FILENAME}: {e}"))
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(PluginError::ManifestInvalid(format!(
            "{PLUGIN_MANIFEST_FILENAME} must be a regular non-symlink file"
        )));
    }
    if meta.len() > u64::from(MAX_PLUGIN_MANIFEST_BYTES) {
        return Err(PluginError::ManifestInvalid(format!(
            "{PLUGIN_MANIFEST_FILENAME} exceeds {MAX_PLUGIN_MANIFEST_BYTES} bytes"
        )));
    }
    let raw = fs::read_to_string(&path)?;
    let manifest = parse_and_validate_manifest(&raw)?;
    Ok((manifest, raw))
}
