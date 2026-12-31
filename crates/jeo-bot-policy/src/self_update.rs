//! Pure-safe policy validation for signed `self-update` (`ed25519-dalek` + SHA-256 + SemVer).
//!
//! Security invariants:
//! - Canonical signing payload binds `version`, `target`, `sha256`, `url`, and `notes`.
//! - Plain `http://` is strictly rejected unless `allow_loopback_http == true` AND the host
//!   is an explicit loopback IP (`127.0.0.1` or `::1`).
//! - Public `https://` URLs pass full SSRF pinning (`validate_public_https_url_ssrf`).
//! - Downgrades are rejected unless `allow_downgrade == true`.

use crate::channels::verify_ed25519_raw;
use crate::router::validate_public_https_url_ssrf;
use jeo_bot_types::SelfUpdateManifest;
use std::net::IpAddr;
use thiserror::Error;

pub const SELF_UPDATE_MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const SELF_UPDATE_MAX_BINARY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SelfUpdatePolicyError {
    #[error("invalid semver '{0}'")]
    InvalidSemver(String),
    #[error("invalid target triple '{0}'")]
    InvalidTarget(String),
    #[error("invalid sha256 digest '{0}'")]
    InvalidSha256(String),
    #[error("invalid update URL: {0}")]
    InvalidUrl(String),
    #[error("invalid ed25519 signature: {0}")]
    InvalidSignature(String),
    #[error("downgrade rejected ({candidate} < {current})")]
    DowngradeRejected { current: String, candidate: String },
    #[error("target mismatch (expected {expected}, got {actual})")]
    TargetMismatch { expected: String, actual: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleSemver {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl Ord for SimpleSemver {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            Ordering::Equal => match (&self.prerelease, &other.prerelease) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => {
                    let mut ai = a.split('.');
                    let mut bi = b.split('.');
                    loop {
                        match (ai.next(), bi.next()) {
                            (None, None) => return Ordering::Equal,
                            (None, Some(_)) => return Ordering::Less,
                            (Some(_), None) => return Ordering::Greater,
                            (Some(sa), Some(sb)) => {
                                if sa == sb {
                                    continue;
                                }
                                let na = sa.parse::<u64>().ok();
                                let nb = sb.parse::<u64>().ok();
                                return match (na, nb) {
                                    (Some(x), Some(y)) => x.cmp(&y),
                                    (Some(_), None) => Ordering::Less,
                                    (None, Some(_)) => Ordering::Greater,
                                    (None, None) => sa.cmp(sb),
                                };
                            }
                        }
                    }
                }
            },
            ord => ord,
        }
    }
}

