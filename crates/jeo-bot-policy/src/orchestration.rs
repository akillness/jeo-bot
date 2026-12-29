//! Structured orchestrator policy invariants: delegation depth cap,
//! start-failure circuit breaker, 3-verdict liveness, and Agent Mail targeting.

use jeo_bot_types::{LivenessVerdict, MailTarget};
use thiserror::Error;

pub const MAX_DELEGATION_DEPTH: u32 = 4;
pub const MAX_CONSECUTIVE_START_FAILURES: u32 = 3;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OrchestrationPolicyError {
    #[error("delegation depth {depth} exceeds MAX_DELEGATION_DEPTH ({MAX_DELEGATION_DEPTH})")]
    DepthExceeded { depth: u32 },
    #[error("invalid mail target '{0}'")]
    InvalidMailTarget(String),
}

pub fn validate_delegation_depth(depth: u32) -> Result<(), OrchestrationPolicyError> {
    if depth > MAX_DELEGATION_DEPTH {
        return Err(OrchestrationPolicyError::DepthExceeded { depth });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitDecision {
    RetryAllowed { failures: u32 },
    Tripped { failures: u32 },
}

pub fn evaluate_start_failure_circuit(consecutive_failures: u32) -> CircuitDecision {
    if consecutive_failures >= MAX_CONSECUTIVE_START_FAILURES {
        CircuitDecision::Tripped {
            failures: consecutive_failures,
        }
    } else {
        CircuitDecision::RetryAllowed {
            failures: consecutive_failures,
        }
    }
}

pub fn parse_mail_target(raw: &str) -> Result<MailTarget, OrchestrationPolicyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c == '\0') {
        return Err(OrchestrationPolicyError::InvalidMailTarget(raw.to_string()));
    }
    if trimmed.eq_ignore_ascii_case("@all") {
        return Ok(MailTarget::All);
    }
    if trimmed.eq_ignore_ascii_case("@idle") {
        return Ok(MailTarget::Idle);
    }
    if let Some(wt_id) = trimmed.strip_prefix("@worktree:") {
        let wt_id = wt_id.trim();
        if wt_id.is_empty() {
            return Err(OrchestrationPolicyError::InvalidMailTarget(raw.to_string()));
        }
        return Ok(MailTarget::Worktree(wt_id.to_string()));
    }
    if let Some(session_id) = trimmed.strip_prefix("session:") {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(OrchestrationPolicyError::InvalidMailTarget(raw.to_string()));
        }
        return Ok(MailTarget::Session(session_id.to_string()));
    }
    Ok(MailTarget::Direct(trimmed.to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    ProcessAlive,
    ProcessNotFound,
    PermissionDenied,
    Timeout,
    RemoteUnreachable,
    ProbeError(String),
}

/// Strictly preserves 3-verdict liveness: timeout, permission error, missing contact,
/// or probe errors MUST return `Unverifiable` and never collapse into `Exited`.
pub fn classify_liveness(outcome: &ProbeOutcome) -> (LivenessVerdict, &'static str) {
    match outcome {
        ProbeOutcome::ProcessAlive => (LivenessVerdict::Live, "process_alive"),
        ProbeOutcome::ProcessNotFound => (LivenessVerdict::Exited, "process_esrch"),
        ProbeOutcome::PermissionDenied => (LivenessVerdict::Unverifiable, "permission_denied"),
        ProbeOutcome::Timeout => (LivenessVerdict::Unverifiable, "probe_timeout"),
        ProbeOutcome::RemoteUnreachable => (LivenessVerdict::Unverifiable, "remote_unreachable"),
        ProbeOutcome::ProbeError(_) => (LivenessVerdict::Unverifiable, "probe_error"),
    }
}

/// Duplicate worker auto-respawn is forbidden for both `Live` and `Unverifiable`
/// (and currently disabled for all verdicts until explicit user retry).
pub const fn should_auto_respawn(verdict: LivenessVerdict) -> bool {
    match verdict {
        LivenessVerdict::Live | LivenessVerdict::Unverifiable | LivenessVerdict::Exited => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_depth_cap_and_circuit_breaker() {
        assert!(validate_delegation_depth(0).is_ok());
        assert!(validate_delegation_depth(4).is_ok());
        assert_eq!(
            validate_delegation_depth(5),
            Err(OrchestrationPolicyError::DepthExceeded { depth: 5 })
        );

        assert_eq!(
            evaluate_start_failure_circuit(0),
            CircuitDecision::RetryAllowed { failures: 0 }
        );
        assert_eq!(
            evaluate_start_failure_circuit(2),
            CircuitDecision::RetryAllowed { failures: 2 }
        );
        assert_eq!(
            evaluate_start_failure_circuit(3),
            CircuitDecision::Tripped { failures: 3 }
        );
        assert_eq!(
            evaluate_start_failure_circuit(5),
            CircuitDecision::Tripped { failures: 5 }
        );
    }

    #[test]
    fn classifies_three_verdict_liveness_and_never_respawns_unverifiable() {
        assert_eq!(
            classify_liveness(&ProbeOutcome::ProcessAlive).0,
            LivenessVerdict::Live
        );
        assert_eq!(
            classify_liveness(&ProbeOutcome::ProcessNotFound).0,
            LivenessVerdict::Exited
        );
        for outcome in [
            ProbeOutcome::PermissionDenied,
            ProbeOutcome::Timeout,
            ProbeOutcome::RemoteUnreachable,
            ProbeOutcome::ProbeError("spawn failed".to_string()),
        ] {
            let (verdict, _) = classify_liveness(&outcome);
            assert_eq!(verdict, LivenessVerdict::Unverifiable);
            assert!(!should_auto_respawn(verdict));
        }
        assert!(!should_auto_respawn(LivenessVerdict::Live));
    }

    #[test]
    fn parses_mail_targets() {
        assert_eq!(parse_mail_target("@all").unwrap(), MailTarget::All);
        assert_eq!(parse_mail_target("@idle").unwrap(), MailTarget::Idle);
        assert_eq!(
            parse_mail_target("@worktree:wt-1").unwrap(),
            MailTarget::Worktree("wt-1".to_string())
        );
        assert_eq!(
            parse_mail_target("bot:alpha").unwrap(),
            MailTarget::Direct("bot:alpha".to_string())
        );
        assert_eq!(
            parse_mail_target("session:sess_abc123").unwrap(),
            MailTarget::Session("sess_abc123".to_string())
        );
        assert!(parse_mail_target("session:   ").is_err());
        assert!(parse_mail_target("@worktree:   ").is_err());
        assert!(parse_mail_target("").is_err());
        assert!(parse_mail_target("bad\naddr").is_err());
    }
}
