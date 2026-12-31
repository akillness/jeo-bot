//! Pure Rust mirror of `rattle/crates/peer_acl_fsm/src/lib.rt` (10th Rattle FSM).
//!
//! Enforces split-privilege UDS Host/Cell session lifecycle transitions, kernel peer-cred UID
//! checks, token revocation, frame size caps, and role-scoped RPC method allowlists.

use jeo_bot_types::{PeerRole, PeerRpcDecision, PeerSessionState, PeerTransitionDecision};

pub const UDS_MAX_FRAME_BYTES: u32 = 262144;
pub const UDS_MAX_CONCURRENT_PEERS: u32 = 32;
pub const UDS_MAX_METHODS_PER_ROLE: u32 = 12;
pub const UDS_TOKEN_MIN_BYTES: u32 = 32;
pub const UDS_REQUEST_TIMEOUT_MS: u64 = 15000;
pub const UDS_DEFAULT_TTL_SECS: u64 = 3600;

pub const READONLY_PEER_METHODS: &[&str] = &[
    "host.ping",
    "sentinel.check",
    "sentinel.approval_status",
    "authd.list_handles",
    "telemetry.emit",
];

pub const WORKER_PEER_METHODS: &[&str] = &[
    "host.ping",
    "sentinel.check",
    "sentinel.request_approval",
    "sentinel.approval_status",
    "authd.capture_request",
    "authd.list_handles",
    "inference.chat",
    "telemetry.emit",
];

pub const CONNECTOR_PEER_METHODS: &[&str] = &[
    "host.ping",
    "sentinel.check",
    "sentinel.request_approval",
    "sentinel.approval_status",
    "authd.resolve_relay",
    "authd.capture_request",
    "authd.list_handles",
    "privsep.connector_call",
    "telemetry.emit",
];

pub fn is_terminal_peer_state(state: PeerSessionState) -> bool {
    match state {
        PeerSessionState::Revoked => true,
        PeerSessionState::Closed => true,
        PeerSessionState::Unauthenticated => false,
        PeerSessionState::Authenticated => false,
        PeerSessionState::Scoped => false,
        PeerSessionState::Denied => false,
    }
}

pub fn can_transition(from: PeerSessionState, to: PeerSessionState) -> bool {
    match from {
        PeerSessionState::Unauthenticated => match to {
            PeerSessionState::Authenticated => true,
            PeerSessionState::Denied => true,
            PeerSessionState::Revoked => true,
            PeerSessionState::Closed => true,
            PeerSessionState::Unauthenticated => false,
            PeerSessionState::Scoped => false,
        },
        PeerSessionState::Authenticated => match to {
            PeerSessionState::Scoped => true,
            PeerSessionState::Denied => true,
            PeerSessionState::Revoked => true,
            PeerSessionState::Closed => true,
            PeerSessionState::Unauthenticated => false,
            PeerSessionState::Authenticated => false,
        },
        PeerSessionState::Scoped => match to {
            PeerSessionState::Scoped => true,
            PeerSessionState::Denied => true,
            PeerSessionState::Revoked => true,
            PeerSessionState::Closed => true,
            PeerSessionState::Unauthenticated => false,
            PeerSessionState::Authenticated => false,
        },
        PeerSessionState::Denied => match to {
            PeerSessionState::Closed => true,
            PeerSessionState::Unauthenticated => false,
            PeerSessionState::Authenticated => false,
            PeerSessionState::Scoped => false,
            PeerSessionState::Denied => false,
            PeerSessionState::Revoked => false,
        },
        PeerSessionState::Revoked => false,
        PeerSessionState::Closed => false,
    }
}

pub fn check_peer_transition(
    from: PeerSessionState,
    to: PeerSessionState,
) -> PeerTransitionDecision {
    if is_terminal_peer_state(from) {
        return PeerTransitionDecision::RejectTerminal;
    }
    if can_transition(from, to) {
        PeerTransitionDecision::Allow
    } else {
        PeerTransitionDecision::RejectInvalidTransition
    }
}

pub fn can_invoke_peer_rpc(
    state: PeerSessionState,
    uid_matched: bool,
    token_valid: bool,
    token_revoked: bool,
    method_allowed: bool,
    frame_bytes: u32,
) -> PeerRpcDecision {
    if !uid_matched {
        return PeerRpcDecision::DenyUidMismatch;
    }
    if token_revoked {
        return PeerRpcDecision::DenyRevoked;
    }
    if !token_valid {
        return PeerRpcDecision::DenyInvalidToken;
    }
    if frame_bytes > UDS_MAX_FRAME_BYTES {
        return PeerRpcDecision::DenyPayloadTooLarge;
    }
    match state {
        PeerSessionState::Scoped => {
            if method_allowed {
                PeerRpcDecision::Allow
            } else {
                PeerRpcDecision::DenyMethodNotAllowed
            }
        }
        PeerSessionState::Unauthenticated => PeerRpcDecision::DenyInvalidState,
        PeerSessionState::Authenticated => PeerRpcDecision::DenyInvalidState,
        PeerSessionState::Denied => PeerRpcDecision::DenyInvalidState,
        PeerSessionState::Revoked => PeerRpcDecision::DenyRevoked,
        PeerSessionState::Closed => PeerRpcDecision::DenyInvalidState,
    }
}

