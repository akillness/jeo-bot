//! At-rest database encryption helpers (`sqlcipher` feature-gated, default off).
//!
//! When built with `--features sqlcipher` (enabling `rusqlite/bundled-sqlcipher`),
//! supports opening/exporting/verifying AES-256 SQLCipher-encrypted `state.db`.
//! When built with default features, plaintext `state.db` upgrades (`v5 -> v11`) remain
//! unaffected and `db status` honestly reports `sqlcipher_compiled: false`.

use crate::{BotHome, StoreError, SCHEMA_VERSION};
use jeo_bot_policy::{derive_vault_key_from_passphrase, hex_encode};
use jeo_bot_types::DbEncryptionStatus;
use rusqlite::Connection;
use std::fs;
use std::io::Read;
use std::path::Path;

const SQLITE_PLAINTEXT_MAGIC: &[u8; 16] = b"SQLite format 3\0";

pub const DB_KEY_ENV_VAR: &str = "JEO_BOT_DB_KEY";

pub const fn sqlcipher_compiled() -> bool {
    cfg!(feature = "sqlcipher")
}

/// Resolves optional `JEO_BOT_DB_KEY` env var into a 64-char SQLCipher hex key.
/// Accepts either a raw 64-hex-char key or a passphrase (derived via `derive_vault_key_from_passphrase`).
/// Returns `Ok(None)` if unset or blank; fails closed if set on a non-sqlcipher build.
pub fn resolve_env_db_key_hex() -> Result<Option<String>, StoreError> {
    let raw = match std::env::var(DB_KEY_ENV_VAR) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if !sqlcipher_compiled() {
        return Err(StoreError::InvalidArg(
            "JEO_BOT_DB_KEY provided, but binary was built without --features sqlcipher"
                .to_string(),
        ));
    }
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(Some(trimmed.to_ascii_lowercase()));
    }
    let key = derive_vault_key_from_passphrase(trimmed)
        .map_err(|e| StoreError::InvalidArg(e.to_string()))?;
    Ok(Some(hex_encode(&key)))
}

pub fn file_has_sqlite_plaintext_header(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut hdr = [0u8; 16];
    f.read_exact(&mut hdr).is_ok() && &hdr == SQLITE_PLAINTEXT_MAGIC
}

pub fn db_encryption_status(home: &BotHome) -> DbEncryptionStatus {
    let db_path = home.db_path();
    let db_exists = db_path.is_file();
    let plaintext = db_exists && file_has_sqlite_plaintext_header(&db_path);
    let (schema_version, journal_mode, cipher_version) = if db_exists {
        let key_hex = resolve_env_db_key_hex().ok().flatten();
        let opened = if key_hex.is_some() {
            open_db_connection_with_optional_key(&db_path, key_hex.as_deref()).ok()
        } else {
            Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()
        };
        match opened {
            Some(conn) => {
                let sv = conn
                    .query_row("PRAGMA user_version;", [], |r| r.get::<_, i64>(0))
                    .ok();
                let jm = conn
                    .query_row("PRAGMA journal_mode;", [], |r| r.get::<_, String>(0))
                    .ok();
                let cv = if sqlcipher_compiled() {
                    conn.query_row("PRAGMA cipher_version;", [], |r| r.get::<_, String>(0))
                        .ok()
                } else {
                    None
                };
                (sv, jm, cv)
            }
            None => (None, None, None),
        }
    } else {
        (None, None, None)
    };
    let note = if sqlcipher_compiled() {
        "SQLCipher support compiled in (--features sqlcipher). JEO_BOT_DB_KEY encrypts state.db only; kg.db remains plaintext SQLite (kg_db_encrypted: false) — use LUKS/FileVault or encrypted backups to protect kg.db at rest.".to_string()
    } else {
        "Built without --features sqlcipher (default plaintext WAL for v5->v11 compatibility). JEO_BOT_DB_KEY encrypts state.db only when compiled with --features sqlcipher; kg.db remains plaintext SQLite (kg_db_encrypted: false). Use `jeo-bot backup create --encrypt` or Linux LUKS via `deploy/luks-setup.sh`.".to_string()
    };
    DbEncryptionStatus {
        db_path: db_path.to_string_lossy().to_string(),
        db_exists,
        sqlcipher_compiled: sqlcipher_compiled(),
        db_header_plaintext_sqlite: plaintext,
        kg_db_encrypted: false,
        cipher_version,
        schema_version,
        journal_mode,
        vault_backend: "encrypted_file_hkdf_chacha20_hmac_v1".to_string(),
        luks_helper_path: "deploy/luks-setup.sh".to_string(),
        note,
    }
}

