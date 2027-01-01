#![forbid(unsafe_code)]

pub mod contract_bridge;
pub mod integrity;
pub mod linter;
pub mod manager;
pub mod manifest;

pub use contract_bridge::{
    project_unified_skill_registry, sync_verified_contract_projection, KgSkillSnapshot,
    UnifiedRegistryProjection, UnifiedSkillEntry,
};

pub use integrity::{compute_plugin_dir_sha256, compute_plugin_manifest_sha256, PluginDirDigest};
pub use linter::{lint_plugin_content, PluginLintFinding, PluginLintResult};
pub use manager::{PluginInstallOutcome, PluginManager, PluginVerifyOutcome};
pub use manifest::{
    load_and_validate_manifest_file, parse_and_validate_manifest, validate_plugin_entrypoint,
    validate_plugin_slug, validate_strict_semver, PluginCapabilityKind, PluginManifest,
    PluginSandboxBinding, PLUGIN_MANIFEST_FILENAME,
};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("manifest invalid: {0}")]
    ManifestInvalid(String),
    #[error("security lint rejected plugin: {0}")]
    SecurityRejected(String),
    #[error("plugin integrity failure: {0}")]
    IntegrityMismatch(String),
    #[error("plugin transition rejected: {0}")]
    InvalidTransition(String),
    #[error("plugin not found: {0}")]
    NotFound(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("store error: {0}")]
    Store(#[from] jeo_bot_store::StoreError),
}