impl PartialOrd for SimpleSemver {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub fn parse_simple_semver(raw: &str) -> Result<SimpleSemver, SelfUpdatePolicyError> {
    let trimmed = raw.trim().trim_start_matches('v');
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, prerelease) = if let Some((c, pre)) = without_build.split_once('-') {
        if pre.is_empty()
            || pre.split('.').any(|seg| {
                seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(SelfUpdatePolicyError::InvalidSemver(raw.to_string()));
        }
        (c, Some(pre.to_string()))
    } else {
        (without_build, None)
    };
    let mut parts = core.split('.');
    let major = parts
        .next()
        .ok_or_else(|| SelfUpdatePolicyError::InvalidSemver(raw.to_string()))?
        .parse::<u64>()
        .map_err(|_| SelfUpdatePolicyError::InvalidSemver(raw.to_string()))?;
    let minor = parts
        .next()
        .ok_or_else(|| SelfUpdatePolicyError::InvalidSemver(raw.to_string()))?
        .parse::<u64>()
        .map_err(|_| SelfUpdatePolicyError::InvalidSemver(raw.to_string()))?;
    let patch = parts
        .next()
        .ok_or_else(|| SelfUpdatePolicyError::InvalidSemver(raw.to_string()))?
        .parse::<u64>()
        .map_err(|_| SelfUpdatePolicyError::InvalidSemver(raw.to_string()))?;
    if parts.next().is_some() {
        return Err(SelfUpdatePolicyError::InvalidSemver(raw.to_string()));
    }
    Ok(SimpleSemver {
        major,
        minor,
        patch,
        prerelease,
    })
}

pub fn is_valid_update_target(target: &str) -> bool {
    let t = target.trim();
    !t.is_empty()
        && t.len() <= 64
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn is_valid_sha256_hex(hex: &str) -> bool {
    let h = hex.trim();
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn current_platform_target() -> String {
    format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
}

/// Validates an update manifest or artifact URL.
/// Plain `http://` is rejected unless `allow_loopback_http == true` AND host is `127.0.0.1` or `[::1]`.
pub fn validate_self_update_url(
    raw: &str,
    allow_loopback_http: bool,
) -> Result<String, SelfUpdatePolicyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return Err(SelfUpdatePolicyError::InvalidUrl(
            "URL is empty, too long, or contains control characters".into(),
        ));
    }
    if let Some(rest) = trimmed.strip_prefix("http://") {
        if !allow_loopback_http {
            return Err(SelfUpdatePolicyError::InvalidUrl(
                "plain HTTP refused (pass --allow-loopback-http only for isolated loopback tests)"
                    .into(),
            ));
        }
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.contains('@') || authority.is_empty() {
            return Err(SelfUpdatePolicyError::InvalidUrl(
                "userinfo or empty host forbidden".into(),
            ));
        }
        let host = if let Some(after_bracket) = authority.strip_prefix('[') {
            let end = after_bracket
                .find(']')
                .ok_or_else(|| SelfUpdatePolicyError::InvalidUrl("malformed IPv6 host".into()))?;
            &after_bracket[..end]
        } else {
            authority.split(':').next().unwrap_or("")
        };
        let ip: IpAddr = host.parse().map_err(|_| {
            SelfUpdatePolicyError::InvalidUrl(
                "loopback HTTP requires literal 127.0.0.1 or [::1] IP".into(),
            )
        })?;
        if !ip.is_loopback() {
            return Err(SelfUpdatePolicyError::InvalidUrl(
                "non-loopback HTTP URL refused".into(),
            ));
        }
        return Ok(trimmed.to_string());
    }
    validate_public_https_url_ssrf(trimmed)
        .map_err(|e| SelfUpdatePolicyError::InvalidUrl(e.to_string()))?;
    Ok(trimmed.to_string())
}

/// Canonical newline-delimited signing message covered by Ed25519 signature.
pub fn canonical_self_update_message(manifest: &SelfUpdateManifest) -> Vec<u8> {
    let notes = manifest.notes.as_deref().unwrap_or("").trim();
    format!(
        "jeo-bot-release-v1\nversion={}\ntarget={}\nsha256={}\nurl={}\nnotes={}\n",
        manifest.version.trim(),
        manifest.target.trim(),
        manifest.sha256.trim().to_ascii_lowercase(),
        manifest.url.trim(),
        notes,
    )
    .into_bytes()
}

pub fn verify_self_update_manifest(
    manifest: &SelfUpdateManifest,
    pubkey_hex: &str,
    expected_target: &str,
    current_version: &str,
    allow_downgrade: bool,
    allow_loopback_http: bool,
) -> Result<(), SelfUpdatePolicyError> {
    let cand_ver = parse_simple_semver(&manifest.version)?;
    let cur_ver = parse_simple_semver(current_version)?;
    if !is_valid_update_target(&manifest.target) {
        return Err(SelfUpdatePolicyError::InvalidTarget(
            manifest.target.clone(),
        ));
    }
    if manifest.target.trim() != expected_target.trim() {
        return Err(SelfUpdatePolicyError::TargetMismatch {
            expected: expected_target.trim().to_string(),
            actual: manifest.target.trim().to_string(),
        });
    }
    if !is_valid_sha256_hex(&manifest.sha256) {
        return Err(SelfUpdatePolicyError::InvalidSha256(
            manifest.sha256.clone(),
        ));
    }
    if manifest
        .notes
        .as_deref()
        .is_some_and(|n| n.contains('\r') || n.contains('\n') || n.contains('\0'))
    {
        return Err(SelfUpdatePolicyError::InvalidSignature(
            "manifest notes must not contain newline or NUL bytes".into(),
        ));
    }
    validate_self_update_url(&manifest.url, allow_loopback_http)?;

    let msg = canonical_self_update_message(manifest);
    verify_ed25519_raw(pubkey_hex.trim(), manifest.signature.trim(), &msg)
        .map_err(|e| SelfUpdatePolicyError::InvalidSignature(e.to_string()))?;

    if !allow_downgrade && cand_ver < cur_ver {
        return Err(SelfUpdatePolicyError::DowngradeRejected {
            current: current_version.trim().to_string(),
            candidate: manifest.version.trim().to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256::hex_encode;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn self_update_manifest_signature_url_and_downgrade_checks() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let pk_hex = hex_encode(sk.verifying_key().as_bytes());
        let mut m = SelfUpdateManifest {
            version: "0.5.0".into(),
            target: "aarch64-macos".into(),
            sha256: "a".repeat(64),
            url: "http://127.0.0.1:9999/jeo-bot".into(),
            signature: String::new(),
            notes: None,
        };
        let sig = sk.sign(&canonical_self_update_message(&m));
        m.signature = hex_encode(&sig.to_bytes());

        // Plain HTTP blocked unless allow_loopback_http
        assert!(
            verify_self_update_manifest(&m, &pk_hex, "aarch64-macos", "0.4.0", false, false)
                .is_err()
        );
        assert!(
            verify_self_update_manifest(&m, &pk_hex, "aarch64-macos", "0.4.0", false, true).is_ok()
        );

        // Downgrade blocked unless allow_downgrade
        assert!(
            verify_self_update_manifest(&m, &pk_hex, "aarch64-macos", "0.6.0", false, true)
                .is_err()
        );
        assert!(
            verify_self_update_manifest(&m, &pk_hex, "aarch64-macos", "0.6.0", true, true).is_ok()
        );

        // Tampered sha256 fails signature
        let mut bad = m.clone();
        bad.sha256 = "b".repeat(64);
        assert!(matches!(
            verify_self_update_manifest(&bad, &pk_hex, "aarch64-macos", "0.4.0", false, true),
            Err(SelfUpdatePolicyError::InvalidSignature(_))
        ));

        // Non-loopback plain HTTP blocked even when allow_loopback_http is true
        assert!(validate_self_update_url("http://example.com/bin", true).is_err());
        assert!(validate_self_update_url("http://127.0.0.1:8080/bin", true).is_ok());
        assert!(validate_self_update_url("http://[::1]:8080/bin", true).is_ok());

        // SemVer prerelease ordering
        assert!(
            parse_simple_semver("0.4.0-alpha").unwrap()
                < parse_simple_semver("0.4.0-beta").unwrap()
        );
        assert!(parse_simple_semver("0.4.0-beta").unwrap() < parse_simple_semver("0.4.0").unwrap());
        assert!(parse_simple_semver("0.4.0-2").unwrap() < parse_simple_semver("0.4.0-10").unwrap());
        assert!(parse_simple_semver("0.4.0-").is_err());

        // Tampered notes invalidates signature
        let mut noted = m.clone();
        noted.notes = Some("injected release note".into());
        assert!(matches!(
            verify_self_update_manifest(&noted, &pk_hex, "aarch64-macos", "0.4.0", false, true),
            Err(SelfUpdatePolicyError::InvalidSignature(_))
        ));
    }
}
