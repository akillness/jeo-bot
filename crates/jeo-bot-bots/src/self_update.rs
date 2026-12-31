//! D4: Signed `self-update` runtime (`ed25519-dalek` + SHA-256 + atomic `<bin>.prev` rollback).

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    constant_time_eq, current_platform_target, parse_simple_semver, sha256_hex,
    validate_self_update_url, verify_self_update_manifest, SELF_UPDATE_MAX_BINARY_BYTES,
    SELF_UPDATE_MAX_MANIFEST_BYTES,
};
use jeo_bot_store::{random_hex, NewActivityEvent};
use jeo_bot_types::{SelfUpdateManifest, SelfUpdateStatus};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_UPDATE_REDIRECTS: usize = 3;

fn resolve_redirect_url(current: &str, location: &str) -> Result<String, BotsError> {
    let loc = location.trim();
    if loc.is_empty() || loc.chars().any(char::is_control) {
        return Err(BotsError::InvalidArg("invalid redirect Location".into()));
    }
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return Ok(loc.to_string());
    }
    if loc.starts_with('/') {
        let (scheme, rest) = current
            .split_once("://")
            .ok_or_else(|| BotsError::InvalidArg("malformed base update URL".into()))?;
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        return Ok(format!("{scheme}://{authority}{loc}"));
    }
    Err(BotsError::InvalidArg(format!(
        "unsupported relative redirect Location '{loc}'"
    )))
}

fn fetch_bounded_bytes(
    url: &str,
    max_bytes: usize,
    allow_loopback_http: bool,
) -> Result<Vec<u8>, BotsError> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(30))
        .redirects(0)
        .build();
    let mut current = validate_self_update_url(url, allow_loopback_http)
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
    let mut hops = 0usize;
    loop {
        let resp = agent
            .get(&current)
            .call()
            .map_err(|e| BotsError::InvalidArg(format!("update fetch failed: {e}")))?;
        let code = resp.status();
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            if hops >= MAX_UPDATE_REDIRECTS {
                return Err(BotsError::InvalidArg(format!(
                    "update fetch exceeded max redirects ({MAX_UPDATE_REDIRECTS})"
                )));
            }
            let Some(loc) = resp.header("Location") else {
                return Err(BotsError::InvalidArg(
                    "redirect missing Location header".into(),
                ));
            };
            let next = resolve_redirect_url(&current, loc)?;
            if current.starts_with("https://") && next.starts_with("http://") {
                return Err(BotsError::InvalidArg(
                    "refusing HTTPS to HTTP downgrade redirect".into(),
                ));
            }
            // L-8: Re-run full SSRF / loopback check on every redirect hop.
            current = validate_self_update_url(&next, allow_loopback_http)
                .map_err(|e| BotsError::InvalidArg(format!("redirect blocked: {e}")))?;
            hops += 1;
            continue;
        }
        if !(200..300).contains(&code) {
            return Err(BotsError::InvalidArg(format!(
                "update fetch returned HTTP {code}"
            )));
        }
        let mut reader = resp
            .into_reader()
            .take((max_bytes as u64).saturating_add(1));
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf)?;
        if buf.len() > max_bytes {
            return Err(BotsError::InvalidArg(format!(
                "downloaded payload exceeds cap ({max_bytes} bytes)"
            )));
        }
        return Ok(buf);
    }
}

fn ensure_non_symlink_parent(path: &Path) -> Result<(), BotsError> {
    let Some(parent) = path.parent() else {
        return Err(BotsError::InvalidArg(
            "target binary has no parent dir".into(),
        ));
    };
    if parent.exists() || fs::symlink_metadata(parent).is_ok() {
        let meta = fs::symlink_metadata(parent)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(BotsError::InvalidArg(
                "target binary parent directory must not be a symlink".into(),
            ));
        }
    }
    Ok(())
}

fn ensure_non_symlink_regular_if_exists(path: &Path, label: &str) -> Result<bool, BotsError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(BotsError::InvalidArg(format!(
                    "refusing symlink or non-regular {label} '{}'",
                    path.display()
                )));
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub fn prev_backup_path(target_bin: &Path) -> PathBuf {
    let mut name = target_bin
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".prev");
    target_bin.with_file_name(name)
}

