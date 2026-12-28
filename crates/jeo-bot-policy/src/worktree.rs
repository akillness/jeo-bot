//! Git worktree validation, path containment, and deterministic `jeo.yaml`/`orca.yaml` hook parser.

use jeo_bot_types::{RepoHookConfig, WorktreeSetupMode};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

pub const WORKTREE_NAME_MAX_LEN: usize = 64;
pub const WORKTREE_HOOK_MIN_TIMEOUT_SECS: u64 = 1;
pub const WORKTREE_HOOK_DEFAULT_TIMEOUT_SECS: u64 = 60;
pub const WORKTREE_HOOK_MAX_TIMEOUT_SECS: u64 = 600;
pub const MAX_REPO_HOOK_YAML_BYTES: u64 = 64 * 1024;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WorktreePolicyError {
    #[error(
        "invalid worktree name '{0}': must match ^[a-zA-Z0-9][a-zA-Z0-9._-]{{0,63}}$ without '..'"
    )]
    InvalidName(String),
    #[error("invalid {kind} '{value}': {reason}")]
    InvalidRef {
        kind: &'static str,
        value: String,
        reason: String,
    },
    #[error("invalid worktree path: {0}")]
    InvalidPath(String),
    #[error("invalid repo hook config ({source_file}): {reason}")]
    InvalidHookConfig { source_file: String, reason: String },
}

/// Validates worktree name: `^[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$` and forbids `..`.
pub fn validate_worktree_name(name: &str) -> Result<String, WorktreePolicyError> {
    let trimmed = name.trim();
    let bytes = trimmed.as_bytes();
    if bytes.is_empty() || bytes.len() > WORKTREE_NAME_MAX_LEN {
        return Err(WorktreePolicyError::InvalidName(name.to_string()));
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(WorktreePolicyError::InvalidName(name.to_string()));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(WorktreePolicyError::InvalidName(name.to_string()));
    }
    if trimmed.contains("..") {
        return Err(WorktreePolicyError::InvalidName(name.to_string()));
    }
    Ok(trimmed.to_string())
}

/// Validates a git branch name or base ref while forbidding option injection,
/// traversal, control chars, whitespace, and shell metacharacters.
pub fn validate_git_ref_name(kind: &'static str, raw: &str) -> Result<String, WorktreePolicyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(WorktreePolicyError::InvalidRef {
            kind,
            value: raw.to_string(),
            reason: "must not be empty".to_string(),
        });
    }
    if trimmed.len() > 200 {
        return Err(WorktreePolicyError::InvalidRef {
            kind,
            value: raw.to_string(),
            reason: "must be <= 200 bytes".to_string(),
        });
    }
    if trimmed.starts_with('-') {
        return Err(WorktreePolicyError::InvalidRef {
            kind,
            value: raw.to_string(),
            reason: "must not start with '-'".to_string(),
        });
    }
    if trimmed.starts_with('/') || trimmed.ends_with('/') {
        return Err(WorktreePolicyError::InvalidRef {
            kind,
            value: raw.to_string(),
            reason: "must not start or end with '/'".to_string(),
        });
    }
    if trimmed.starts_with('.') || trimmed.ends_with('.') || trimmed.ends_with(".lock") {
        return Err(WorktreePolicyError::InvalidRef {
            kind,
            value: raw.to_string(),
            reason: "must not start/end with '.' or end with '.lock'".to_string(),
        });
    }
    if trimmed.contains("..") || trimmed.contains("//") || trimmed.contains("@{") {
        return Err(WorktreePolicyError::InvalidRef {
            kind,
            value: raw.to_string(),
            reason: "must not contain '..', '//', or '@{'".to_string(),
        });
    }
    for ch in trimmed.chars() {
        if ch == '\0' || ch.is_control() || ch.is_whitespace() {
            return Err(WorktreePolicyError::InvalidRef {
                kind,
                value: raw.to_string(),
                reason: "must not contain NUL, control chars, or whitespace".to_string(),
            });
        }
        if matches!(
            ch,
            '~' | '^'
                | ':'
                | '?'
                | '*'
                | '['
                | ']'
                | '\\'
                | ';'
                | '&'
                | '|'
                | '$'
                | '`'
                | '('
                | ')'
                | '<'
                | '>'
                | '"'
                | '\''
        ) {
            return Err(WorktreePolicyError::InvalidRef {
                kind,
                value: raw.to_string(),
                reason: format!("contains forbidden character '{ch}'"),
            });
        }
    }
    Ok(trimmed.to_string())
}

