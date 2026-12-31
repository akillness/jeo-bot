//! D3: Atomic online SQLite backup / verify / restore (`jeo-bot backup`)
//! with optional AEAD passphrase encryption (`PBKDF2-HMAC-SHA256` + `HKDF-SHA256` +
//! `ChaCha20` + `HMAC-SHA256` via existing `jeo_bot_policy::vault_crypto`). Zero new Cargo deps.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    constant_time_eq, derive_vault_key_from_passphrase, hex_decode, pbkdf2_hmac_sha256, sha256_hex,
    vault_open, vault_seal, VAULT_PBKDF2_ITERATIONS,
};
use jeo_bot_store::{
    ensure_private_dir, now_iso, random_hex, verify_database_integrity, write_private_file,
    NewActivityEvent, SCHEMA_VERSION,
};
use jeo_bot_types::{BackupFileEntry, BackupManifest, BackupVerifyReport};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const BACKUP_PLAIN_MAGIC: &[u8; 8] = b"JEOBKP01";
const BACKUP_ENC_MAGIC: &[u8; 8] = b"JEOBKPE1";
const BACKUP_AAD: &[u8] = b"jeo-bot:backup:v1";
const MAX_BACKUP_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BACKUP_TOTAL_BYTES: usize = 256 * 1024 * 1024;

fn validate_backup_rel_path(rel: &str) -> Result<(), BotsError> {
    if rel.is_empty()
        || rel.len() > 512
        || rel.starts_with('/')
        || rel.ends_with('/')
        || rel.contains('\\')
        || rel.contains('\0')
        || rel.chars().any(char::is_control)
    {
        return Err(BotsError::InvalidArg(format!(
            "unsafe backup relative path '{rel}'"
        )));
    }
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(BotsError::InvalidArg(format!(
                "path traversal rejected in backup entry '{rel}'"
            )));
        }
    }
    Ok(())
}

fn compute_manifest_digest(files: &[BackupFileEntry], schema_version: i64) -> String {
    let mut lines = Vec::with_capacity(files.len() + 1);
    lines.push(format!("schema={schema_version}"));
    for f in files {
        lines.push(format!("{}:{}:{}", f.rel_path, f.size_bytes, f.sha256));
    }
    sha256_hex(lines.join("\n").as_bytes())
}

fn collect_tree_files(
    root: &Path,
    subdir: &str,
    out: &mut BTreeMap<String, Vec<u8>>,
    total_bytes: &mut usize,
) -> Result<(), BotsError> {
    let base = root.join(subdir);
    if !base.exists() && fs::symlink_metadata(&base).is_err() {
        return Ok(());
    }
    let meta = fs::symlink_metadata(&base)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(BotsError::InvalidArg(format!(
            "refusing symlinked backup source dir '{}'",
            base.display()
        )));
    }
    fn walk(
        dir: &Path,
        prefix: &str,
        out: &mut BTreeMap<String, Vec<u8>>,
        total_bytes: &mut usize,
    ) -> Result<(), BotsError> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let rel = format!("{prefix}/{name}");
            let meta = fs::symlink_metadata(&p)?;
            if meta.file_type().is_symlink() {
                continue; // skip symlinks safely
            }
            if meta.is_dir() {
                walk(&p, &rel, out, total_bytes)?;
            } else if meta.is_file() {
                if meta.len() > MAX_BACKUP_FILE_BYTES {
                    return Err(BotsError::InvalidArg(format!(
                        "backup file '{rel}' exceeds 64 MiB limit"
                    )));
                }
                let data = fs::read(&p)?;
                *total_bytes = total_bytes.saturating_add(data.len());
                if *total_bytes > MAX_BACKUP_TOTAL_BYTES {
                    return Err(BotsError::InvalidArg(
                        "backup total size exceeds 256 MiB limit".into(),
                    ));
                }
                validate_backup_rel_path(&rel)?;
                out.insert(rel, data);
            }
        }
        Ok(())
    }
    walk(&base, subdir, out, total_bytes)
}

