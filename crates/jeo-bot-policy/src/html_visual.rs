//! Self-contained Web UI inline HTML visuals policy:
//! - Strictly `< 512 KiB` (`524_288` bytes)
//! - Safe filename regex (`^[a-zA-Z0-9][a-zA-Z0-9._-]{0,120}\.html$`)
//! - Max `8` `::jeo-visual{file="name.html" title="..."}` directives per reply
//! - Tokenizing HTML/CSS sanitizer rejecting external URLs/CDNs, `<script>`, `<audio>`,
//!   `<video>`, `<iframe>`, `on*`, `javascript:`, `vbscript:`, `data:text/html`, and `100vh`
//! - Wraps output with live theme CSS tokens for `<iframe sandbox="" srcdoc="...">`

use jeo_bot_types::VisualDirective;
use thiserror::Error;

pub const MAX_INLINE_VISUAL_BYTES: usize = 512 * 1024;
pub const MAX_VISUAL_DIRECTIVES_PER_REPLY: usize = 8;

const ALLOWED_VISUAL_TAGS: &[&str] = &[
    "div",
    "span",
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "aside",
    "nav",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "th",
    "td",
    "caption",
    "strong",
    "em",
    "b",
    "i",
    "u",
    "s",
    "code",
    "pre",
    "blockquote",
    "hr",
    "br",
    "small",
    "sub",
    "sup",
    "mark",
    "figure",
    "figcaption",
    "details",
    "summary",
    "style",
    "svg",
    "g",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "defs",
    "lineargradient",
    "stop",
    "title",
    "desc",
];

const ALLOWED_VISUAL_ATTRS: &[&str] = &[
    "class",
    "id",
    "title",
    "role",
    "aria-label",
    "aria-hidden",
    "colspan",
    "rowspan",
    "scope",
    "open",
    "viewbox",
    "width",
    "height",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "d",
    "points",
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-dasharray",
    "opacity",
    "fill-opacity",
    "stroke-opacity",
    "transform",
    "text-anchor",
    "dominant-baseline",
    "font-size",
    "font-weight",
    "offset",
    "stop-color",
    "stop-opacity",
];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VisualPolicyError {
    #[error("invalid visual filename '{0}'")]
    InvalidFilename(String),
    #[error("inline visual rejected: {0}")]
    Rejected(String),
}

pub fn validate_visual_filename(name: &str) -> Result<(), VisualPolicyError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed.ends_with(".html")
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.len() > 125
    {
        return Err(VisualPolicyError::InvalidFilename(name.to_string()));
    }
    let bytes = trimmed.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(VisualPolicyError::InvalidFilename(name.to_string()));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
    {
        return Err(VisualPolicyError::InvalidFilename(name.to_string()));
    }
    Ok(())
}

/// Parses standalone `::jeo-visual{file="name.html" title="..."}` directives (max 8).
pub fn extract_visual_directives(text: &str) -> Vec<VisualDirective> {
    let mut out = Vec::new();
    for line in text.lines() {
        if out.len() >= MAX_VISUAL_DIRECTIVES_PER_REPLY {
            break;
        }
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("::jeo-visual{") else {
            continue;
        };
        let Some(inner) = rest.strip_suffix('}') else {
            continue;
        };
        let file = extract_attr_value(inner, "file");
        let title = extract_attr_value(inner, "title").unwrap_or_default();
        if let Some(f) = file {
            if validate_visual_filename(&f).is_ok() {
                out.push(VisualDirective { file: f, title });
            }
        }
    }
    out
}

fn extract_attr_value(inner: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let start = inner.find(&needle)? + needle.len();
    let end_rel = inner[start..].find('"')?;
    Some(inner[start..start + end_rel].trim().to_string())
}

fn escape_html(s: &str) -> String {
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

fn contains_forbidden_uri_or_css(lower: &str) -> Option<&'static str> {
    [
        "http://",
        "https://",
        "ftp://",
        "ws://",
        "wss://",
        "javascript:",
        "vbscript:",
        "data:text/html",
        "url(",
        "@import",
        "expression(",
        "behavior:",
        "-moz-binding",
        "100vh",
        "100dvh",
        "100svh",
        "100lvh",
    ]
    .into_iter()
    .find(|&pat| lower.contains(pat))
}

