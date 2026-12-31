//! D3: Atomic online SQLite backup / verify / restore (`jeo-bot backup`)
//! with optional AEAD passphrase encryption (`PBKDF2-HMAC-SHA256` + `HKDF-SHA256` +
//! `ChaCha20` + `HMAC-SHA256` via existing `jeo_bot_policy::vault_crypto`). Zero new Cargo deps.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    constant_time_eq, derive_vault_key_from_passphrase, hex_decode, pbkdf2_hmac_sha256, sha256_hex,
    vault_open, vault_seal, VAULT_PBKDF2_ITERATIONS,
};
use jeo_bot_store::{
    check_db_not_locked, ensure_private_dir, now_iso, random_hex, verify_database_integrity,
    write_private_file, NewActivityEvent, ACTIVITY_HEAD_FILE_NAME, ACTIVITY_KEY_FILE_NAME,
    SCHEMA_VERSION,
};
use jeo_bot_types::{BackupFileEntry, BackupManifest, BackupVerifyReport};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const BACKUP_PLAIN_MAGIC: &[u8; 8] = b"JEOBKP01";
const BACKUP_ENC_MAGIC: &[u8; 8] = b"JEOBKPE1";
const BACKUP_AAD: &[u8] = b"jeo-bot:backup:v1";
const MAX_BACKUP_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BACKUP_TOTAL_BYTES: usize = 256 * 1024 * 1024;

const BACKUP_EXCLUDED_BASE: &[&str] = &[
    "credentials.json",
    "accounts.json",
    "vault.enc",
    "vault.key",
    "vault.salt",
    "router.json",
    "daemon.token",
    "webhook-secrets.json",
];

const SQLITE_SIDECAR_FILES: &[&str] = &[
    "state.db-wal",
    "state.db-shm",
    "state.db-journal",
    "kg.db-wal",
    "kg.db-shm",
    "kg.db-journal",
];

fn write_private_file_exclusive(path: &Path, bytes: &[u8]) -> Result<(), BotsError> {
    let resolved = jeo_bot_store::resolve_writable_output_path(path)?;
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&resolved)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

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

