//! Pure-safe validation for Wave 5A multi-format `Artifact Builder` and `Your files` vault.

use crate::html_visual::sanitize_inline_visual_html;
use jeo_bot_types::ArtifactFormat;
use thiserror::Error;

pub const MAX_ARTIFACT_BYTES: usize = 512 * 1024;
pub const MAX_SPACE_FILE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_ARTIFACT_TITLE_CHARS: usize = 160;
pub const MAX_SPACE_FILE_PATH_BYTES: usize = 255;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ArtifactPolicyError {
    #[error("invalid artifact title: {0}")]
    InvalidTitle(String),
    #[error("invalid artifact content: {0}")]
    InvalidContent(String),
    #[error("invalid file path '{0}': {1}")]
    InvalidFilePath(String, String),
    #[error("file too large ({0} bytes > max {MAX_SPACE_FILE_BYTES} bytes)")]
    FileTooLarge(usize),
    #[error("disallowed MIME type '{0}'")]
    DisallowedMime(String),
}

pub fn validate_artifact_title(title: &str) -> Result<String, ArtifactPolicyError> {
    let trimmed = title.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_ARTIFACT_TITLE_CHARS
        || trimmed.chars().any(|c| c.is_control() || c == '\0')
    {
        return Err(ArtifactPolicyError::InvalidTitle(format!(
            "title must be 1..={MAX_ARTIFACT_TITLE_CHARS} non-control characters"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates artifact content (`<= 512 KiB`) and returns optional sanitized `srcdoc` for HTML/SVG.
pub fn validate_artifact_content(
    format: ArtifactFormat,
    content: &str,
) -> Result<Option<String>, ArtifactPolicyError> {
    if content.len() > MAX_ARTIFACT_BYTES {
        return Err(ArtifactPolicyError::InvalidContent(format!(
            "content size {} exceeds max {MAX_ARTIFACT_BYTES} bytes",
            content.len()
        )));
    }
    if content.contains('\0') {
        return Err(ArtifactPolicyError::InvalidContent(
            "content must not contain NUL bytes".into(),
        ));
    }
    match format {
        ArtifactFormat::Html | ArtifactFormat::Svg => {
            if content.len() >= MAX_ARTIFACT_BYTES {
                return Err(ArtifactPolicyError::InvalidContent(
                    "HTML/SVG artifact must be strictly < 512 KiB".into(),
                ));
            }
            let srcdoc = sanitize_inline_visual_html(content)
                .map_err(|e| ArtifactPolicyError::InvalidContent(e.to_string()))?;
            Ok(Some(srcdoc))
        }
        ArtifactFormat::Json => {
            serde_json::from_str::<serde_json::Value>(content)
                .map_err(|e| ArtifactPolicyError::InvalidContent(format!("invalid JSON: {e}")))?;
            Ok(None)
        }
        ArtifactFormat::Markdown | ArtifactFormat::Code | ArtifactFormat::Csv => Ok(None),
    }
}

/// Strictly validates a relative path inside `$JEO_BOT_HOME/spaces/<slug>/files/`.
/// Rejects absolute paths, `..`, `.`, backslashes, NUL/control bytes, leading/trailing slashes,
/// and paths > 255 bytes.
pub fn validate_space_file_rel_path(rel: &str) -> Result<String, ArtifactPolicyError> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SPACE_FILE_PATH_BYTES {
        return Err(ArtifactPolicyError::InvalidFilePath(
            rel.to_string(),
            "path must be 1..=255 bytes".into(),
        ));
    }
    if trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.chars().any(char::is_control)
    {
        return Err(ArtifactPolicyError::InvalidFilePath(
            rel.to_string(),
            "absolute path, backslash, trailing slash, or control char forbidden".into(),
        ));
    }
    let mut cleaned = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(ArtifactPolicyError::InvalidFilePath(
                rel.to_string(),
                "empty, '.', or '..' segment forbidden".into(),
            ));
        }
        if seg.contains(':')
            || !seg
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
        {
            return Err(ArtifactPolicyError::InvalidFilePath(
                rel.to_string(),
                format!("unsupported character in segment '{seg}'"),
            ));
        }
        cleaned.push(seg);
    }
    Ok(cleaned.join("/"))
}

pub fn infer_safe_mime_type(
    rel_path: &str,
    explicit: Option<&str>,
) -> Result<String, ArtifactPolicyError> {
    if let Some(m) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = m.to_ascii_lowercase();
        let allowed = lower.starts_with("text/")
            || matches!(
                lower.as_str(),
                "application/json"
                    | "application/pdf"
                    | "application/xml"
                    | "application/octet-stream"
                    | "application/yaml"
                    | "image/png"
                    | "image/jpeg"
                    | "image/webp"
                    | "image/gif"
                    | "image/svg+xml"
            );
        if !allowed {
            return Err(ArtifactPolicyError::DisallowedMime(m.to_string()));
        }
        return Ok(lower);
    }
    let ext = rel_path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let guessed = match ext.as_str() {
        "txt" | "log" | "rs" | "js" | "mjs" | "ts" | "py" | "toml" | "yaml" | "yml" => "text/plain",
        "md" => "text/markdown",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    };
    Ok(guessed.to_string())
}

pub fn sanitize_download_filename(rel_path: &str) -> String {
    let base = rel_path.rsplit('/').next().unwrap_or("download.bin");
    let clean: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(120)
        .collect();
    if clean.is_empty() {
        "download.bin".to_string()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_and_space_file_validators() {
        assert!(validate_artifact_content(ArtifactFormat::Json, "{\"ok\":true}").is_ok());
        assert!(validate_artifact_content(ArtifactFormat::Json, "{bad}").is_err());
        assert!(
            validate_artifact_content(ArtifactFormat::Html, "<h3>Hi</h3>")
                .unwrap()
                .is_some()
        );
        assert!(
            validate_artifact_content(ArtifactFormat::Html, "<script>alert(1)</script>").is_err()
        );
        assert!(validate_artifact_content(
            ArtifactFormat::Svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"5\" height=\"5\"/></svg>"
        )
        .unwrap()
        .is_some());

        assert_eq!(
            validate_space_file_rel_path("notes/q1.md").unwrap(),
            "notes/q1.md"
        );
        for bad in [
            "../secret",
            "/etc/passwd",
            "a/../b",
            "a\\b",
            "a//b",
            "./x",
            "dir/",
        ] {
            assert!(
                validate_space_file_rel_path(bad).is_err(),
                "expected reject for '{bad}'"
            );
        }
        assert!(infer_safe_mime_type("x.exe", Some("application/x-msdownload")).is_err());
        assert_eq!(
            infer_safe_mime_type("report.csv", None).unwrap(),
            "text/csv"
        );
    }
}
