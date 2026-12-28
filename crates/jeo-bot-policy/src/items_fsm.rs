//! 1:1 Rust mirror of `rattle/crates/items_fsm`.

pub use jeo_bot_types::ItemState;
use thiserror::Error;

pub const MAX_ITEM_TITLE_CHARS: u32 = 200;
pub const MAX_ITEM_QUESTION_CHARS: u32 = 140;
pub const MAX_ITEM_QUESTION_OPTIONS: u32 = 8;
pub const WAITING_CHECKBACK_SECS: u64 = 259200;
pub const MAX_ITEM_LINKS: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemTransitionDecision {
    Allow,
    RejectTerminal,
    RejectInvalidTransition,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ItemPolicyError {
    #[error("version conflict: expected {expected}, actual {actual}")]
    VersionConflict { expected: i64, actual: i64 },
    #[error("close blocked: active_workers={active_workers}, pending_waits={pending_waits}, open_prs={open_prs}; pass --force --reason '...' to override")]
    CloseBlocked {
        active_workers: u32,
        pending_waits: u32,
        open_prs: u32,
    },
    #[error("--force close requires a non-empty --reason")]
    ForceReasonRequired,
    #[error("invalid transition from '{from}' to '{to}'")]
    InvalidTransition { from: String, to: String },
    #[error("item is already in terminal state '{0}'")]
    TerminalState(String),
    #[error("invalid question: {0}")]
    InvalidQuestion(String),
    #[error("invalid option: {0}")]
    InvalidOption(String),
    #[error("invalid recommended option index {recommended} for {option_count} option(s)")]
    InvalidRecommended { recommended: u32, option_count: u32 },
}

pub fn is_terminal_item_state(state: ItemState) -> bool {
    match state {
        ItemState::Done => true,
        ItemState::Canceled => true,
        ItemState::Planned => false,
        ItemState::Working => false,
        ItemState::Waiting => false,
        ItemState::NeedsYou => false,
    }
}

pub fn can_transition(from: ItemState, to: ItemState) -> bool {
    match from {
        ItemState::Planned => match to {
            ItemState::Working => true,
            ItemState::Waiting => true,
            ItemState::NeedsYou => true,
            ItemState::Canceled => true,
            ItemState::Planned => false,
            ItemState::Done => false,
        },
        ItemState::Working => match to {
            ItemState::Planned => true,
            ItemState::Waiting => true,
            ItemState::NeedsYou => true,
            ItemState::Done => true,
            ItemState::Canceled => true,
            ItemState::Working => false,
        },
        ItemState::Waiting => match to {
            ItemState::Planned => true,
            ItemState::Working => true,
            ItemState::NeedsYou => true,
            ItemState::Done => true,
            ItemState::Canceled => true,
            ItemState::Waiting => false,
        },
        ItemState::NeedsYou => match to {
            ItemState::Working => true,
            ItemState::Waiting => true,
            ItemState::Done => true,
            ItemState::Canceled => true,
            ItemState::Planned => false,
            ItemState::NeedsYou => false,
        },
        ItemState::Done => false,
        ItemState::Canceled => false,
    }
}

pub fn check_item_transition(from: ItemState, to: ItemState) -> ItemTransitionDecision {
    if is_terminal_item_state(from) {
        return ItemTransitionDecision::RejectTerminal;
    }
    if can_transition(from, to) {
        ItemTransitionDecision::Allow
    } else {
        ItemTransitionDecision::RejectInvalidTransition
    }
}

pub fn can_close_item(
    active_workers: u32,
    pending_waits: u32,
    open_prs: u32,
    force_with_reason: bool,
) -> bool {
    force_with_reason || (active_workers == 0 && pending_waits == 0 && open_prs == 0)
}

pub fn is_valid_option_count(option_count: u32) -> bool {
    option_count <= MAX_ITEM_QUESTION_OPTIONS
}

pub fn is_valid_recommended_option(recommended_1based: u32, option_count: u32) -> bool {
    option_count > 0
        && option_count <= MAX_ITEM_QUESTION_OPTIONS
        && recommended_1based >= 1
        && recommended_1based <= option_count
}

pub fn is_waiting_checkback_due(waiting_elapsed_secs: u64, has_linked_wake: bool) -> bool {
    !has_linked_wake && waiting_elapsed_secs >= WAITING_CHECKBACK_SECS
}

pub fn validate_expected_version(
    expected: Option<i64>,
    actual: i64,
) -> Result<(), ItemPolicyError> {
    if let Some(exp) = expected {
        if exp != actual {
            return Err(ItemPolicyError::VersionConflict {
                expected: exp,
                actual,
            });
        }
    }
    Ok(())
}

pub fn validate_close_guard(
    active_workers: u32,
    pending_waits: u32,
    open_prs: u32,
    force: bool,
    reason: Option<&str>,
) -> Result<(), ItemPolicyError> {
    let has_reason = reason.is_some_and(|r| !r.trim().is_empty());
    if force && !has_reason {
        return Err(ItemPolicyError::ForceReasonRequired);
    }
    let force_with_reason = force && has_reason;
    if !can_close_item(active_workers, pending_waits, open_prs, force_with_reason) {
        return Err(ItemPolicyError::CloseBlocked {
            active_workers,
            pending_waits,
            open_prs,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedItemQuestion {
    pub prompt: String,
    pub options: Vec<String>,
    pub recommended: Option<u32>,
    pub multi: bool,
}

/// Validates a `NeedsYou` question card:
/// - single line (no `\n`, `\r`, or control chars)
/// - length in `1..=140` Unicode scalar values (`chars().count()`)
/// - ends with `?`
/// - `0..=8` non-empty single-line options
/// - optional 1-based `recommended` index within `1..=options.len()`
pub fn validate_item_question_input(
    prompt: &str,
    options: &[String],
    recommended: Option<u32>,
    multi: bool,
) -> Result<ValidatedItemQuestion, ItemPolicyError> {
    if prompt.contains('\n') || prompt.contains('\r') || prompt.chars().any(char::is_control) {
        return Err(ItemPolicyError::InvalidQuestion(
            "question must be a single line without control characters".to_string(),
        ));
    }
    let trimmed = prompt.trim();
    let char_len = trimmed.chars().count();
    if char_len == 0 || char_len > MAX_ITEM_QUESTION_CHARS as usize {
        return Err(ItemPolicyError::InvalidQuestion(format!(
            "question length {char_len} must be in 1..={MAX_ITEM_QUESTION_CHARS} characters"
        )));
    }
    if !trimmed.ends_with('?') {
        return Err(ItemPolicyError::InvalidQuestion(
            "question must end with '?'".to_string(),
        ));
    }
    if !is_valid_option_count(options.len() as u32) {
        return Err(ItemPolicyError::InvalidOption(format!(
            "option count {} exceeds max {MAX_ITEM_QUESTION_OPTIONS}",
            options.len()
        )));
    }
    let mut clean_opts = Vec::with_capacity(options.len());
    for opt in options {
        if opt.contains('\n') || opt.contains('\r') || opt.chars().any(char::is_control) {
            return Err(ItemPolicyError::InvalidOption(
                "option must be a single line without control characters".to_string(),
            ));
        }
        let ot = opt.trim();
        if ot.is_empty() {
            return Err(ItemPolicyError::InvalidOption(
                "option text must not be empty".to_string(),
            ));
        }
        clean_opts.push(ot.to_string());
    }
    if let Some(rec) = recommended {
        if !is_valid_recommended_option(rec, clean_opts.len() as u32) {
            return Err(ItemPolicyError::InvalidRecommended {
                recommended: rec,
                option_count: clean_opts.len() as u32,
            });
        }
    }
    Ok(ValidatedItemQuestion {
        prompt: trimmed.to_string(),
        options: clean_opts,
        recommended,
        multi,
    })
}

pub fn clamp_item_title(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let max_chars = MAX_ITEM_TITLE_CHARS as usize;
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let kept: String = collapsed
            .chars()
            .take(max_chars.saturating_sub(3))
            .collect();
        format!("{kept}...")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_36_item_transition_pairs_match_spec() {
        let expected = |from: ItemState, to: ItemState| -> bool {
            match from {
                ItemState::Planned => matches!(
                    to,
                    ItemState::Working
                        | ItemState::Waiting
                        | ItemState::NeedsYou
                        | ItemState::Canceled
                ),
                ItemState::Working => matches!(
                    to,
                    ItemState::Planned
                        | ItemState::Waiting
                        | ItemState::NeedsYou
                        | ItemState::Done
                        | ItemState::Canceled
                ),
                ItemState::Waiting => matches!(
                    to,
                    ItemState::Planned
                        | ItemState::Working
                        | ItemState::NeedsYou
                        | ItemState::Done
                        | ItemState::Canceled
                ),
                ItemState::NeedsYou => matches!(
                    to,
                    ItemState::Working | ItemState::Waiting | ItemState::Done | ItemState::Canceled
                ),
                ItemState::Done | ItemState::Canceled => false,
            }
        };

        let mut allowed = 0usize;
        for &from in &ItemState::ALL {
            for &to in &ItemState::ALL {
                let want = expected(from, to);
                if want {
                    allowed += 1;
                }
                assert_eq!(can_transition(from, to), want, "{from:?} -> {to:?}");
                let dec = if is_terminal_item_state(from) {
                    ItemTransitionDecision::RejectTerminal
                } else if want {
                    ItemTransitionDecision::Allow
                } else {
                    ItemTransitionDecision::RejectInvalidTransition
                };
                assert_eq!(check_item_transition(from, to), dec, "{from:?} -> {to:?}");
            }
        }
        assert_eq!(allowed, 18);
    }

    #[test]
    fn version_conflict_close_guard_and_checkback() {
        assert!(validate_expected_version(None, 3).is_ok());
        assert!(validate_expected_version(Some(3), 3).is_ok());
        assert_eq!(
            validate_expected_version(Some(2), 3),
            Err(ItemPolicyError::VersionConflict {
                expected: 2,
                actual: 3
            })
        );

        assert!(validate_close_guard(0, 0, 0, false, None).is_ok());
        assert!(matches!(
            validate_close_guard(1, 0, 0, false, None),
            Err(ItemPolicyError::CloseBlocked { .. })
        ));
        assert!(matches!(
            validate_close_guard(0, 1, 0, false, None),
            Err(ItemPolicyError::CloseBlocked { .. })
        ));
        assert!(matches!(
            validate_close_guard(0, 0, 1, false, None),
            Err(ItemPolicyError::CloseBlocked { .. })
        ));
        assert_eq!(
            validate_close_guard(1, 0, 0, true, Some("  ")),
            Err(ItemPolicyError::ForceReasonRequired)
        );
        assert!(validate_close_guard(1, 1, 1, true, Some("owner override")).is_ok());

        assert!(!is_waiting_checkback_due(WAITING_CHECKBACK_SECS - 1, false));
        assert!(is_waiting_checkback_due(WAITING_CHECKBACK_SECS, false));
        assert!(!is_waiting_checkback_due(
            WAITING_CHECKBACK_SECS + 100,
            true
        ));
    }

    #[test]
    fn validates_question_card_edge_cases() {
        let ok = validate_item_question_input(
            "배포 전략을 선택할까요?",
            &["순차 배포".into(), "카나리".into()],
            Some(1),
            false,
        )
        .unwrap();
        assert_eq!(ok.options.len(), 2);
        assert_eq!(ok.recommended, Some(1));

        // Multiline rejected
        assert!(validate_item_question_input("line1\nline2?", &[], None, false).is_err());
        // Missing ? rejected
        assert!(validate_item_question_input("Not a question", &[], None, false).is_err());
        // >140 chars rejected
        let too_long = format!("{}?", "가".repeat(140));
        assert!(validate_item_question_input(&too_long, &[], None, false).is_err());
        // Exact 140 chars accepted
        let exact_140 = format!("{}?", "가".repeat(139));
        assert!(validate_item_question_input(&exact_140, &[], None, false).is_ok());
        // >8 options rejected
        let nine: Vec<String> = (1..=9).map(|i| format!("opt {i}")).collect();
        assert!(validate_item_question_input("Pick?", &nine, None, false).is_err());
        // Bad recommended rejected
        assert!(validate_item_question_input("Pick?", &["a".into()], Some(0), false).is_err());
        assert!(validate_item_question_input("Pick?", &["a".into()], Some(2), false).is_err());
        assert!(validate_item_question_input("Pick?", &[], Some(1), false).is_err());
    }
}