/// Validates that `candidate` has no traversal or symlink components, resolves strictly
/// inside `managed_root` (not equal to `managed_root` itself), and does not overlap any
/// entry in `forbidden_roots`.
pub fn validate_managed_worktree_path(
    managed_root: &Path,
    candidate: &Path,
    forbidden_roots: &[&Path],
) -> Result<PathBuf, WorktreePolicyError> {
    let raw_root = managed_root.to_string_lossy();
    let raw_cand = candidate.to_string_lossy();
    if raw_root.trim().is_empty()
        || raw_cand.trim().is_empty()
        || raw_root.contains(['\0', '\r', '\n'])
        || raw_cand.contains(['\0', '\r', '\n'])
    {
        return Err(WorktreePolicyError::InvalidPath(
            "path is empty or contains control characters".to_string(),
        ));
    }

    for comp in candidate.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(WorktreePolicyError::InvalidPath(format!(
                "path '{}' must not contain '..'",
                candidate.display()
            )));
        }
    }

    let canon_root = fs::canonicalize(managed_root).map_err(|e| {
        WorktreePolicyError::InvalidPath(format!(
            "cannot canonicalize managed root '{}': {e}",
            managed_root.display()
        ))
    })?;
    if !canon_root.is_dir() {
        return Err(WorktreePolicyError::InvalidPath(format!(
            "managed root '{}' is not a directory",
            canon_root.display()
        )));
    }

    // Derive the relative subpath inside the managed root before symlink inspection so OS-level
    // symlinks above the managed root (e.g. macOS /var -> /private/var, /tmp -> /private/tmp)
    // do not cause false rejections.
    let rel = candidate
        .strip_prefix(managed_root)
        .or_else(|_| candidate.strip_prefix(&canon_root))
        .map_err(|_| {
            WorktreePolicyError::InvalidPath(format!(
                "'{}' escapes managed worktree root '{}'",
                candidate.display(),
                canon_root.display()
            ))
        })?;
    if rel.as_os_str().is_empty() {
        return Err(WorktreePolicyError::InvalidPath(format!(
            "'{}' escapes managed worktree root '{}'",
            candidate.display(),
            canon_root.display()
        )));
    }

    // Reject symlinks anywhere along `rel` inside the managed root (even if the leaf does not exist yet).
    let mut prefix = canon_root.clone();
    for comp in rel.components() {
        prefix.push(comp);
        if let Ok(meta) = fs::symlink_metadata(&prefix) {
            if meta.file_type().is_symlink() {
                return Err(WorktreePolicyError::InvalidPath(format!(
                    "symlink component rejected at '{}'",
                    prefix.display()
                )));
            }
        }
    }

    let resolved = if candidate.exists() {
        fs::canonicalize(candidate).map_err(|e| {
            WorktreePolicyError::InvalidPath(format!(
                "cannot canonicalize candidate '{}': {e}",
                candidate.display()
            ))
        })?
    } else {
        let mut cur = candidate;
        let mut missing_parts = Vec::new();
        while !cur.exists() {
            let name = cur.file_name().ok_or_else(|| {
                WorktreePolicyError::InvalidPath(format!(
                    "candidate '{}' has no resolvable parent",
                    candidate.display()
                ))
            })?;
            missing_parts.push(name.to_os_string());
            cur = cur.parent().ok_or_else(|| {
                WorktreePolicyError::InvalidPath(format!(
                    "candidate '{}' has no parent directory",
                    candidate.display()
                ))
            })?;
        }
        let mut base = fs::canonicalize(cur).map_err(|e| {
            WorktreePolicyError::InvalidPath(format!(
                "cannot canonicalize parent '{}': {e}",
                cur.display()
            ))
        })?;
        for part in missing_parts.into_iter().rev() {
            base.push(part);
        }
        base
    };

    if !resolved.starts_with(&canon_root) || resolved == canon_root {
        return Err(WorktreePolicyError::InvalidPath(format!(
            "'{}' escapes managed worktree root '{}'",
            resolved.display(),
            canon_root.display()
        )));
    }

    for root in forbidden_roots {
        let target_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if target_root.is_absolute()
            && (resolved.starts_with(&target_root) || target_root.starts_with(&resolved))
        {
            return Err(WorktreePolicyError::InvalidPath(format!(
                "'{}' overlaps protected root '{}'",
                resolved.display(),
                target_root.display()
            )));
        }
    }

    Ok(resolved)
}

