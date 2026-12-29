#![forbid(unsafe_code)]

pub mod host;
pub mod integrity;
pub mod manifest;
pub mod worker;

pub use host::{
    HookDispatchOutcome, HookDispatchReport, PluginDoctorReport, PluginExtensionItem,
    PluginExtensionsCatalog, PluginHost, PluginInspectView, PluginSidebarCard,
};
pub use integrity::{
    compute_plugin_tree_sha256, killlist_exists, load_killlist, KillListEntry, PluginKillListCache,
    PluginLockEntry, PluginLockfile, PLUGIN_KILLLIST_FILENAME, PLUGIN_LOCKFILE_FILENAME,
};
pub use manifest::{
    load_and_validate_manifest, sanitize_and_validate_sandboxed_ui_html, validate_manifest_v2,
    validate_plugin_key, validate_relative_plugin_path, validate_sandboxed_ui_html,
    PluginExtensions, PluginHookSpec, PluginManifestV2, PluginWorkerSpec, PLUGIN_API_VERSION,
    PLUGIN_MANIFEST_FILENAME,
};
pub use worker::{
    build_worker_scrubbed_env, global_worker_slot_pool, invoke_trusted_worker_rpc,
    is_secret_like_env_key, WorkerRpcResponse, WorkerSlotPool,
};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("manifest invalid: {0}")]
    ManifestInvalid(String),
    #[error("policy rejected plugin: {0}")]
    PolicyRejected(String),
    #[error("plugin integrity failure (tamper/mismatch): {0}")]
    IntegrityMismatch(String),
    #[error("plugin revoked by kill-list: {0}")]
    Revoked(String),
    #[error("plugin not found: {0}")]
    NotFound(String),
    #[error("plugin hook denied by '{plugin}': {reason}")]
    HookDenied { plugin: String, reason: String },
    #[error("plugin worker error: {0}")]
    Worker(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("store error: {0}")]
    Store(#[from] jeo_bot_store::StoreError),
}
