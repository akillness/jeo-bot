//! PluginHost lifecycle manager: list, install, inspect, enable, disable, reverify, revoke,
//! remove, doctor, kill-list refresh, active extension catalog, and 8-hook dispatch with
//! per-hook 2s timeout + `onError: pass | deny`.

use crate::integrity::{
    compute_plugin_tree_sha256, killlist_exists, load_killlist, load_lockfile, save_killlist,
    save_lockfile, KillListEntry, PluginKillListCache, PluginLockEntry,
};
use crate::manifest::{
    load_and_validate_manifest, sanitize_and_validate_sandboxed_ui_html, validate_plugin_key,
    validate_relative_plugin_path, PluginHookSpec, PluginManifestV2,
};
use crate::worker::{
    global_worker_slot_pool, invoke_trusted_worker_rpc_with_context, WorkerSlotPool,
};
use crate::PluginError;
use jeo_bot_policy::{
    can_activate_plugin, check_plugin_transition, is_terminal_plugin_state,
    PluginTransitionDecision, PLUGIN_HOOK_TIMEOUT_MS,
};
use jeo_bot_store::{ensure_private_dir, now_iso, BotHome};
use jeo_bot_types::{
    PluginHookEvent, PluginHookOnError, PluginLifecycleState, PluginRegistryRecord,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginInspectView {
    pub record: PluginRegistryRecord,
    pub lock_verified: bool,
    pub on_killlist: bool,
    pub manifest: Option<PluginManifestV2>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginDoctorReport {
    pub total: usize,
    pub healthy: usize,
    pub quarantined: usize,
    pub revoked: usize,
    pub killlist_fresh: bool,
    pub killlist_count: usize,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookDispatchOutcome {
    pub plugin_key: String,
    pub event: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookDispatchReport {
    pub allowed: bool,
    pub payload: Value,
    pub outcomes: Vec<HookDispatchOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginExtensionItem {
    pub plugin_key: String,
    pub spec: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSidebarCard {
    pub plugin_key: String,
    pub id: String,
    pub title: String,
    pub sanitized_html: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginExtensionsCatalog {
    pub agent_harnesses: Vec<PluginExtensionItem>,
    pub skills: Vec<PluginExtensionItem>,
    pub task_sources: Vec<PluginExtensionItem>,
    pub connections: Vec<PluginExtensionItem>,
    pub sidebar_cards: Vec<PluginSidebarCard>,
    pub jev_policies: Vec<PluginExtensionItem>,
}

#[derive(Clone)]
pub struct PluginHost {
    pub home: BotHome,
    pool: WorkerSlotPool,
}

impl PluginHost {
    pub fn new(home: BotHome) -> Self {
        Self {
            home,
            pool: global_worker_slot_pool().clone(),
        }
    }

    pub fn slot_pool(&self) -> &WorkerSlotPool {
        &self.pool
    }

    fn active_pid_path(&self, plugin_key: &str) -> std::path::PathBuf {
        self.home
            .plugins_dir()
            .join(".active")
            .join(format!("{plugin_key}.pid"))
    }

    fn pid_is_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        #[cfg(unix)]
        {
            std::process::Command::new("/bin/kill")
                .args(["-0", &pid.to_string()])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            true
        }
    }

    /// Recovers plugin rows stuck in `active` after a mid-hook crash when no live hook PID
    /// owns `<plugins_dir>/.active/<plugin_key>.pid` (R2-L4).
    fn recover_stale_active_plugins(&self, records: &mut [PluginRegistryRecord]) {
        for rec in records.iter_mut() {
            if rec.state != PluginLifecycleState::Active {
                continue;
            }
            let pid_path = self.active_pid_path(&rec.plugin_key);
            let alive = fs::read_to_string(&pid_path)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .is_some_and(Self::pid_is_alive);
            if !alive {
                let _ = fs::remove_file(&pid_path);
                if let Ok(db) = self.home.open_db() {
                    if db
                        .transition_plugin_state_if(
                            &rec.plugin_key,
                            PluginLifecycleState::Active,
                            PluginLifecycleState::Enabled,
                        )
                        .unwrap_or(false)
                    {
                        rec.state = PluginLifecycleState::Enabled;
                        rec.updated_at = now_iso();
                    }
                }
            }
        }
    }

    pub fn list(&self) -> Result<Vec<PluginRegistryRecord>, PluginError> {
        let db = self.home.open_db()?;
        let mut records = db.list_plugin_registry_records()?;
        drop(db);
        self.recover_stale_active_plugins(&mut records);
        Ok(records)
    }

    fn ensure_killlist_fresh_if_present(&self) -> Result<PluginKillListCache, PluginError> {
        let has_file = killlist_exists(&self.home);
        let cache = load_killlist(&self.home)?;
        // R2-L3: Local-only revocations do NOT impose a 6-hour outage on unrelated plugins
        // when no remote kill-list feed has been cached. Explicit cached/remote feeds
        // (`local_only == false`) still fail closed when stale (>6h) (R1 H10).
        if has_file && !cache.local_only && !cache.is_fresh() {
            return Err(PluginError::IntegrityMismatch(
                "plugin-killlist.json cache is stale (>6h); run `jeo-bot plugin killlist refresh`"
                    .into(),
            ));
        }
        Ok(cache)
    }

    /// Refreshes the local 6h kill-list cache, preserving all revoked entries from both
    /// `plugin-killlist.json`, `plugin-lock.json.revoked`, and SQLite `plugin_registry_state`.
    pub fn refresh_killlist(&self) -> Result<PluginKillListCache, PluginError> {
        let mut cache = load_killlist(&self.home).unwrap_or_default();
        let lock = load_lockfile(&self.home).unwrap_or_default();
        let ts = now_iso();
        for (k, reason) in lock.revoked {
            cache.revoked.entry(k.clone()).or_insert(KillListEntry {
                plugin_key: k,
                reason,
                revoked_at: ts.clone(),
            });
        }
        if let Ok(records) = self.list() {
            for rec in records {
                if rec.state == PluginLifecycleState::Revoked {
                    cache
                        .revoked
                        .entry(rec.plugin_key.clone())
                        .or_insert(KillListEntry {
                            plugin_key: rec.plugin_key,
                            reason: rec
                                .revoked_reason
                                .unwrap_or_else(|| "revoked in registry".into()),
                            revoked_at: ts.clone(),
                        });
                }
            }
        }
        cache.fetched_at = ts;
        save_killlist(&self.home, &cache)?;
        Ok(cache)
    }

    pub fn install(&self, source_dir: &Path) -> Result<PluginRegistryRecord, PluginError> {
        let manifest = load_and_validate_manifest(source_dir)?;
        let plugin_key = manifest.plugin_key();
        let _ = validate_plugin_key(&plugin_key)?;

        // H10: Enforce fail-closed kill-list staleness, kill-list revocations, lockfile
        // revocations, AND terminal SQLite Revoked records (deleting killlist cannot bypass).
        let killlist = self.ensure_killlist_fresh_if_present()?;
        if let Some(entry) = killlist.lookup_revoked(&plugin_key) {
            return Err(PluginError::Revoked(format!(
                "{plugin_key}: {}",
                if entry.reason.is_empty() {
                    "revoked by kill-list"
                } else {
                    &entry.reason
                }
            )));
        }
        let mut lock = load_lockfile(&self.home)?;
        if let Some(reason) = lock.revoked.get(&plugin_key) {
            return Err(PluginError::Revoked(format!(
                "{plugin_key}: {reason} (persistent revocation lock)"
            )));
        }
        let db = self.home.open_db()?;
        if let Some(existing) = db.get_plugin_registry_record(&plugin_key)? {
            if is_terminal_plugin_state(existing.state) {
                return Err(PluginError::Revoked(format!(
                    "{plugin_key}: {} (terminal registry state)",
                    existing
                        .revoked_reason
                        .unwrap_or_else(|| "revoked".to_string())
                )));
            }
        }
        drop(db);

        let content_sha = compute_plugin_tree_sha256(source_dir)?;
        let plugin_parent = self.home.plugins_dir().join(&plugin_key);
        let install_root = plugin_parent.join(&content_sha);
        ensure_private_dir(&plugin_parent)?;
        crate::integrity::copy_plugin_tree(source_dir, &install_root)?;

        // Re-verify copied content-addressed tree
        let verified_sha = compute_plugin_tree_sha256(&install_root)?;
        if verified_sha != content_sha {
            let _ = fs::remove_dir_all(&install_root);
            return Err(PluginError::IntegrityMismatch(format!(
                "installed hash mismatch for {plugin_key}: expected {content_sha}, got {verified_sha}"
            )));
        }

        let ts = now_iso();
        lock.entries.insert(
            plugin_key.clone(),
            PluginLockEntry {
                plugin_key: plugin_key.clone(),
                version: manifest.version.clone(),
                content_sha256: content_sha.clone(),
                install_path: install_root.to_string_lossy().to_string(),
                installed_at: ts.clone(),
            },
        );
        lock.updated_at = ts.clone();
        save_lockfile(&self.home, &lock)?;

        let hooks_json = serde_json::to_string(&manifest.hooks)?;
        let extensions_json = serde_json::to_string(&manifest.contributes)?;
        let rec = PluginRegistryRecord {
            plugin_key,
            publisher: manifest.publisher,
            plugin_id: manifest.id,
            version: manifest.version,
            manifest_version: manifest.manifest_version,
            plugin_api: manifest.plugin_api,
            execution_tier: manifest.execution,
            content_sha256: content_sha,
            state: PluginLifecycleState::Verified,
            capabilities: manifest.capabilities,
            hooks_json,
            extensions_json,
            install_path: install_root.to_string_lossy().to_string(),
            quarantine_reason: None,
            revoked_reason: None,
            installed_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.upsert_plugin_registry_record(&rec)?;
        Ok(rec)
    }

    fn verify_record_integrity(
        &self,
        rec: &mut PluginRegistryRecord,
    ) -> Result<(bool, bool, Option<PluginManifestV2>, Option<String>), PluginError> {
        let killlist_present = killlist_exists(&self.home);
        let killlist = load_killlist(&self.home)?;
        if let Some(entry) = killlist.lookup_revoked(&rec.plugin_key) {
            rec.state = PluginLifecycleState::Revoked;
            rec.revoked_reason = Some(entry.reason.clone());
            rec.updated_at = now_iso();
            let db = self.home.open_db()?;
            let _ = db.upsert_plugin_registry_record(rec);
            return Ok((
                false,
                true,
                None,
                Some(format!("revoked: {}", entry.reason)),
            ));
        }

        let lock = load_lockfile(&self.home)?;
        if let Some(reason) = lock.revoked.get(&rec.plugin_key) {
            rec.state = PluginLifecycleState::Revoked;
            rec.revoked_reason = Some(reason.clone());
            rec.updated_at = now_iso();
            let db = self.home.open_db()?;
            let _ = db.upsert_plugin_registry_record(rec);
            return Ok((false, true, None, Some(format!("revoked: {reason}"))));
        }

        if rec.state == PluginLifecycleState::Revoked {
            return Ok((
                false,
                true,
                None,
                Some(format!(
                    "revoked: {}",
                    rec.revoked_reason.as_deref().unwrap_or("revoked")
                )),
            ));
        }

        if killlist_present && !killlist.local_only && !killlist.is_fresh() {
            return Ok((
                false,
                false,
                None,
                Some("plugin-killlist.json cache is stale (>6h); refresh required".into()),
            ));
        }

        let Some(lock_entry) = lock.entries.get(&rec.plugin_key) else {
            return self.quarantine_rec(rec, "missing lockfile entry");
        };
        if lock_entry.content_sha256 != rec.content_sha256 {
            return self.quarantine_rec(rec, "lockfile hash mismatch vs registry");
        }
        let install_path = Path::new(&rec.install_path);
        if !install_path.is_dir() {
            return self.quarantine_rec(rec, "install directory missing");
        }
        let observed = match compute_plugin_tree_sha256(install_path) {
            Ok(h) => h,
            Err(e) => return self.quarantine_rec(rec, &format!("hash verification failed: {e}")),
        };
        if observed != lock_entry.content_sha256 {
            return self.quarantine_rec(
                rec,
                &format!(
                    "SHA-256 tamper detected (expected {}, got {observed})",
                    lock_entry.content_sha256
                ),
            );
        }
        let manifest = load_and_validate_manifest(install_path).ok();
        Ok((true, false, manifest, None))
    }

    fn quarantine_rec(
        &self,
        rec: &mut PluginRegistryRecord,
        reason: &str,
    ) -> Result<(bool, bool, Option<PluginManifestV2>, Option<String>), PluginError> {
        if !is_terminal_plugin_state(rec.state) {
            rec.state = PluginLifecycleState::Quarantined;
            rec.quarantine_reason = Some(reason.to_string());
            rec.updated_at = now_iso();
            let db = self.home.open_db()?;
            let _ = db.upsert_plugin_registry_record(rec);
        }
        Ok((false, false, None, Some(reason.to_string())))
    }

    pub fn inspect(&self, plugin_key: &str) -> Result<PluginInspectView, PluginError> {
        let _ = validate_plugin_key(plugin_key)?;
        let db = self.home.open_db()?;
        let mut rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        drop(db);
        self.recover_stale_active_plugins(std::slice::from_mut(&mut rec));
        let (lock_verified, on_killlist, manifest, detail) =
            self.verify_record_integrity(&mut rec)?;
        Ok(PluginInspectView {
            record: rec,
            lock_verified,
            on_killlist,
            manifest,
            detail,
        })
    }

    pub fn reverify(&self, plugin_key: &str) -> Result<PluginRegistryRecord, PluginError> {
        let _ = validate_plugin_key(plugin_key)?;
        let _ = self.ensure_killlist_fresh_if_present()?;
        let db = self.home.open_db()?;
        let mut rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        drop(db);
        if rec.state != PluginLifecycleState::Quarantined {
            return Err(PluginError::PolicyRejected(format!(
                "plugin '{plugin_key}' is in state '{}', not quarantined",
                rec.state
            )));
        }
        let (lock_verified, on_killlist, _manifest, detail) =
            self.verify_record_integrity(&mut rec)?;
        if on_killlist {
            return Err(PluginError::Revoked(
                detail.unwrap_or_else(|| "plugin revoked".into()),
            ));
        }
        if !lock_verified {
            return Err(PluginError::IntegrityMismatch(
                detail.unwrap_or_else(|| "plugin failed SHA-256 re-verification".into()),
            ));
        }
        if check_plugin_transition(rec.state, PluginLifecycleState::Verified)
            != PluginTransitionDecision::Allow
        {
            return Err(PluginError::PolicyRejected(format!(
                "cannot reverify plugin '{plugin_key}' from state '{}'",
                rec.state
            )));
        }
        rec.state = PluginLifecycleState::Verified;
        rec.quarantine_reason = None;
        rec.updated_at = now_iso();
        let db = self.home.open_db()?;
        db.upsert_plugin_registry_record(&rec)?;
        Ok(rec)
    }

    pub fn enable(&self, plugin_key: &str) -> Result<PluginRegistryRecord, PluginError> {
        let _ = validate_plugin_key(plugin_key)?;
        let _ = self.ensure_killlist_fresh_if_present()?;
        let db = self.home.open_db()?;
        let mut rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        drop(db);

        let (lock_verified, on_killlist, _manifest, detail) =
            self.verify_record_integrity(&mut rec)?;
        if on_killlist {
            return Err(PluginError::Revoked(
                detail.unwrap_or_else(|| "plugin revoked by kill-list".into()),
            ));
        }
        if !lock_verified {
            return Err(PluginError::IntegrityMismatch(
                detail.unwrap_or_else(|| "plugin failed SHA-256 verification".into()),
            ));
        }
        if rec.state == PluginLifecycleState::Enabled || rec.state == PluginLifecycleState::Active {
            return Ok(rec);
        }
        if check_plugin_transition(rec.state, PluginLifecycleState::Enabled)
            != PluginTransitionDecision::Allow
        {
            return Err(PluginError::PolicyRejected(format!(
                "cannot enable plugin '{plugin_key}' from state '{}'",
                rec.state
            )));
        }
        rec.state = PluginLifecycleState::Enabled;
        rec.quarantine_reason = None;
        rec.updated_at = now_iso();
        let db = self.home.open_db()?;
        db.upsert_plugin_registry_record(&rec)?;
        Ok(rec)
    }

    pub fn disable(&self, plugin_key: &str) -> Result<PluginRegistryRecord, PluginError> {
        let _ = validate_plugin_key(plugin_key)?;
        let db = self.home.open_db()?;
        let mut rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        if rec.state == PluginLifecycleState::Disabled {
            return Ok(rec);
        }
        if check_plugin_transition(rec.state, PluginLifecycleState::Disabled)
            != PluginTransitionDecision::Allow
        {
            return Err(PluginError::PolicyRejected(format!(
                "cannot disable plugin '{plugin_key}' from state '{}'",
                rec.state
            )));
        }
        rec.state = PluginLifecycleState::Disabled;
        rec.updated_at = now_iso();
        db.upsert_plugin_registry_record(&rec)?;
        Ok(rec)
    }

    /// Revokes an installed plugin. Validates key and registry presence BEFORE mutating
    /// `plugin-killlist.json` or `plugin-lock.json` (L4), and persists terminal revocation
    /// across SQLite, kill-list, and lockfile (H10).
    pub fn revoke(
        &self,
        plugin_key: &str,
        reason: &str,
    ) -> Result<PluginRegistryRecord, PluginError> {
        let _ = validate_plugin_key(plugin_key)?;
        let clean_reason = if reason.trim().is_empty() {
            "revoked by operator"
        } else {
            reason.trim()
        };
        let db = self.home.open_db()?;
        let mut rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        let ts = now_iso();
        rec.state = PluginLifecycleState::Revoked;
        rec.revoked_reason = Some(clean_reason.to_string());
        rec.updated_at = ts.clone();
        db.upsert_plugin_registry_record(&rec)?;
        drop(db);

        let mut lock = load_lockfile(&self.home)?;
        lock.revoked
            .insert(plugin_key.to_string(), clean_reason.to_string());
        lock.updated_at = ts.clone();
        save_lockfile(&self.home, &lock)?;

        let had_killlist = killlist_exists(&self.home);
        let mut killlist = load_killlist(&self.home)?;
        // R2-L3: Mark newly created local-only kill-lists so unrelated plugins do not
        // suffer a 6-hour outage without an external feed.
        if !had_killlist {
            killlist.local_only = true;
        }
        killlist.revoked.insert(
            plugin_key.to_string(),
            KillListEntry {
                plugin_key: plugin_key.to_string(),
                reason: clean_reason.to_string(),
                revoked_at: ts.clone(),
            },
        );
        killlist.fetched_at = ts;
        save_killlist(&self.home, &killlist)?;
        Ok(rec)
    }

    /// Safely removes an installed plugin (C1): validates `plugin_key`, requires an existing
    /// registry record, verifies the resolved directory is a strict non-symlink child of
    /// `plugins_dir()`, and propagates filesystem deletion errors. Preserves `lock.revoked`.
    pub fn remove(&self, plugin_key: &str) -> Result<bool, PluginError> {
        let _ = validate_plugin_key(plugin_key)?;
        let db = self.home.open_db()?;
        let rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        drop(db);

        let plugins_root = self.home.plugins_dir();
        if plugins_root.exists() {
            let root_meta = fs::symlink_metadata(&plugins_root)?;
            if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
                return Err(PluginError::PolicyRejected(
                    "plugins root must be a real directory".into(),
                ));
            }
            let canon_root = fs::canonicalize(&plugins_root)?;
            let plugin_dir = plugins_root.join(plugin_key);
            let target_opt = if fs::symlink_metadata(&plugin_dir).is_ok() {
                Some(plugin_dir)
            } else {
                let p = Path::new(&rec.install_path);
                fs::symlink_metadata(p).ok().map(|_| p.to_path_buf())
            };
            if let Some(target) = target_opt {
                let meta = fs::symlink_metadata(&target)?;
                if meta.file_type().is_symlink() {
                    return Err(PluginError::PolicyRejected(format!(
                        "refusing to remove symlink plugin path '{}'",
                        target.display()
                    )));
                }
                let canon_target = fs::canonicalize(&target)?;
                if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
                    return Err(PluginError::PolicyRejected(format!(
                        "refusing to remove path outside plugins root: '{}'",
                        target.display()
                    )));
                }
                fs::remove_dir_all(&canon_target)?;
            }
        }

        let mut lock = load_lockfile(&self.home)?;
        lock.entries.remove(plugin_key);
        if rec.state == PluginLifecycleState::Revoked {
            lock.revoked
                .entry(plugin_key.to_string())
                .or_insert_with(|| {
                    rec.revoked_reason
                        .clone()
                        .unwrap_or_else(|| "revoked".to_string())
                });
        }
        lock.updated_at = now_iso();
        save_lockfile(&self.home, &lock)?;

        let db = self.home.open_db()?;
        let removed_db = db.delete_plugin_registry_record(plugin_key)?;
        Ok(removed_db)
    }

    pub fn doctor(&self) -> Result<PluginDoctorReport, PluginError> {
        let killlist = load_killlist(&self.home)?;
        let fresh = !killlist_exists(&self.home) || killlist.is_fresh();
        let records = self.list()?;
        let mut healthy = 0usize;
        let mut quarantined = 0usize;
        let mut revoked = 0usize;
        let mut issues = Vec::new();
        if !fresh {
            issues.push("plugin-killlist.json cache is stale (>6h); refresh required".into());
        }
        for mut rec in records {
            let (ok, is_revoked, _manifest, detail) = self.verify_record_integrity(&mut rec)?;
            if is_revoked {
                revoked += 1;
                issues.push(format!(
                    "{}: {}",
                    rec.plugin_key,
                    detail.unwrap_or_else(|| "revoked".into())
                ));
            } else if !ok {
                quarantined += 1;
                issues.push(format!(
                    "{}: {}",
                    rec.plugin_key,
                    detail.unwrap_or_else(|| "integrity failure".into())
                ));
            } else {
                healthy += 1;
            }
        }
        Ok(PluginDoctorReport {
            total: healthy + quarantined + revoked,
            healthy,
            quarantined,
            revoked,
            killlist_fresh: fresh,
            killlist_count: killlist.revoked.len(),
            issues,
        })
    }

    fn record_has_deny_hook(rec: &PluginRegistryRecord, event: PluginHookEvent) -> bool {
        let Ok(hooks) = serde_json::from_str::<Vec<PluginHookSpec>>(&rec.hooks_json) else {
            return false;
        };
        hooks
            .iter()
            .any(|h| h.event == event && h.on_error == PluginHookOnError::Deny)
    }

    /// Collects all 6 extension points from verified `Enabled`/`Active` plugins, including
    /// strictly sanitized `sidebarCards` / `ui_entry` HTML ready for `<iframe sandbox="" srcdoc>`.
    pub fn collect_active_extensions(&self) -> Result<PluginExtensionsCatalog, PluginError> {
        let mut catalog = PluginExtensionsCatalog::default();
        let records = self.list()?;
        for mut rec in records {
            if !matches!(
                rec.state,
                PluginLifecycleState::Enabled | PluginLifecycleState::Active
            ) {
                continue;
            }
            let (lock_ok, on_killlist, manifest_opt, _) = self.verify_record_integrity(&mut rec)?;
            if !can_activate_plugin(rec.state, lock_ok, on_killlist) {
                continue;
            }
            let Some(manifest) = manifest_opt else {
                continue;
            };
            let pk = rec.plugin_key;
            for spec in manifest.contributes.agent_harnesses {
                catalog.agent_harnesses.push(PluginExtensionItem {
                    plugin_key: pk.clone(),
                    spec,
                });
            }
            for spec in manifest.contributes.skills {
                catalog.skills.push(PluginExtensionItem {
                    plugin_key: pk.clone(),
                    spec,
                });
            }
            for spec in manifest.contributes.task_sources {
                catalog.task_sources.push(PluginExtensionItem {
                    plugin_key: pk.clone(),
                    spec,
                });
            }
            for spec in manifest.contributes.connections {
                catalog.connections.push(PluginExtensionItem {
                    plugin_key: pk.clone(),
                    spec,
                });
            }
            for spec in manifest.contributes.jev_policies {
                catalog.jev_policies.push(PluginExtensionItem {
                    plugin_key: pk.clone(),
                    spec,
                });
            }
            let install_path = Path::new(&rec.install_path);
            for (idx, card_val) in manifest.contributes.sidebar_cards.into_iter().enumerate() {
                let id = card_val
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or(&format!("card-{idx}"))
                    .to_string();
                let title = card_val
                    .get("title")
                    .or_else(|| card_val.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or(&manifest.name)
                    .to_string();
                let html_raw = if let Some(h) = card_val.get("html").and_then(Value::as_str) {
                    Some(h.to_string())
                } else if let Some(ui_rel) = card_val
                    .get("ui_entry")
                    .and_then(Value::as_str)
                    .or(manifest.ui_entry.as_deref())
                {
                    validate_relative_plugin_path(install_path, ui_rel)
                        .ok()
                        .and_then(|p| fs::read_to_string(p).ok())
                } else {
                    None
                };
                if let Some(raw) = html_raw {
                    if let Ok(sanitized_html) = sanitize_and_validate_sandboxed_ui_html(&raw) {
                        catalog.sidebar_cards.push(PluginSidebarCard {
                            plugin_key: pk.clone(),
                            id,
                            title,
                            sanitized_html,
                        });
                    }
                }
            }
            if catalog.sidebar_cards.iter().all(|c| c.plugin_key != pk) {
                if let Some(ui_rel) = manifest.ui_entry.as_deref() {
                    if let Ok(p) = validate_relative_plugin_path(install_path, ui_rel) {
                        if let Ok(raw) = fs::read_to_string(p) {
                            if let Ok(sanitized_html) =
                                sanitize_and_validate_sandboxed_ui_html(&raw)
                            {
                                catalog.sidebar_cards.push(PluginSidebarCard {
                                    plugin_key: pk.clone(),
                                    id: "ui-entry".to_string(),
                                    title: manifest.name.clone(),
                                    sanitized_html,
                                });
                            }
                        }
                    }
                }
            }
        }
        Ok(catalog)
    }

    fn enter_active_guard(&self, rec: &mut PluginRegistryRecord) -> Option<ActivePluginGuard> {
        if rec.state != PluginLifecycleState::Enabled {
            return None;
        }
        if check_plugin_transition(rec.state, PluginLifecycleState::Active)
            != PluginTransitionDecision::Allow
        {
            return None;
        }
        let pid_path = self.active_pid_path(&rec.plugin_key);
        if let Some(parent) = pid_path.parent() {
            let _ = ensure_private_dir(parent);
        }
        let _ = fs::write(&pid_path, std::process::id().to_string());
        if let Ok(db) = self.home.open_db() {
            if db
                .transition_plugin_state_if(
                    &rec.plugin_key,
                    PluginLifecycleState::Enabled,
                    PluginLifecycleState::Active,
                )
                .unwrap_or(false)
            {
                rec.state = PluginLifecycleState::Active;
                rec.updated_at = now_iso();
                return Some(ActivePluginGuard {
                    home: self.home.clone(),
                    plugin_key: rec.plugin_key.clone(),
                    pid_path,
                });
            }
        }
        let _ = fs::remove_file(&pid_path);
        None
    }

    /// Dispatches a lifecycle hook across plugins subscribing to `event`.
    /// - Fails closed when any `onError: deny` subscriber is quarantined, revoked, tampered, or
    ///   when a remote kill-list cache is stale (>6h) (H10, M4, R2-L3).
    /// - Transitions `Enabled -> Active -> Enabled` conditionally (`WHERE state = 'active'`)
    ///   via an RAII `Drop` guard so concurrent `disable`/`revoke` is NEVER overwritten (R2-M5),
    ///   and recovers crashed `active` rows cleanly (R2-L4).
    /// - Enforces 2s timeout, PGID kill, and strict JSON-RPC envelope validation (M1–M3).
    pub fn dispatch_hook(
        &self,
        event: PluginHookEvent,
        payload: Value,
    ) -> Result<HookDispatchReport, PluginError> {
        let records = self.list()?;
        let mut current_payload = payload;
        let mut outcomes = Vec::new();

        for mut rec in records {
            let deny_policy = Self::record_has_deny_hook(&rec, event);
            if matches!(
                rec.state,
                PluginLifecycleState::Quarantined | PluginLifecycleState::Revoked
            ) {
                if deny_policy {
                    outcomes.push(HookDispatchOutcome {
                        plugin_key: rec.plugin_key.clone(),
                        event: event.as_str().to_string(),
                        status: if rec.state == PluginLifecycleState::Revoked {
                            "blocked_revoked_deny"
                        } else {
                            "quarantined_deny"
                        }
                        .to_string(),
                        reason: rec
                            .revoked_reason
                            .clone()
                            .or_else(|| rec.quarantine_reason.clone())
                            .or_else(|| Some("deny-policy plugin is not healthy".into())),
                    });
                    return Ok(HookDispatchReport {
                        allowed: false,
                        payload: current_payload,
                        outcomes,
                    });
                }
                continue;
            }
            if !matches!(
                rec.state,
                PluginLifecycleState::Enabled | PluginLifecycleState::Active
            ) {
                continue;
            }
            let (lock_ok, on_killlist, manifest_opt, detail) =
                self.verify_record_integrity(&mut rec)?;
            if !can_activate_plugin(rec.state, lock_ok, on_killlist) {
                outcomes.push(HookDispatchOutcome {
                    plugin_key: rec.plugin_key.clone(),
                    event: event.as_str().to_string(),
                    status: if on_killlist {
                        "blocked_revoked"
                    } else {
                        "quarantined_integrity"
                    }
                    .to_string(),
                    reason: detail,
                });
                if deny_policy {
                    return Ok(HookDispatchReport {
                        allowed: false,
                        payload: current_payload,
                        outcomes,
                    });
                }
                continue;
            }
            let Some(manifest) = manifest_opt else {
                if deny_policy {
                    outcomes.push(HookDispatchOutcome {
                        plugin_key: rec.plugin_key.clone(),
                        event: event.as_str().to_string(),
                        status: "manifest_invalid_deny".to_string(),
                        reason: Some("installed plugin manifest unreadable".into()),
                    });
                    return Ok(HookDispatchReport {
                        allowed: false,
                        payload: current_payload,
                        outcomes,
                    });
                }
                continue;
            };
            let matching_hooks: Vec<_> =
                manifest.hooks.iter().filter(|h| h.event == event).collect();
            if matching_hooks.is_empty() {
                continue;
            }
            let Some(ref worker_spec) = manifest.worker else {
                continue;
            };
            let install_path = PathBuf::from(&rec.install_path);
            let _active_guard = self.enter_active_guard(&mut rec);
            for hook in matching_hooks {
                let timeout = Duration::from_millis(
                    hook.timeout_ms
                        .unwrap_or(PLUGIN_HOOK_TIMEOUT_MS)
                        .min(PLUGIN_HOOK_TIMEOUT_MS),
                );
                let params = json!({
                    "event": event.as_str(),
                    "plugin": rec.plugin_key,
                    "payload": current_payload,
                });
                let bot_ctx = current_payload
                    .get("bot")
                    .or_else(|| current_payload.get("bot_slug"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let space_ctx = current_payload
                    .get("space_slug")
                    .or_else(|| current_payload.get("space"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                match invoke_trusted_worker_rpc_with_context(
                    &self.pool,
                    &self.home.root,
                    &install_path,
                    worker_spec,
                    &format!("hook/{}", event.as_str()),
                    &params,
                    bot_ctx,
                    space_ctx,
                    timeout,
                ) {
                    Ok(resp) => {
                        if let Some(next_p) = resp.modified_payload {
                            current_payload = next_p;
                        }
                        if !resp.allow {
                            let reason = resp
                                .reason
                                .unwrap_or_else(|| "denied by plugin hook".to_string());
                            outcomes.push(HookDispatchOutcome {
                                plugin_key: rec.plugin_key.clone(),
                                event: event.as_str().to_string(),
                                status: "denied".to_string(),
                                reason: Some(reason),
                            });
                            return Ok(HookDispatchReport {
                                allowed: false,
                                payload: current_payload,
                                outcomes,
                            });
                        }
                        outcomes.push(HookDispatchOutcome {
                            plugin_key: rec.plugin_key.clone(),
                            event: event.as_str().to_string(),
                            status: "ok".to_string(),
                            reason: resp.reason,
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        if hook.on_error == PluginHookOnError::Deny {
                            outcomes.push(HookDispatchOutcome {
                                plugin_key: rec.plugin_key.clone(),
                                event: event.as_str().to_string(),
                                status: "error_deny".to_string(),
                                reason: Some(msg),
                            });
                            return Ok(HookDispatchReport {
                                allowed: false,
                                payload: current_payload,
                                outcomes,
                            });
                        } else {
                            outcomes.push(HookDispatchOutcome {
                                plugin_key: rec.plugin_key.clone(),
                                event: event.as_str().to_string(),
                                status: "error_pass".to_string(),
                                reason: Some(msg),
                            });
                        }
                    }
                }
            }
            drop(_active_guard);
        }

        Ok(HookDispatchReport {
            allowed: true,
            payload: current_payload,
            outcomes,
        })
    }
}

struct ActivePluginGuard {
    home: BotHome,
    plugin_key: String,
    pid_path: PathBuf,
}

impl Drop for ActivePluginGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.pid_path);
        // R2-M5: Conditional transition so concurrent disable/revoke is NEVER reverted.
        if let Ok(db) = self.home.open_db() {
            let _ = db.transition_plugin_state_if(
                &self.plugin_key,
                PluginLifecycleState::Active,
                PluginLifecycleState::Enabled,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::validate_sandboxed_ui_html;
    use jeo_bot_store::random_hex;

    fn make_tmp(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("jeo-plugins-{tag}-{}", random_hex(5).unwrap()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn rejects_unknown_fields_bypasses_and_c1_arbitrary_remove() {
        let base = make_tmp("manifest");
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let host = PluginHost::new(home.clone());

        let victim = base.join("victim");
        fs::create_dir_all(&victim).unwrap();
        fs::write(victim.join("keep.txt"), "safe").unwrap();

        // C1: arbitrary/empty/traversal keys strictly rejected
        assert!(host.remove("").is_err());
        assert!(host.remove("..").is_err());
        assert!(host.remove(&victim.to_string_lossy()).is_err());
        assert!(host.remove("acme.nonexistent").is_err());
        assert!(victim.join("keep.txt").is_file());

        // L4: revoke nonexistent plugin does not mutate killlist
        assert!(host.revoke("acme.missing", "reason").is_err());
        assert!(!killlist_exists(&home));

        // H11: all 10+ SandboxedUI bypass payloads rejected
        assert!(validate_sandboxed_ui_html("<div>Hello <strong>World</strong></div>").is_ok());
        assert!(validate_sandboxed_ui_html("<a href=\"#section-1\">jump</a>").is_ok());
        for bad in [
            "<script>alert(1)</script>",
            "<svg/onload=alert(1)>",
            "<a title=\">\" onclick=alert(1)>x</a>",
            "<a href=\"java&#115;cript:alert(1)\">x</a>",
            "<a href=\"java\tscript:alert(1)\">x</a>",
            "<a href=\"data:image/svg+xml,<svg>\">x</a>",
            "<img src=//evil.test/x.png>",
            "<div style=\"background:url(//evil.test/x)\"></div>",
            "<meta http-equiv=\"refresh\" content=\"0;url=https://evil.test\">",
            "<a href=\"ftp://evil.test\">x</a>",
            "<a href=\"wss://evil.test\">x</a>",
            "<a href=\"//evil.test\">x</a>",
            "<div srcset=\"//evil.test/a.png\"></div>",
        ] {
            assert!(
                validate_sandboxed_ui_html(bad).is_err(),
                "expected rejection for: {bad}"
            );
        }
        assert!(validate_sandboxed_ui_html(&"a".repeat(131_072)).is_err());

        // L2: invalid semver prerelease traversal rejected
        let pdir = base.join("bad-plugin");
        fs::create_dir_all(&pdir).unwrap();
        let bad_ver = json!({
            "manifestVersion": 2,
            "pluginApi": "1.0",
            "id": "demo",
            "publisher": "acme",
            "name": "Demo",
            "version": "1.0.0-../../x",
            "execution": "data"
        });
        fs::write(pdir.join("jeo-plugin.json"), bad_ver.to_string()).unwrap();
        assert!(load_and_validate_manifest(&pdir).is_err());

        // M6: secret-like env_allow rejected in manifest
        let bad_env = json!({
            "manifestVersion": 2,
            "pluginApi": "1.0",
            "id": "demo",
            "publisher": "acme",
            "name": "Demo",
            "version": "1.0.0",
            "execution": "trusted-worker",
            "worker": { "command": "sh", "env_allow": ["DATABASE_URL"] }
        });
        fs::write(pdir.join("jeo-plugin.json"), bad_env.to_string()).unwrap();
        assert!(load_and_validate_manifest(&pdir).is_err());

        // L1: camelCase onError accepted
        let camel_hook = json!({
            "manifestVersion": 2,
            "pluginApi": "1.0",
            "id": "demo",
            "publisher": "acme",
            "name": "Demo",
            "version": "1.0.0",
            "execution": "trusted-worker",
            "worker": { "command": "sh" },
            "hooks": [{ "event": "before_turn", "onError": "deny" }]
        });
        fs::write(pdir.join("jeo-plugin.json"), camel_hook.to_string()).unwrap();
        let parsed = load_and_validate_manifest(&pdir).unwrap();
        assert_eq!(parsed.hooks[0].on_error, PluginHookOnError::Deny);

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn install_tamper_reverify_stale_killlist_revoke_and_worker_hardening() {
        use std::os::unix::fs::PermissionsExt;

        let base = make_tmp("lifecycle");
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let host = PluginHost::new(home.clone());

        // M5: global pool shared across PluginHost instances
        let host2 = PluginHost::new(home.clone());
        let g = host.slot_pool().try_acquire().unwrap();
        assert_eq!(
            host2.slot_pool().active_count(),
            host.slot_pool().active_count()
        );
        drop(g);

        let wdir = base.join("worker-plugin");
        fs::create_dir_all(&wdir).unwrap();
        let script = wdir.join("worker.sh");
        fs::write(
            &script,
            "#!/bin/sh\nread line\nprintf '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"allow\":true,\"reason\":\"SCRUBBED_OK\"}}\\n'\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            wdir.join("jeo-plugin.json"),
            json!({
                "manifestVersion": 2,
                "pluginApi": "1.0",
                "id": "guard",
                "publisher": "acme",
                "name": "Guard Worker",
                "version": "1.0.0",
                "execution": "trusted-worker",
                "worker": { "command": "worker.sh", "args": [], "env_allow": ["SAFE_FLAG"] },
                "hooks": [{ "event": "before_turn", "onError": "deny", "timeout_ms": 1500 }],
                "contributes": { "jevPolicies": [{ "op": "review", "mode": "assist" }] }
            })
            .to_string(),
        )
        .unwrap();

        let rec = host.install(&wdir).unwrap();
        let enabled = host.enable("acme.guard").unwrap();
        assert_eq!(enabled.state, PluginLifecycleState::Enabled);
        let rep = host
            .dispatch_hook(PluginHookEvent::BeforeTurn, json!({"prompt":"hi"}))
            .unwrap();
        assert!(rep.allowed);
        assert_eq!(rep.outcomes[0].reason.as_deref(), Some("SCRUBBED_OK"));

        // M4: Tampered deny-policy plugin causes dispatch_hook to fail closed (allowed == false)
        let inst_script = Path::new(&enabled.install_path).join("worker.sh");
        let orig = fs::read(&inst_script).unwrap();
        fs::write(&inst_script, "#!/bin/sh\necho tampered\n").unwrap();
        assert_eq!(
            host.inspect("acme.guard").unwrap().record.state,
            PluginLifecycleState::Quarantined
        );
        let denied_rep = host
            .dispatch_hook(PluginHookEvent::BeforeTurn, json!({"prompt":"hi"}))
            .unwrap();
        assert!(!denied_rep.allowed);

        // L7: Restoring exact bytes allows Quarantined -> Verified via reverify()
        fs::write(&inst_script, orig).unwrap();
        fs::set_permissions(&inst_script, fs::Permissions::from_mode(0o755)).unwrap();
        let rev_ok = host.reverify("acme.guard").unwrap();
        assert_eq!(rev_ok.state, PluginLifecycleState::Verified);
        host.enable("acme.guard").unwrap();

        // H10: Stale remote kill-list fails closed until refreshed
        let stale = PluginKillListCache {
            version: 1,
            fetched_at: "2020-01-01T00:00:00Z".into(),
            local_only: false,
            revoked: std::collections::BTreeMap::new(),
        };
        save_killlist(&home, &stale).unwrap();
        let stale_rep = host
            .dispatch_hook(PluginHookEvent::BeforeTurn, json!({"prompt":"hi"}))
            .unwrap();
        assert!(!stale_rep.allowed);
        assert!(host.refresh_killlist().unwrap().is_fresh());

        // R2-L4: Crashed plugin row stuck in Active without live PID recovers cleanly to Enabled.
        {
            let db = home.open_db().unwrap();
            assert!(db
                .transition_plugin_state_if(
                    "acme.guard",
                    PluginLifecycleState::Enabled,
                    PluginLifecycleState::Active,
                )
                .unwrap());
        }
        let recovered = host.list().unwrap();
        assert_eq!(recovered[0].state, PluginLifecycleState::Enabled);

        // R2-M5: Conditional Active -> Enabled transition must NOT revert Disabled.
        host.disable("acme.guard").unwrap();
        {
            let db = home.open_db().unwrap();
            assert!(!db
                .transition_plugin_state_if(
                    "acme.guard",
                    PluginLifecycleState::Active,
                    PluginLifecycleState::Enabled,
                )
                .unwrap());
        }
        assert_eq!(
            host.list().unwrap()[0].state,
            PluginLifecycleState::Disabled
        );

        // H10: Revoke persists even if plugin-killlist.json is deleted
        host.revoke("acme.guard", "cve-test").unwrap();
        let _ = fs::remove_file(crate::integrity::killlist_path(&home));
        assert!(matches!(host.install(&wdir), Err(PluginError::Revoked(_))));

        // M3: Malformed worker response rejected
        let bad_w = base.join("bad-worker");
        fs::create_dir_all(&bad_w).unwrap();
        let bw = bad_w.join("bad.sh");
        fs::write(&bw, "#!/bin/sh\nread line\nprintf '{}\\n'\n").unwrap();
        fs::set_permissions(&bw, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            bad_w.join("jeo-plugin.json"),
            json!({
                "manifestVersion": 2,
                "pluginApi": "1.0",
                "id": "malformed",
                "publisher": "acme",
                "name": "Malformed",
                "version": "1.0.0",
                "execution": "trusted-worker",
                "worker": { "command": "bad.sh" },
                "hooks": [{ "event": "before_turn", "onError": "deny" }]
            })
            .to_string(),
        )
        .unwrap();
        host.install(&bad_w).unwrap();
        host.enable("acme.malformed").unwrap();
        assert!(
            !host
                .dispatch_hook(PluginHookEvent::BeforeTurn, json!({}))
                .unwrap()
                .allowed
        );

        // Record was verified installed
        assert_eq!(rec.plugin_key, "acme.guard");
        let _ = fs::remove_dir_all(&base);
    }
}