/// Validates and canonically re-emits a self-contained inline visual HTML document (`< 512 KiB`)
/// with live theme token fallbacks injected, ready strictly for `<iframe sandbox="" srcdoc="...">`.
pub fn sanitize_inline_visual_html(raw: &str) -> Result<String, VisualPolicyError> {
    if raw.len() >= MAX_INLINE_VISUAL_BYTES {
        return Err(VisualPolicyError::Rejected(format!(
            "visual size {} must be strictly < {MAX_INLINE_VISUAL_BYTES} bytes",
            raw.len()
        )));
    }
    if raw.contains('\0') {
        return Err(VisualPolicyError::Rejected("contains NUL byte".into()));
    }
    // Strip optional outer `<!DOCTYPE html>`, `<html>`, `<head>`, `<body>` wrappers cleanly.
    let lowered_full = raw.to_ascii_lowercase();
    for forbidden_tag in [
        "<script", "<audio", "<video", "<iframe", "<object", "<embed", "<meta", "<link", "<base",
        "<form", "<input", "<img", "<source",
    ] {
        if lowered_full.contains(forbidden_tag) {
            return Err(VisualPolicyError::Rejected(format!(
                "forbidden tag '{forbidden_tag}>'"
            )));
        }
    }
    if let Some(pat) = contains_forbidden_uri_or_css(&lowered_full) {
        return Err(VisualPolicyError::Rejected(format!(
            "forbidden external URL/CSS pattern '{pat}'"
        )));
    }
    // Check protocol-relative `//host` URLs outside CSS comments.
    if raw.contains("\"//") || raw.contains("'//") {
        return Err(VisualPolicyError::Rejected(
            "protocol-relative URL forbidden".into(),
        ));
    }

    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len() + 512);
    let mut i = 0usize;
    let n = chars.len();
    let mut in_style = false;

    while i < n {
        if chars[i] != '<' {
            let start = i;
            while i < n && chars[i] != '<' {
                i += 1;
            }
            let txt: String = chars[start..i].iter().collect();
            if in_style {
                let lc = txt.to_ascii_lowercase();
                if let Some(pat) = contains_forbidden_uri_or_css(&lc) {
                    return Err(VisualPolicyError::Rejected(format!(
                        "forbidden CSS construct '{pat}'"
                    )));
                }
                out.push_str(&txt);
            } else {
                out.push_str(&escape_html(&txt));
            }
            continue;
        }

        i += 1; // skip '<'
        if i >= n {
            return Err(VisualPolicyError::Rejected("truncated tag".into()));
        }
        if chars[i] == '!' || chars[i] == '?' {
            // Skip HTML comments / doctype declarations safely without emitting raw markup.
            let marker: String = chars[i..n.min(i + 9)].iter().collect();
            if marker.to_ascii_lowercase().starts_with("!doctype") {
                while i < n && chars[i] != '>' {
                    i += 1;
                }
                i = (i + 1).min(n);
                continue;
            }
            return Err(VisualPolicyError::Rejected(
                "comments and processing instructions are forbidden".into(),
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

        // Allow bare structural wrappers without emitting duplicate html/head/body.
        if matches!(tag.as_str(), "html" | "head" | "body") {
            while i < n && chars[i] != '>' {
                i += 1;
            }
            i = (i + 1).min(n);
            continue;
        }
        if tag.is_empty() || !ALLOWED_VISUAL_TAGS.contains(&tag.as_str()) {
            return Err(VisualPolicyError::Rejected(format!(
                "disallowed tag '<{tag}>'"
            )));
        }

        if closing {
            while i < n && chars[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= n || chars[i] != '>' {
                return Err(VisualPolicyError::Rejected(format!(
                    "malformed closing tag '</{tag}>'"
                )));
            }
            i += 1;
            if tag == "style" {
                in_style = false;
            }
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
                return Err(VisualPolicyError::Rejected(format!(
                    "unclosed tag '<{tag}>'"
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
                    return Err(VisualPolicyError::Rejected(format!(
                        "malformed self-closing tag '<{tag}>'"
                    )));
                }
                i += 1;
                self_closing = true;
                break;
            }
            let a_start = i;
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '-' || chars[i] == '_')
            {
                i += 1;
            }
            let attr_name: String = chars[a_start..i]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            if attr_name.is_empty() {
                return Err(VisualPolicyError::Rejected(format!(
                    "invalid attribute in '<{tag}>'"
                )));
            }
            if attr_name.starts_with("on")
                || attr_name == "style"
                || !ALLOWED_VISUAL_ATTRS.contains(&attr_name.as_str())
            {
                return Err(VisualPolicyError::Rejected(format!(
                    "disallowed attribute '{attr_name}' on '<{tag}>'"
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
                    return Err(VisualPolicyError::Rejected(
                        "truncated attribute value".into(),
                    ));
                }
                if chars[i] == '"' || chars[i] == '\'' {
                    let q = chars[i];
                    i += 1;
                    let v_start = i;
                    while i < n && chars[i] != q {
                        i += 1;
                    }
                    if i >= n {
                        return Err(VisualPolicyError::Rejected(
                            "unclosed attribute quote".into(),
                        ));
                    }
                    let v: String = chars[v_start..i].iter().collect();
                    i += 1;
                    v
                } else {
                    let v_start = i;
                    while i < n && !chars[i].is_ascii_whitespace() && chars[i] != '>' {
                        i += 1;
                    }
                    chars[v_start..i].iter().collect()
                }
            } else {
                String::new()
            };
            let lv = attr_val.to_ascii_lowercase();
            if let Some(pat) = contains_forbidden_uri_or_css(&lv) {
                return Err(VisualPolicyError::Rejected(format!(
                    "forbidden attribute value pattern '{pat}'"
                )));
            }
            attrs.push((attr_name, attr_val));
        }

        if tag == "style" {
            in_style = !self_closing;
        }
        out.push('<');
        out.push_str(&tag);
        for (k, v) in attrs {
            out.push(' ');
            out.push_str(&k);
            out.push_str("=\"");
            out.push_str(&escape_html(&v));
            out.push('"');
        }
        if self_closing {
            out.push_str(" />");
        } else {
            out.push('>');
        }
    }

    let theme_style = ":root{--background:#0f1419;--foreground:#e6edf3;--card:#161b22;--popover:#1c2128;--primary:#3b82f6;--secondary:#21262d;--muted:#8b949e;--accent:#2563eb;--destructive:#f85149;--border:#30363d;--input:#30363d;--ring:#3b82f6;--radius:8px;--font-sans:system-ui,sans-serif;--font-mono:ui-monospace,monospace;--chart-1:#3b82f6;--chart-2:#10b981;--chart-3:#f59e0b;--chart-4:#ef4444;--chart-5:#8b5cf6}body{margin:0;padding:12px;font-family:var(--font-sans);background:var(--card);color:var(--foreground);line-height:1.45}";
    Ok(format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>{theme_style}</style></head><body>{out}</body></html>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_visual_sanitizer_and_directives() {
        let txt =
            "Here is a chart:\n::jeo-visual{file=\"latency-chart.html\" title=\"Latency\"}\nDone.";
        let dirs = extract_visual_directives(txt);
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].file, "latency-chart.html");

        assert!(validate_visual_filename("../escape.html").is_err());
        assert!(validate_visual_filename("good-chart_1.html").is_ok());

        let good = "<div class=\"card\"><h3>Stats</h3><svg viewBox=\"0 0 100 20\"><rect x=\"0\" y=\"0\" width=\"60\" height=\"16\" fill=\"#3b82f6\" /></svg></div>";
        let sanitized = sanitize_inline_visual_html(good).unwrap();
        assert!(sanitized.contains("--background:"));
        assert!(sanitized.contains("<svg viewbox=\"0 0 100 20\">"));

        for bad in [
            "<script>alert(1)</script>",
            "<audio src=\"x\"></audio>",
            "<video src=\"x\"></video>",
            "<div onclick=\"alert(1)\">x</div>",
            "<style>.box{height:100vh}</style>",
            "<style>@import 'https://cdn.example/x.css';</style>",
            "<div>https://cdn.jsdelivr.net/npm/foo</div>",
            &"a".repeat(MAX_INLINE_VISUAL_BYTES),
        ] {
            assert!(
                sanitize_inline_visual_html(bad).is_err(),
                "expected reject for visual: {}",
                &bad[..bad.len().min(60)]
            );
        }
    }
}
