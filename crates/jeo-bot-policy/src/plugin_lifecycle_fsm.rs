//! 1:1 Rust mirror of `rattle/crates/plugin_lifecycle_fsm`.

pub use jeo_bot_types::PluginLifecycleState;
use thiserror::Error;

pub const PLUGIN_MANIFEST_VERSION: u32 = 2;
pub const MAX_PLUGIN_CAPABILITIES: u32 = 15;
pub const MAX_SANDBOXED_UI_BYTES: u32 = 131072;
pub const PLUGIN_HOOK_TIMEOUT_MS: u64 = 2000;
pub const PLUGIN_KILLLIST_TTL_SECS: u64 = 21600;
pub const PLUGIN_WORKER_MAX_ACTIVE: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginTransitionDecision {
    Allow,
    RejectTerminal,
    RejectInvalidTransition,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PluginPolicyError {
    #[error("plugin is in terminal state '{0}'")]
    TerminalState(String),
    #[error("invalid plugin transition from '{from}' to '{to}'")]
    InvalidTransition { from: String, to: String },
    #[error("plugin activation denied: hash_verified={hash_verified}, on_killlist={on_killlist}")]
    ActivationDenied {
        hash_verified: bool,
        on_killlist: bool,
    },
    #[error("sandboxed UI size {bytes} exceeds limit (< {MAX_SANDBOXED_UI_BYTES})")]
    SandboxedUiTooLarge { bytes: usize },
    #[error("trusted worker concurrency limit reached (max {PLUGIN_WORKER_MAX_ACTIVE})")]
    WorkerPoolExhausted,
}

pub fn is_terminal_plugin_state(state: PluginLifecycleState) -> bool {
    match state {
        PluginLifecycleState::Revoked => true,
        PluginLifecycleState::Discovered => false,
        PluginLifecycleState::Verified => false,
        PluginLifecycleState::Enabled => false,
        PluginLifecycleState::Active => false,
        PluginLifecycleState::Disabled => false,
        PluginLifecycleState::Quarantined => false,
    }
}

pub fn can_transition(from: PluginLifecycleState, to: PluginLifecycleState) -> bool {
    match from {
        PluginLifecycleState::Discovered => match to {
            PluginLifecycleState::Verified => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Discovered => false,
            PluginLifecycleState::Enabled => false,
            PluginLifecycleState::Active => false,
            PluginLifecycleState::Disabled => false,
        },
        PluginLifecycleState::Verified => match to {
            PluginLifecycleState::Enabled => true,
            PluginLifecycleState::Disabled => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Discovered => false,
            PluginLifecycleState::Verified => false,
            PluginLifecycleState::Active => false,
        },
        PluginLifecycleState::Enabled => match to {
            PluginLifecycleState::Active => true,
            PluginLifecycleState::Disabled => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Discovered => false,
            PluginLifecycleState::Verified => false,
            PluginLifecycleState::Enabled => false,
        },
        PluginLifecycleState::Active => match to {
            PluginLifecycleState::Enabled => true,
            PluginLifecycleState::Disabled => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Discovered => false,
            PluginLifecycleState::Verified => false,
            PluginLifecycleState::Active => false,
        },
        PluginLifecycleState::Disabled => match to {
            PluginLifecycleState::Enabled => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Discovered => false,
            PluginLifecycleState::Verified => false,
            PluginLifecycleState::Active => false,
            PluginLifecycleState::Disabled => false,
        },
        PluginLifecycleState::Quarantined => match to {
            PluginLifecycleState::Verified => true,
            PluginLifecycleState::Disabled => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Discovered => false,
            PluginLifecycleState::Enabled => false,
            PluginLifecycleState::Active => false,
            PluginLifecycleState::Quarantined => false,
        },
        PluginLifecycleState::Revoked => false,
    }
}

pub fn check_plugin_transition(
    from: PluginLifecycleState,
    to: PluginLifecycleState,
) -> PluginTransitionDecision {
    if is_terminal_plugin_state(from) {
        return PluginTransitionDecision::RejectTerminal;
    }
    if can_transition(from, to) {
        PluginTransitionDecision::Allow
    } else {
        PluginTransitionDecision::RejectInvalidTransition
    }
}

pub fn can_activate_plugin(
    state: PluginLifecycleState,
    hash_verified: bool,
    on_killlist: bool,
) -> bool {
    hash_verified
        && !on_killlist
        && match state {
            PluginLifecycleState::Enabled => true,
            PluginLifecycleState::Active => true,
            PluginLifecycleState::Discovered => false,
            PluginLifecycleState::Verified => false,
            PluginLifecycleState::Disabled => false,
            PluginLifecycleState::Quarantined => false,
            PluginLifecycleState::Revoked => false,
        }
}

pub fn is_sandboxed_ui_size_allowed(bytes: u32) -> bool {
    bytes < MAX_SANDBOXED_UI_BYTES
}

pub fn is_killlist_cache_fresh(elapsed_secs: u64) -> bool {
    elapsed_secs <= PLUGIN_KILLLIST_TTL_SECS
}

pub fn can_acquire_worker_slot(active_workers: u32) -> bool {
    active_workers < PLUGIN_WORKER_MAX_ACTIVE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_49_plugin_transition_pairs_match_spec() {
        let mut allowed = 0usize;
        for &from in &PluginLifecycleState::ALL {
            for &to in &PluginLifecycleState::ALL {
                let ok = can_transition(from, to);
                if ok {
                    allowed += 1;
                }
                let dec = check_plugin_transition(from, to);
                if from == PluginLifecycleState::Revoked {
                    assert!(!ok);
                    assert_eq!(dec, PluginTransitionDecision::RejectTerminal);
                } else if ok {
                    assert_eq!(dec, PluginTransitionDecision::Allow);
                } else {
                    assert_eq!(dec, PluginTransitionDecision::RejectInvalidTransition);
                }
            }
        }
        assert_eq!(allowed, 21);
        assert!(can_activate_plugin(
            PluginLifecycleState::Enabled,
            true,
            false
        ));
        assert!(!can_activate_plugin(
            PluginLifecycleState::Enabled,
            false,
            false
        ));
        assert!(!can_activate_plugin(
            PluginLifecycleState::Active,
            true,
            true
        ));
        assert!(is_sandboxed_ui_size_allowed(131_071));
        assert!(!is_sandboxed_ui_size_allowed(131_072));
        assert!(is_killlist_cache_fresh(PLUGIN_KILLLIST_TTL_SECS));
        assert!(!is_killlist_cache_fresh(PLUGIN_KILLLIST_TTL_SECS + 1));
        assert!(can_acquire_worker_slot(4));
        assert!(!can_acquire_worker_slot(5));
    }
}
