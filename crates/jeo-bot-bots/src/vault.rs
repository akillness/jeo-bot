//! D3: Host-only Credential Capture & Unified Vault Hardening (`jeo-authd` Phase 1, Pass 2).
//!
//! Invariants:
//! - Encrypted `vault.enc` (mode `0600`, symlink-rejected, atomic write under PID/age stale-recovering lock)
//!   using pure-safe HKDF-SHA256 + ChaCha20 + HMAC-SHA256 Encrypt-then-MAC.
//! - Master key sourced from `JEO_BOT_VAULT_KEY` (64 hex OR >=12-char passphrase via 100k PBKDF2, L3)
//!   OR isolated `0600` `$JEO_BOT_HOME/vault.key` (rejects group/other readable keys, L2).
//! - Rollback of `vault.enc` if SQLite metadata insert fails; idempotent revoke (L5).
//! - Strict `origin_pin` requirement for URL-based credential resolution (M14).
//! - Redacted `label` in receipt (L4). ZERO raw secrets stored in SQLite/logs/responses.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    canonical_url_origin, derive_existing_vault_key_from_passphrase, derive_legacy_pass1_vault_key,
    derive_vault_key_from_passphrase, hex_decode, redact_secrets, validate_vault_capture_input,
    vault_open, vault_seal, VaultCryptoError,
};
use jeo_bot_store::{
    ensure_private_dir, now_iso, random_hex, write_private_file, NewActivityEvent,
};
use jeo_bot_types::{CredentialCaptureReceipt, VaultEntryMetadata, VaultStatusSummary};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const VAULT_FILE_NAME: &str = "vault.enc";
pub const VAULT_KEY_FILE_NAME: &str = "vault.key";
pub const VAULT_LOCK_FILE_NAME: &str = "vault.lock";
pub const VAULT_BACKEND_NAME: &str = "encrypted_file_hkdf_chacha20_hmac_v1";
const VAULT_AAD: &[u8] = b"jeo-bot:vault.enc:v1";

#[derive(Debug, Default, Serialize, Deserialize)]
struct VaultPlaintextStore {
    #[serde(default = "default_vault_version")]
    version: u32,
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

const fn default_vault_version() -> u32 {
    1
}

fn ensure_regular_non_symlink(path: &Path) -> Result<(), BotsError> {
    if path.exists() || fs::symlink_metadata(path).is_ok() {
        let meta = fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(BotsError::InvalidArg(format!(
                "refusing symlink or non-regular vault file '{}'",
                path.display()
            )));
        }
    }
    Ok(())
}

fn file_mode_octal(path: &Path) -> Option<(u32, String)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::symlink_metadata(path).ok().and_then(|m| {
            if m.file_type().is_symlink() || !m.is_file() {
                return None;
            }
            let mode = m.permissions().mode() & 0o777;
            Some((mode, format!("{mode:04o}")))
        })
    }
    #[cfg(not(unix))]
    {
        path.is_file().then(|| (0o600, "0600".to_string()))
    }
}

fn ensure_private_key_permissions(path: &Path) -> Result<(), BotsError> {
    ensure_regular_non_symlink(path)?;
    #[cfg(unix)]
    {
        if let Some((mode, octal)) = file_mode_octal(path) {
            if (mode & 0o077) != 0 {
                return Err(BotsError::InvalidArg(format!(
                    "insecure permissions {octal} on vault.key (must have no group/other access; run chmod 0600)"
                )));
            }
        }
    }
    Ok(())
}

type LoadedVaultKey = ([u8; 32], Option<[u8; 32]>, String, Option<String>);