pub struct SelfUpdateRequest<'a> {
    pub manifest_url: &'a str,
    pub pubkey_hex: &'a str,
    pub target_bin: &'a Path,
    pub target_triple: Option<&'a str>,
    pub current_version: &'a str,
    pub allow_downgrade: bool,
    pub allow_loopback_http: bool,
}

impl BotOrchestrator {
    pub fn self_update_status(
        &self,
        target_bin: Option<&Path>,
        current_version: &str,
    ) -> SelfUpdateStatus {
        let fallback_bin = std::env::current_exe().ok();
        let bin = target_bin.or(fallback_bin.as_deref());
        let rollback_available = bin
            .map(prev_backup_path)
            .is_some_and(|p| fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()));
        SelfUpdateStatus {
            current_version: current_version.to_string(),
            target: current_platform_target(),
            update_available: false,
            latest_version: None,
            signature_verified: false,
            manifest_sha256: None,
            rollback_available,
            detail: Some(
                "Pass --manifest-url and --pubkey-hex to verify a signed release manifest.".into(),
            ),
        }
    }

    pub fn self_update_check(
        &self,
        req: &SelfUpdateRequest<'_>,
    ) -> Result<(SelfUpdateStatus, SelfUpdateManifest), BotsError> {
        let checked_url = validate_self_update_url(req.manifest_url, req.allow_loopback_http)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let manifest_bytes = fetch_bounded_bytes(
            &checked_url,
            SELF_UPDATE_MAX_MANIFEST_BYTES,
            req.allow_loopback_http,
        )?;
        let manifest_sha256 = sha256_hex(&manifest_bytes);
        let manifest: SelfUpdateManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|e| BotsError::InvalidArg(format!("invalid manifest JSON: {e}")))?;
        let expected_target = req
            .target_triple
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(current_platform_target);
        verify_self_update_manifest(
            &manifest,
            req.pubkey_hex,
            &expected_target,
            req.current_version,
            req.allow_downgrade,
            req.allow_loopback_http,
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let cand = parse_simple_semver(&manifest.version)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let cur = parse_simple_semver(req.current_version)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let rollback_available =
            fs::symlink_metadata(prev_backup_path(req.target_bin)).is_ok_and(|m| m.is_file());
        let status = SelfUpdateStatus {
            current_version: req.current_version.to_string(),
            target: expected_target,
            update_available: cand > cur || (req.allow_downgrade && cand != cur),
            latest_version: Some(manifest.version.clone()),
            signature_verified: true,
            manifest_sha256: Some(manifest_sha256),
            rollback_available,
            detail: manifest.notes.clone(),
        };
        Ok((status, manifest))
    }

    pub fn self_update_apply(
        &self,
        req: &SelfUpdateRequest<'_>,
    ) -> Result<SelfUpdateStatus, BotsError> {
        let (mut status, manifest) = self.self_update_check(req)?;
        // L-8: Reject same-version re-apply unless --allow-downgrade so `.prev` is preserved.
        let cand_ver = parse_simple_semver(&manifest.version)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let cur_ver = parse_simple_semver(req.current_version)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !req.allow_downgrade && cand_ver <= cur_ver {
            return Err(BotsError::InvalidArg(format!(
                "update version '{}' is not newer than current '{}' (pass --allow-downgrade to force re-apply)",
                manifest.version.trim(),
                req.current_version.trim()
            )));
        }
        ensure_non_symlink_parent(req.target_bin)?;
        let existed = ensure_non_symlink_regular_if_exists(req.target_bin, "target binary")?;
        if !existed {
            return Err(BotsError::InvalidArg(format!(
                "target binary does not exist: {}",
                req.target_bin.display()
            )));
        }
        let prev = prev_backup_path(req.target_bin);
        let _ = ensure_non_symlink_regular_if_exists(&prev, "rollback backup")?;

        let bin_bytes = fetch_bounded_bytes(
            &manifest.url,
            SELF_UPDATE_MAX_BINARY_BYTES,
            req.allow_loopback_http,
        )?;
        let actual_sha = sha256_hex(&bin_bytes);
        let expected_sha = manifest.sha256.trim().to_ascii_lowercase();
        if !constant_time_eq(actual_sha.as_bytes(), expected_sha.as_bytes()) {
            return Err(BotsError::InvalidArg(format!(
                "binary SHA-256 mismatch (expected {expected_sha}, got {actual_sha}); original binary untouched"
            )));
        }

        // Write temp new binary in same directory for atomic rename.
        let parent = req.target_bin.parent().unwrap();
        let tmp_new = parent.join(format!(".jeo-update-{}.tmp", random_hex(6)?));
        let tmp_prev = parent.join(format!(".jeo-prev-{}.tmp", random_hex(6)?));

        // Copy current binary to atomic `.prev` backup first.
        let old_bytes = fs::read(req.target_bin)?;
        fs::write(&tmp_prev, &old_bytes)?;
        fs::write(&tmp_new, &bin_bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_prev, fs::Permissions::from_mode(0o755));
            let _ = fs::set_permissions(&tmp_new, fs::Permissions::from_mode(0o755));
        }
        if let Err(e) = fs::rename(&tmp_prev, &prev) {
            let _ = fs::remove_file(&tmp_prev);
            let _ = fs::remove_file(&tmp_new);
            return Err(e.into());
        }
        if let Err(e) = fs::rename(&tmp_new, req.target_bin) {
            let _ = fs::remove_file(&tmp_new);
            return Err(e.into());
        }

        status.rollback_available = true;
        status.detail = Some(format!(
            "applied v{} (sha256={}) with rollback backup at {}",
            manifest.version,
            &actual_sha[..12],
            prev.display()
        ));
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: None,
                bot_slug: None,
                actor: "owner".to_string(),
                category: "self_update".to_string(),
                action: "apply".to_string(),
                provenance_tier: "user_direct".to_string(),
                safety_verdict: "allow".to_string(),
                summary: format!(
                    "applied signed update {} -> {} sha256={}",
                    req.current_version,
                    manifest.version,
                    &actual_sha[..12]
                ),
                receipt_hash: Some(actual_sha),
            });
        }
        Ok(status)
    }

    pub fn self_update_rollback(&self, target_bin: &Path) -> Result<SelfUpdateStatus, BotsError> {
        ensure_non_symlink_parent(target_bin)?;
        let _ = ensure_non_symlink_regular_if_exists(target_bin, "target binary")?;
        let prev = prev_backup_path(target_bin);
        if !ensure_non_symlink_regular_if_exists(&prev, "rollback backup")? {
            return Err(BotsError::InvalidArg(format!(
                "no rollback backup found at {}",
                prev.display()
            )));
        }
        let prev_bytes = fs::read(&prev)?;
        let sha = sha256_hex(&prev_bytes);
        let parent = target_bin.parent().unwrap();
        let tmp_restore = parent.join(format!(".jeo-rollback-{}.tmp", random_hex(6)?));
        fs::write(&tmp_restore, &prev_bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_restore, fs::Permissions::from_mode(0o755));
        }
        fs::rename(&tmp_restore, target_bin)?;
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: None,
                bot_slug: None,
                actor: "owner".to_string(),
                category: "self_update".to_string(),
                action: "rollback".to_string(),
                provenance_tier: "user_direct".to_string(),
                safety_verdict: "allow".to_string(),
                summary: format!(
                    "rolled back {} to .prev sha256={}",
                    target_bin.display(),
                    &sha[..12]
                ),
                receipt_hash: Some(sha.clone()),
            });
        }
        Ok(SelfUpdateStatus {
            current_version: "rolled_back".to_string(),
            target: current_platform_target(),
            update_available: false,
            latest_version: None,
            signature_verified: false,
            manifest_sha256: Some(sha),
            rollback_available: true,
            detail: Some(format!(
                "restored {} from {}",
                target_bin.display(),
                prev.display()
            )),
        })
    }
}
