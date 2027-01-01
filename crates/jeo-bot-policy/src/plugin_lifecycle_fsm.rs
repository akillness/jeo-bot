//! Plugin lifecycle finite-state machine mirroring `rattle/crates/plugin_lifecycle_fsm`.
//!
//! Static parity verified by `scripts/check-rattle-parity.mjs`.
//! Formal Rattle/AnTT proof checking requires x86-64 Linux + Bazel.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub const PLUGIN_MANIFEST_VERSION: u32 = 2;
pub const MAX_PLUGIN_CAPABILITIES: u32 = 4;
pub const MAX_PLUGIN_MANIFEST_BYTES: u32 = 65536;
pub const MAX_PLUGIN_FILE_BYTES: u32 = 262144;
pub const MAX_PLUGIN_FILES: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginLifecycleState {
    Registered,
    Verified,
    Active,
    Disabled,
    Revoked,
    Quarantined,
}

impl PluginLifecycleState {
    pub const ALL: [Self; 6] = [
        Self::Registered,
        Self::Verified,
        Self::Active,
        Self::Disabled,
        Self::Revoked,
        Self::Quarantined,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Verified => "verified",
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::Revoked => "revoked",
            Self::Quarantined => "quarantined",
        }
    }
}

impl fmt::Display for PluginLifecycleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluginLifecycleState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "registered" => Ok(Self::Registered),
            "verified" => Ok(Self::Verified),
            "active" => Ok(Self::Active),
            "disabled" => Ok(Self::Disabled),
            "revoked" => Ok(Self::Revoked),
            "quarantined" => Ok(Self::Quarantined),
            other => Err(format!("invalid plugin lifecycle state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginTransitionDecision {
    Allow,
    RejectTerminal,
    RejectInvalidTransition,
}

pub fn is_terminal_plugin_state(state: PluginLifecycleState) -> bool {
    match state {
        PluginLifecycleState::Revoked => true,
        PluginLifecycleState::Registered => false,
        PluginLifecycleState::Verified => false,
        PluginLifecycleState::Active => false,
        PluginLifecycleState::Disabled => false,
        PluginLifecycleState::Quarantined => false,
    }
}

pub fn can_plugin_transition(from: PluginLifecycleState, to: PluginLifecycleState) -> bool {
    match from {
        PluginLifecycleState::Registered => match to {
            PluginLifecycleState::Verified => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Registered => false,
            PluginLifecycleState::Active => false,
            PluginLifecycleState::Disabled => false,
        },
        PluginLifecycleState::Verified => match to {
            PluginLifecycleState::Active => true,
            PluginLifecycleState::Disabled => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Registered => false,
            PluginLifecycleState::Verified => false,
        },
        PluginLifecycleState::Active => match to {
            PluginLifecycleState::Disabled => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Registered => false,
            PluginLifecycleState::Verified => false,
            PluginLifecycleState::Active => false,
        },
        PluginLifecycleState::Disabled => match to {
            PluginLifecycleState::Active => true,
            PluginLifecycleState::Quarantined => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Registered => false,
            PluginLifecycleState::Verified => false,
            PluginLifecycleState::Disabled => false,
        },
        PluginLifecycleState::Quarantined => match to {
            PluginLifecycleState::Verified => true,
            PluginLifecycleState::Disabled => true,
            PluginLifecycleState::Revoked => true,
            PluginLifecycleState::Registered => false,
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
    if can_plugin_transition(from, to) {
        PluginTransitionDecision::Allow
    } else {
        PluginTransitionDecision::RejectInvalidTransition
    }
}

pub fn can_activate_plugin(
    state: PluginLifecycleState,
    hash_verified: bool,
    lint_clean: bool,
) -> bool {
    match state {
        PluginLifecycleState::Verified => hash_verified && lint_clean,
        PluginLifecycleState::Disabled => hash_verified && lint_clean,
        PluginLifecycleState::Active => hash_verified && lint_clean,
        PluginLifecycleState::Registered => false,
        PluginLifecycleState::Quarantined => false,
        PluginLifecycleState::Revoked => false,
    }
}

pub fn is_plugin_manifest_size_allowed(bytes: u32) -> bool {
    bytes > 0 && bytes <= MAX_PLUGIN_MANIFEST_BYTES
}

pub fn is_plugin_file_count_allowed(files: u32) -> bool {
    files > 0 && files <= MAX_PLUGIN_FILES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoked_is_strictly_terminal_and_blocks_all_transitions() {
        assert!(is_terminal_plugin_state(PluginLifecycleState::Revoked));
        for st in PluginLifecycleState::ALL {
            if st != PluginLifecycleState::Revoked {
                assert!(!is_terminal_plugin_state(st));
            }
            assert!(!can_plugin_transition(PluginLifecycleState::Revoked, st));
            assert_eq!(
                check_plugin_transition(PluginLifecycleState::Revoked, st),
                PluginTransitionDecision::RejectTerminal
            );
        }
    }

    #[test]
    fn lifecycle_allows_expected_edges_and_rejects_unverified_activation() {
        assert_eq!(
            check_plugin_transition(
                PluginLifecycleState::Registered,
                PluginLifecycleState::Verified
            ),
            PluginTransitionDecision::Allow
        );
        assert_eq!(
            check_plugin_transition(
                PluginLifecycleState::Registered,
                PluginLifecycleState::Active
            ),
            PluginTransitionDecision::RejectInvalidTransition
        );
        assert_eq!(
            check_plugin_transition(
                PluginLifecycleState::Quarantined,
                PluginLifecycleState::Active
            ),
            PluginTransitionDecision::RejectInvalidTransition
        );
        assert_eq!(
            check_plugin_transition(
                PluginLifecycleState::Quarantined,
                PluginLifecycleState::Verified
            ),
            PluginTransitionDecision::Allow
        );
        assert!(can_activate_plugin(
            PluginLifecycleState::Verified,
            true,
            true
        ));
        assert!(!can_activate_plugin(
            PluginLifecycleState::Verified,
            false,
            true
        ));
        assert!(!can_activate_plugin(
            PluginLifecycleState::Verified,
            true,
            false
        ));
        assert!(!can_activate_plugin(
            PluginLifecycleState::Registered,
            true,
            true
        ));
        assert!(!can_activate_plugin(
            PluginLifecycleState::Quarantined,
            true,
            true
        ));
        assert!(!can_activate_plugin(
            PluginLifecycleState::Revoked,
            true,
            true
        ));
    }

    #[test]
    fn size_and_file_count_bounds_hold() {
        assert!(!is_plugin_manifest_size_allowed(0));
        assert!(is_plugin_manifest_size_allowed(1));
        assert!(is_plugin_manifest_size_allowed(MAX_PLUGIN_MANIFEST_BYTES));
        assert!(!is_plugin_manifest_size_allowed(
            MAX_PLUGIN_MANIFEST_BYTES + 1
        ));
        assert!(!is_plugin_file_count_allowed(0));
        assert!(is_plugin_file_count_allowed(MAX_PLUGIN_FILES));
        assert!(!is_plugin_file_count_allowed(MAX_PLUGIN_FILES + 1));
    }
}
