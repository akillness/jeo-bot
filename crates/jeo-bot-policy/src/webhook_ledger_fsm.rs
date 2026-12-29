//! Rust mirror of `rattle/crates/webhook_ledger_fsm/src/lib.rt`.
//! Enforces monotonic `epoch` fencing, 15-state webhook call DAG, and exactly-once
//! start grant transitions across rolling-hour and daily caps.

pub use jeo_bot_types::WebhookCallState;

pub const WEBHOOK_MAX_BODY_BYTES: u32 = 102400;
pub const WEBHOOK_MAX_WHERE_CLAUSES: u32 = 8;
pub const WEBHOOK_MAX_IN_VALUES: u32 = 10;
pub const WEBHOOK_MAX_PICK_FIELDS: u32 = 12;
pub const WEBHOOK_MAX_PATH_LENGTH: u32 = 200;
pub const WEBHOOK_MAX_VALUE_LENGTH: u32 = 200;
pub const WEBHOOK_MAX_SUBJECT_LENGTH: u32 = 256;
pub const WEBHOOK_MAX_RULE_BYTES: u32 = 2560;
pub const WEBHOOK_MAX_JSON_DEPTH: u32 = 128;
pub const WEBHOOK_MAX_JSON_NODES: u32 = 100000;
pub const WEBHOOK_HOOK_HOURLY_CAP: u32 = 200;
pub const WEBHOOK_ACCOUNT_HOURLY_CAP: u32 = 300;
pub const WEBHOOK_DAILY_CAP: u32 = 10000;
pub const WEBHOOK_MAX_FENCED_TEXT_CHARS: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookTransitionDecision {
    Allow,
    RejectTerminal,
    RejectInvalidTransition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookStartGrantDecision {
    Allow,
    RejectStaleEpoch,
    RejectInvalidState,
    RejectCapReached,
}

pub fn is_terminal_webhook_call_state(state: WebhookCallState) -> bool {
    match state {
        WebhookCallState::Received => false,
        WebhookCallState::Queued => false,
        WebhookCallState::Ignored => true,
        WebhookCallState::Paused => false,
        WebhookCallState::Delivered => false,
        WebhookCallState::Cancelled => true,
        WebhookCallState::WaitingCapacity => false,
        WebhookCallState::Started => false,
        WebhookCallState::Folded => true,
        WebhookCallState::Refused => true,
        WebhookCallState::Missed => true,
        WebhookCallState::Unavailable => true,
        WebhookCallState::Completed => true,
        WebhookCallState::Failed => true,
        WebhookCallState::Unverifiable => true,
    }
}

pub fn can_transition(from: WebhookCallState, to: WebhookCallState) -> bool {
    match from {
        WebhookCallState::Received => match to {
            WebhookCallState::Queued => true,
            WebhookCallState::Ignored => true,
            WebhookCallState::Paused => true,
            WebhookCallState::Refused => true,
            WebhookCallState::Folded => true,
            WebhookCallState::Received => false,
            WebhookCallState::Delivered => false,
            WebhookCallState::Cancelled => false,
            WebhookCallState::WaitingCapacity => false,
            WebhookCallState::Started => false,
            WebhookCallState::Missed => false,
            WebhookCallState::Unavailable => false,
            WebhookCallState::Completed => false,
            WebhookCallState::Failed => false,
            WebhookCallState::Unverifiable => false,
        },
        WebhookCallState::Queued => match to {
            WebhookCallState::Delivered => true,
            WebhookCallState::Paused => true,
            WebhookCallState::Cancelled => true,
            WebhookCallState::WaitingCapacity => true,
            WebhookCallState::Refused => true,
            WebhookCallState::Missed => true,
            WebhookCallState::Unavailable => true,
            WebhookCallState::Folded => true,
            WebhookCallState::Received => false,
            WebhookCallState::Queued => false,
            WebhookCallState::Ignored => false,
            WebhookCallState::Started => false,
            WebhookCallState::Completed => false,
            WebhookCallState::Failed => false,
            WebhookCallState::Unverifiable => false,
        },
        WebhookCallState::Paused => match to {
            WebhookCallState::Queued => true,
            WebhookCallState::Cancelled => true,
            WebhookCallState::Ignored => true,
            WebhookCallState::Received => false,
            WebhookCallState::Paused => false,
            WebhookCallState::Delivered => false,
            WebhookCallState::WaitingCapacity => false,
            WebhookCallState::Started => false,
            WebhookCallState::Folded => false,
            WebhookCallState::Refused => false,
            WebhookCallState::Missed => false,
            WebhookCallState::Unavailable => false,
            WebhookCallState::Completed => false,
            WebhookCallState::Failed => false,
            WebhookCallState::Unverifiable => false,
        },
        WebhookCallState::Delivered => match to {
            WebhookCallState::WaitingCapacity => true,
            WebhookCallState::Started => true,
            WebhookCallState::Folded => true,
            WebhookCallState::Refused => true,
            WebhookCallState::Missed => true,
            WebhookCallState::Unavailable => true,
            WebhookCallState::Cancelled => true,
            WebhookCallState::Received => false,
            WebhookCallState::Queued => false,
            WebhookCallState::Ignored => false,
            WebhookCallState::Paused => false,
            WebhookCallState::Delivered => false,
            WebhookCallState::Completed => false,
            WebhookCallState::Failed => false,
            WebhookCallState::Unverifiable => false,
        },
        WebhookCallState::WaitingCapacity => match to {
            WebhookCallState::Started => true,
            WebhookCallState::Folded => true,
            WebhookCallState::Cancelled => true,
            WebhookCallState::Missed => true,
            WebhookCallState::Unavailable => true,
            WebhookCallState::Refused => true,
            WebhookCallState::Received => false,
            WebhookCallState::Queued => false,
            WebhookCallState::Ignored => false,
            WebhookCallState::Paused => false,
            WebhookCallState::Delivered => false,
            WebhookCallState::WaitingCapacity => false,
            WebhookCallState::Completed => false,
            WebhookCallState::Failed => false,
            WebhookCallState::Unverifiable => false,
        },
        WebhookCallState::Started => match to {
            WebhookCallState::Completed => true,
            WebhookCallState::Failed => true,
            WebhookCallState::Unverifiable => true,
            WebhookCallState::Received => false,
            WebhookCallState::Queued => false,
            WebhookCallState::Ignored => false,
            WebhookCallState::Paused => false,
            WebhookCallState::Delivered => false,
            WebhookCallState::Cancelled => false,
            WebhookCallState::WaitingCapacity => false,
            WebhookCallState::Started => false,
            WebhookCallState::Folded => false,
            WebhookCallState::Refused => false,
            WebhookCallState::Missed => false,
            WebhookCallState::Unavailable => false,
        },
        WebhookCallState::Ignored => false,
        WebhookCallState::Cancelled => false,
        WebhookCallState::Folded => false,
        WebhookCallState::Refused => false,
        WebhookCallState::Missed => false,
        WebhookCallState::Unavailable => false,
        WebhookCallState::Completed => false,
        WebhookCallState::Failed => false,
        WebhookCallState::Unverifiable => false,
    }
}

pub fn check_webhook_transition(
    from: WebhookCallState,
    to: WebhookCallState,
) -> WebhookTransitionDecision {
    if is_terminal_webhook_call_state(from) {
        return WebhookTransitionDecision::RejectTerminal;
    }
    if can_transition(from, to) {
        WebhookTransitionDecision::Allow
    } else {
        WebhookTransitionDecision::RejectInvalidTransition
    }
}

pub fn is_epoch_fresh(delivery_epoch: u64, seen_epoch: u64) -> bool {
    delivery_epoch >= seen_epoch
}

pub fn is_webhook_body_allowed(body_bytes: u32) -> bool {
    body_bytes <= WEBHOOK_MAX_BODY_BYTES
}

pub fn effective_hook_hourly_cap(configured_hook_cap: u32) -> u32 {
    if configured_hook_cap == 0 || configured_hook_cap > WEBHOOK_HOOK_HOURLY_CAP {
        WEBHOOK_HOOK_HOURLY_CAP
    } else {
        configured_hook_cap
    }
}

pub fn can_grant_start(
    state: WebhookCallState,
    delivery_epoch: u64,
    seen_epoch: u64,
    hook_hour_runs: u32,
    hook_hourly_cap: u32,
    account_hour_runs: u32,
    daily_runs: u32,
) -> WebhookStartGrantDecision {
    if !is_epoch_fresh(delivery_epoch, seen_epoch) {
        return WebhookStartGrantDecision::RejectStaleEpoch;
    }
    if !can_transition(state, WebhookCallState::Started) {
        return WebhookStartGrantDecision::RejectInvalidState;
    }
    if hook_hour_runs >= effective_hook_hourly_cap(hook_hourly_cap)
        || account_hour_runs >= WEBHOOK_ACCOUNT_HOURLY_CAP
        || daily_runs >= WEBHOOK_DAILY_CAP
    {
        return WebhookStartGrantDecision::RejectCapReached;
    }
    WebhookStartGrantDecision::Allow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_ledger_fsm_enforces_epoch_caps_and_exactly_once() {
        assert_eq!(effective_hook_hourly_cap(0), WEBHOOK_HOOK_HOURLY_CAP);
        assert_eq!(effective_hook_hourly_cap(500), WEBHOOK_HOOK_HOURLY_CAP);
        assert_eq!(effective_hook_hourly_cap(2), 2);
        assert_eq!(
            can_grant_start(WebhookCallState::Delivered, 2, 2, 0, 200, 0, 0),
            WebhookStartGrantDecision::Allow
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Delivered, 2, 2, 1, 2, 0, 0),
            WebhookStartGrantDecision::Allow
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Delivered, 2, 2, 2, 2, 0, 0),
            WebhookStartGrantDecision::RejectCapReached
        );
        assert_eq!(
            can_grant_start(WebhookCallState::WaitingCapacity, 3, 2, 199, 0, 299, 9999),
            WebhookStartGrantDecision::Allow
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Delivered, 1, 2, 0, 200, 0, 0),
            WebhookStartGrantDecision::RejectStaleEpoch
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Started, 2, 2, 0, 200, 0, 0),
            WebhookStartGrantDecision::RejectInvalidState
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Completed, 2, 2, 0, 200, 0, 0),
            WebhookStartGrantDecision::RejectInvalidState
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Delivered, 2, 2, 200, 500, 0, 0),
            WebhookStartGrantDecision::RejectCapReached
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Delivered, 2, 2, 0, 200, 300, 0),
            WebhookStartGrantDecision::RejectCapReached
        );
        assert_eq!(
            can_grant_start(WebhookCallState::Delivered, 2, 2, 0, 200, 0, 10000),
            WebhookStartGrantDecision::RejectCapReached
        );
        assert_eq!(
            check_webhook_transition(WebhookCallState::Completed, WebhookCallState::Started),
            WebhookTransitionDecision::RejectTerminal
        );
        assert!(is_webhook_body_allowed(102400));
        assert!(!is_webhook_body_allowed(102401));
    }
}