fn encode_plain_archive(
    manifest: &BackupManifest,
    data_map: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<u8>, BotsError> {
    let manifest_bytes = serde_json::to_vec(manifest)?;
    let mut buf = Vec::with_capacity(12 + manifest_bytes.len());
    buf.extend_from_slice(BACKUP_PLAIN_MAGIC);
    buf.extend_from_slice(&(manifest_bytes.len() as u32).to_be_bytes());
    buf.extend_from_slice(&manifest_bytes);
    for entry in &manifest.files {
        let payload = data_map.get(&entry.rel_path).ok_or_else(|| {
            BotsError::InvalidArg(format!("missing payload for '{}'", entry.rel_path))
        })?;
        let rel_b = entry.rel_path.as_bytes();
        buf.extend_from_slice(&(rel_b.len() as u32).to_be_bytes());
        buf.extend_from_slice(rel_b);
        buf.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        buf.extend_from_slice(payload);
    }
    Ok(buf)
}

fn decode_plain_archive(
    raw: &[u8],
) -> Result<(BackupManifest, BTreeMap<String, Vec<u8>>), BotsError> {
    if raw.len() < 12 || &raw[0..8] != BACKUP_PLAIN_MAGIC {
        return Err(BotsError::InvalidArg(
            "invalid backup archive header".into(),
        ));
    }
    let m_len = u32::from_be_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    let mut pos = 12usize;
    if raw.len().saturating_sub(pos) < m_len {
        return Err(BotsError::InvalidArg("truncated backup manifest".into()));
    }
    let manifest: BackupManifest = serde_json::from_slice(&raw[pos..pos + m_len])
        .map_err(|e| BotsError::InvalidArg(format!("corrupt backup manifest JSON: {e}")))?;
    pos += m_len;
    let mut data_map = BTreeMap::new();
    for entry in &manifest.files {
        validate_backup_rel_path(&entry.rel_path)?;
        if raw.len().saturating_sub(pos) < 4 {
            return Err(BotsError::InvalidArg(
                "truncated backup entry path len".into(),
            ));
        }
        let r_len =
            u32::from_be_bytes([raw[pos], raw[pos + 1], raw[pos + 2], raw[pos + 3]]) as usize;
        pos += 4;
        if raw.len().saturating_sub(pos) < r_len + 8 {
            return Err(BotsError::InvalidArg(
                "truncated backup entry header".into(),
            ));
        }
        let rel = std::str::from_utf8(&raw[pos..pos + r_len])
            .map_err(|_| BotsError::InvalidArg("non-UTF-8 backup entry path".into()))?
            .to_string();
        pos += r_len;
        validate_backup_rel_path(&rel)?;
        if rel != entry.rel_path {
            return Err(BotsError::InvalidArg(format!(
                "backup manifest entry order mismatch ('{rel}' != '{}')",
                entry.rel_path
            )));
        }
        let d_len = u64::from_be_bytes([
            raw[pos],
            raw[pos + 1],
            raw[pos + 2],
            raw[pos + 3],
            raw[pos + 4],
            raw[pos + 5],
            raw[pos + 6],
            raw[pos + 7],
        ]) as usize;
        pos += 8;
        if raw.len().saturating_sub(pos) < d_len {
            return Err(BotsError::InvalidArg(
                "truncated backup entry payload".into(),
            ));
        }
        let bytes = raw[pos..pos + d_len].to_vec();
        pos += d_len;
        data_map.insert(rel, bytes);
    }
    if pos != raw.len() {
        return Err(BotsError::InvalidArg(
            "unexpected trailing bytes in backup archive".into(),
        ));
    }
    Ok((manifest, data_map))
}

fn seal_backup(plain: &[u8], passphrase: &str) -> Result<Vec<u8>, BotsError> {
    let _ = derive_vault_key_from_passphrase(passphrase)
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
    let salt_v = hex_decode(&random_hex(32)?).expect("valid random hex");
    let nonce_v = hex_decode(&random_hex(32)?).expect("valid random hex");
    let mut salt = [0u8; 32];
    let mut nonce = [0u8; 32];
    salt.copy_from_slice(&salt_v);
    nonce.copy_from_slice(&nonce_v);
    let dk = pbkdf2_hmac_sha256(
        passphrase.trim().as_bytes(),
        &salt,
        VAULT_PBKDF2_ITERATIONS,
        32,
    );
    let mut key = [0u8; 32];
    key.copy_from_slice(&dk);
    let sealed = vault_seal(&key, &nonce, BACKUP_AAD, plain);
    let mut out = Vec::with_capacity(8 + 32 + sealed.len());
    out.extend_from_slice(BACKUP_ENC_MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&sealed);
    Ok(out)
}

fn open_backup_bytes(raw: &[u8], passphrase: Option<&str>) -> Result<(bool, Vec<u8>), BotsError> {
    if raw.len() >= 8 && &raw[0..8] == BACKUP_ENC_MAGIC {
        let Some(pass) = passphrase.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(BotsError::InvalidArg(
                "backup is encrypted; pass --passphrase-env <VAR>".into(),
            ));
        };
        if raw.len() < 40 {
            return Err(BotsError::InvalidArg("truncated encrypted backup".into()));
        }
        let salt = &raw[8..40];
        let dk = pbkdf2_hmac_sha256(pass.as_bytes(), salt, VAULT_PBKDF2_ITERATIONS, 32);
        let mut key = [0u8; 32];
        key.copy_from_slice(&dk);
        let plain = vault_open(&key, BACKUP_AAD, &raw[40..])
            .map_err(|e| BotsError::InvalidArg(format!("backup decryption failed: {e}")))?;
        Ok((true, plain))
    } else if raw.len() >= 8 && &raw[0..8] == BACKUP_PLAIN_MAGIC {
        Ok((false, raw.to_vec()))
    } else {
        Err(BotsError::InvalidArg(
            "unrecognized backup archive magic".into(),
        ))
    }
}