fn load_or_create_vault_key(
    home_root: &Path,
    vault_exists: bool,
) -> Result<LoadedVaultKey, BotsError> {
    if let Ok(env_val) = std::env::var("JEO_BOT_VAULT_KEY") {
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            if vault_exists {
                // M-4: Allow opening/capturing/revoking existing Pass-1/Pass-2 weak-key vaults!
                let (key, legacy, warning) = derive_existing_vault_key_from_passphrase(trimmed)
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                return Ok((key, legacy, "env:JEO_BOT_VAULT_KEY".to_string(), warning));
            }
            // Strict policy strictly for NEW vault creation.
            let key = derive_vault_key_from_passphrase(trimmed)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            let legacy = derive_legacy_pass1_vault_key(trimmed)
                .ok()
                .filter(|lk| lk != &key);
            return Ok((key, legacy, "env:JEO_BOT_VAULT_KEY".to_string(), None));
        }
    }

    ensure_private_dir(home_root)?;
    let key_path = home_root.join(VAULT_KEY_FILE_NAME);
    if key_path.exists() || fs::symlink_metadata(&key_path).is_ok() {
        ensure_private_key_permissions(&key_path)?;
        let raw = fs::read_to_string(&key_path)?;
        let hex_s = raw.trim();
        let bytes = hex_decode(hex_s).filter(|b| b.len() == 32).ok_or_else(|| {
            BotsError::InvalidArg("corrupt vault.key (expected 64 hex chars)".into())
        })?;
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        return Ok((key, None, "file:vault.key(0600)".to_string(), None));
    }
    let key_hex = random_hex(32)?;
    write_private_file(&key_path, key_hex.as_bytes())?;
    let bytes = hex_decode(&key_hex).expect("random_hex(32) yields valid 32 bytes");
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok((key, None, "file:vault.key(0600)".to_string(), None))
}

/// M-3: Decrypts `vault.enc`; on `AuthFailed` with a PBKDF2 env key, falls back to the
/// legacy Pass-1 single-SHA-256 derivation and transparently re-encrypts under PBKDF2.
fn read_vault_store(
    home_root: &Path,
    master_key: &[u8; 32],
    legacy_pass1_key: Option<&[u8; 32]>,
) -> Result<VaultPlaintextStore, BotsError> {
    let vault_path = home_root.join(VAULT_FILE_NAME);
    if !vault_path.exists() {
        return Ok(VaultPlaintextStore {
            version: 1,
            secrets: BTreeMap::new(),
        });
    }
    ensure_regular_non_symlink(&vault_path)?;
    let blob = fs::read(&vault_path)?;
    let (plain, upgraded_from_legacy) = match vault_open(master_key, VAULT_AAD, &blob) {
        Ok(p) => (p, false),
        Err(VaultCryptoError::AuthFailed) => {
            if let Some(lk) = legacy_pass1_key {
                let p = vault_open(lk, VAULT_AAD, &blob)
                    .map_err(|e| BotsError::InvalidArg(format!("vault decrypt failed: {e}")))?;
                (p, true)
            } else {
                return Err(BotsError::InvalidArg(format!(
                    "vault decrypt failed: {}",
                    VaultCryptoError::AuthFailed
                )));
            }
        }
        Err(e) => return Err(BotsError::InvalidArg(format!("vault decrypt failed: {e}"))),
    };
    let store: VaultPlaintextStore = serde_json::from_slice(&plain)
        .map_err(|e| BotsError::InvalidArg(format!("corrupt decrypted vault JSON: {e}")))?;
    if upgraded_from_legacy {
        // Transparently re-encrypt under the PBKDF2 master key so Pass-1 vaults upgrade in place.
        write_vault_store(home_root, master_key, &store)?;
    }
    Ok(store)
}

fn write_vault_store(
    home_root: &Path,
    master_key: &[u8; 32],
    store: &VaultPlaintextStore,
) -> Result<(), BotsError> {
    let nonce_hex = random_hex(32)?;
    let nonce_vec = hex_decode(&nonce_hex).expect("random_hex(32) yields 32 bytes");
    let mut nonce = [0u8; 32];
    nonce.copy_from_slice(&nonce_vec);
    let plain = serde_json::to_vec(store)?;
    let sealed = vault_seal(master_key, &nonce, VAULT_AAD, &plain);
    write_private_file(&home_root.join(VAULT_FILE_NAME), &sealed)?;
    Ok(())
}

fn check_mode_0600(path: &Path) -> bool {
    file_mode_octal(path).is_some_and(|(m, _)| m == 0o600)
}

