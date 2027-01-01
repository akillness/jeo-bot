//! Sandbox mode finite-state machine mirroring `rattle/crates/sandbox_mode_fsm`.
//!
//! Static parity verified by `scripts/check-rattle-parity.mjs`.
//! Formal Rattle/AnTT proof checking requires x86-64 Linux + Bazel.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub const SANDBOX_DEFAULT_TIMEOUT_SECS: u64 = 60;
pub const SANDBOX_MAX_TIMEOUT_SECS: u64 = 600;
pub const SANDBOX_MAX_OUTPUT_BYTES: u32 = 65536;
pub const SANDBOX_SECRET_SCAN_MAX_DEPTH: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxPolicyMode {
    Off,
    Observe,
    Enforce,
}

impl SandboxPolicyMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Observe, Self::Enforce];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Observe => "observe",
            Self::Enforce => "enforce",
        }
    }
}

impl fmt::Display for SandboxPolicyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SandboxPolicyMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "observe" => Ok(Self::Observe),
            "enforce" => Ok(Self::Enforce),
            other => Err(format!(
                "invalid sandbox mode '{other}' (expected off|observe|enforce)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxBackendState {
    Available,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxExecDecision {
    RunUnsandboxed,
    RunSandboxed,
    WarnAndFallback,
    DenyFailClosed,
}

pub fn decide_sandbox_execution(
    mode: SandboxPolicyMode,
    backend: SandboxBackendState,
) -> SandboxExecDecision {
    match mode {
        SandboxPolicyMode::Off => SandboxExecDecision::RunUnsandboxed,
        SandboxPolicyMode::Observe => match backend {
            SandboxBackendState::Available => SandboxExecDecision::RunSandboxed,
            SandboxBackendState::Unavailable => SandboxExecDecision::WarnAndFallback,
        },
        SandboxPolicyMode::Enforce => match backend {
            SandboxBackendState::Available => SandboxExecDecision::RunSandboxed,
            SandboxBackendState::Unavailable => SandboxExecDecision::DenyFailClosed,
        },
    }
}

pub fn clamp_sandbox_timeout_secs(requested: u64) -> u64 {
    if requested == 0 {
        SANDBOX_DEFAULT_TIMEOUT_SECS
    } else if requested > SANDBOX_MAX_TIMEOUT_SECS {
        SANDBOX_MAX_TIMEOUT_SECS
    } else {
        requested
    }
}

pub fn is_sandbox_enforced(mode: SandboxPolicyMode) -> bool {
    match mode {
        SandboxPolicyMode::Enforce => true,
        SandboxPolicyMode::Observe => false,
        SandboxPolicyMode::Off => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforce_fails_closed_while_observe_warns_and_falls_back() {
        assert_eq!(
            decide_sandbox_execution(SandboxPolicyMode::Off, SandboxBackendState::Unavailable),
            SandboxExecDecision::RunUnsandboxed
        );
        assert_eq!(
            decide_sandbox_execution(SandboxPolicyMode::Observe, SandboxBackendState::Available),
            SandboxExecDecision::RunSandboxed
        );
        assert_eq!(
            decide_sandbox_execution(SandboxPolicyMode::Observe, SandboxBackendState::Unavailable),
            SandboxExecDecision::WarnAndFallback
        );
        assert_eq!(
            decide_sandbox_execution(SandboxPolicyMode::Enforce, SandboxBackendState::Available),
            SandboxExecDecision::RunSandboxed
        );
        assert_eq!(
            decide_sandbox_execution(SandboxPolicyMode::Enforce, SandboxBackendState::Unavailable),
            SandboxExecDecision::DenyFailClosed
        );
        assert!(is_sandbox_enforced(SandboxPolicyMode::Enforce));
        assert!(!is_sandbox_enforced(SandboxPolicyMode::Observe));
        assert!(!is_sandbox_enforced(SandboxPolicyMode::Off));
    }

    #[test]
    fn timeout_clamps_to_safe_bounds() {
        assert_eq!(clamp_sandbox_timeout_secs(0), SANDBOX_DEFAULT_TIMEOUT_SECS);
        assert_eq!(clamp_sandbox_timeout_secs(15), 15);
        assert_eq!(clamp_sandbox_timeout_secs(9999), SANDBOX_MAX_TIMEOUT_SECS);
    }
}
