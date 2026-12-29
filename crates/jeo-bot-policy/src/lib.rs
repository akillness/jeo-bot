#![forbid(unsafe_code)]

pub mod agent_login;
pub mod automation;
pub mod channels;
pub mod cua_risk;
pub mod env_filter;
pub mod items_fsm;
pub mod jev_policy;
pub mod kg_policy;
pub mod orchestration;
pub mod output_compress;
pub mod plugin_lifecycle_fsm;
pub mod policy_gate;
pub mod room_fsm;
pub mod router;
pub mod scheduler_fsm;
pub mod sha256;
pub mod skill_lifecycle_fsm;
pub mod task_fsm;
pub mod verify;
pub mod worktree;

pub use agent_login::*;
pub use automation::*;
pub use channels::*;
pub use cua_risk::*;
pub use env_filter::*;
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
pub use orchestration::*;
pub use output_compress::*;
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
pub use scheduler_fsm::*;
pub use sha256::*;
pub use skill_lifecycle_fsm::*;
pub use task_fsm::*;
pub use verify::*;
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