pub fn is_uds_frame_size_allowed(frame_bytes: u32) -> bool {
    frame_bytes > 0 && frame_bytes <= UDS_MAX_FRAME_BYTES
}

pub fn can_accept_peer(active_peers: u32) -> bool {
    active_peers < UDS_MAX_CONCURRENT_PEERS
}

pub fn allowed_methods_for_role(role: PeerRole) -> &'static [&'static str] {
    match role {
        PeerRole::Readonly => READONLY_PEER_METHODS,
        PeerRole::Worker => WORKER_PEER_METHODS,
        PeerRole::Connector => CONNECTOR_PEER_METHODS,
    }
}

pub fn is_method_allowed_for_role(role: PeerRole, method: &str) -> bool {
    let m = method.trim();
    allowed_methods_for_role(role).contains(&m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_acl_fsm_transitions_and_role_matrix() {
        assert_eq!(
            check_peer_transition(
                PeerSessionState::Unauthenticated,
                PeerSessionState::Authenticated
            ),
            PeerTransitionDecision::Allow
        );
        assert_eq!(
            check_peer_transition(PeerSessionState::Unauthenticated, PeerSessionState::Scoped),
            PeerTransitionDecision::RejectInvalidTransition
        );
        assert_eq!(
            check_peer_transition(PeerSessionState::Authenticated, PeerSessionState::Scoped),
            PeerTransitionDecision::Allow
        );
        assert_eq!(
            check_peer_transition(PeerSessionState::Denied, PeerSessionState::Scoped),
            PeerTransitionDecision::RejectInvalidTransition
        );
        assert_eq!(
            check_peer_transition(PeerSessionState::Revoked, PeerSessionState::Closed),
            PeerTransitionDecision::RejectTerminal
        );
        assert_eq!(
            check_peer_transition(PeerSessionState::Closed, PeerSessionState::Authenticated),
            PeerTransitionDecision::RejectTerminal
        );
        assert!(READONLY_PEER_METHODS.len() <= UDS_MAX_METHODS_PER_ROLE as usize);
        assert!(WORKER_PEER_METHODS.len() <= UDS_MAX_METHODS_PER_ROLE as usize);
        assert!(CONNECTOR_PEER_METHODS.len() <= UDS_MAX_METHODS_PER_ROLE as usize);

        assert!(is_method_allowed_for_role(
            PeerRole::Readonly,
            "sentinel.check"
        ));
        assert!(!is_method_allowed_for_role(
            PeerRole::Readonly,
            "privsep.connector_call"
        ));
        assert!(!is_method_allowed_for_role(
            PeerRole::Readonly,
            "authd.resolve_relay"
        ));
        assert!(is_method_allowed_for_role(
            PeerRole::Worker,
            "inference.chat"
        ));
        assert!(!is_method_allowed_for_role(
            PeerRole::Worker,
            "privsep.connector_call"
        ));
        assert!(is_method_allowed_for_role(
            PeerRole::Connector,
            "privsep.connector_call"
        ));
        assert!(is_method_allowed_for_role(
            PeerRole::Connector,
            "authd.resolve_relay"
        ));

        assert_eq!(
            can_invoke_peer_rpc(PeerSessionState::Scoped, false, true, false, true, 64),
            PeerRpcDecision::DenyUidMismatch
        );
        assert_eq!(
            can_invoke_peer_rpc(PeerSessionState::Scoped, true, true, true, true, 64),
            PeerRpcDecision::DenyRevoked
        );
        assert_eq!(
            can_invoke_peer_rpc(PeerSessionState::Scoped, true, false, false, true, 64),
            PeerRpcDecision::DenyInvalidToken
        );
        assert_eq!(
            can_invoke_peer_rpc(
                PeerSessionState::Scoped,
                true,
                true,
                false,
                true,
                UDS_MAX_FRAME_BYTES + 1
            ),
            PeerRpcDecision::DenyPayloadTooLarge
        );
        assert_eq!(
            can_invoke_peer_rpc(PeerSessionState::Scoped, true, true, false, false, 64),
            PeerRpcDecision::DenyMethodNotAllowed
        );
        assert_eq!(
            can_invoke_peer_rpc(PeerSessionState::Scoped, true, true, false, true, 64),
            PeerRpcDecision::Allow
        );
    }
}