pub fn clamp_hook_timeout_secs(raw: u64) -> u64 {
    raw.clamp(
        WORKTREE_HOOK_MIN_TIMEOUT_SECS,
        WORKTREE_HOOK_MAX_TIMEOUT_SECS,
    )
}

/// Fail-closed gate: repo hooks execute only on explicit `--setup run`.
pub const fn should_run_repo_hook(mode: WorktreeSetupMode) -> bool {
    matches!(mode, WorktreeSetupMode::Run)
}

fn is_block_scalar_indicator(val: &str) -> Option<(bool, char)> {
    let before_comment = match val.find(" #") {
        Some(idx) => val[..idx].trim_end(),
        None => val.trim(),
    };
    let (folded, chomp) = match before_comment {
        "|" => (false, 'c'),
        "|-" => (false, '-'),
        "|+" => (false, '+'),
        ">" => (true, 'c'),
        ">-" => (true, '-'),
        ">+" => (true, '+'),
        _ => return None,
    };
    Some((folded, chomp))
}

fn unquote_yaml_scalar(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => return Err("unterminated escape in double-quoted string".to_string()),
                }
            } else if ch == '"' {
                closed = true;
                break;
            } else {
                out.push(ch);
            }
        }
        if !closed {
            return Err("unterminated double-quoted string".to_string());
        }
        let trailing: String = chars.collect();
        let trailing_trimmed = trailing.trim_start();
        if !trailing_trimmed.is_empty() && !trailing_trimmed.starts_with('#') {
            return Err("unexpected trailing characters after double-quoted string".to_string());
        }
        return Ok(out);
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    out.push('\'');
                } else {
                    closed = true;
                    break;
                }
            } else {
                out.push(ch);
            }
        }
        if !closed {
            return Err("unterminated single-quoted string".to_string());
        }
        let trailing: String = chars.collect();
        let trailing_trimmed = trailing.trim_start();
        if !trailing_trimmed.is_empty() && !trailing_trimmed.starts_with('#') {
            return Err("unexpected trailing characters after single-quoted string".to_string());
        }
        return Ok(out);
    }
    // Strip inline `# comment` only when preceded by whitespace.
    let mut out = trimmed;
    if let Some(idx) = trimmed.find(" #") {
        out = trimmed[..idx].trim_end();
    }
    if is_block_scalar_indicator(out).is_some() {
        return Err("block scalar indicator requires indented body lines".to_string());
    }
    Ok(out.to_string())
}

