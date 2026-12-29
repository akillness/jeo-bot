//! Strict Manifest v2 validation, canonical plugin key validation, strict SemVer,
//! closed 15-variant capabilities, 4-tier execution ladder, tokenizing SandboxedUI
//! HTML allowlist sanitizer, and 6 validated extension points.

use crate::worker::is_secret_like_env_key;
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
const MAX_EXTENSION_ITEMS_PER_POINT: usize = 32;

const RESERVED_IDS: &[&str] = &["constructor", "prototype", "__proto__", "default", "all"];

const ALLOWED_HTML_TAGS: &[&str] = &[
    "div",
    "span",
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "strong",
    "em",
    "b",
    "i",
    "code",
    "pre",
    "br",
    "hr",
    "section",
    "article",
    "header",
    "footer",
    "nav",
    "main",
    "small",
    "dl",
    "dt",
    "dd",
    "blockquote",
    "label",
    "a",
];

const VOID_HTML_TAGS: &[&str] = &["br", "hr"];

const ALLOWED_HTML_ATTRS: &[&str] = &[
    "class",
    "id",
    "title",
    "role",
    "dir",
    "lang",
    "colspan",
    "rowspan",
    "aria-label",
    "aria-hidden",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginHookSpec {
    pub event: PluginHookEvent,
    #[serde(default, rename = "onError", alias = "on_error")]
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

/// Validates a canonical `publisher.id` plugin key, rejecting empty strings, `..`,
/// slashes, backslashes, absolute paths, and non-kebab-case segments.
pub fn validate_plugin_key(plugin_key: &str) -> Result<(&str, &str), PluginError> {
    if plugin_key.is_empty()
        || plugin_key.contains('\0')
        || plugin_key.contains('/')
        || plugin_key.contains('\\')
        || plugin_key.contains("..")
    {
        return Err(PluginError::PolicyRejected(format!(
            "invalid plugin key '{plugin_key}' (expected canonical <publisher>.<id>)"
        )));
    }
    let Some((publisher, id)) = plugin_key.split_once('.') else {
        return Err(PluginError::PolicyRejected(format!(
            "invalid plugin key '{plugin_key}' (expected canonical <publisher>.<id>)"
        )));
    };
    if id.contains('.') {
        return Err(PluginError::PolicyRejected(format!(
            "invalid plugin key '{plugin_key}' (must contain exactly one '.')"
        )));
    }
    validate_kebab_ident("publisher", publisher)?;
    validate_kebab_ident("id", id)?;
    Ok((publisher, id))
}

fn validate_semver_ident(
    label: &str,
    raw: &str,
    forbid_leading_zero_num: bool,
) -> Result<(), PluginError> {
    if raw.is_empty() {
        return Err(PluginError::ManifestInvalid(format!(
            "empty semver {label} identifier"
        )));
    }
    for part in raw.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(PluginError::ManifestInvalid(format!(
                "invalid semver {label} identifier '{part}'"
            )));
        }
        if forbid_leading_zero_num
            && part.len() > 1
            && part.starts_with('0')
            && part.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(PluginError::ManifestInvalid(format!(
                "numeric semver {label} identifier '{part}' must not have leading zeros"
            )));
        }
    }
    Ok(())
}

