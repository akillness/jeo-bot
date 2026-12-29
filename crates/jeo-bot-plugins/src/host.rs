//! PluginHost lifecycle manager: list, install, inspect, enable, disable, revoke, remove,
//! doctor, and 8-hook dispatch with per-hook 2s timeout + `onError: pass | deny`.

use crate::integrity::{
    compute_plugin_tree_sha256, copy_plugin_tree, load_killlist, load_lockfile, save_killlist,
    save_lockfile, KillListEntry, PluginLockEntry,
};
use crate::manifest::{load_and_validate_manifest, PluginManifestV2};
use crate::worker::{invoke_trusted_worker_rpc, WorkerSlotPool};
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
use std::path::Path;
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

#[derive(Clone)]
pub struct PluginHost {
    pub home: BotHome,
    pool: WorkerSlotPool,
}

impl PluginHost {
    pub fn new(home: BotHome) -> Self {
        Self {
            home,
            pool: WorkerSlotPool::new(),
        }
    }

    pub fn slot_pool(&self) -> &WorkerSlotPool {
        &self.pool
    }

    pub fn list(&self) -> Result<Vec<PluginRegistryRecord>, PluginError> {
        let db = self.home.open_db()?;
        Ok(db.list_plugin_registry_records()?)
    }

    pub fn install(&self, source_dir: &Path) -> Result<PluginRegistryRecord, PluginError> {
        let manifest = load_and_validate_manifest(source_dir)?;
        let plugin_key = manifest.plugin_key();

        let killlist = load_killlist(&self.home)?;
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

        let content_sha = compute_plugin_tree_sha256(source_dir)?;
        let install_root = self.home.plugins_dir().join(&plugin_key).join(&content_sha);
        ensure_private_dir(&self.home.plugins_dir().join(&plugin_key))?;
        copy_plugin_tree(source_dir, &install_root)?;

        // Re-verify copied content-addressed tree
        let verified_sha = compute_plugin_tree_sha256(&install_root)?;
        if verified_sha != content_sha {
            let _ = fs::remove_dir_all(&install_root);
            return Err(PluginError::IntegrityMismatch(format!(
                "installed hash mismatch for {plugin_key}: expected {content_sha}, got {verified_sha}"
            )));
        }

        let ts = now_iso();
        let mut lock = load_lockfile(&self.home)?;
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
        let db = self.home.open_db()?;
        let mut rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        drop(db);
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

    pub fn enable(&self, plugin_key: &str) -> Result<PluginRegistryRecord, PluginError> {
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

    pub fn revoke(
        &self,
        plugin_key: &str,
        reason: &str,
    ) -> Result<PluginRegistryRecord, PluginError> {
        let clean_reason = if reason.trim().is_empty() {
            "revoked by operator"
        } else {
            reason.trim()
        };
        let ts = now_iso();
        let mut killlist = load_killlist(&self.home)?;
        killlist.revoked.insert(
            plugin_key.to_string(),
            KillListEntry {
                plugin_key: plugin_key.to_string(),
                reason: clean_reason.to_string(),
                revoked_at: ts.clone(),
            },
        );
        killlist.fetched_at = ts.clone();
        save_killlist(&self.home, &killlist)?;

        let db = self.home.open_db()?;
        let mut rec = db
            .get_plugin_registry_record(plugin_key)?
            .ok_or_else(|| PluginError::NotFound(plugin_key.to_string()))?;
        rec.state = PluginLifecycleState::Revoked;
        rec.revoked_reason = Some(clean_reason.to_string());
        rec.updated_at = ts;
        db.upsert_plugin_registry_record(&rec)?;
        Ok(rec)
    }

    pub fn remove(&self, plugin_key: &str) -> Result<bool, PluginError> {
        let db = self.home.open_db()?;
        let rec = db.get_plugin_registry_record(plugin_key)?;
        let removed_db = db.delete_plugin_registry_record(plugin_key)?;
        drop(db);

        let mut lock = load_lockfile(&self.home)?;
        lock.entries.remove(plugin_key);
        lock.updated_at = now_iso();
        save_lockfile(&self.home, &lock)?;

        let plugin_dir = self.home.plugins_dir().join(plugin_key);
        if plugin_dir.is_dir() {
            let _ = fs::remove_dir_all(&plugin_dir);
        } else if let Some(r) = rec {
            let p = Path::new(&r.install_path);
            if p.is_dir() && p.starts_with(self.home.plugins_dir()) {
                let _ = fs::remove_dir_all(p);
            }
        }
        Ok(removed_db)
    }

    pub fn doctor(&self) -> Result<PluginDoctorReport, PluginError> {
        let killlist = load_killlist(&self.home)?;
        let records = self.list()?;
        let mut healthy = 0usize;
        let mut quarantined = 0usize;
        let mut revoked = 0usize;
        let mut issues = Vec::new();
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
            killlist_fresh: killlist.is_fresh(),
            killlist_count: killlist.revoked.len(),
            issues,
        })
    }

