#![forbid(unsafe_code)]

pub mod agent_login;
pub mod artifacts;
pub mod automation;
pub mod browser;
pub mod channels;
pub mod connectors;
pub mod cua_risk;
pub mod env_filter;
pub mod html_visual;
pub mod items_fsm;
pub mod jev_policy;
pub mod kg_policy;
pub mod look_around;
pub mod memory_tidy;
pub mod orchestration;
pub mod output_compress;
pub mod peer_acl_fsm;
pub mod plugin_lifecycle_fsm;
pub mod policy_gate;
pub mod room_fsm;
pub mod router;
pub mod safety;
pub mod sandbox;
pub mod scheduler_fsm;
pub mod self_update;
pub mod sha256;
pub mod skill_lifecycle_fsm;
pub mod slack_cards;
pub mod task_fsm;
pub mod vault_crypto;
pub mod verify;
pub mod wave5b;
pub mod webhook_ledger_fsm;
pub mod webhooks;
pub mod worktree;

pub use agent_login::*;
pub use artifacts::*;
pub use automation::*;
pub use browser::*;
pub use channels::*;
pub use connectors::*;
pub use cua_risk::*;
pub use env_filter::*;
pub use html_visual::*;
pub use items_fsm::{
    can_close_item, can_transition as can_transition_item, check_item_transition, clamp_item_title,
    is_terminal_item_state, is_valid_option_count, is_valid_recommended_option,
    is_waiting_checkback_due, validate_close_guard, validate_expected_version,
    validate_item_question_input, ItemPolicyError, ItemTransitionDecision, ValidatedItemQuestion,
    MAX_ITEM_LINKS, MAX_ITEM_QUESTION_CHARS, MAX_ITEM_QUESTION_OPTIONS, MAX_ITEM_TITLE_CHARS,
    WAITING_CHECKBACK_SECS,
};
pub use jev_policy::*;
pub use kg_policy::*;
pub use look_around::*;
pub use memory_tidy::*;
pub use orchestration::*;
pub use output_compress::*;
pub use peer_acl_fsm::{
    allowed_methods_for_role, can_accept_peer, can_invoke_peer_rpc,
    can_transition as can_transition_peer, check_peer_transition, is_method_allowed_for_role,
    is_terminal_peer_state, is_uds_frame_size_allowed, CONNECTOR_PEER_METHODS,
    READONLY_PEER_METHODS, UDS_DEFAULT_TTL_SECS, UDS_MAX_CONCURRENT_PEERS, UDS_MAX_FRAME_BYTES,
    UDS_MAX_METHODS_PER_ROLE, UDS_REQUEST_TIMEOUT_MS, UDS_TOKEN_MIN_BYTES, WORKER_PEER_METHODS,
};
pub use plugin_lifecycle_fsm::{
    can_acquire_worker_slot, can_activate_plugin, can_transition as can_transition_plugin,
    check_plugin_transition, is_killlist_cache_fresh, is_sandboxed_ui_size_allowed,
    is_terminal_plugin_state, PluginTransitionDecision, MAX_PLUGIN_CAPABILITIES,
    MAX_SANDBOXED_UI_BYTES, PLUGIN_HOOK_TIMEOUT_MS, PLUGIN_KILLLIST_TTL_SECS,
    PLUGIN_MANIFEST_VERSION, PLUGIN_WORKER_MAX_ACTIVE,
};
pub use policy_gate::*;
pub use room_fsm::*;
pub use router::*;
pub use safety::*;
pub use sandbox::*;
pub use scheduler_fsm::*;
pub use self_update::*;
pub use sha256::*;
pub use skill_lifecycle_fsm::*;
pub use slack_cards::*;
pub use task_fsm::*;
pub use vault_crypto::*;
pub use verify::*;
pub use wave5b::*;
pub use webhook_ledger_fsm::{
    can_grant_start, can_transition as can_transition_webhook_call, check_webhook_transition,
    is_epoch_fresh, is_terminal_webhook_call_state, is_webhook_body_allowed,
    WebhookStartGrantDecision, WebhookTransitionDecision, WEBHOOK_ACCOUNT_HOURLY_CAP,
    WEBHOOK_DAILY_CAP, WEBHOOK_HOOK_HOURLY_CAP, WEBHOOK_MAX_BODY_BYTES,
    WEBHOOK_MAX_FENCED_TEXT_CHARS, WEBHOOK_MAX_IN_VALUES, WEBHOOK_MAX_JSON_DEPTH,
    WEBHOOK_MAX_JSON_NODES, WEBHOOK_MAX_PATH_LENGTH, WEBHOOK_MAX_PICK_FIELDS,
    WEBHOOK_MAX_RULE_BYTES, WEBHOOK_MAX_SUBJECT_LENGTH, WEBHOOK_MAX_VALUE_LENGTH,
    WEBHOOK_MAX_WHERE_CLAUSES,
};
pub use webhooks::*;
pub use worktree::*;

pub const RATTLE_UPSTREAM_COMMIT: &str = "3237c1496bb7566637d2bacf51c67d8c984d4e56";

/// Computes a fair per-address TCP connect timeout within a remaining wall-clock budget,
/// floored at 500ms so a blackhole first address cannot starve subsequent addresses.
pub fn compute_per_addr_connect_timeout(
    remaining: std::time::Duration,
    addrs_left: usize,
) -> std::time::Duration {
    let div = addrs_left.max(1) as u32;
    let fair = (remaining / div).max(std::time::Duration::from_millis(500));
    remaining.min(fair)
}