pub struct VaultCaptureRequest {
    pub space_slug: String,
    pub kind: String,
    pub scope: String,
    pub label: String,
    pub origin_pin: Option<String>,
    pub secret: String,
    pub relay_handle: bool,
}

impl BotOrchestrator {
    pub fn vault_status(&self, space_slug: Option<&str>) -> Result<VaultStatusSummary, BotsError> {
        let vault_path = self.home.root.join(VAULT_FILE_NAME);
        let key_path = self.home.root.join(VAULT_KEY_FILE_NAME);
        let (key_source, vault_key_mode_ok, vault_key_mode_octal, key_warning) = if let Ok(
            env_val,
        ) =
            std::env::var("JEO_BOT_VAULT_KEY")
        {
            if !env_val.trim().is_empty() {
                let warn = derive_vault_key_from_passphrase(env_val.trim())
                        .err()
                        .map(|e| {
                            format!(
                                "legacy or weak vault key in use ({e}); consider rotating to a strong key"
                            )
                        });
                ("env:JEO_BOT_VAULT_KEY".to_string(), true, None, warn)
            } else if key_path.exists() {
                match file_mode_octal(&key_path) {
                    Some((mode, octal)) => {
                        let ok = (mode & 0o077) == 0;
                        (format!("file:vault.key({octal})"), ok, Some(octal), None)
                    }
                    None => ("file:vault.key(invalid)".to_string(), false, None, None),
                }
            } else {
                ("uninitialized".to_string(), true, None, None)
            }
        } else if key_path.exists() {
            match file_mode_octal(&key_path) {
                Some((mode, octal)) => {
                    let ok = (mode & 0o077) == 0;
                    (format!("file:vault.key({octal})"), ok, Some(octal), None)
                }
                None => ("file:vault.key(invalid)".to_string(), false, None, None),
            }
        } else {
            ("uninitialized".to_string(), true, None, None)
        };
        let db = self.home.open_db()?;
        let entries = db.list_vault_entries(space_slug)?;
        let active_entries = entries.iter().filter(|e| e.revoked_at.is_none()).count();
        let revoked_entries = entries.len().saturating_sub(active_entries);
        Ok(VaultStatusSummary {
            storage_backend: VAULT_BACKEND_NAME.to_string(),
            vault_file_exists: vault_path.exists(),
            vault_file_mode_ok: !vault_path.exists() || check_mode_0600(&vault_path),
            vault_key_mode_ok,
            vault_key_mode_octal,
            key_source,
            key_warning,
            keychain_touched: false,
            active_entries,
            revoked_entries,
            entries,
        })
    }