    /// Dispatches a lifecycle hook across all enabled/active plugins subscribing to `event`.
    /// Enforces SHA-256 verification, kill-list check, 2s per-hook timeout, and `onError: pass | deny`.
    pub fn dispatch_hook(
        &self,
        event: PluginHookEvent,
        payload: Value,
    ) -> Result<HookDispatchReport, PluginError> {
        let records = self.list()?;
        let mut current_payload = payload;
        let mut outcomes = Vec::new();

        for mut rec in records {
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
                    plugin_key: rec.plugin_key,
                    event: event.as_str().to_string(),
                    status: if on_killlist {
                        "blocked_revoked"
                    } else {
                        "quarantined_integrity"
                    }
                    .to_string(),
                    reason: detail,
                });
                continue;
            }
            let Some(manifest) = manifest_opt else {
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
            let install_path = Path::new(&rec.install_path);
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
                match invoke_trusted_worker_rpc(
                    &self.pool,
                    install_path,
                    worker_spec,
                    &format!("hook/{}", event.as_str()),
                    &params,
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
                                reason: Some(reason.clone()),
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
        }

        Ok(HookDispatchReport {
            allowed: true,
            payload: current_payload,
            outcomes,
        })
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
    fn rejects_unknown_fields_unknown_capability_and_sandboxed_ui_violations() {
        let base = make_tmp("manifest");
        let pdir = base.join("bad-plugin");
        fs::create_dir_all(&pdir).unwrap();

        // Top-level unknown field rejected
        let bad_top = json!({
            "manifestVersion": 2,
            "pluginApi": "1.0",
            "id": "demo",
            "publisher": "acme",
            "name": "Demo",
            "version": "1.0.0",
            "execution": "data",
            "bogus": true
        });
        fs::write(pdir.join("jeo-plugin.json"), bad_top.to_string()).unwrap();
        assert!(load_and_validate_manifest(&pdir).is_err());

        // Unknown capability rejected
        let bad_cap = json!({
            "manifestVersion": 2,
            "pluginApi": "1.0",
            "id": "demo",
            "publisher": "acme",
            "name": "Demo",
            "version": "1.0.0",
            "execution": "data",
            "capabilities": ["kernel:root"]
        });
        fs::write(pdir.join("jeo-plugin.json"), bad_cap.to_string()).unwrap();
        assert!(load_and_validate_manifest(&pdir).is_err());

        // Nested unknown field in contributes rejected
        let bad_nested = json!({
            "manifestVersion": 2,
            "pluginApi": "1.0",
            "id": "demo",
            "publisher": "acme",
            "name": "Demo",
            "version": "1.0.0",
            "execution": "declarative",
            "contributes": { "mystery": [] }
        });
        fs::write(pdir.join("jeo-plugin.json"), bad_nested.to_string()).unwrap();
        assert!(load_and_validate_manifest(&pdir).is_err());

        // SandboxedUI strict checks
        assert!(validate_sandboxed_ui_html("<div>Hello</div>").is_ok());
        assert!(validate_sandboxed_ui_html("<script>alert(1)</script>").is_err());
        assert!(validate_sandboxed_ui_html("<img src='x' onerror='alert(1)'>").is_err());
        assert!(validate_sandboxed_ui_html("<a href='javascript:void(0)'>x</a>").is_err());
        assert!(validate_sandboxed_ui_html(
            "<div style='background:url(https://evil.test/x)'></div>"
        )
        .is_err());
        assert!(validate_sandboxed_ui_html(&"a".repeat(131_072)).is_err());

        // Traversal rejected
        assert!(crate::manifest::validate_relative_plugin_path(&pdir, "../escape").is_err());
        assert!(crate::manifest::validate_relative_plugin_path(&pdir, "/etc/passwd").is_err());

        // terminal:send refused outside trusted-worker
        let bad_term = json!({
            "manifestVersion": 2,
            "pluginApi": "1.0",
            "id": "demo",
            "publisher": "acme",
            "name": "Demo",
            "version": "1.0.0",
            "execution": "declarative",
            "capabilities": ["terminal:send"]
        });
        fs::write(pdir.join("jeo-plugin.json"), bad_term.to_string()).unwrap();
        assert!(load_and_validate_manifest(&pdir).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn install_tamper_quarantine_revoke_and_trusted_worker_env_scrub_timeout() {
        use std::os::unix::fs::PermissionsExt;

        let base = make_tmp("lifecycle");
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let host = PluginHost::new(home.clone());

        // Symlink escape rejected on manifest load
        let sym_plugin = base.join("sym-plugin");
        fs::create_dir_all(&sym_plugin).unwrap();
        let outside = base.join("outside.html");
        fs::write(&outside, "<div>ok</div>").unwrap();
        std::os::unix::fs::symlink(&outside, sym_plugin.join("panel.html")).unwrap();
        fs::write(
            sym_plugin.join("jeo-plugin.json"),
            json!({
                "manifestVersion": 2,
                "pluginApi": "1.0",
                "id": "sym-test",
                "publisher": "acme",
                "name": "Sym Test",
                "version": "1.0.0",
                "execution": "sandboxed-ui",
                "ui_entry": "panel.html"
            })
            .to_string(),
        )
        .unwrap();
        assert!(host.install(&sym_plugin).is_err());

        // Valid TrustedWorker plugin verifying env scrubbing + hook onError: deny/pass
        let wdir = base.join("worker-plugin");
        fs::create_dir_all(&wdir).unwrap();
        let script = wdir.join("worker.sh");
        fs::write(
            &script,
            "#!/bin/sh\nread line\nif [ -n \"${OPENAI_API_KEY:-}\" ] || [ -n \"${JEO_BOT_HOME:-}\" ]; then\n  printf '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"allow\":false,\"reason\":\"LEAKED_ENV\"}}\\n'\n  exit 0\nfi\nprintf '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"allow\":true,\"reason\":\"SCRUBBED_OK\"}}\\n'\n",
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
                "capabilities": ["workspace:read"],
                "worker": {
                    "command": "worker.sh",
                    "args": [],
                    "env_allow": ["OPENAI_API_KEY", "SAFE_FLAG"]
                },
                "hooks": [
                    { "event": "before_turn", "on_error": "deny", "timeout_ms": 1500 }
                ],
                "contributes": {
                    "jevPolicies": [{ "op": "review", "mode": "assist" }]
                }
            })
            .to_string(),
        )
        .unwrap();

        let rec = host.install(&wdir).unwrap();
        assert_eq!(rec.plugin_key, "acme.guard");
        assert_eq!(rec.state, PluginLifecycleState::Verified);
        let enabled = host.enable("acme.guard").unwrap();
        assert_eq!(enabled.state, PluginLifecycleState::Enabled);

        let hook_rep = host
            .dispatch_hook(PluginHookEvent::BeforeTurn, json!({ "prompt": "hi" }))
            .unwrap();
        assert!(hook_rep.allowed);
        assert_eq!(hook_rep.outcomes[0].reason.as_deref(), Some("SCRUBBED_OK"));

        // Tamper test: mutate installed file -> fail-closed quarantine
        let installed_script = Path::new(&enabled.install_path).join("worker.sh");
        fs::write(&installed_script, "#!/bin/sh\necho tampered\n").unwrap();
        assert!(!host.inspect("acme.guard").unwrap().lock_verified);
        assert_eq!(
            host.inspect("acme.guard").unwrap().record.state,
            PluginLifecycleState::Quarantined
        );

        // Revoke test: terminal state + kill-list blocks reinstall
        let rev = host.revoke("acme.guard", "cve-test").unwrap();
        assert_eq!(rev.state, PluginLifecycleState::Revoked);
        assert!(matches!(host.install(&wdir), Err(PluginError::Revoked(_))));

        // Timeout test on slow worker with onError: deny
        let sdir = base.join("slow-plugin");
        fs::create_dir_all(&sdir).unwrap();
        let slow = sdir.join("slow.sh");
        fs::write(&slow, "#!/bin/sh\nsleep 5\n").unwrap();
        fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            sdir.join("jeo-plugin.json"),
            json!({
                "manifestVersion": 2,
                "pluginApi": "1.0",
                "id": "slow-deny",
                "publisher": "acme",
                "name": "Slow Deny",
                "version": "1.0.0",
                "execution": "trusted-worker",
                "worker": { "command": "slow.sh" },
                "hooks": [{ "event": "before_tool", "on_error": "deny", "timeout_ms": 200 }]
            })
            .to_string(),
        )
        .unwrap();
        host.install(&sdir).unwrap();
        host.enable("acme.slow-deny").unwrap();
        let slow_rep = host
            .dispatch_hook(PluginHookEvent::BeforeTool, json!({ "tool": "x" }))
            .unwrap();
        assert!(!slow_rep.allowed);
        assert_eq!(slow_rep.outcomes[0].status, "error_deny");

        // Slot pool bounded at 5
        let pool = WorkerSlotPool::new();
        let _guards: Vec<_> = (0..5).map(|_| pool.try_acquire().unwrap()).collect();
        assert!(pool.try_acquire().is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
