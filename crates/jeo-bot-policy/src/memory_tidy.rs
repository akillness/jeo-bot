//! Tool-free nightly Memory Tidy-Up policy:
//! - `L<n>#<sha256-4hex>` refs
//! - Accepts ONLY `{ op: "merge" | "retire" | "demote" }` (zero `add`!)
//! - `max_loss <= 25%`, `target_facts = 60`, `max_filed = 20`, protected lines & owner decisions immutable
//! - 256-removal log + 14-day re-add guard (`>= 0.8` similarity, `>= 0.5` owner-asked coverage)
//! - 90-day undo history (`undoable: false` for secret-redacted lines)
//! - Append-only monthly journal format (`- YYYY-MM-DD | item #<n> | <status> | [PR #x |] <title>[ | <closedFor>]`)

use crate::env_filter::redact_secrets;
use crate::sha256::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

pub const TIDY_UP_WINDOW_START_HOUR: u32 = 3;
pub const TIDY_UP_WINDOW_END_HOUR: u32 = 8; // exclusive [03:00, 08:00)
pub const TIDY_UP_RUN_LIMIT_SECS: u64 = 10 * 60;
pub const TIDY_UP_MAX_LOSS_RATIO: f64 = 0.25;
pub const TIDY_UP_TARGET_FACTS: usize = 60;
pub const TIDY_UP_MAX_FILED: usize = 20;
pub const MEMORY_OPS_LOG_MAX_ROWS: usize = 256;
pub const MEMORY_HISTORY_DAYS: i64 = 90;
pub const MEMORY_READD_GUARD_MS: i64 = 14 * 24 * 60 * 60 * 1000;
pub const MEMORY_READD_SIMILARITY_THRESHOLD: f64 = 0.8;
pub const MEMORY_OWNER_ASKED_THRESHOLD: f64 = 0.5;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MemoryTidyError {
    #[error("tidy-up op rejected: {0}")]
    InvalidOp(String),
    #[error("tidy-up loss cap exceeded: {lost}/{total} exceeds 25%")]
    MaxLossExceeded { lost: usize, total: usize },
    #[error("tidy-up cannot modify protected or owner-decision line '{0}'")]
    ProtectedLineImmutable(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum TidyUpOp {
    Merge {
        refs: Vec<String>,
        into: String,
    },
    Retire {
        #[serde(rename = "ref")]
        line_ref: String,
        #[serde(default)]
        reason: String,
    },
    Demote {
        #[serde(rename = "ref")]
        line_ref: String,
        #[serde(default)]
        topic: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TidyUpOutcome {
    pub kept_lines: Vec<String>,
    pub archived_lines: Vec<String>,
    pub retired_lines: Vec<String>,
    #[serde(default)]
    pub merged_originals: Vec<String>,
    pub ops_applied: usize,
    pub loss_count: usize,
    pub initial_fact_count: usize,
    pub filed_count: usize,
}

pub fn is_in_tidy_up_window(local_hour: u32) -> bool {
    (TIDY_UP_WINDOW_START_HOUR..TIDY_UP_WINDOW_END_HOUR).contains(&local_hour)
}

pub fn format_memory_line_ref(line_1based: usize, text: &str) -> String {
    let h = sha256_hex(text.trim().as_bytes());
    format!("L{line_1based}#{}", &h[..4])
}

/// Protected lines and owner decisions are immutable under automated Tidy-Up.
pub fn is_protected_memory_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with('#') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("[protected]")
        || lower.contains("[owner decision]")
        || lower.contains("owner decision:")
        || lower.contains("pinned:")
        || lower.starts_with("- never:")
        || lower.starts_with("never:")
    {
        return true;
    }
    // Undated fact lines (no leading ISO date `YYYY-MM-DD`) stay protected per spec.
    let stripped = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .unwrap_or(trimmed);
    let b = stripped.as_bytes();
    let has_iso_date = b.len() >= 10
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit);
    !has_iso_date
}

/// Applies strictly validated `{merge, retire, demote}` ops (NO `add` op exists).
/// Enforces `max_loss <= 25%`, `max_filed <= 20`, exact `L<n>#<sha256-4hex>` matching,
/// and immutability of protected/owner-decision lines.
pub fn apply_tidy_up_ops(
    lines: &[String],
    ops: &[TidyUpOp],
) -> Result<TidyUpOutcome, MemoryTidyError> {
    let refs: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(idx, l)| format_memory_line_ref(idx + 1, l))
        .collect();
    let ref_to_idx = |r: &str| -> Result<usize, MemoryTidyError> {
        refs.iter()
            .position(|cand| cand == r.trim())
            .ok_or_else(|| MemoryTidyError::InvalidOp(format!("unknown or stale line ref '{r}'")))
    };

    let initial_fact_count = lines
        .iter()
        .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
        .count();
    let mut removed = vec![false; lines.len()];
    let mut replacements: Vec<(usize, String)> = Vec::new();
    let mut archived_lines = Vec::new();
    let mut retired_lines = Vec::new();
    let mut merged_originals = Vec::new();
    let mut ops_applied = 0usize;
    let mut filed_count = 0usize;

    for op in ops {
        match op {
            TidyUpOp::Merge {
                refs: merge_refs,
                into,
            } => {
                if merge_refs.len() < 2 {
                    return Err(MemoryTidyError::InvalidOp(
                        "merge requires at least 2 line refs".into(),
                    ));
                }
                if into
                    .chars()
                    .any(|c| c == '\n' || c == '\r' || c.is_control())
                {
                    return Err(MemoryTidyError::InvalidOp(
                        "merge target must be a single line without newlines or control characters"
                            .into(),
                    ));
                }
                let merged_clean = redact_secrets(into.trim()).text;
                if merged_clean.is_empty() {
                    return Err(MemoryTidyError::InvalidOp(
                        "merge target text must not be empty".into(),
                    ));
                }
                let mut indices = Vec::with_capacity(merge_refs.len());
                for mr in merge_refs {
                    let i = ref_to_idx(mr)?;
                    if is_protected_memory_line(&lines[i]) {
                        return Err(MemoryTidyError::ProtectedLineImmutable(mr.clone()));
                    }
                    if removed[i] || indices.contains(&i) {
                        return Err(MemoryTidyError::InvalidOp(format!(
                            "duplicate or already-modified ref '{mr}'"
                        )));
                    }
                    indices.push(i);
                }
                for &i in &indices {
                    merged_originals.push(lines[i].clone());
                }
                let keep_idx = indices[0];
                for &i in &indices[1..] {
                    removed[i] = true;
                }
                replacements.push((keep_idx, merged_clean));
                ops_applied += 1;
            }
            TidyUpOp::Retire { line_ref, .. } => {
                let i = ref_to_idx(line_ref)?;
                if is_protected_memory_line(&lines[i]) {
                    return Err(MemoryTidyError::ProtectedLineImmutable(line_ref.clone()));
                }
                if removed[i] {
                    return Err(MemoryTidyError::InvalidOp(format!(
                        "line ref '{line_ref}' already modified"
                    )));
                }
                removed[i] = true;
                retired_lines.push(lines[i].clone());
                ops_applied += 1;
            }
            TidyUpOp::Demote { line_ref, .. } => {
                let i = ref_to_idx(line_ref)?;
                if is_protected_memory_line(&lines[i]) {
                    return Err(MemoryTidyError::ProtectedLineImmutable(line_ref.clone()));
                }
                if removed[i] {
                    return Err(MemoryTidyError::InvalidOp(format!(
                        "line ref '{line_ref}' already modified"
                    )));
                }
                if filed_count >= TIDY_UP_MAX_FILED {
                    return Err(MemoryTidyError::InvalidOp(format!(
                        "demote/filed cap exceeded (max {TIDY_UP_MAX_FILED})"
                    )));
                }
                removed[i] = true;
                archived_lines.push(lines[i].clone());
                filed_count += 1;
                ops_applied += 1;
            }
        }
    }

    let loss_count = removed.iter().filter(|&&x| x).count();
    if initial_fact_count > 0
        && (loss_count as f64) > (initial_fact_count as f64 * TIDY_UP_MAX_LOSS_RATIO + 1e-9)
    {
        return Err(MemoryTidyError::MaxLossExceeded {
            lost: loss_count,
            total: initial_fact_count,
        });
    }

    let mut kept_lines = Vec::with_capacity(lines.len().saturating_sub(loss_count));
    for (i, line) in lines.iter().enumerate() {
        if removed[i] {
            continue;
        }
        if let Some((_, repl)) = replacements.iter().find(|(idx, _)| *idx == i) {
            kept_lines.push(repl.clone());
        } else {
            kept_lines.push(line.clone());
        }
    }

    Ok(TidyUpOutcome {
        kept_lines,
        archived_lines,
        retired_lines,
        merged_originals,
        ops_applied,
        loss_count,
        initial_fact_count,
        filed_count,
    })
}

fn normalized_tokens(s: &str) -> BTreeSet<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(|t| t.to_string())
        .collect()
}