    pub fn vault_list(
        &self,
        space_slug: Option<&str>,
    ) -> Result<Vec<VaultEntryMetadata>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_vault_entries(space_slug)?)
    }

    /// Captures a secret into `vault.enc` (`0600`) and stores ONLY non-secret metadata in SQLite.
    /// Rolls back `vault.enc` if SQLite insert fails (`L5`), redacts `label` (`L4`), uses PID/age
    /// stale-lock recovery (`M13`), and NEVER echoes the secret.
    pub fn vault_capture(
        &self,
        req: VaultCaptureRequest,
    ) -> Result<CredentialCaptureReceipt, BotsError> {
        let origin_pin = validate_vault_capture_input(
            &req.kind,
            &req.scope,
            req.origin_pin.as_deref(),
            &req.secret,
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let space = if req.space_slug.trim().is_empty() {
            "default".to_string()
        } else {
            req.space_slug.trim().to_string()
        };
        let prefix = if req.relay_handle {
            "jeo_relay_"
        } else {
            "jeo_vault_"
        };
        let handle = format!("{prefix}{}", random_hex(12)?);
        let clean_label = redact_secrets(req.label.trim()).text;
        let ts = now_iso();
        let meta = VaultEntryMetadata {
            id: handle.clone(),
            space_slug: space.clone(),
            scope: req.scope.trim().to_string(),
            kind: req.kind.trim().to_string(),
            label: clean_label,
            origin_pin,
            storage_backend: VAULT_BACKEND_NAME.to_string(),
            revocation_generation: 1,
            created_at: ts.clone(),
            updated_at: ts,
            revoked_at: None,
        };

        let lock_path = self.home.root.join(VAULT_LOCK_FILE_NAME);
        let mut inner_err: Option<BotsError> = None;
        let mut key_warning_out: Option<String> = None;
        let lock_res = self.home.with_private_file_lock(&lock_path, "vault", || {
            let op = (|| -> Result<(), BotsError> {
                let vault_path = self.home.root.join(VAULT_FILE_NAME);
                let vault_exists = vault_path.exists();
                let (master_key, legacy_key, _src, key_warn) =
                    load_or_create_vault_key(&self.home.root, vault_exists)?;
                key_warning_out = key_warn;
                let prev_bytes = if vault_exists {
                    ensure_regular_non_symlink(&vault_path)?;
                    Some(fs::read(&vault_path)?)
                } else {
                    None
                };
                let mut store =
                    read_vault_store(&self.home.root, &master_key, legacy_key.as_ref())?;
                store.secrets.insert(handle.clone(), req.secret);
                write_vault_store(&self.home.root, &master_key, &store)?;

                let db = self.home.open_db()?;
                if let Err(db_err) = db.insert_vault_entry(&meta) {
                    // L5: Roll back `vault.enc` so no orphaned secret remains on DB failure!
                    match prev_bytes {
                        Some(old) => {
                            let _ = write_private_file(&vault_path, &old);
                        }
                        None => {
                            let _ = fs::remove_file(&vault_path);
                        }
                    }
                    return Err(db_err.into());
                }
                let _ = db.append_activity_log(&NewActivityEvent {
                    space_slug: Some(space),
                    bot_slug: None,
                    actor: "owner".to_string(),
                    category: "vault".to_string(),
                    action: "capture".to_string(),
                    provenance_tier: "user_direct".to_string(),
                    safety_verdict: "allow".to_string(),
                    summary: format!(
                        "captured vault handle {} kind={} scope={}",
                        meta.id, meta.kind, meta.scope
                    ),
                    receipt_hash: None,
                });
                Ok(())
            })();
            if let Err(e) = op {
                inner_err = Some(e);
            }
            Ok(())
        });
        if let Some(err) = inner_err {
            return Err(err);
        }
        lock_res?;

        Ok(CredentialCaptureReceipt {
            handle,
            entry: meta,
            secret_echoed: false,
            key_warning: key_warning_out,
        })
    }

    pub fn vault_revoke(&self, id: &str) -> Result<Option<VaultEntryMetadata>, BotsError> {
        Ok(self.vault_revoke_with_warning(id)?.map(|(entry, _)| entry))
    }

    pub fn vault_revoke_with_warning(
        &self,
        id: &str,
    ) -> Result<Option<(VaultEntryMetadata, Option<String>)>, BotsError> {
        let trimmed = id.trim();
        let lock_path = self.home.root.join(VAULT_LOCK_FILE_NAME);
        let mut inner_err: Option<BotsError> = None;
        let mut updated_out: Option<(VaultEntryMetadata, Option<String>)> = None;
        let lock_res = self.home.with_private_file_lock(&lock_path, "vault", || {
            let op = (|| -> Result<Option<(VaultEntryMetadata, Option<String>)>, BotsError> {
                let vault_exists = self.home.root.join(VAULT_FILE_NAME).exists();
                let (master_key, legacy_key, _src, key_warn) =
                    load_or_create_vault_key(&self.home.root, vault_exists)?;
                let mut store =
                    read_vault_store(&self.home.root, &master_key, legacy_key.as_ref())?;
                if store.secrets.remove(trimmed).is_some() {
                    write_vault_store(&self.home.root, &master_key, &store)?;
                }
                let db = self.home.open_db()?;
                let prev = db.get_vault_entry(trimmed)?;
                let updated = db.revoke_vault_entry(trimmed)?;
                if let Some(ref entry) = updated {
                    if prev.as_ref().is_some_and(|p| p.revoked_at.is_none()) {
                        let _ = db.append_activity_log(&NewActivityEvent {
                            space_slug: Some(entry.space_slug.clone()),
                            bot_slug: None,
                            actor: "owner".to_string(),
                            category: "vault".to_string(),
                            action: "revoke".to_string(),
                            provenance_tier: "user_direct".to_string(),
                            safety_verdict: "allow".to_string(),
                            summary: format!(
                                "revoked vault handle {} gen={}",
                                entry.id, entry.revocation_generation
                            ),
                            receipt_hash: None,
                        });
                    }
                }
                Ok(updated.map(|entry| (entry, key_warn)))
            })();
            match op {
                Ok(u) => updated_out = u,
                Err(e) => inner_err = Some(e),
            }
            Ok(())
        });
        if let Some(err) = inner_err {
            return Err(err);
        }
        lock_res?;
        Ok(updated_out)
    }

    /// M14: Internal-only origin-pinned resolver for host-side connector/relay callers.
    /// REFUSES handles without an explicit `origin_pin` so a captured token can never be sent
    /// to an arbitrary destination URL.
    pub fn vault_resolve_for_origin(
        &self,
        id: &str,
        target_url: &str,
    ) -> Result<String, BotsError> {
        let db = self.home.open_db()?;
        let meta = db
            .get_vault_entry(id)?
            .ok_or_else(|| BotsError::InvalidArg("vault handle not found".into()))?;
        if meta.revoked_at.is_some() {
            return Err(BotsError::InvalidArg(
                "vault handle has been revoked".into(),
            ));
        }
        let Some(ref pinned) = meta.origin_pin else {
            return Err(BotsError::InvalidArg(
                "vault handle has no origin_pin; refusing URL-based credential resolution".into(),
            ));
        };
        let actual = canonical_url_origin(target_url)
            .ok_or_else(|| BotsError::InvalidArg("invalid target URL for origin pin".into()))?;
        if &actual != pinned {
            return Err(BotsError::InvalidArg(format!(
                "vault origin pin mismatch (expected {pinned}, got {actual})"
            )));
        }
        drop(db);

        let lock_path = self.home.root.join(VAULT_LOCK_FILE_NAME);
        let mut inner_err: Option<BotsError> = None;
        let mut secret_out: Option<String> = None;
        let lock_res = self.home.with_private_file_lock(&lock_path, "vault", || {
            let op = (|| -> Result<String, BotsError> {
                let vault_exists = self.home.root.join(VAULT_FILE_NAME).exists();
                let (master_key, legacy_key, _src, _warn) =
                    load_or_create_vault_key(&self.home.root, vault_exists)?;
                let store = read_vault_store(&self.home.root, &master_key, legacy_key.as_ref())?;
                store.secrets.get(id).cloned().ok_or_else(|| {
                    BotsError::InvalidArg("vault secret missing from vault.enc".into())
                })
            })();
            match op {
                Ok(s) => secret_out = Some(s),
                Err(e) => inner_err = Some(e),
            }
            Ok(())
        });
        if let Some(err) = inner_err {
            return Err(err);
        }
        lock_res?;
        secret_out.ok_or_else(|| BotsError::InvalidArg("vault secret missing".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::BotHome;

    #[test]
    fn vault_capture_zero_secret_origin_pin_idempotent_revoke_and_key_mode() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w45-vault-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let secret = "sk-live-secret_token_xyz_987654";

        let receipt = orch
            .vault_capture(VaultCaptureRequest {
                space_slug: "main".into(),
                kind: "api_key".into(),
                scope: "github".into(),
                label: format!("token {secret}"),
                origin_pin: Some("https://api.github.com/repos".into()),
                secret: secret.into(),
                relay_handle: true,
            })
            .unwrap();
        assert!(receipt.handle.starts_with("jeo_relay_"));
        assert!(!receipt.secret_echoed);
        // L4: redacted label in receipt
        let receipt_json = serde_json::to_string(&receipt).unwrap();
        assert!(!receipt_json.contains(secret));

        // M14: unpinned handle refused for URL resolution
        let unpinned = orch
            .vault_capture(VaultCaptureRequest {
                space_slug: "main".into(),
                kind: "api_key".into(),
                scope: "generic".into(),
                label: "unpinned".into(),
                origin_pin: None,
                secret: "another-secret-val".into(),
                relay_handle: false,
            })
            .unwrap();
        assert!(orch
            .vault_resolve_for_origin(&unpinned.handle, "https://example.com/")
            .is_err());

        // Origin pin enforced
        assert!(orch
            .vault_resolve_for_origin(&receipt.handle, "https://api.github.com/user")
            .is_ok());
        assert!(orch
            .vault_resolve_for_origin(&receipt.handle, "https://evil.example.com/user")
            .is_err());

        // L5: Double-revoke is idempotent (generation stays 2)
        let rev1 = orch.vault_revoke(&receipt.handle).unwrap().unwrap();
        assert_eq!(rev1.revocation_generation, 2);
        let rev2 = orch.vault_revoke(&receipt.handle).unwrap().unwrap();
        assert_eq!(rev2.revocation_generation, 2);

        // L2: Reject vault.key with mode 0644
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let kp = orch.home.root.join(VAULT_KEY_FILE_NAME);
            fs::set_permissions(&kp, fs::Permissions::from_mode(0o644)).unwrap();
            let st = orch.vault_status(Some("main")).unwrap();
            assert!(!st.vault_key_mode_ok);
            assert_eq!(st.vault_key_mode_octal.as_deref(), Some("0644"));
            assert!(orch
                .vault_resolve_for_origin(&receipt.handle, "https://api.github.com/user")
                .is_err());
            fs::set_permissions(&kp, fs::Permissions::from_mode(0o600)).unwrap();
        }

        // M13: Dead PID stale lock is reclaimed automatically
        let lp = orch.home.root.join(VAULT_LOCK_FILE_NAME);
        fs::write(&lp, "pid=999999\nnonce=deadlock\ncreated_unix=1\n").unwrap();
        let recovered = orch.vault_capture(VaultCaptureRequest {
            space_slug: "main".into(),
            kind: "api_key".into(),
            scope: "openai".into(),
            label: "after stale lock".into(),
            origin_pin: Some("https://api.openai.com".into()),
            secret: "sk-recovered-12345".into(),
            relay_handle: false,
        });
        assert!(
            recovered.is_ok(),
            "stale vault.lock must recover: {recovered:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pass1_sha256_passphrase_vault_opens_and_upgrades_to_pbkdf2_m3() {
        let dir = std::env::temp_dir().join(format!("jeo-vault-m3-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let pass = "legacy-pass1-strong-phrase-2026";
        let legacy_key = derive_legacy_pass1_vault_key(pass).unwrap();
        let pbkdf2_key = derive_vault_key_from_passphrase(pass).unwrap();
        assert_ne!(legacy_key, pbkdf2_key);

        let nonce = [0x55u8; 32];
        let payload = serde_json::json!({
            "version": 1,
            "secrets": { "jeo_vault_legacy1": "secret-from-pass1" }
        });
        let sealed_legacy = vault_seal(
            &legacy_key,
            &nonce,
            VAULT_AAD,
            &serde_json::to_vec(&payload).unwrap(),
        );
        write_private_file(&dir.join(VAULT_FILE_NAME), &sealed_legacy).unwrap();

        let opened = read_vault_store(&dir, &pbkdf2_key, Some(&legacy_key)).unwrap();
        assert_eq!(
            opened.secrets.get("jeo_vault_legacy1").map(String::as_str),
            Some("secret-from-pass1")
        );
        // Must now be re-encrypted under PBKDF2 key (opening with legacy key alone fails!).
        let upgraded_blob = fs::read(dir.join(VAULT_FILE_NAME)).unwrap();
        assert!(vault_open(&pbkdf2_key, VAULT_AAD, &upgraded_blob).is_ok());
        assert!(vault_open(&legacy_key, VAULT_AAD, &upgraded_blob).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