pub type ParsedBackupArchive = (BackupManifest, BTreeMap<String, Vec<u8>>);

pub fn backup_verify_file(
    archive_path: &Path,
    passphrase: Option<&str>,
) -> Result<(BackupVerifyReport, Option<ParsedBackupArchive>), BotsError> {
    let meta = fs::symlink_metadata(archive_path)
        .map_err(|e| BotsError::InvalidArg(format!("backup not readable: {e}")))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(BotsError::InvalidArg(
            "backup archive must be a regular non-symlink file".into(),
        ));
    }
    let raw = fs::read(archive_path)?;
    let (encrypted, plain) = open_backup_bytes(&raw, passphrase)?;
    let (manifest, data_map) = decode_plain_archive(&plain)?;
    let mut errors = Vec::new();
    let expected_manifest_sha = compute_manifest_digest(&manifest.files, manifest.schema_version);
    if !constant_time_eq(
        manifest.manifest_sha256.as_bytes(),
        expected_manifest_sha.as_bytes(),
    ) {
        errors.push("manifest SHA-256 mismatch".to_string());
    }
    for entry in &manifest.files {
        match data_map.get(&entry.rel_path) {
            None => errors.push(format!("missing file '{}'", entry.rel_path)),
            Some(bytes) => {
                if bytes.len() as u64 != entry.size_bytes {
                    errors.push(format!("size mismatch for '{}'", entry.rel_path));
                }
                let actual = sha256_hex(bytes);
                if !constant_time_eq(actual.as_bytes(), entry.sha256.as_bytes()) {
                    errors.push(format!("SHA-256 mismatch for '{}'", entry.rel_path));
                }
            }
        }
    }
    let mut db_integrity = "missing".to_string();
    if let Some(state_bytes) = data_map.get("state.db") {
        let tmp_dir = std::env::temp_dir().join(format!("jeo-bkp-vfy-{}", random_hex(6)?));
        ensure_private_dir(&tmp_dir)?;
        let tmp_db = tmp_dir.join("state.db");
        let check = write_private_file(&tmp_db, state_bytes)
            .and_then(|_| verify_database_integrity(&tmp_db, None));
        let _ = fs::remove_dir_all(&tmp_dir);
        match check {
            Ok((integ, _)) => {
                db_integrity = integ.clone();
                if integ != "ok" {
                    errors.push(format!("state.db integrity_check={integ}"));
                }
            }
            Err(e) => {
                db_integrity = "error".to_string();
                errors.push(format!("state.db verify failed: {e}"));
            }
        }
    }
    let ok = errors.is_empty();
    let report = BackupVerifyReport {
        ok,
        path: archive_path.to_string_lossy().to_string(),
        encrypted,
        file_count: manifest.files.len(),
        schema_version: manifest.schema_version,
        manifest_sha256: manifest.manifest_sha256.clone(),
        db_integrity,
        errors,
    };
    Ok((report, ok.then_some((manifest, data_map))))
}