fn consume_yaml_block_scalar(
    lines: &[&str],
    start_idx: usize,
    key_indent: usize,
    folded: bool,
    chomp: char,
    source_file: &str,
    line_no: usize,
) -> Result<(String, usize), WorktreePolicyError> {
    let mut idx = start_idx;
    let mut raw_body: Vec<String> = Vec::new();
    let mut base_indent: Option<usize> = None;

    while idx < lines.len() {
        let line = lines[idx].strip_suffix('\r').unwrap_or(lines[idx]);
        if line.starts_with('\t') {
            return Err(WorktreePolicyError::InvalidHookConfig {
                source_file: source_file.to_string(),
                reason: format!("line {}: tabs are not supported in block scalar", idx + 1),
            });
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            raw_body.push(String::new());
            idx += 1;
            continue;
        }
        let line_indent = line.bytes().take_while(|b| *b == b' ').count();
        if line_indent <= key_indent {
            break;
        }
        let bi = *base_indent.get_or_insert(line_indent);
        let strip_n = bi.min(line.len());
        raw_body.push(line[strip_n..].to_string());
        idx += 1;
    }

    // Trim trailing blank lines unless keep chomp (`+`)
    let mut end_len = raw_body.len();
    if chomp != '+' {
        while end_len > 0 && raw_body[end_len - 1].is_empty() {
            end_len -= 1;
        }
    }
    let body = &raw_body[..end_len];
    if body.iter().all(|l| l.trim().is_empty()) {
        return Err(WorktreePolicyError::InvalidHookConfig {
            source_file: source_file.to_string(),
            reason: format!("line {line_no}: empty block scalar"),
        });
    }

    let rendered = if folded {
        let mut out = String::new();
        let mut prev_blank = false;
        for (i, l) in body.iter().enumerate() {
            if l.is_empty() {
                out.push('\n');
                prev_blank = true;
            } else {
                if i > 0 && !prev_blank {
                    out.push(' ');
                }
                out.push_str(l.trim_end());
                prev_blank = false;
            }
        }
        out
    } else {
        body.join("\n")
    };
    let final_val = if chomp == '-' {
        rendered.trim_end_matches('\n').to_string()
    } else {
        rendered
    };
    if final_val.trim().is_empty() {
        return Err(WorktreePolicyError::InvalidHookConfig {
            source_file: source_file.to_string(),
            reason: format!("line {line_no}: empty block scalar"),
        });
    }
    Ok((final_val, idx))
}

