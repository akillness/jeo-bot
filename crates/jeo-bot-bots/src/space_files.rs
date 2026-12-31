//! D5: Managed per-Space `Your files` vault under `$JEO_BOT_HOME/spaces/<slug>/files/`.
//!
//! Enforces strict path-traversal rejection, symlink refusal on every component, 10 MiB cap,
//! MIME allowlist check, SHA-256 integrity recording, and safe private permissions.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    infer_safe_mime_type, sha256_hex, validate_bot_slug, validate_space_file_rel_path,
    MAX_SPACE_FILE_BYTES,
};
use jeo_bot_store::{
    ensure_private_dir, now_iso, random_hex, write_private_file, NewActivityEvent,
};
use jeo_bot_types::SpaceFileRecord;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

fn validate_space_files_dir(
    home_root: &Path,
    space_slug: &str,
    create_if_missing: bool,
) -> Result<Option<PathBuf>, BotsError> {
    validate_bot_slug(space_slug)
        .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
    let spaces_dir = home_root.join("spaces");
    let space_dir = spaces_dir.join(space_slug);
    let files_dir = space_dir.join("files");

    for dir in [&spaces_dir, &space_dir, &files_dir] {
        match fs::symlink_metadata(dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(BotsError::InvalidArg(format!(
                        "refusing symlink or non-directory vault path '{}'",
                        dir.display()
                    )));
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if !create_if_missing {
                    return Ok(None);
                }
                ensure_private_dir(dir)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    let canon_home = fs::canonicalize(home_root).unwrap_or_else(|_| home_root.to_path_buf());
    let canon_files = fs::canonicalize(&files_dir)?;
    if !canon_files.starts_with(&canon_home) {
        return Err(BotsError::InvalidArg(
            "space files directory escapes JEO_BOT_HOME".into(),
        ));
    }
    Ok(Some(canon_files))
}

fn ensure_no_symlink_segments(
    root: &Path,
    rel_path: &str,
    create_parents: bool,
) -> Result<PathBuf, BotsError> {
    let mut cur = root.to_path_buf();
    let segs: Vec<&str> = rel_path.split('/').collect();
    for (idx, seg) in segs.iter().enumerate() {
        cur.push(seg);
        let is_leaf = idx + 1 == segs.len();
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(BotsError::InvalidArg(format!(
                        "refusing symlink in space file vault: '{rel_path}'"
                    )));
                }
                if is_leaf && !meta.is_file() {
                    return Err(BotsError::InvalidArg(format!(
                        "target path is not a regular file: '{rel_path}'"
                    )));
                }
                if !is_leaf && !meta.is_dir() {
                    return Err(BotsError::InvalidArg(format!(
                        "parent component is not a directory: '{rel_path}'"
                    )));
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if !is_leaf && create_parents {
                    ensure_private_dir(&cur)?;
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(cur)
}

impl BotOrchestrator {
    pub fn space_files_list(&self, space_slug: &str) -> Result<Vec<SpaceFileRecord>, BotsError> {
        let slug = space_slug.trim().to_ascii_lowercase();
        let _ = validate_space_files_dir(&self.home.root, &slug, false)?;
        let db = self.home.open_db()?;
        Ok(db.list_space_files(&slug)?)
    }

    pub fn space_file_put(
        &self,
        space_slug: &str,
        rel_path: &str,
        bytes: &[u8],
        explicit_mime: Option<&str>,
    ) -> Result<SpaceFileRecord, BotsError> {
        let slug = space_slug.trim().to_ascii_lowercase();
        let clean_rel = validate_space_file_rel_path(rel_path)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if bytes.len() > MAX_SPACE_FILE_BYTES {
            return Err(BotsError::InvalidArg(format!(
                "file size {} exceeds max {MAX_SPACE_FILE_BYTES} bytes",
                bytes.len()
            )));
        }
        let mime_type = infer_safe_mime_type(&clean_rel, explicit_mime)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        // L-9: Verify non-main space exists and reject case-insensitive filename collisions.
        let db = self.home.open_db()?;
        if slug != "main" && slug != "default" && db.get_space(&slug)?.is_none() {
            return Err(BotsError::InvalidArg(format!(
                "space '{slug}' does not exist"
            )));
        }
        if let Some(existing) = db.has_case_insensitive_space_file_collision(&slug, &clean_rel)? {
            return Err(BotsError::InvalidArg(format!(
                "case-insensitive filename collision with existing '{existing}'"
            )));
        }
        drop(db);
        let root = validate_space_files_dir(&self.home.root, &slug, true)?
            .ok_or_else(|| BotsError::InvalidArg("failed to prepare space files dir".into()))?;
        let dst = ensure_no_symlink_segments(&root, &clean_rel, true)?;
        let sha = sha256_hex(bytes);
        write_private_file(&dst, bytes)?;

        let ts = now_iso();
        let rec = SpaceFileRecord {
            id: format!("sf_{}", random_hex(8)?),
            space_slug: slug.clone(),
            rel_path: clean_rel.clone(),
            mime_type,
            size_bytes: bytes.len() as u64,
            sha256: sha.clone(),
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        let stored = db.upsert_space_file(&rec)?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(slug),
            bot_slug: None,
            actor: "owner".to_string(),
            category: "space_file".to_string(),
            action: "put".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("stored file '{}' ({} bytes)", clean_rel, bytes.len()),
            receipt_hash: Some(sha),
        });
        Ok(stored)
    }

    pub fn space_file_get(
        &self,
        space_slug: &str,
        rel_path: &str,
    ) -> Result<(SpaceFileRecord, Vec<u8>), BotsError> {
        let slug = space_slug.trim().to_ascii_lowercase();
        let clean_rel = validate_space_file_rel_path(rel_path)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let root = validate_space_files_dir(&self.home.root, &slug, false)?
            .ok_or_else(|| BotsError::InvalidArg(format!("space '{slug}' file vault is empty")))?;
        let path = ensure_no_symlink_segments(&root, &clean_rel, false)?;
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| BotsError::InvalidArg(format!("file '{clean_rel}' not found")))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(BotsError::InvalidArg(format!(
                "refusing symlink or non-regular file '{clean_rel}'"
            )));
        }
        let canon = fs::canonicalize(&path)?;
        if !canon.starts_with(&root) {
            return Err(BotsError::InvalidArg(
                "file path escapes space vault".into(),
            ));
        }
        let bytes = fs::read(&canon)?;
        let sha = sha256_hex(&bytes);
        let db = self.home.open_db()?;
        let rec = db.get_space_file(&slug, &clean_rel)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("file '{clean_rel}' metadata not found"))
        })?;
        if rec.sha256 != sha {
            return Err(BotsError::InvalidArg(format!(
                "integrity mismatch for '{clean_rel}' (expected {}, got {sha})",
                rec.sha256
            )));
        }
        Ok((rec, bytes))
    }

    pub fn space_file_rm(&self, space_slug: &str, rel_path: &str) -> Result<bool, BotsError> {
        let slug = space_slug.trim().to_ascii_lowercase();
        let clean_rel = validate_space_file_rel_path(rel_path)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if let Some(root) = validate_space_files_dir(&self.home.root, &slug, false)? {
            let path = ensure_no_symlink_segments(&root, &clean_rel, false)?;
            if fs::symlink_metadata(&path).is_ok() {
                fs::remove_file(&path)?;
            }
        }
        let db = self.home.open_db()?;
        let ok = db.delete_space_file(&slug, &clean_rel)?;
        if ok {
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: Some(slug),
                bot_slug: None,
                actor: "owner".to_string(),
                category: "space_file".to_string(),
                action: "delete".to_string(),
                provenance_tier: "user_direct".to_string(),
                safety_verdict: "allow".to_string(),
                summary: format!("deleted file '{clean_rel}'"),
                receipt_hash: None,
            });
        }
        Ok(ok)
    }
}
