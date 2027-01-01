//! Agent run steering finite-state machine mirroring `rattle/crates/agent_steer_fsm`.
//!
//! Static parity verified by `scripts/check-rattle-parity.mjs`.
//! Formal Rattle/AnTT proof checking requires x86-64 Linux + Bazel.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub const MAX_STEER_RETRIES: u32 = 5;
pub const MAX_STEER_SKIP_STEPS: u32 = 8;
pub const MAX_STEER_REROUTES: u32 = 3;
pub const MAX_AGENT_STEPS_PER_RUN: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRunFsmState {
    Queued,
    Running,
    Paused,
    NeedsConfirm,
    Blocked,
    Completed,
    Failed,
    Cancelled,
}

impl AgentRunFsmState {
    pub const ALL: [Self; 8] = [
        Self::Queued,
        Self::Running,
        Self::Paused,
        Self::NeedsConfirm,
        Self::Blocked,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::NeedsConfirm => "needs_confirm",
            Self::Blocked => "blocked",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for AgentRunFsmState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AgentRunFsmState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "paused" => Ok(Self::Paused),
            "needs_confirm" => Ok(Self::NeedsConfirm),
            "blocked" => Ok(Self::Blocked),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(format!("invalid agent run fsm state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentSteerAction {
    Retry,
    FallbackModel,
    FallbackTool,
    SkipStep,
    RerouteBot,
    Pause,
    Resume,
    Cancel,
    ApplyOwnerDecision,
}

impl AgentSteerAction {
    pub const ALL: [Self; 9] = [
        Self::Retry,
        Self::FallbackModel,
        Self::FallbackTool,
        Self::SkipStep,
        Self::RerouteBot,
        Self::Pause,
        Self::Resume,
        Self::Cancel,
        Self::ApplyOwnerDecision,
    ];
}

pub fn is_terminal_agent_run_state(state: AgentRunFsmState) -> bool {
    match state {
        AgentRunFsmState::Completed => true,
        AgentRunFsmState::Cancelled => true,
        AgentRunFsmState::Queued => false,
        AgentRunFsmState::Running => false,
        AgentRunFsmState::Paused => false,
        AgentRunFsmState::NeedsConfirm => false,
        AgentRunFsmState::Blocked => false,
        AgentRunFsmState::Failed => false,
    }
}

pub fn can_steer_run(state: AgentRunFsmState, action: AgentSteerAction) -> bool {
    match state {
        AgentRunFsmState::Queued => match action {
            AgentSteerAction::Pause => true,
            AgentSteerAction::Cancel => true,
            AgentSteerAction::RerouteBot => true,
            AgentSteerAction::Retry => false,
            AgentSteerAction::FallbackModel => false,
            AgentSteerAction::FallbackTool => false,
            AgentSteerAction::SkipStep => false,
            AgentSteerAction::Resume => false,
            AgentSteerAction::ApplyOwnerDecision => false,
        },
        AgentRunFsmState::Running => match action {
            AgentSteerAction::Pause => true,
            AgentSteerAction::Cancel => true,
            AgentSteerAction::FallbackModel => true,
            AgentSteerAction::FallbackTool => true,
            AgentSteerAction::SkipStep => true,
            AgentSteerAction::Retry => false,
            AgentSteerAction::RerouteBot => false,
            AgentSteerAction::Resume => false,
            AgentSteerAction::ApplyOwnerDecision => false,
        },
        AgentRunFsmState::Paused => match action {
            AgentSteerAction::Resume => true,
            AgentSteerAction::SkipStep => true,
            AgentSteerAction::Cancel => true,
            AgentSteerAction::Retry => false,
            AgentSteerAction::FallbackModel => false,
            AgentSteerAction::FallbackTool => false,
            AgentSteerAction::RerouteBot => false,
            AgentSteerAction::Pause => false,
            AgentSteerAction::ApplyOwnerDecision => false,
        },
        AgentRunFsmState::NeedsConfirm => match action {
            AgentSteerAction::ApplyOwnerDecision => true,
            AgentSteerAction::Cancel => true,
            AgentSteerAction::Retry => false,
            AgentSteerAction::FallbackModel => false,
            AgentSteerAction::FallbackTool => false,
            AgentSteerAction::SkipStep => false,
            AgentSteerAction::RerouteBot => false,
            AgentSteerAction::Pause => false,
            AgentSteerAction::Resume => false,
        },
        AgentRunFsmState::Blocked => match action {
            AgentSteerAction::Retry => true,
            AgentSteerAction::FallbackModel => true,
            AgentSteerAction::FallbackTool => true,
            AgentSteerAction::SkipStep => true,
            AgentSteerAction::RerouteBot => true,
            AgentSteerAction::Cancel => true,
            AgentSteerAction::Pause => false,
            AgentSteerAction::Resume => false,
            AgentSteerAction::ApplyOwnerDecision => false,
        },
        AgentRunFsmState::Failed => match action {
            AgentSteerAction::Retry => true,
            AgentSteerAction::FallbackModel => true,
            AgentSteerAction::FallbackTool => true,
            AgentSteerAction::RerouteBot => true,
            AgentSteerAction::SkipStep => false,
            AgentSteerAction::Pause => false,
            AgentSteerAction::Resume => false,
            AgentSteerAction::Cancel => false,
            AgentSteerAction::ApplyOwnerDecision => false,
        },
        AgentRunFsmState::Completed => false,
        AgentRunFsmState::Cancelled => false,
    }
}

pub fn can_retry_steer(retry_count: u32) -> bool {
    retry_count < MAX_STEER_RETRIES
}

pub fn can_reroute_steer(reroute_count: u32) -> bool {
    reroute_count < MAX_STEER_REROUTES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_agent_runs_reject_every_steer_action() {
        for term in [AgentRunFsmState::Completed, AgentRunFsmState::Cancelled] {
            assert!(is_terminal_agent_run_state(term));
            for action in AgentSteerAction::ALL {
                assert!(!can_steer_run(term, action));
            }
        }
    }

    #[test]
    fn needs_confirm_and_paused_enforce_exact_actions() {
        assert!(can_steer_run(
            AgentRunFsmState::NeedsConfirm,
            AgentSteerAction::ApplyOwnerDecision
        ));
        assert!(can_steer_run(
            AgentRunFsmState::NeedsConfirm,
            AgentSteerAction::Cancel
        ));
        assert!(!can_steer_run(
            AgentRunFsmState::NeedsConfirm,
            AgentSteerAction::Resume
        ));
        assert!(can_steer_run(
            AgentRunFsmState::Paused,
            AgentSteerAction::Resume
        ));
        assert!(!can_steer_run(
            AgentRunFsmState::Paused,
            AgentSteerAction::Pause
        ));
        assert!(can_retry_steer(MAX_STEER_RETRIES - 1));
        assert!(!can_retry_steer(MAX_STEER_RETRIES));
        assert!(can_reroute_steer(MAX_STEER_REROUTES - 1));
        assert!(!can_reroute_steer(MAX_STEER_REROUTES));
    }
}