pub fn fact_similarity(a: &str, b: &str) -> f64 {
    let ta = normalized_tokens(a);
    let tb = normalized_tokens(b);
    if ta.is_empty() && tb.is_empty() {
        return 1.0;
    }
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    inter / union
}

pub fn owner_asked_coverage(fact: &str, owner_typed_text: &str) -> f64 {
    let tf = normalized_tokens(fact);
    if tf.is_empty() {
        return 0.0;
    }
    let to = normalized_tokens(owner_typed_text);
    let hits = tf.intersection(&to).count() as f64;
    hits / (tf.len() as f64)
}

/// Returns true if a re-introduced line matches a recently tidied-up line (`>= 0.8`)
/// and the owner's own typed text did NOT explicitly ask for it (`< 0.5` coverage).
pub fn should_redirect_readd_to_archive(
    candidate_fact: &str,
    recently_removed_fact: &str,
    owner_typed_text: &str,
) -> bool {
    fact_similarity(candidate_fact, recently_removed_fact) >= MEMORY_READD_SIMILARITY_THRESHOLD
        && owner_asked_coverage(candidate_fact, owner_typed_text) < MEMORY_OWNER_ASKED_THRESHOLD
}

/// Formats an append-only monthly journal entry:
/// `- YYYY-MM-DD | item #<n> | <status> | [PR #x |] <title>[ | <closedFor>]`
pub fn format_monthly_journal_entry(
    date_ymd: &str,
    item_id: u64,
    status: &str,
    pr_number: Option<u64>,
    title: &str,
    closed_for: Option<&str>,
) -> String {
    let clean_title = title.trim().replace(['\r', '\n', '|'], " ");
    let mut parts = vec![
        format!("- {date_ymd}"),
        format!("item #{item_id}"),
        status.trim().to_ascii_lowercase(),
    ];
    if let Some(pr) = pr_number {
        parts.push(format!("PR #{pr}"));
    }
    parts.push(clean_title);
    if let Some(cf) = closed_for.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(cf.replace(['\r', '\n', '|'], " "));
    }
    parts.join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_up_rejects_add_protected_and_over_25pct_loss() {
        let lines = vec![
            "# Header".to_string(),
            "Undated invariant line".to_string(),
            "- 2026-12-01 owner decision: always keep WAL".to_string(),
            "- 2026-12-02 old fact one".to_string(),
            "- 2026-12-03 old fact two".to_string(),
            "- 2026-12-04 old fact three".to_string(),
            "- 2026-12-05 old fact four".to_string(),
        ];
        // No `add` op allowed
        assert!(serde_json::from_str::<TidyUpOp>(r#"{"op":"add","text":"nope"}"#).is_err());

        // Protected & owner decision immutable
        let r_prot = format_memory_line_ref(3, &lines[2]);
        assert!(matches!(
            apply_tidy_up_ops(
                &lines,
                &[TidyUpOp::Retire {
                    line_ref: r_prot,
                    reason: "try".into()
                }]
            ),
            Err(MemoryTidyError::ProtectedLineImmutable(_))
        ));

        // 1/6 (16.7%) <= 25% allowed
        let r4 = format_memory_line_ref(4, &lines[3]);
        let r5 = format_memory_line_ref(5, &lines[4]);
        let ok = apply_tidy_up_ops(
            &lines,
            &[TidyUpOp::Demote {
                line_ref: r4.clone(),
                topic: Some("archive".into()),
            }],
        )
        .unwrap();
        assert_eq!(ok.loss_count, 1);
        assert_eq!(ok.archived_lines.len(), 1);

        // 2/6 (33.3%) > 25% rejected
        assert!(matches!(
            apply_tidy_up_ops(
                &lines,
                &[
                    TidyUpOp::Retire {
                        line_ref: r4,
                        reason: "a".into()
                    },
                    TidyUpOp::Retire {
                        line_ref: r5,
                        reason: "b".into()
                    }
                ]
            ),
            Err(MemoryTidyError::MaxLossExceeded { .. })
        ));
    }

    #[test]
    fn readd_guard_and_journal_format() {
        assert!(should_redirect_readd_to_archive(
            "2026-12-02 prefers concise morning brief summary",
            "2026-12-02 prefers concise morning brief summary",
            "hello world"
        ));
        assert!(!should_redirect_readd_to_archive(
            "2026-12-02 prefers concise morning brief summary",
            "2026-12-02 prefers concise morning brief summary",
            "remember prefers concise morning brief summary"
        ));
        assert_eq!(
            format_monthly_journal_entry(
                "2026-12-30",
                89,
                "done",
                Some(42),
                "Ship wave4",
                Some("verified")
            ),
            "- 2026-12-30 | item #89 | done | PR #42 | Ship wave4 | verified"
        );
        assert!(is_in_tidy_up_window(3));
        assert!(is_in_tidy_up_window(7));
        assert!(!is_in_tidy_up_window(8));
    }
}