pub fn open_db_connection_with_optional_key(
    path: &Path,
    key_hex: Option<&str>,
) -> Result<Connection, StoreError> {
    if let Some(hex_key) = key_hex.map(str::trim).filter(|s| !s.is_empty()) {
        if !sqlcipher_compiled() {
            return Err(StoreError::InvalidArg(
                "JEO_BOT_DB_KEY provided, but binary was built without --features sqlcipher"
                    .to_string(),
            ));
        }
        if hex_key.len() != 64 || !hex_key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(StoreError::InvalidArg(
                "SQLCipher key must be exactly 64 hex characters (32 bytes)".to_string(),
            ));
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(&format!("PRAGMA key = \"x'{hex_key}'\";"))?;
        return Ok(conn);
    }
    Ok(Connection::open(path)?)
}

/// Exports a plaintext SQLite database at `src` to a SQLCipher-encrypted copy at `dst`.
/// Fails with clear guidance when compiled without `--features sqlcipher`.
#[cfg(feature = "sqlcipher")]
pub fn encrypt_database_file(
    src: &Path,
    dst: &Path,
    passphrase: &str,
) -> Result<String, StoreError> {
    if !src.is_file() {
        return Err(StoreError::InvalidArg(format!(
            "source database not found: {}",
            src.display()
        )));
    }
    let key = derive_vault_key_from_passphrase(passphrase)
        .map_err(|e| StoreError::InvalidArg(e.to_string()))?;
    let key_hex = hex_encode(&key);
    if dst.exists() || fs::symlink_metadata(dst).is_ok() {
        return Err(StoreError::InvalidArg(format!(
            "refusing to overwrite existing output path: {}",
            dst.display()
        )));
    }
    let resolved_dst = crate::resolve_writable_output_path(dst)?;
    let dst_s = resolved_dst
        .to_str()
        .ok_or_else(|| StoreError::InvalidArg("non-UTF-8 output path".into()))?
        .replace('\'', "''");
    let conn = Connection::open(src)?;
    conn.execute_batch("PRAGMA busy_timeout = 10000;")?;
    let src_ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    conn.execute_batch(&format!(
        "ATTACH DATABASE '{dst_s}' AS encrypted KEY \"x'{key_hex}'\";
         SELECT sqlcipher_export('encrypted');
         PRAGMA encrypted.user_version = {src_ver};
         DETACH DATABASE encrypted;"
    ))?;
    drop(conn);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&resolved_dst, fs::Permissions::from_mode(0o600));
    }
    // Verify encrypted copy opens with key and is no longer plaintext SQLite.
    let vconn = open_db_connection_with_optional_key(&resolved_dst, Some(&key_hex))?;
    let integrity: String = vconn.query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err(StoreError::InvalidArg(format!(
            "encrypted DB integrity check failed: {integrity}"
        )));
    }
    let cipher_ver: String = vconn
        .query_row("PRAGMA cipher_version;", [], |r| r.get(0))
        .unwrap_or_else(|_| "unknown".to_string());
    Ok(cipher_ver)
}

#[cfg(not(feature = "sqlcipher"))]
pub fn encrypt_database_file(
    _src: &Path,
    _dst: &Path,
    passphrase: &str,
) -> Result<String, StoreError> {
    let _ = derive_vault_key_from_passphrase(passphrase)
        .map_err(|e| StoreError::InvalidArg(e.to_string()))?;
    let _ = hex_encode(&[]);
    Err(StoreError::InvalidArg(
        "SQLCipher support is not compiled into this binary (default build keeps plaintext WAL for v5->v11 compatibility). Rebuild with `cargo build --release --features sqlcipher`, use `jeo-bot backup create --encrypt --passphrase-env <VAR>`, or configure Linux LUKS via `deploy/luks-setup.sh`.".to_string(),
    ))
}

pub fn verify_database_integrity(
    path: &Path,
    passphrase: Option<&str>,
) -> Result<(String, i64), StoreError> {
    if !path.is_file() {
        return Err(StoreError::InvalidArg(format!(
            "database not found: {}",
            path.display()
        )));
    }
    let key_hex = match passphrase.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => {
            if p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit()) {
                Some(p.to_ascii_lowercase())
            } else {
                let k = derive_vault_key_from_passphrase(p)
                    .map_err(|e| StoreError::InvalidArg(e.to_string()))?;
                Some(hex_encode(&k))
            }
        }
        None => resolve_env_db_key_hex()?,
    };
    let conn = open_db_connection_with_optional_key(path, key_hex.as_deref())?;
    let integrity: String = conn.query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
    let ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    if ver > SCHEMA_VERSION {
        return Err(StoreError::UnsupportedSchemaVersion(ver));
    }
    Ok((integrity, ver))
}