impl BotOrchestrator {
    pub fn backup_create(
        &self,
        out_path: &Path,
        encrypt: bool,
        passphrase: Option<&str>,
    ) -> Result<BackupManifest, BotsError> {
        if out_path.exists() || fs::symlink_metadata(out_path).is_ok() {
            let meta = fs::symlink_metadata(out_path)?;
            if meta.file_type().is_symlink() || meta.is_dir() {
                return Err(BotsError::InvalidArg(
                    "refusing symlink or directory backup destination".into(),
                ));
            }
        }
        if encrypt
            && passphrase
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
        {
            return Err(BotsError::InvalidArg(
                "--encrypt requires --passphrase-env <VAR>".into(),
            ));
        }
        let stage = std::env::temp_dir().join(format!("jeo-bkp-stage-{}", random_hex(6)?));
        ensure_private_dir(&stage)?;
        let res = (|| -> Result<BackupManifest, BotsError> {
            let mut data_map = BTreeMap::new();
            let mut total_bytes = 0usize;

            let db_path = self.home.db_path();
            if db_path.is_file() {
                let db = self.home.open_db()?;
                let snap = stage.join("state.db");
                db.vacuum_into(&snap)?;
                drop(db);
                let bytes = fs::read(&snap)?;
                total_bytes = total_bytes.saturating_add(bytes.len());
                data_map.insert("state.db".to_string(), bytes);
            }
            let kg_path = self.home.kg_db_path();
            if kg_path.is_file() {
                if let Ok(kg) = self.open_kg() {
                    let snap = stage.join("kg.db");
                    if kg.vacuum_into(&snap).is_ok() {
                        drop(kg);
                        let bytes = fs::read(&snap)?;
                        total_bytes = total_bytes.saturating_add(bytes.len());
                        data_map.insert("kg.db".to_string(), bytes);
                    }
                }
            }
            for sub in ["bots", "spaces", "goals"] {
                collect_tree_files(&self.home.root, sub, &mut data_map, &mut total_bytes)?;
            }

            let files: Vec<BackupFileEntry> = data_map
                .iter()
                .map(|(rel, bytes)| BackupFileEntry {
                    rel_path: rel.clone(),
                    size_bytes: bytes.len() as u64,
                    sha256: sha256_hex(bytes),
                })
                .collect();
            let manifest_sha256 = compute_manifest_digest(&files, SCHEMA_VERSION);
            let manifest = BackupManifest {
                version: 1,
                created_at: now_iso(),
                schema_version: SCHEMA_VERSION,
                encrypted: encrypt,
                files,
                manifest_sha256,
            };
            let plain = encode_plain_archive(&manifest, &data_map)?;
            let final_bytes = if encrypt {
                seal_backup(&plain, passphrase.unwrap())?
            } else {
                plain
            };
            write_private_file(out_path, &final_bytes)?;
            if let Ok(db) = self.home.open_db() {
                let _ = db.append_activity_log(&NewActivityEvent {
                    space_slug: None,
                    bot_slug: None,
                    actor: "owner".to_string(),
                    category: "backup".to_string(),
                    action: "create".to_string(),
                    provenance_tier: "user_direct".to_string(),
                    safety_verdict: "allow".to_string(),
                    summary: format!(
                        "created {} backup ({} files) sha256={}",
                        if encrypt { "encrypted" } else { "plain" },
                        manifest.files.len(),
                        &manifest.manifest_sha256[..12]
                    ),
                    receipt_hash: Some(manifest.manifest_sha256.clone()),
                });
            }
            Ok(manifest)
        })();
        let _ = fs::remove_dir_all(&stage);
        res
    }

    pub fn backup_verify(
        &self,
        archive_path: &Path,
        passphrase: Option<&str>,
    ) -> Result<BackupVerifyReport, BotsError> {
        Ok(backup_verify_file(archive_path, passphrase)?.0)
    }

    pub fn backup_restore(
        &self,
        archive_path: &Path,
        target_dir: &Path,
        passphrase: Option<&str>,
        force_nonempty: bool,
        confirm_live_overwrite: bool,
    ) -> Result<BackupVerifyReport, BotsError> {
        let (report, parsed) = backup_verify_file(archive_path, passphrase)?;
        let Some((_manifest, data_map)) = parsed else {
            return Err(BotsError::InvalidArg(format!(
                "backup verification failed: {}",
                report.errors.join("; ")
            )));
        };
        if target_dir.exists() || fs::symlink_metadata(target_dir).is_ok() {
            let meta = fs::symlink_metadata(target_dir)?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(BotsError::InvalidArg(
                    "restore target must be a real non-symlink directory".into(),
                ));
            }
            let canon_target = fs::canonicalize(target_dir)?;
            let canon_live =
                fs::canonicalize(&self.home.root).unwrap_or_else(|_| self.home.root.clone());
            if canon_target == canon_live && !confirm_live_overwrite {
                return Err(BotsError::InvalidArg(
                    "refusing to overwrite live JEO_BOT_HOME without --confirm-live-overwrite"
                        .into(),
                ));
            }
            let has_entries = fs::read_dir(target_dir)?.next().is_some();
            if has_entries && !force_nonempty && canon_target != canon_live {
                return Err(BotsError::InvalidArg(
                    "restore target directory is non-empty; use a fresh dir or pass --force-nonempty".into(),
                ));
            }
        } else {
            ensure_private_dir(target_dir)?;
        }
        let canon_target: PathBuf = fs::canonicalize(target_dir)?;
        for (rel, bytes) in &data_map {
            validate_backup_rel_path(rel)?;
            let mut cur = canon_target.clone();
            let segs: Vec<&str> = rel.split('/').collect();
            for (idx, seg) in segs.iter().enumerate() {
                cur.push(seg);
                let is_leaf = idx + 1 == segs.len();
                if let Ok(m) = fs::symlink_metadata(&cur) {
                    if m.file_type().is_symlink() {
                        return Err(BotsError::InvalidArg(format!(
                            "refusing symlink at restore path '{}'",
                            cur.display()
                        )));
                    }
                } else if !is_leaf {
                    ensure_private_dir(&cur)?;
                }
            }
            write_private_file(&cur, bytes)?;
        }
        Ok(report)
    }
}
