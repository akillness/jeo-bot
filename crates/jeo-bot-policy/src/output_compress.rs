//! Lossless/bounded output compression guards to prevent distorting structured
//! data, hashes, diffs, or explicitly raw command invocations.

use serde::{Deserialize, Serialize};

pub const OUTPUT_COMPRESS_MIN_BYTES: usize = 512;
pub const OUTPUT_COMPRESS_ERROR_CONTEXT_LINES: usize = 3;
pub const OUTPUT_COMPRESS_HEAD_LINES: usize = 20;
pub const OUTPUT_COMPRESS_TAIL_LINES: usize = 40;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionMode {
    #[default]
    Auto,
    LosslessOnly,
    Raw,
}

pub fn is_compress_bypass_flags(args: &[&str]) -> bool {
    args.iter()
        .any(|arg| matches!(*arg, "--raw" | "--no-compress"))
}

pub fn is_compress_bypass_env_val(
    jeo_no_compress: Option<&str>,
    rtk_disabled: Option<&str>,
) -> bool {
    let is_enabled = |val: Option<&str>| {
        val.map(str::trim)
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    };
    is_enabled(jeo_no_compress) || is_enabled(rtk_disabled)
}

pub fn is_do_not_distort_command(cmd: &str) -> bool {
    let lower = cmd.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "--json",
        "--message-format=json",
        "--format=",
        "--porcelain",
        "cargo metadata",
        "jq ",
        "sha256sum",
        "shasum",
        "md5",
        "b2sum",
        "git rev-parse",
        "git log --format",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

fn is_hex_digest_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let first_tok = trimmed.split_ascii_whitespace().next().unwrap_or("");
    let tok = first_tok
        .strip_prefix("0x")
        .or_else(|| first_tok.strip_prefix("0X"))
        .unwrap_or(first_tok);
    tok.len() >= 32 && tok.bytes().all(|b| b.is_ascii_hexdigit())
}

fn looks_like_toml_or_yaml(text: &str) -> bool {
    let non_empty: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    if non_empty.len() < 2 {
        return false;
    }
    if non_empty[0] == "---" {
        return true;
    }
    // TOML section header + key = value
    let has_toml_section = non_empty
        .iter()
        .any(|l| l.starts_with('[') && l.ends_with(']') && l.len() >= 3 && !l.contains(' '));
    let has_toml_kv = non_empty.iter().any(|l| {
        l.split_once('=').is_some_and(|(k, v)| {
            let key = k.trim();
            !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
                && !v.trim().is_empty()
        })
    });
    if has_toml_section && has_toml_kv {
        return true;
    }
    // YAML: majority of lines look like `key: value` or list entries `- item`
    let yaml_like = non_empty
        .iter()
        .filter(|l| {
            l.starts_with("- ")
                || l.split_once(':').is_some_and(|(k, rest)| {
                    let key = k.trim();
                    !key.is_empty()
                        && key
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        && (rest.is_empty() || rest.starts_with(' '))
                })
        })
        .count();
    yaml_like * 2 >= non_empty.len() && yaml_like >= 2
}

pub fn looks_like_structured_or_hash_payload(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    // Valid JSON object or array.
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if val.is_object() || val.is_array() {
                return true;
            }
        }
    }

    // NDJSON: at least 2 non-empty lines, all valid JSON objects/arrays.
    let lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() >= 2
        && lines.iter().all(|l| {
            ((l.starts_with('{') && l.ends_with('}')) || (l.starts_with('[') && l.ends_with(']')))
                && serde_json::from_str::<serde_json::Value>(l)
                    .is_ok_and(|v| v.is_object() || v.is_array())
        })
    {
        return true;
    }

    // Unified diff.
    if lines
        .iter()
        .any(|l| l.starts_with("diff --git ") || l.starts_with("@@ -"))
    {
        return true;
    }

    // Hash digest lines (>= 32 hex chars).
    if lines.iter().any(|l| is_hex_digest_line(l)) {
        return true;
    }

    // Simple TOML or YAML.
    looks_like_toml_or_yaml(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_flags_env_commands_and_structured_detection() {
        assert!(is_compress_bypass_flags(&["status", "--raw"]));
        assert!(is_compress_bypass_flags(&["--no-compress"]));
        assert!(!is_compress_bypass_flags(&["status", "--json"]));

        assert!(is_compress_bypass_env_val(Some("1"), None));
        assert!(is_compress_bypass_env_val(None, Some("true")));
        assert!(!is_compress_bypass_env_val(Some("0"), Some("false")));

        assert!(is_do_not_distort_command(
            "cargo test --message-format=json"
        ));
        assert!(is_do_not_distort_command("git status --porcelain"));
        assert!(is_do_not_distort_command("sha256sum file.bin"));
        assert!(is_do_not_distort_command("jq '.foo' data.json"));
        assert!(!is_do_not_distort_command("cargo build"));

        assert!(looks_like_structured_or_hash_payload(
            r#"{"ok":true,"n":1}"#
        ));
        assert!(looks_like_structured_or_hash_payload(
            "{\"a\":1}\n{\"b\":2}\n"
        ));
        assert!(looks_like_structured_or_hash_payload(
            "diff --git a/x b/x\n@@ -1 +1 @@"
        ));
        assert!(looks_like_structured_or_hash_payload(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  empty"
        ));
        assert!(looks_like_structured_or_hash_payload(
            "[package]\nname = \"demo\""
        ));
        assert!(looks_like_structured_or_hash_payload(
            "kind: bot\nname: demo"
        ));
        assert!(!looks_like_structured_or_hash_payload(
            "plain compiler output line"
        ));
    }
}