fn compute_manifest_digest(
    version: u32,
    created_at: &str,
    encrypted: bool,
    schema_version: i64,
    files: &[BackupFileEntry],
) -> String {
    let mut lines = Vec::with_capacity(files.len() + 4);
    lines.push(format!("version={version}"));
    lines.push(format!("created_at={created_at}"));
    lines.push(format!("encrypted={encrypted}"));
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
    skipped: &mut Vec<String>,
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
        skipped: &mut Vec<String>,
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
                skipped.push(format!("{rel} (symlink)"));
                continue;
            }
            if meta.is_dir() {
                walk(&p, &rel, out, skipped, total_bytes)?;
            } else if meta.is_file() {
                // M-5: Skip oversized or unsafe-named user files cleanly instead of aborting backup.
                if validate_backup_rel_path(&rel).is_err() {
                    skipped.push(format!("{rel} (unsafe_name)"));
                    continue;
                }
                if meta.len() > MAX_BACKUP_FILE_BYTES {
                    skipped.push(format!("{rel} (exceeds_64mib)"));
                    continue;
                }
                let data = fs::read(&p)?;
                *total_bytes = total_bytes.saturating_add(data.len());
                if *total_bytes > MAX_BACKUP_TOTAL_BYTES {
                    return Err(BotsError::InvalidArg(
                        "backup total size exceeds 256 MiB limit".into(),
                    ));
                }
                out.insert(rel, data);
            }
        }
        Ok(())
    }
    walk(&base, subdir, out, skipped, total_bytes)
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
    let mut notes = Vec::new();
    if manifest.encrypted != encrypted {
        errors.push(format!(
            "manifest encrypted flag ({}) does not match archive framing ({encrypted})",
            manifest.encrypted
        ));
    }
    let expected_manifest_sha = compute_manifest_digest(
        manifest.version,
        &manifest.created_at,
        manifest.encrypted,
        manifest.schema_version,
        &manifest.files,
    );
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
    } else {
        // M-5: Missing state.db MUST fail backup verification.
        errors.push("missing required file 'state.db'".to_string());
    }
    if let Some(kg_bytes) = data_map.get("kg.db") {
        let tmp_dir = std::env::temp_dir().join(format!("jeo-bkp-kgv-{}", random_hex(6)?));
        ensure_private_dir(&tmp_dir)?;
        let tmp_kg = tmp_dir.join("kg.db");
        let check = write_private_file(&tmp_kg, kg_bytes)
            .and_then(|_| verify_database_integrity(&tmp_kg, None));
        let _ = fs::remove_dir_all(&tmp_dir);
        match check {
            Ok((integ, _)) if integ == "ok" => {}
            Ok((integ, _)) => errors.push(format!("kg.db integrity_check={integ}")),
            Err(e) => errors.push(format!("kg.db verify failed: {e}")),
        }
    }
    if !encrypted && !data_map.contains_key(ACTIVITY_KEY_FILE_NAME) {
        notes.push(
            "plaintext backup omits activity.key/activity-head.json; use --encrypt to preserve activity verify-chain across restores".to_string(),
        );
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
        excluded_files: manifest.excluded_files.clone(),
        skipped_files: manifest.skipped_files.clone(),
        notes,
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
        self.backup_create_with_options(out_path, encrypt, passphrase, false)
    }

    pub fn backup_create_with_options(
        &self,
        out_path: &Path,
        encrypt: bool,
        passphrase: Option<&str>,
        exclusive: bool,
    ) -> Result<BackupManifest, BotsError> {
        if out_path.exists() || fs::symlink_metadata(out_path).is_ok() {
            let meta = fs::symlink_metadata(out_path)?;
            if meta.file_type().is_symlink() || meta.is_dir() {
                return Err(BotsError::InvalidArg(
                    "refusing symlink or directory backup destination".into(),
                ));
            }
            if exclusive {
                return Err(BotsError::InvalidArg(format!(
                    "backup destination '{}' already exists",
                    out_path.display()
                )));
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
        // R2-L5: Fail cleanly if required state.db is missing before creating staging/archive.
        let db_path = self.home.db_path();
        match fs::symlink_metadata(&db_path) {
            Ok(meta) if !meta.file_type().is_symlink() && meta.is_file() => {}
            _ => {
                return Err(BotsError::InvalidArg(format!(
                    "cannot create backup: required state.db not found at '{}'",
                    db_path.display()
                )));
            }
        }
        let stage = std::env::temp_dir().join(format!("jeo-bkp-stage-{}", random_hex(6)?));
        ensure_private_dir(&stage)?;
        let res = (|| -> Result<BackupManifest, BotsError> {
            let mut data_map = BTreeMap::new();
            let mut skipped_files = Vec::new();
            let mut total_bytes = 0usize;

            let db = self.home.open_db()?;
            let snap = stage.join("state.db");
            db.vacuum_into(&snap)?;
            drop(db);
            let bytes = fs::read(&snap)?;
            total_bytes = total_bytes.saturating_add(bytes.len());
            data_map.insert("state.db".to_string(), bytes);
            let kg_path = self.home.kg_db_path();
            if kg_path.is_file() {
                // M-5: Propagate kg.db open/backup corruption errors instead of swallowing them.
                let kg = self.open_kg()?;
                let snap = stage.join("kg.db");
                kg.vacuum_into(&snap)?;
                drop(kg);
                let bytes = fs::read(&snap)?;
                total_bytes = total_bytes.saturating_add(bytes.len());
                data_map.insert("kg.db".to_string(), bytes);
            }
            // M-4: Include activity.key and activity-head.json inside encrypted backups so
            // restored encrypted homes pass `activity verify-chain` immediately.
            let mut excluded_files: Vec<String> = BACKUP_EXCLUDED_BASE
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            if encrypt {
                for name in [ACTIVITY_KEY_FILE_NAME, ACTIVITY_HEAD_FILE_NAME] {
                    let p = self.home.root.join(name);
                    if let Ok(meta) = fs::symlink_metadata(&p) {
                        if !meta.file_type().is_symlink() && meta.is_file() {
                            let bytes = fs::read(&p)?;
                            total_bytes = total_bytes.saturating_add(bytes.len());
                            data_map.insert(name.to_string(), bytes);
                        }
                    }
                }
            } else {
                excluded_files.push(ACTIVITY_KEY_FILE_NAME.to_string());
                excluded_files.push(ACTIVITY_HEAD_FILE_NAME.to_string());
            }
            for sub in ["bots", "spaces", "goals"] {
                collect_tree_files(
                    &self.home.root,
                    sub,
                    &mut data_map,
                    &mut skipped_files,
                    &mut total_bytes,
                )?;
            }

            let files: Vec<BackupFileEntry> = data_map
                .iter()
                .map(|(rel, bytes)| BackupFileEntry {
                    rel_path: rel.clone(),
                    size_bytes: bytes.len() as u64,
                    sha256: sha256_hex(bytes),
                })
                .collect();
            let created_at = now_iso();
            let version = 1u32;
            let manifest_sha256 =
                compute_manifest_digest(version, &created_at, encrypt, SCHEMA_VERSION, &files);
            let manifest = BackupManifest {
                version,
                created_at,
                schema_version: SCHEMA_VERSION,
                encrypted: encrypt,
                files,
                excluded_files,
                skipped_files,
                manifest_sha256,
            };
            let plain = encode_plain_archive(&manifest, &data_map)?;
            let final_bytes = if encrypt {
                seal_backup(&plain, passphrase.unwrap())?
            } else {
                plain
            };
            if exclusive {
                write_private_file_exclusive(out_path, &final_bytes)?;
            } else {
                write_private_file(out_path, &final_bytes)?;
            }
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
        let (mut report, parsed) = backup_verify_file(archive_path, passphrase)?;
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

        // H-1: Refuse restore while a live jeo-host UDS listener or DB write lock is active.
        #[cfg(unix)]
        {
            let sock = canon_target.join("run/jeo-host.sock");
            if fs::symlink_metadata(&sock).is_ok()
                && std::os::unix::net::UnixStream::connect(&sock).is_ok()
            {
                return Err(BotsError::InvalidArg(
                    "refusing restore while live jeo-host UDS socket is active; stop jeo-host first"
                        .into(),
                ));
            }
        }
        for db_name in ["state.db", "kg.db"] {
            let p = canon_target.join(db_name);
            if p.is_file() {
                check_db_not_locked(&p)?;
            }
        }

        // R2-M4: Stage restore files INSIDE the target directory (works even when the
        // target's parent directory is read-only, e.g. systemd /var/lib or Compose /data).
        let stage = canon_target.join(format!(".jeo-restore-staging-{}", random_hex(6)?));
        ensure_private_dir(&stage)?;
        let res = (|| -> Result<BackupVerifyReport, BotsError> {
            for (rel, bytes) in &data_map {
                validate_backup_rel_path(rel)?;
                let mut cur = stage.clone();
                let segs: Vec<&str> = rel.split('/').collect();
                for (idx, seg) in segs.iter().enumerate() {
                    cur.push(seg);
                    if idx + 1 < segs.len() {
                        ensure_private_dir(&cur)?;
                    }
                }
                write_private_file(&cur, bytes)?;
            }
            if stage.join("state.db").is_file() {
                let (integ, _) = verify_database_integrity(&stage.join("state.db"), None)?;
                if integ != "ok" {
                    return Err(BotsError::InvalidArg(format!(
                        "staged state.db integrity check failed: {integ}"
                    )));
                }
            }
            if stage.join("kg.db").is_file() {
                let (integ, _) = verify_database_integrity(&stage.join("kg.db"), None)?;
                if integ != "ok" {
                    return Err(BotsError::InvalidArg(format!(
                        "staged kg.db integrity check failed: {integ}"
                    )));
                }
            }

            // H-1: Explicitly unlink stale SQLite WAL/SHM/journal sidecars BEFORE swapping DBs in.
            for sidecar in SQLITE_SIDECAR_FILES {
                let sp = canon_target.join(sidecar);
                if let Ok(meta) = fs::symlink_metadata(&sp) {
                    if meta.file_type().is_symlink() {
                        return Err(BotsError::InvalidArg(format!(
                            "refusing symlink at SQLite sidecar path '{}'",
                            sp.display()
                        )));
                    }
                    fs::remove_file(&sp)?;
                }
            }

            // Swap staged files atomically into target directory.
            for rel in data_map.keys() {
                validate_backup_rel_path(rel)?;
                let src = stage.join(rel);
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
                if fs::rename(&src, &cur).is_err() {
                    let bytes = fs::read(&src)?;
                    write_private_file(&cur, &bytes)?;
                }
            }

            // H-1: Verify PRAGMA integrity_check on the ACTUAL restored target DBs.
            let target_state = canon_target.join("state.db");
            if target_state.is_file() {
                let (integ, _) = verify_database_integrity(&target_state, None)?;
                report.db_integrity = integ.clone();
                if integ != "ok" {
                    return Err(BotsError::InvalidArg(format!(
                        "restored target state.db integrity check failed: {integ}"
                    )));
                }
            }
            let target_kg = canon_target.join("kg.db");
            if target_kg.is_file() {
                let (integ, _) = verify_database_integrity(&target_kg, None)?;
                if integ != "ok" {
                    return Err(BotsError::InvalidArg(format!(
                        "restored target kg.db integrity check failed: {integ}"
                    )));
                }
            }
            if !report.encrypted {
                // R2-L6: Warn explicitly on plaintext restore that activity.key/head were excluded.
                let warn = "plaintext restore omits activity.key/activity-head.json; if this home already logged activity entries, `jeo-bot activity verify-chain` may report TAMPERED/mismatch (use --encrypt to preserve the chain)".to_string();
                if !report
                    .notes
                    .iter()
                    .any(|n| n.contains("activity verify-chain") || n.contains("verify-chain"))
                {
                    report.notes.push(warn);
                }
            }
            Ok(report)
        })();
        let _ = fs::remove_dir_all(&stage);
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArtifactCreateRequest;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::ArtifactFormat;

    #[test]
    fn wave5a_pass2_backup_h1_m4_m5_l7_regressions() {
        let base = std::env::temp_dir().join(format!("jeo-bkp-p2-{}", random_hex(6).unwrap()));
        let home_dir = base.join("home");
        ensure_private_dir(&home_dir).unwrap();
        let home = BotHome::new(home_dir.clone());
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();

        // Seed an artifact and an activity log entry.
        let art = orch
            .artifact_create(ArtifactCreateRequest {
                space_slug: "main",
                bot_slug: None,
                title: "keep me",
                format: ArtifactFormat::Markdown,
                language: None,
                content: "# Keep Me",
                note: None,
                actor: "owner",
            })
            .unwrap();

        // M-5: file with backslash in name is skipped cleanly instead of aborting backup.
        let bad_dir = home_dir.join("spaces/main");
        ensure_private_dir(&bad_dir).unwrap();
        fs::write(bad_dir.join("weird\\name.txt"), b"skip me").unwrap();

        let plain_bkp = base.join("plain.jeobkp");
        let manifest = orch.backup_create(&plain_bkp, false, None).unwrap();
        assert!(
            manifest
                .skipped_files
                .iter()
                .any(|s| s.contains("weird\\name.txt")),
            "expected backslash file in skipped_files: {:?}",
            manifest.skipped_files
        );
        assert!(
            manifest
                .excluded_files
                .iter()
                .any(|s| s == ACTIVITY_KEY_FILE_NAME),
            "plaintext backup must report excluded activity.key"
        );

        // M-4: Encrypted backup preserves activity.key + activity-head.json so restored encrypted home passes activity verify-chain!
        let enc_bkp = base.join("enc.jeobkp.enc");
        let pass = "strong-test-passphrase-wave5a";
        let _enc_m = orch.backup_create(&enc_bkp, true, Some(pass)).unwrap();
        let enc_target = base.join("enc_restored");
        let _vr = orch
            .backup_restore(&enc_bkp, &enc_target, Some(pass), false, false)
            .unwrap();
        let restored_orch = BotOrchestrator::new(BotHome::new(enc_target));
        let chain = restored_orch.activity_verify_chain().unwrap();
        assert!(
            chain.ok,
            "M-4 encrypted restore activity chain failed: {chain:?}"
        );

        // H-1: Create a non-empty leftover state.db-wal then restore over live home.
        let db = home.open_db().unwrap();
        db.append_activity_log(&NewActivityEvent {
            space_slug: Some("main".into()),
            bot_slug: None,
            actor: "owner".into(),
            category: "test".into(),
            action: "wal_dirty".into(),
            provenance_tier: "user_direct".into(),
            safety_verdict: "allow".into(),
            summary: "write extra wal data".into(),
            receipt_hash: None,
        })
        .unwrap();
        // Deliberately write extra garbage bytes to state.db-wal simulating mismatched WAL!
        drop(db);
        fs::write(home_dir.join("state.db-wal"), vec![0xAAu8; 8192]).unwrap();

        let restored = orch
            .backup_restore(&plain_bkp, &home_dir, None, true, true)
            .unwrap();
        assert_eq!(restored.db_integrity, "ok");
        assert!(
            !home_dir.join("state.db-wal").exists()
                || fs::metadata(home_dir.join("state.db-wal")).unwrap().len() == 0
        );
        let arts = orch.artifact_list(None, 20).unwrap();
        assert_eq!(arts.len(), 1);
        assert_eq!(arts[0].id, art.artifact.id);

        // L-7: Tampering created_at in plaintext archive manifest MUST fail backup_verify.
        let mut raw = fs::read(&plain_bkp).unwrap();
        let m_len = u32::from_be_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
        let mut m_val: serde_json::Value = serde_json::from_slice(&raw[12..12 + m_len]).unwrap();
        m_val["created_at"] = serde_json::json!("2099-01-01T00:00:00Z");
        let new_m = serde_json::to_vec(&m_val).unwrap();
        let mut tampered = Vec::new();
        tampered.extend_from_slice(&raw[0..8]);
        tampered.extend_from_slice(&(new_m.len() as u32).to_be_bytes());
        tampered.extend_from_slice(&new_m);
        tampered.extend_from_slice(&raw[12 + m_len..]);
        let bad_bkp = base.join("tampered_ts.jeobkp");
        fs::write(&bad_bkp, &tampered).unwrap();
        let bad_v = backup_verify_file(&bad_bkp, None).unwrap().0;
        assert!(!bad_v.ok, "L-7 expected tampered created_at to fail");
        raw.clear();

        // M-5: Missing state.db fails backup_verify.
        let mut no_db_map = BTreeMap::new();
        no_db_map.insert("bots/a.txt".to_string(), b"hi".to_vec());
        let no_db_files = vec![BackupFileEntry {
            rel_path: "bots/a.txt".into(),
            size_bytes: 2,
            sha256: sha256_hex(b"hi"),
        }];
        let nd_ts = now_iso();
        let nd_sha = compute_manifest_digest(1, &nd_ts, false, SCHEMA_VERSION, &no_db_files);
        let nd_manifest = BackupManifest {
            version: 1,
            created_at: nd_ts,
            schema_version: SCHEMA_VERSION,
            encrypted: false,
            files: no_db_files,
            excluded_files: vec![],
            skipped_files: vec![],
            manifest_sha256: nd_sha,
        };
        let nd_bytes = encode_plain_archive(&nd_manifest, &no_db_map).unwrap();
        let nd_path = base.join("nodb.jeobkp");
        fs::write(&nd_path, nd_bytes).unwrap();
        let nd_v = backup_verify_file(&nd_path, None).unwrap().0;
        assert!(!nd_v.ok, "M-5 expected missing state.db to fail verify");

        // M-5: Corrupted kg.db fails backup_create instead of swallowing error.
        fs::write(home_dir.join("kg.db"), b"NOT A SQLITE DATABASE AT ALL").unwrap();
        assert!(orch
            .backup_create(&base.join("corruptkg.jeobkp"), false, None)
            .is_err());
        let _ = fs::remove_file(home_dir.join("kg.db"));

        // R2-L5: backup_create fails cleanly when state.db is missing (never creates 0-file archive).
        let empty_home = BotOrchestrator::new(BotHome::new(base.join("empty_home")));
        fs::create_dir_all(&empty_home.home.root).unwrap();
        let empty_out = base.join("empty.jeobkp");
        assert!(empty_home.backup_create(&empty_out, false, None).is_err());
        assert!(!empty_out.exists());

        // R2-M4: Restoring over garbage/corrupt live state.db succeeds with --confirm-live-overwrite.
        fs::write(home_dir.join("state.db"), b"GARBAGE NOT A SQLITE DB").unwrap();
        let r_garbage = orch
            .backup_restore(&plain_bkp, &home_dir, None, true, true)
            .unwrap();
        assert_eq!(r_garbage.db_integrity, "ok");
        // R2-L6: Plaintext restore reports activity-chain warning note.
        assert!(
            r_garbage
                .notes
                .iter()
                .any(|n| n.contains("activity.key") && n.contains("verify-chain")),
            "expected R2-L6 warning note, got {:?}",
            r_garbage.notes
        );

        // R2-M4: Restore succeeds when target's parent directory is read-only (0555).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ro_parent = base.join("ro_parent");
            let writable_target = ro_parent.join("target");
            ensure_private_dir(&writable_target).unwrap();
            fs::set_permissions(&ro_parent, fs::Permissions::from_mode(0o555)).unwrap();
            let ro_res = orch.backup_restore(&plain_bkp, &writable_target, None, false, false);
            let _ = fs::set_permissions(&ro_parent, fs::Permissions::from_mode(0o755));
            let ro_rep = ro_res.expect("R2-M4 restore must succeed with 0555 parent dir");
            assert_eq!(ro_rep.db_integrity, "ok");
        }

        let _ = fs::remove_dir_all(&base);
    }
}
