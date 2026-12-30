//! D3: Host-only Credential Capture & Unified Vault Hardening (`jeo-authd` Phase 1).
//!
//! Invariants:
//! - Encrypted `vault.enc` (mode `0600`, symlink-rejected, atomic write under nonce file lock)
//!   using pure-safe HKDF-SHA256 + ChaCha20 + HMAC-SHA256 Encrypt-then-MAC.
//! - Master key sourced from `JEO_BOT_VAULT_KEY` env var OR isolated `0600` `$JEO_BOT_HOME/vault.key`.
//! - NEVER touches the host macOS login Keychain during vault operations or tests.
//! - ZERO raw secrets stored in SQLite (`vault_entries`), `activity_log`, CLI stdout, or API responses.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    canonical_url_origin, hex_decode, hex_encode, sha256, validate_vault_capture_input, vault_open,
    vault_seal,
};
use jeo_bot_store::{
    ensure_private_dir, now_iso, random_hex, write_private_file, NewActivityEvent,
};
use jeo_bot_types::{CredentialCaptureReceipt, VaultEntryMetadata, VaultStatusSummary};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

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

struct VaultLockGuard(PathBuf);

impl Drop for VaultLockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn acquire_vault_lock(home_root: &std::path::Path) -> Result<VaultLockGuard, BotsError> {
    ensure_private_dir(home_root)?;
    let lock_path = home_root.join(VAULT_LOCK_FILE_NAME);
    let nonce = random_hex(8)?;
    for attempt in 0..40 {
        use std::io::Write;
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&lock_path) {
            Ok(mut f) => {
                let _ = writeln!(f, "pid={}\nnonce={nonce}", std::process::id());
                return Ok(VaultLockGuard(lock_path));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if attempt == 39 {
                    return Err(BotsError::Conflict("vault lock busy; retry shortly".into()));
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(BotsError::Conflict("vault lock busy".into()))
}

fn ensure_regular_non_symlink(path: &std::path::Path) -> Result<(), BotsError> {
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

fn load_or_create_vault_key(home_root: &std::path::Path) -> Result<([u8; 32], String), BotsError> {
    if let Ok(env_val) = std::env::var("JEO_BOT_VAULT_KEY") {
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            if trimmed.len() == 64 {
                if let Some(bytes) = hex_decode(trimmed) {
                    if bytes.len() == 32 {
                        let mut key = [0u8; 32];
                        key.copy_from_slice(&bytes);
                        return Ok((key, "env:JEO_BOT_VAULT_KEY".to_string()));
                    }
                }
            }
            // Domain-separated SHA-256 derivation for passphrase env values
            let key = sha256(format!("jeo-vault-key-v1:{trimmed}").as_bytes());
            return Ok((key, "env:JEO_BOT_VAULT_KEY".to_string()));
        }
    }

    ensure_private_dir(home_root)?;
    let key_path = home_root.join(VAULT_KEY_FILE_NAME);
    ensure_regular_non_symlink(&key_path)?;
    if key_path.exists() {
        let raw = fs::read_to_string(&key_path)?;
        let hex_s = raw.trim();
        let bytes = hex_decode(hex_s).filter(|b| b.len() == 32).ok_or_else(|| {
            BotsError::InvalidArg("corrupt vault.key (expected 64 hex chars)".into())
        })?;
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        return Ok((key, "file:vault.key(0600)".to_string()));
    }
    let key_hex = random_hex(32)?;
    write_private_file(&key_path, key_hex.as_bytes())?;
    let bytes = hex_decode(&key_hex).expect("random_hex(32) yields valid 32 bytes");
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok((key, "file:vault.key(0600)".to_string()))
}

fn read_vault_store(
    home_root: &std::path::Path,
    master_key: &[u8; 32],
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
    let plain = vault_open(master_key, VAULT_AAD, &blob)
        .map_err(|e| BotsError::InvalidArg(format!("vault decrypt failed: {e}")))?;
    let store: VaultPlaintextStore = serde_json::from_slice(&plain)
        .map_err(|e| BotsError::InvalidArg(format!("corrupt decrypted vault JSON: {e}")))?;
    Ok(store)
}

fn write_vault_store(
    home_root: &std::path::Path,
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

fn check_mode_0600(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::symlink_metadata(path)
            .map(|m| !m.file_type().is_symlink() && (m.permissions().mode() & 0o777) == 0o600)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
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
        let key_source = if std::env::var("JEO_BOT_VAULT_KEY")
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
        {
            "env:JEO_BOT_VAULT_KEY".to_string()
        } else if self.home.root.join(VAULT_KEY_FILE_NAME).exists() {
            "file:vault.key(0600)".to_string()
        } else {
            "uninitialized".to_string()
        };
        let db = self.home.open_db()?;
        let entries = db.list_vault_entries(space_slug)?;
        let active_entries = entries.iter().filter(|e| e.revoked_at.is_none()).count();
        let revoked_entries = entries.len().saturating_sub(active_entries);
        Ok(VaultStatusSummary {
            storage_backend: VAULT_BACKEND_NAME.to_string(),
            vault_file_exists: vault_path.exists(),
            vault_file_mode_ok: !vault_path.exists() || check_mode_0600(&vault_path),
            key_source,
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
    /// Returns an opaque `jeo_vault_...` or `jeo_relay_...` handle and NEVER echoes the secret.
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

        let _lock = acquire_vault_lock(&self.home.root)?;
        let (master_key, _src) = load_or_create_vault_key(&self.home.root)?;
        let mut store = read_vault_store(&self.home.root, &master_key)?;
        store.secrets.insert(handle.clone(), req.secret);
        write_vault_store(&self.home.root, &master_key, &store)?;
        drop(_lock);

        let ts = now_iso();
        let meta = VaultEntryMetadata {
            id: handle.clone(),
            space_slug: space.clone(),
            scope: req.scope.trim().to_string(),
            kind: req.kind.trim().to_string(),
            label: req.label.trim().to_string(),
            origin_pin,
            storage_backend: VAULT_BACKEND_NAME.to_string(),
            revocation_generation: 1,
            created_at: ts.clone(),
            updated_at: ts,
            revoked_at: None,
        };
        let db = self.home.open_db()?;
        db.insert_vault_entry(&meta)?;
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

        Ok(CredentialCaptureReceipt {
            handle,
            entry: meta,
            secret_echoed: false,
        })
    }

    pub fn vault_revoke(&self, id: &str) -> Result<Option<VaultEntryMetadata>, BotsError> {
        let trimmed = id.trim();
        let _lock = acquire_vault_lock(&self.home.root)?;
        let (master_key, _src) = load_or_create_vault_key(&self.home.root)?;
        let mut store = read_vault_store(&self.home.root, &master_key)?;
        if store.secrets.remove(trimmed).is_some() {
            write_vault_store(&self.home.root, &master_key, &store)?;
        }
        drop(_lock);

        let db = self.home.open_db()?;
        let updated = db.revoke_vault_entry(trimmed)?;
        if let Some(ref entry) = updated {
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
        Ok(updated)
    }

    /// Internal-only origin-pinned resolver for host-side connector/relay callers.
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
        if let Some(ref pinned) = meta.origin_pin {
            let actual = canonical_url_origin(target_url)
                .ok_or_else(|| BotsError::InvalidArg("invalid target URL for origin pin".into()))?;
            if &actual != pinned {
                return Err(BotsError::InvalidArg(format!(
                    "vault origin pin mismatch (expected {pinned}, got {actual})"
                )));
            }
        }
        let _lock = acquire_vault_lock(&self.home.root)?;
        let (master_key, _src) = load_or_create_vault_key(&self.home.root)?;
        let store = read_vault_store(&self.home.root, &master_key)?;
        store
            .secrets
            .get(id)
            .cloned()
            .ok_or_else(|| BotsError::InvalidArg("vault secret missing from vault.enc".into()))
    }
}

/// Safe helper for tests/debugging to verify secret bytes never leak into DB text.
pub fn vault_key_hex_sample() -> String {
    hex_encode(&[0u8; 4])
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::BotHome;

    #[test]
    fn vault_capture_zero_secret_in_sqlite_origin_pin_and_revoke() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w45-vault-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let secret = "super_secret_token_xyz_987654";

        let receipt = orch
            .vault_capture(VaultCaptureRequest {
                space_slug: "main".into(),
                kind: "api_key".into(),
                scope: "github".into(),
                label: "CI Token".into(),
                origin_pin: Some("https://api.github.com/repos".into()),
                secret: secret.into(),
                relay_handle: true,
            })
            .unwrap();
        assert!(receipt.handle.starts_with("jeo_relay_"));
        assert!(!receipt.secret_echoed);
        let receipt_json = serde_json::to_string(&receipt).unwrap();
        assert!(!receipt_json.contains(secret));

        // Zero raw secret in state.db file bytes or vault.enc plaintext bytes
        let db_bytes = fs::read(orch.home.root.join("state.db")).unwrap_or_default();
        assert!(!db_bytes
            .windows(secret.len())
            .any(|w| w == secret.as_bytes()));
        let enc_bytes = fs::read(orch.home.root.join(VAULT_FILE_NAME)).unwrap();
        assert!(!enc_bytes
            .windows(secret.len())
            .any(|w| w == secret.as_bytes()));

        // Origin pin enforced
        assert!(orch
            .vault_resolve_for_origin(&receipt.handle, "https://api.github.com/user")
            .is_ok());
        assert!(orch
            .vault_resolve_for_origin(&receipt.handle, "https://evil.example.com/user")
            .is_err());

        // Revoke increments revocation_generation and removes ciphertext entry
        let rev = orch.vault_revoke(&receipt.handle).unwrap().unwrap();
        assert_eq!(rev.revocation_generation, 2);
        assert!(rev.revoked_at.is_some());
        assert!(orch
            .vault_resolve_for_origin(&receipt.handle, "https://api.github.com/user")
            .is_err());

        let status = orch.vault_status(Some("main")).unwrap();
        assert!(!status.keychain_touched);
        assert_eq!(status.active_entries, 0);
        assert_eq!(status.revoked_entries, 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
