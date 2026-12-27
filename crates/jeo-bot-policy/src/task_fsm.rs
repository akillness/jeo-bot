//! 1:1 Rust mirror of `rattle/crates/task_fsm`.

use crate::env_filter::redact_secrets;
pub use jeo_bot_types::TaskState;

pub const MAX_CONCURRENT_TASKS: u32 = 4;
pub const MAX_TASK_QUEUE_DEPTH: u32 = 64;
pub const MAX_TASK_TITLE_CHARS: u32 = 120;
pub const MAX_CONFIRM_OPTIONS: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionDecision {
    Allow,
    RejectTerminal,
    RejectInvalidTransition,
}

pub fn is_terminal_state(state: TaskState) -> bool {
    match state {
        TaskState::Done => true,
        TaskState::Failed => true,
        TaskState::Cancelled => true,
        TaskState::Queued => false,
        TaskState::Running => false,
        TaskState::NeedsConfirm => false,
    }
}

pub fn can_transition(from: TaskState, to: TaskState) -> bool {
    match from {
        TaskState::Queued => match to {
            TaskState::Running => true,
            TaskState::Cancelled => true,
            TaskState::Failed => true,
            TaskState::Queued => false,
            TaskState::NeedsConfirm => false,
            TaskState::Done => false,
        },
        TaskState::Running => match to {
            TaskState::NeedsConfirm => true,
            TaskState::Done => true,
            TaskState::Failed => true,
            TaskState::Cancelled => true,
            TaskState::Queued => false,
            TaskState::Running => false,
        },
        TaskState::NeedsConfirm => match to {
            TaskState::Queued => true,
            TaskState::Running => true,
            TaskState::Cancelled => true,
            TaskState::Failed => true,
            TaskState::NeedsConfirm => false,
            TaskState::Done => false,
        },
        TaskState::Done => false,
        TaskState::Failed => false,
        TaskState::Cancelled => false,
    }
}

pub fn check_transition(from: TaskState, to: TaskState) -> TransitionDecision {
    if is_terminal_state(from) {
        return TransitionDecision::RejectTerminal;
    }
    if can_transition(from, to) {
        TransitionDecision::Allow
    } else {
        TransitionDecision::RejectInvalidTransition
    }
}

pub fn can_enqueue(queued_count: u32, max_queue_depth: u32) -> bool {
    queued_count < max_queue_depth
}

pub fn available_task_slots(max_concurrent: u32, running_count: u32) -> u32 {
    max_concurrent.saturating_sub(running_count)
}

pub fn is_valid_confirm_choice(choice_index: u32, option_count: u32) -> bool {
    option_count > 0 && option_count <= MAX_CONFIRM_OPTIONS && choice_index < option_count
}

pub fn clamp_task_title(raw: &str) -> String {
    let redacted = redact_secrets(raw).text;
    let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return "(untitled task)".to_string();
    }
    let max_chars = MAX_TASK_TITLE_CHARS as usize;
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
    fn all_36_transition_pairs_match_spec() {
        let expected_allowed = |from: TaskState, to: TaskState| -> bool {
            matches!(
                (from, to),
                (TaskState::Queued, TaskState::Running)
                    | (TaskState::Queued, TaskState::Cancelled)
                    | (TaskState::Queued, TaskState::Failed)
                    | (TaskState::Running, TaskState::NeedsConfirm)
                    | (TaskState::Running, TaskState::Done)
                    | (TaskState::Running, TaskState::Failed)
                    | (TaskState::Running, TaskState::Cancelled)
                    | (TaskState::NeedsConfirm, TaskState::Queued)
                    | (TaskState::NeedsConfirm, TaskState::Running)
                    | (TaskState::NeedsConfirm, TaskState::Cancelled)
                    | (TaskState::NeedsConfirm, TaskState::Failed)
            )
        };

        let mut allowed_count = 0usize;
        for &from in &TaskState::ALL {
            for &to in &TaskState::ALL {
                let allowed = expected_allowed(from, to);
                if allowed {
                    allowed_count += 1;
                }
                assert_eq!(can_transition(from, to), allowed, "{from:?} -> {to:?}");
                let expected_decision = if is_terminal_state(from) {
                    TransitionDecision::RejectTerminal
                } else if allowed {
                    TransitionDecision::Allow
                } else {
                    TransitionDecision::RejectInvalidTransition
                };
                assert_eq!(
                    check_transition(from, to),
                    expected_decision,
                    "{from:?} -> {to:?}"
                );
            }
        }
        assert_eq!(allowed_count, 11);
    }

    #[test]
    fn terminal_states_and_bounds() {
        assert!(!is_terminal_state(TaskState::Queued));
        assert!(!is_terminal_state(TaskState::Running));
        assert!(!is_terminal_state(TaskState::NeedsConfirm));
        assert!(is_terminal_state(TaskState::Done));
        assert!(is_terminal_state(TaskState::Failed));
        assert!(is_terminal_state(TaskState::Cancelled));

        assert!(can_enqueue(0, MAX_TASK_QUEUE_DEPTH));
        assert!(can_enqueue(MAX_TASK_QUEUE_DEPTH - 1, MAX_TASK_QUEUE_DEPTH));
        assert!(!can_enqueue(MAX_TASK_QUEUE_DEPTH, MAX_TASK_QUEUE_DEPTH));
        assert!(!can_enqueue(
            MAX_TASK_QUEUE_DEPTH + 10,
            MAX_TASK_QUEUE_DEPTH
        ));

        assert_eq!(available_task_slots(MAX_CONCURRENT_TASKS, 0), 4);
        assert_eq!(available_task_slots(MAX_CONCURRENT_TASKS, 3), 1);
        assert_eq!(available_task_slots(MAX_CONCURRENT_TASKS, 4), 0);
        assert_eq!(available_task_slots(MAX_CONCURRENT_TASKS, 9), 0);
    }

    #[test]
    fn confirm_choice_bounds() {
        assert!(!is_valid_confirm_choice(0, 0));
        assert!(is_valid_confirm_choice(0, 1));
        assert!(!is_valid_confirm_choice(1, 1));
        assert!(is_valid_confirm_choice(5, MAX_CONFIRM_OPTIONS));
        assert!(!is_valid_confirm_choice(6, MAX_CONFIRM_OPTIONS));
        assert!(!is_valid_confirm_choice(0, MAX_CONFIRM_OPTIONS + 1));
    }

    #[test]
    fn clamp_task_title_redacts_collapses_and_truncates_utf8() {
        assert_eq!(clamp_task_title(""), "(untitled task)");
        assert_eq!(clamp_task_title("   \n\t\r  "), "(untitled task)");
        assert_eq!(clamp_task_title("  fix\t\tbuild\n  now  "), "fix build now");

        let secret = "api_key: sk-secret-value-1234567890";
        let redacted = clamp_task_title(secret);
        assert!(!redacted.contains("sk-secret-value-1234567890"));
        assert!(!redacted.is_empty());

        let long_ascii = "a".repeat(200);
        let clamped_ascii = clamp_task_title(&long_ascii);
        assert_eq!(clamped_ascii.chars().count(), MAX_TASK_TITLE_CHARS as usize);
        assert!(clamped_ascii.ends_with("..."));

        let long_ko = "가".repeat(150);
        let clamped_ko = clamp_task_title(&long_ko);
        assert_eq!(clamped_ko.chars().count(), MAX_TASK_TITLE_CHARS as usize);
        assert!(clamped_ko.ends_with("..."));

        let exact = "b".repeat(MAX_TASK_TITLE_CHARS as usize);
        assert_eq!(clamp_task_title(&exact), exact);
    }
}