/// Lightweight deterministic parser (zero external YAML crate) for `jeo.yaml` / `orca.yaml`.
/// Supports top-level `setup` / `archive` / `timeout_secs` / `timeout`, Orca-style nested
/// `scripts: { setup, archive }`, YAML block scalars (`|`, `|-`, `|+`, `>`, `>-`, `>+`),
/// and quoted scalars with trailing `#` comments. Duplicate keys or NUL bytes fail closed.
pub fn parse_repo_hook_yaml(
    content: &str,
    source_file: &str,
) -> Result<RepoHookConfig, WorktreePolicyError> {
    if content.contains('\0') {
        return Err(WorktreePolicyError::InvalidHookConfig {
            source_file: source_file.to_string(),
            reason: "contains NUL byte".to_string(),
        });
    }
    let mut setup_command: Option<String> = None;
    let mut archive_command: Option<String> = None;
    let mut timeout_secs: u64 = WORKTREE_HOOK_DEFAULT_TIMEOUT_SECS;
    let mut seen_keys = BTreeSet::new();
    let mut current_section: Option<String> = None;
    let mut section_indent: usize = 0;

    let lines: Vec<&str> = content.lines().collect();
    let mut idx = 0usize;
    while idx < lines.len() {
        let line_no = idx + 1;
        let line = lines[idx].strip_suffix('\r').unwrap_or(lines[idx]);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            idx += 1;
            continue;
        }
        let indent = line.bytes().take_while(|b| *b == b' ').count();
        if line.starts_with('\t') {
            return Err(WorktreePolicyError::InvalidHookConfig {
                source_file: source_file.to_string(),
                reason: format!("line {line_no}: tabs are not supported for indentation"),
            });
        }
        if indent == 0 {
            current_section = None;
            section_indent = 0;
        }
        let Some((k_raw, v_raw)) = trimmed.split_once(':') else {
            return Err(WorktreePolicyError::InvalidHookConfig {
                source_file: source_file.to_string(),
                reason: format!("line {line_no}: expected 'key: value'"),
            });
        };
        let key = k_raw.trim();
        if key.is_empty() {
            return Err(WorktreePolicyError::InvalidHookConfig {
                source_file: source_file.to_string(),
                reason: format!("line {line_no}: empty key"),
            });
        }
        let val_trimmed = v_raw.trim();
        idx += 1;

        if indent == 0 {
            if !seen_keys.insert(key.to_string()) {
                return Err(WorktreePolicyError::InvalidHookConfig {
                    source_file: source_file.to_string(),
                    reason: format!("line {line_no}: duplicate key '{key}'"),
                });
            }
            if val_trimmed.is_empty() {
                current_section = Some(key.to_string());
                section_indent = indent;
                continue;
            }
            let val = if let Some((folded, chomp)) = is_block_scalar_indicator(val_trimmed) {
                let (block_val, next_idx) = consume_yaml_block_scalar(
                    &lines,
                    idx,
                    indent,
                    folded,
                    chomp,
                    source_file,
                    line_no,
                )?;
                idx = next_idx;
                block_val
            } else {
                unquote_yaml_scalar(val_trimmed).map_err(|reason| {
                    WorktreePolicyError::InvalidHookConfig {
                        source_file: source_file.to_string(),
                        reason: format!("line {line_no}: {reason}"),
                    }
                })?
            };
            match key {
                "setup" => {
                    if !val.is_empty() {
                        setup_command = Some(val);
                    }
                }
                "archive" => {
                    if !val.is_empty() {
                        archive_command = Some(val);
                    }
                }
                "timeout" | "timeout_secs" => {
                    let parsed: u64 =
                        val.parse()
                            .map_err(|_| WorktreePolicyError::InvalidHookConfig {
                                source_file: source_file.to_string(),
                                reason: format!("line {line_no}: invalid timeout '{val}'"),
                            })?;
                    timeout_secs = clamp_hook_timeout_secs(parsed);
                }
                _ => {}
            }
        } else if indent > section_indent {
            let Some(ref section) = current_section else {
                continue;
            };
            let full_key = format!("{section}.{key}");
            if !seen_keys.insert(full_key.clone()) {
                return Err(WorktreePolicyError::InvalidHookConfig {
                    source_file: source_file.to_string(),
                    reason: format!("line {line_no}: duplicate key '{full_key}'"),
                });
            }
            let maybe_block = is_block_scalar_indicator(val_trimmed);
            let val = if let Some((folded, chomp)) = maybe_block {
                let (block_val, next_idx) = consume_yaml_block_scalar(
                    &lines,
                    idx,
                    indent,
                    folded,
                    chomp,
                    source_file,
                    line_no,
                )?;
                idx = next_idx;
                Some(block_val)
            } else if section == "scripts" {
                Some(unquote_yaml_scalar(val_trimmed).map_err(|reason| {
                    WorktreePolicyError::InvalidHookConfig {
                        source_file: source_file.to_string(),
                        reason: format!("line {line_no}: {reason}"),
                    }
                })?)
            } else {
                None
            };
            if section == "scripts" {
                let val = val.unwrap_or_default();
                match key {
                    "setup" => {
                        if setup_command.is_some() && !val.is_empty() {
                            return Err(WorktreePolicyError::InvalidHookConfig {
                                source_file: source_file.to_string(),
                                reason: format!("line {line_no}: duplicate setup hook"),
                            });
                        }
                        if !val.is_empty() {
                            setup_command = Some(val);
                        }
                    }
                    "archive" => {
                        if archive_command.is_some() && !val.is_empty() {
                            return Err(WorktreePolicyError::InvalidHookConfig {
                                source_file: source_file.to_string(),
                                reason: format!("line {line_no}: duplicate archive hook"),
                            });
                        }
                        if !val.is_empty() {
                            archive_command = Some(val);
                        }
                    }
                    "timeout" | "timeout_secs" => {
                        let parsed: u64 =
                            val.parse()
                                .map_err(|_| WorktreePolicyError::InvalidHookConfig {
                                    source_file: source_file.to_string(),
                                    reason: format!("line {line_no}: invalid timeout '{val}'"),
                                })?;
                        timeout_secs = clamp_hook_timeout_secs(parsed);
                    }
                    _ => {}
                }
            }
        }
    }

    Ok(RepoHookConfig {
        source_file: source_file.to_string(),
        setup_command,
        archive_command,
        timeout_secs: clamp_hook_timeout_secs(timeout_secs),
    })
}