pub fn validate_semver(raw: &str) -> Result<(), PluginError> {
    if raw.is_empty()
        || raw.len() > 64
        || raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
    {
        return Err(PluginError::ManifestInvalid(format!(
            "version '{raw}' is not valid strict semver"
        )));
    }
    let (without_build, build) = match raw.split_once('+') {
        Some((l, r)) => (l, Some(r)),
        None => (raw, None),
    };
    if let Some(b) = build {
        validate_semver_ident("build", b, false)?;
    }
    let (core, pre) = match without_build.split_once('-') {
        Some((l, r)) => (l, Some(r)),
        None => (without_build, None),
    };
    if let Some(p) = pre {
        validate_semver_ident("prerelease", p, true)?;
    }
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

fn decode_html_entities_once(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            if let Some(semi_rel) = chars[i + 1..].iter().take(12).position(|&c| c == ';') {
                let ent: String = chars[i + 1..i + 1 + semi_rel].iter().collect();
                let decoded =
                    if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                        u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                    } else if let Some(dec) = ent.strip_prefix('#') {
                        dec.parse::<u32>().ok().and_then(char::from_u32)
                    } else {
                        match ent.to_ascii_lowercase().as_str() {
                            "lt" => Some('<'),
                            "gt" => Some('>'),
                            "quot" => Some('"'),
                            "apos" => Some('\''),
                            "amp" => Some('&'),
                            "colon" => Some(':'),
                            "tab" => Some('\t'),
                            "newline" => Some('\n'),
                            _ => None,
                        }
                    };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i += semi_rel + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn decode_and_strip_controls(s: &str) -> String {
    let pass1 = decode_html_entities_once(s);
    let pass2 = decode_html_entities_once(&pass1);
    pass2
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn escape_html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Strictly parses, validates against a closed tag/attribute allowlist, and re-emits canonical
/// sanitized HTML (`< 128 KiB`). Rejects `<script>`, `<svg>`, `<math>`, `<style>`, `<meta>`,
/// `<img>`, `<iframe>`, `on*`, `style`, `src`, `srcset`, `javascript:`, `data:`, `vbscript:`,
/// `http://`, `https://`, `ftp://`, `ws://`, `wss://`, `//`, `url(`, comments, DOCTYPE, and
/// malformed/unclosed tags.
pub fn sanitize_and_validate_sandboxed_ui_html(raw: &str) -> Result<String, PluginError> {
    let bytes = raw.len();
    if bytes > u32::MAX as usize || !is_sandboxed_ui_size_allowed(bytes as u32) {
        return Err(PluginError::PolicyRejected(format!(
            "sandboxed UI payload size {bytes} must be strictly < {MAX_SANDBOXED_UI_BYTES} bytes"
        )));
    }
    if raw.contains('\0') {
        return Err(PluginError::PolicyRejected(
            "sandboxed UI contains forbidden NUL byte".into(),
        ));
    }

    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    let n = chars.len();

    while i < n {
        if chars[i] != '<' {
            let start = i;
            while i < n && chars[i] != '<' {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            let decoded_check = decode_and_strip_controls(&text);
            if decoded_check.contains("javascript:")
                || decoded_check.contains("vbscript:")
                || decoded_check.contains("url(")
            {
                return Err(PluginError::PolicyRejected(
                    "sandboxed UI text contains forbidden script/url construct".into(),
                ));
            }
            out.push_str(&escape_html_text(&decode_html_entities_once(&text)));
            continue;
        }

        i += 1; // skip '<'
        if i >= n {
            return Err(PluginError::PolicyRejected(
                "sandboxed UI contains truncated tag".into(),
            ));
        }
        if chars[i] == '!' || chars[i] == '?' {
            return Err(PluginError::PolicyRejected(
                "sandboxed UI forbids comments, DOCTYPE, and processing instructions".into(),
            ));
        }
        let closing = if chars[i] == '/' {
            i += 1;
            true
        } else {
            false
        };
        while i < n && chars[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '-') {
            i += 1;
        }
        let tag: String = chars[name_start..i]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        if tag.is_empty() || !ALLOWED_HTML_TAGS.contains(&tag.as_str()) {
            return Err(PluginError::PolicyRejected(format!(
                "sandboxed UI forbids tag '<{tag}>'"
            )));
        }

        if closing {
            while i < n && chars[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= n || chars[i] != '>' {
                return Err(PluginError::PolicyRejected(format!(
                    "sandboxed UI malformed closing tag '</{tag}>'"
                )));
            }
            i += 1;
            out.push_str(&format!("</{tag}>"));
            continue;
        }

        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        loop {
            while i < n && chars[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= n {
                return Err(PluginError::PolicyRejected(format!(
                    "sandboxed UI unclosed tag '<{tag}>'"
                )));
            }
            if chars[i] == '>' {
                i += 1;
                break;
            }
            if chars[i] == '/' {
                i += 1;
                while i < n && chars[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i >= n || chars[i] != '>' {
                    return Err(PluginError::PolicyRejected(format!(
                        "sandboxed UI malformed self-closing tag '<{tag}>'"
                    )));
                }
                self_closing = true;
                i += 1;
                break;
            }

            let attr_start = i;
            while i < n
                && (chars[i].is_ascii_alphanumeric()
                    || chars[i] == '-'
                    || chars[i] == '_'
                    || chars[i] == ':')
            {
                i += 1;
            }
            let attr_name: String = chars[attr_start..i]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            if attr_name.is_empty() {
                return Err(PluginError::PolicyRejected(format!(
                    "sandboxed UI contains invalid attribute character in '<{tag}>'"
                )));
            }
            while i < n && chars[i].is_ascii_whitespace() {
                i += 1;
            }
            let attr_val = if i < n && chars[i] == '=' {
                i += 1;
                while i < n && chars[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i >= n {
                    return Err(PluginError::PolicyRejected(
                        "sandboxed UI truncated attribute value".into(),
                    ));
                }
                if chars[i] == '"' || chars[i] == '\'' {
                    let q = chars[i];
                    i += 1;
                    let vstart = i;
                    while i < n && chars[i] != q {
                        i += 1;
                    }
                    if i >= n {
                        return Err(PluginError::PolicyRejected(
                            "sandboxed UI unclosed quoted attribute value".into(),
                        ));
                    }
                    let val: String = chars[vstart..i].iter().collect();
                    i += 1;
                    val
                } else {
                    let vstart = i;
                    while i < n && !chars[i].is_ascii_whitespace() && chars[i] != '>' {
                        i += 1;
                    }
                    chars[vstart..i].iter().collect()
                }
            } else {
                String::new()
            };

            if attr_name.starts_with("on") {
                return Err(PluginError::PolicyRejected(format!(
                    "sandboxed UI forbids inline event attribute '{attr_name}'"
                )));
            }
            let folded = decode_and_strip_controls(&attr_val);
            for bad in [
                "javascript:",
                "vbscript:",
                "data:",
                "http://",
                "https://",
                "ftp://",
                "ws://",
                "wss://",
                "url(",
                "@import",
            ] {
                if folded.contains(bad) {
                    return Err(PluginError::PolicyRejected(format!(
                        "sandboxed UI attribute '{attr_name}' contains forbidden construct '{bad}'"
                    )));
                }
            }
            if attr_name == "href" {
                if tag != "a" {
                    return Err(PluginError::PolicyRejected(format!(
                        "sandboxed UI forbids 'href' on '<{tag}>'"
                    )));
                }
                if folded.starts_with("//") || !folded.starts_with('#') {
                    return Err(PluginError::PolicyRejected(format!(
                        "sandboxed UI only allows fragment '#...' href values, got '{attr_val}'"
                    )));
                }
            } else if !ALLOWED_HTML_ATTRS.contains(&attr_name.as_str()) {
                return Err(PluginError::PolicyRejected(format!(
                    "sandboxed UI forbids attribute '{attr_name}' on '<{tag}>'"
                )));
            }
            let clean_val = decode_html_entities_once(&attr_val);
            attrs.push((attr_name, clean_val));
        }

        out.push('<');
        out.push_str(&tag);
        for (k, v) in attrs {
            out.push(' ');
            out.push_str(&k);
            out.push_str("=\"");
            out.push_str(&escape_html_text(&v));
            out.push('"');
        }
        if self_closing && VOID_HTML_TAGS.contains(&tag.as_str()) {
            out.push_str(" />");
        } else {
            out.push('>');
        }
    }

    Ok(out)
}

pub fn validate_sandboxed_ui_html(raw: &str) -> Result<(), PluginError> {
    let _ = sanitize_and_validate_sandboxed_ui_html(raw)?;
    Ok(())
}

fn validate_extension_array(label: &str, items: &[Value]) -> Result<(), PluginError> {
    if items.len() > MAX_EXTENSION_ITEMS_PER_POINT {
        return Err(PluginError::ManifestInvalid(format!(
            "contributes.{label} exceeds max {MAX_EXTENSION_ITEMS_PER_POINT} entries"
        )));
    }
    for (idx, item) in items.iter().enumerate() {
        let obj = item.as_object().ok_or_else(|| {
            PluginError::ManifestInvalid(format!(
                "contributes.{label}[{idx}] must be a JSON object"
            ))
        })?;
        let has_ident = ["id", "name", "title", "op"].iter().any(|k| {
            obj.get(*k)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
        });
        if !has_ident {
            return Err(PluginError::ManifestInvalid(format!(
                "contributes.{label}[{idx}] requires non-empty id, name, title, or op"
            )));
        }
        if label == "sidebarCards" {
            if let Some(html) = obj.get("html").and_then(Value::as_str) {
                validate_sandboxed_ui_html(html)?;
            }
        }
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
    let _ = validate_plugin_key(&manifest.plugin_key())?;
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

    // L2: every declared data_file must exist as a regular non-symlink file inside plugin_root.
    for rel in &manifest.data_files {
        let p = validate_relative_plugin_path(plugin_root, rel)?;
        let meta = fs::symlink_metadata(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                PluginError::ManifestInvalid(format!("declared data_file '{rel}' does not exist"))
            } else {
                PluginError::Io(e)
            }
        })?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(PluginError::PolicyRejected(format!(
                "declared data_file '{rel}' must be a regular file"
            )));
        }
    }

    // L2: validate contributes shapes for all 6 extension points.
    validate_extension_array("agentHarnesses", &manifest.contributes.agent_harnesses)?;
    validate_extension_array("skills", &manifest.contributes.skills)?;
    validate_extension_array("taskSources", &manifest.contributes.task_sources)?;
    validate_extension_array("connections", &manifest.contributes.connections)?;
    validate_extension_array("sidebarCards", &manifest.contributes.sidebar_cards)?;
    validate_extension_array("jevPolicies", &manifest.contributes.jev_policies)?;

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
            // M6: Reject secret-like env_allow entries at manifest load time too.
            for env_key in &worker.env_allow {
                if env_key.is_empty() || env_key.contains('=') || is_secret_like_env_key(env_key) {
                    return Err(PluginError::PolicyRejected(format!(
                        "forbidden secret-like worker env_allow key '{env_key}'"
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