fn is_sqlite_lock_or_busy(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

/// Probes whether a SQLite database file is currently held with an active write lock.
/// R2-M4: Treats ONLY `SQLITE_BUSY` / `SQLITE_LOCKED` as actively locked so restoring
/// over a corrupt or garbage `state.db` succeeds cleanly.
pub fn check_db_not_locked(path: &Path) -> Result<(), StoreError> {
    if !path.is_file() {
        return Ok(());
    }
    let key_hex = resolve_env_db_key_hex()?;
    let conn = match open_db_connection_with_optional_key(path, key_hex.as_deref()) {
        Ok(c) => c,
        Err(StoreError::Sqlite(e)) if is_sqlite_lock_or_busy(&e) => {
            return Err(StoreError::InvalidArg(format!(
                "database '{}' is actively locked by a running process: {e}",
                path.display()
            )));
        }
        Err(StoreError::Sqlite(_)) => return Ok(()),
        Err(e) => return Err(e),
    };
    if let Err(e) = conn.execute_batch("PRAGMA busy_timeout = 100;") {
        if is_sqlite_lock_or_busy(&e) {
            return Err(StoreError::InvalidArg(format!(
                "database '{}' is actively locked by a running process: {e}",
                path.display()
            )));
        }
        return Ok(());
    }
    if let Err(e) = conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK;") {
        if is_sqlite_lock_or_busy(&e) {
            return Err(StoreError::InvalidArg(format!(
                "database '{}' is actively locked by a running process: {e}",
                path.display()
            )));
        }
        return Ok(());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlcipher_feature_gate_behavior() {
        let base =
            std::env::temp_dir().join(format!("jeo-w5a-db-{}", crate::random_hex(6).unwrap()));
        let home = BotHome::new(base.clone());
        std::fs::create_dir_all(&home.root).unwrap();
        let db = home.open_db().unwrap();
        drop(db);

        let st = db_encryption_status(&home);
        assert!(st.db_exists);
        assert!(st.db_header_plaintext_sqlite);
        assert!(!st.kg_db_encrypted);
        assert_eq!(st.schema_version, Some(SCHEMA_VERSION));

        // R2-M4: garbage/corrupt DB must NOT be reported as locked by check_db_not_locked.
        let garbage_db = base.join("garbage.db");
        std::fs::write(&garbage_db, b"this is definitely not a sqlite database").unwrap();
        assert!(check_db_not_locked(&garbage_db).is_ok());

        let out_enc = base.join("state.enc.db");
        let res =
            encrypt_database_file(&home.db_path(), &out_enc, "correct-horse-battery-staple-5a");
        if sqlcipher_compiled() {
            assert!(res.is_ok(), "sqlcipher encrypt failed: {res:?}");
            assert!(!file_has_sqlite_plaintext_header(&out_enc));
            let (integ, ver) =
                verify_database_integrity(&out_enc, Some("correct-horse-battery-staple-5a"))
                    .unwrap();
            assert_eq!(integ, "ok");
            assert_eq!(ver, SCHEMA_VERSION);
            // Opening without key must fail.
            assert!(verify_database_integrity(&out_enc, None).is_err());

            // M-11: Live BotHome::open_db() must honor JEO_BOT_DB_KEY (succeeds with right key, fails without/wrong)
            let enc_home_dir = base.join("enc_home");
            std::fs::create_dir_all(&enc_home_dir).unwrap();
            std::fs::copy(&out_enc, enc_home_dir.join("state.db")).unwrap();
            let enc_home = BotHome::new(enc_home_dir);
            let prev = std::env::var_os(DB_KEY_ENV_VAR);
            std::env::remove_var(DB_KEY_ENV_VAR);
            assert!(
                enc_home.open_db().is_err(),
                "encrypted DB must fail without key"
            );
            std::env::set_var(DB_KEY_ENV_VAR, "wrong-passphrase-must-fail-5a");
            assert!(
                enc_home.open_db().is_err(),
                "encrypted DB must fail with wrong key"
            );
            std::env::set_var(DB_KEY_ENV_VAR, "correct-horse-battery-staple-5a");
            let live_db = enc_home
                .open_db()
                .expect("encrypted DB must open with JEO_BOT_DB_KEY");
            assert!(live_db.list_artifacts(None, 10).is_ok());
            drop(live_db);
            match prev {
                Some(v) => std::env::set_var(DB_KEY_ENV_VAR, v),
                None => std::env::remove_var(DB_KEY_ENV_VAR),
            }
        } else {
            let err = res.unwrap_err().to_string();
            assert!(err.contains("--features sqlcipher"), "got: {err}");
        }
        let _ = fs::remove_dir_all(&base);
    }
}