/// Loads `jeo.yaml` if present, otherwise falls back to `orca.yaml`.
/// Rejects symlinks and files exceeding `MAX_REPO_HOOK_YAML_BYTES`.
pub fn load_repo_hook_config(
    repo_root: &Path,
) -> Result<Option<RepoHookConfig>, WorktreePolicyError> {
    for candidate in ["jeo.yaml", "orca.yaml"] {
        let path = repo_root.join(candidate);
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(WorktreePolicyError::InvalidHookConfig {
                source_file: candidate.to_string(),
                reason: "hook config must be a regular non-symlink file".to_string(),
            });
        }
        if meta.len() > MAX_REPO_HOOK_YAML_BYTES {
            return Err(WorktreePolicyError::InvalidHookConfig {
                source_file: candidate.to_string(),
                reason: format!("file exceeds {MAX_REPO_HOOK_YAML_BYTES} bytes"),
            });
        }
        let content =
            fs::read_to_string(&path).map_err(|e| WorktreePolicyError::InvalidHookConfig {
                source_file: candidate.to_string(),
                reason: e.to_string(),
            })?;
        return parse_repo_hook_yaml(&content, candidate).map(Some);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_worktree_name_and_git_refs() {
        assert!(validate_worktree_name("feat-wave1.0_a").is_ok());
        assert!(validate_worktree_name("a").is_ok());
        assert!(validate_worktree_name(&"a".repeat(64)).is_ok());
        assert!(validate_worktree_name("").is_err());
        assert!(validate_worktree_name("-bad").is_err());
        assert!(validate_worktree_name(".hidden").is_err());
        assert!(validate_worktree_name("bad..name").is_err());
        assert!(validate_worktree_name("bad/name").is_err());
        assert!(validate_worktree_name(&"a".repeat(65)).is_err());
        assert!(validate_worktree_name("bad name").is_err());

        assert!(validate_git_ref_name("branch", "jeo/wave-1").is_ok());
        assert!(validate_git_ref_name("base_ref", "HEAD").is_ok());
        assert!(validate_git_ref_name("branch", "--exec=sh").is_err());
        assert!(validate_git_ref_name("branch", "a..b").is_err());
        assert!(validate_git_ref_name("branch", "a;rm -rf /").is_err());
        assert!(validate_git_ref_name("branch", "a$(id)").is_err());
        assert!(validate_git_ref_name("branch", "foo.lock").is_err());
        assert!(validate_git_ref_name("branch", "bad\nref").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_and_protected_root_overlap() {
        let base = std::env::temp_dir().join(format!(
            "jeo-wt-policy-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let root = base.join("worktrees");
        let outside = base.join("outside");
        let protected = root.join("protected");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&protected).unwrap();

        let escape_link = root.join("link-out");
        std::os::unix::fs::symlink(&outside, &escape_link).unwrap();

        assert!(validate_managed_worktree_path(&root, &escape_link, &[]).is_err());
        assert!(validate_managed_worktree_path(&root, &escape_link.join("child"), &[]).is_err());
        assert!(
            validate_managed_worktree_path(&root, &root.join("..").join("outside"), &[]).is_err()
        );
        assert!(validate_managed_worktree_path(&root, &root, &[]).is_err());
        assert!(validate_managed_worktree_path(
            &root,
            &protected.join("sub"),
            &[protected.as_path()]
        )
        .is_err());
        assert!(validate_managed_worktree_path(&root, &root.join("safe-wt"), &[]).is_ok());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_jeo_yaml_orca_fallback_clamps_timeout_and_rejects_duplicates() {
        let parsed = parse_repo_hook_yaml(
            "setup: \"echo setup\"\narchive: 'echo archive'\ntimeout_secs: 9999\n",
            "jeo.yaml",
        )
        .unwrap();
        assert_eq!(parsed.setup_command.as_deref(), Some("echo setup"));
        assert_eq!(parsed.archive_command.as_deref(), Some("echo archive"));
        assert_eq!(parsed.timeout_secs, 600);

        let orca = parse_repo_hook_yaml(
            "scripts:\n  setup: echo hi # comment\n  archive: echo bye\ntimeout: 0\n",
            "orca.yaml",
        )
        .unwrap();
        assert_eq!(orca.source_file, "orca.yaml");
        assert_eq!(orca.setup_command.as_deref(), Some("echo hi"));
        assert_eq!(orca.archive_command.as_deref(), Some("echo bye"));
        assert_eq!(orca.timeout_secs, 1);

        assert!(parse_repo_hook_yaml("setup: a\nsetup: b\n", "jeo.yaml").is_err());
        assert!(!should_run_repo_hook(WorktreeSetupMode::Skip));
        assert!(should_run_repo_hook(WorktreeSetupMode::Run));

        // Block scalars and quoted trailing comments (H6)
        let block = parse_repo_hook_yaml(
            "setup: |\n  npm ci\n  echo ok\narchive: >-\n  echo line1\n  line2\ntimeout_secs: 30\n",
            "jeo.yaml",
        )
        .unwrap();
        assert_eq!(block.setup_command.as_deref(), Some("npm ci\necho ok"));
        assert_eq!(block.archive_command.as_deref(), Some("echo line1 line2"));

        let nested_block = parse_repo_hook_yaml(
            "scripts:\n  setup: |-\n    echo hi: world\n  archive: 'echo bye' # trailing\n",
            "orca.yaml",
        )
        .unwrap();
        assert_eq!(
            nested_block.setup_command.as_deref(),
            Some("echo hi: world")
        );
        assert_eq!(nested_block.archive_command.as_deref(), Some("echo bye"));

        let quoted_comment = parse_repo_hook_yaml(
            "setup: \"echo hi\" # inline comment\narchive: 'echo ok' # single comment\n",
            "jeo.yaml",
        )
        .unwrap();
        assert_eq!(quoted_comment.setup_command.as_deref(), Some("echo hi"));
        assert_eq!(quoted_comment.archive_command.as_deref(), Some("echo ok"));

        assert!(parse_repo_hook_yaml("setup: |\n", "jeo.yaml").is_err());
        assert!(parse_repo_hook_yaml("setup: |\nkey: val\n", "jeo.yaml").is_err());
        assert!(parse_repo_hook_yaml("setup: \"bad\" trailing\n", "jeo.yaml").is_err());

        let dir = std::env::temp_dir().join(format!(
            "jeo-yaml-fb-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("orca.yaml"), "scripts:\n  setup: echo from-orca\n").unwrap();
        let loaded = load_repo_hook_config(&dir).unwrap().unwrap();
        assert_eq!(loaded.source_file, "orca.yaml");
        assert_eq!(loaded.setup_command.as_deref(), Some("echo from-orca"));

        fs::write(dir.join("jeo.yaml"), "setup: echo from-jeo\n").unwrap();
        let loaded2 = load_repo_hook_config(&dir).unwrap().unwrap();
        assert_eq!(loaded2.source_file, "jeo.yaml");
        assert_eq!(loaded2.setup_command.as_deref(), Some("echo from-jeo"));

        let _ = fs::remove_dir_all(&dir);
    }
}
