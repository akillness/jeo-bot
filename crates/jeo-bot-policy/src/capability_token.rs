//! Short-lived Ed25519 attenuating capability tokens for Bot -> Sub-Agent delegation.
//!
//! Cryptographic primitive:
//! - Reuses the workspace's existing `ed25519-dalek` v2.2 (`features = ["std", "zeroize"]`)
//!   with `SigningKey::sign`, `VerifyingKey::verify_strict`, domain-separated canonical bytes
//!   (`b"jeobts.cap.v1\0"`), and `crate::sha256::constant_time_eq` for digest comparison.
//! - Zero external crates.io dependencies added; `#![forbid(unsafe_code)]` preserved.

use crate::sha256::{constant_time_eq, hex_decode, hex_encode, sha256_hex};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::str::FromStr;
use thiserror::Error;

pub const MAX_CAPABILITY_TOKEN_TTL_SECS: u64 = 900;
pub const MAX_CAPABILITY_ACTIONS: u32 = 32;
pub const MAX_CAPABILITY_PATHS: u32 = 32;
const TOKEN_DOMAIN_PREFIX: &[u8] = b"jeobts.cap.v1\0";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CapabilityTokenError {
    #[error("invalid capability token claims: {0}")]
    InvalidClaims(String),
    #[error("invalid capability token ttl (must be 1..={MAX_CAPABILITY_TOKEN_TTL_SECS}s)")]
    InvalidTtl,
    #[error("capability token expired or not yet valid")]
    ExpiredOrNotYetValid,
    #[error("capability token lease_epoch mismatch")]
    LeaseEpochMismatch,
    #[error("invalid Ed25519 public key or signature")]
    InvalidSignature,
    #[error("capability widening rejected: {0}")]
    WideningRejected(String),
    #[error("capability action denied: {0}")]
    ActionDenied(String),
    #[error("capability path denied: {0}")]
    PathDenied(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentRole {
    Planner,
    Researcher,
    Coder,
    Verifier,
    BrowserPc,
}

impl SubagentRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planner => "planner",
            Self::Researcher => "researcher",
            Self::Coder => "coder",
            Self::Verifier => "verifier",
            Self::BrowserPc => "browser_pc",
        }
    }
}

impl FromStr for SubagentRole {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "planner" => Ok(Self::Planner),
            "researcher" => Ok(Self::Researcher),
            "coder" => Ok(Self::Coder),
            "verifier" => Ok(Self::Verifier),
            "browser_pc" | "browser-pc" => Ok(Self::BrowserPc),
            other => Err(format!(
                "invalid subagent role '{other}' (expected planner|researcher|coder|verifier|browser_pc)"
            )),
        }
    }
}

/// Wrapper around `ed25519_dalek::SigningKey` so downstream crates need no crypto dep.
#[derive(Clone)]
pub struct CapabilitySigningKey(SigningKey);

impl CapabilitySigningKey {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self(SigningKey::from_bytes(&seed))
    }

    pub fn verifying_key(&self) -> CapabilityVerifyingKey {
        CapabilityVerifyingKey(self.0.verifying_key())
    }
}

/// Wrapper around `ed25519_dalek::VerifyingKey`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityVerifyingKey(VerifyingKey);

impl CapabilityVerifyingKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self, CapabilityTokenError> {
        VerifyingKey::from_bytes(&bytes)
            .map(Self)
            .map_err(|_| CapabilityTokenError::InvalidSignature)
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityTokenClaims {
    pub owner_bot_slug: String,
    pub subagent_run_id: String,
    pub role: SubagentRole,
    pub execution_target: String,
    pub allowed_actions: Vec<String>,
    pub allowed_paths: Vec<String>,
    pub lease_epoch: u64,
    pub issued_at: u64,
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_token_sha256: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttenuationRequest {
    #[serde(default)]
    pub owner_bot_slug: Option<String>,
    #[serde(default)]
    pub subagent_run_id: Option<String>,
    #[serde(default)]
    pub lease_epoch: Option<u64>,
    #[serde(default)]
    pub allowed_actions: Option<Vec<String>>,
    #[serde(default)]
    pub allowed_paths: Option<Vec<String>>,
    #[serde(default)]
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityToken {
    pub claims: CapabilityTokenClaims,
    pub signature_hex: String,
}

/// Pure Rattle-mirrored helper: TTL must be strictly positive and `<= 900s`.
pub fn is_valid_capability_ttl(issued_at: u64, expires_at: u64) -> bool {
    expires_at > issued_at && expires_at - issued_at <= MAX_CAPABILITY_TOKEN_TTL_SECS
}

/// Pure Rattle-mirrored helper: child expiry may only shrink or match parent expiry.
pub fn is_attenuated_expiry_valid(
    parent_expires_at: u64,
    child_expires_at: u64,
    issued_at: u64,
) -> bool {
    child_expires_at > issued_at
        && child_expires_at <= parent_expires_at
        && child_expires_at - issued_at <= MAX_CAPABILITY_TOKEN_TTL_SECS
}

/// Pure Rattle-mirrored helper: positive epoch matching the active lease exactly.
pub fn is_lease_epoch_fenced(token_epoch: u64, current_epoch: u64) -> bool {
    token_epoch > 0 && token_epoch == current_epoch
}

fn normalize_actions(raw: &[String]) -> Result<Vec<String>, CapabilityTokenError> {
    if raw.len() > MAX_CAPABILITY_ACTIONS as usize {
        return Err(CapabilityTokenError::InvalidClaims(format!(
            "allowed_actions exceeds MAX_CAPABILITY_ACTIONS ({MAX_CAPABILITY_ACTIONS})"
        )));
    }
    let mut set = BTreeSet::new();
    for item in raw {
        let clean = item.trim().to_ascii_lowercase();
        if clean.is_empty()
            || clean.len() > 64
            || clean.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(CapabilityTokenError::InvalidClaims(format!(
                "invalid action name '{item}'"
            )));
        }
        set.insert(clean);
    }
    Ok(set.into_iter().collect())
}

fn normalize_cap_path(raw: &str) -> Result<String, CapabilityTokenError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(['\0', '\r', '\n']) {
        return Err(CapabilityTokenError::InvalidClaims(
            "capability path cannot be empty or contain control characters".to_string(),
        ));
    }
    // Cross-OS slash normalization without assuming Unix root-only paths.
    let unified = trimmed.replace('\\', "/");
    let has_windows_drive = unified.len() >= 2
        && unified.as_bytes()[0].is_ascii_alphabetic()
        && unified.as_bytes()[1] == b':';
    let is_abs_unix = unified.starts_with('/');
    let (prefix, rest) = if has_windows_drive {
        let drive = unified[..2].to_ascii_lowercase();
        let after = unified[2..].trim_start_matches('/');
        (format!("{drive}/"), after)
    } else if is_abs_unix {
        ("/".to_string(), unified.trim_start_matches('/'))
    } else {
        (String::new(), unified.as_str())
    };

    let mut segs = Vec::new();
    for seg in rest.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(CapabilityTokenError::InvalidClaims(format!(
                "path traversal '..' rejected in '{raw}'"
            )));
        }
        segs.push(seg);
    }
    if prefix.is_empty() && segs.is_empty() {
        Ok(".".to_string())
    } else if segs.is_empty() {
        Ok(prefix)
    } else {
        Ok(format!("{prefix}{}", segs.join("/")))
    }
}

fn normalize_paths(raw: &[String]) -> Result<Vec<String>, CapabilityTokenError> {
    if raw.len() > MAX_CAPABILITY_PATHS as usize {
        return Err(CapabilityTokenError::InvalidClaims(format!(
            "allowed_paths exceeds MAX_CAPABILITY_PATHS ({MAX_CAPABILITY_PATHS})"
        )));
    }
    let mut set = BTreeSet::new();
    for p in raw {
        set.insert(normalize_cap_path(p)?);
    }
    Ok(set.into_iter().collect())
}

fn path_is_within(child: &str, parent: &str) -> bool {
    if child == parent {
        return true;
    }
    if parent == "/" {
        return child.starts_with('/');
    }
    if parent.len() == 3
        && parent.as_bytes()[0].is_ascii_alphabetic()
        && parent.as_bytes()[1] == b':'
        && parent.as_bytes()[2] == b'/'
    {
        return child.starts_with(parent);
    }
    if parent == "." {
        return !(child.starts_with('/')
            || child.len() >= 2
                && child.as_bytes()[0].is_ascii_alphabetic()
                && child.as_bytes()[1] == b':');
    }
    child.strip_prefix(parent).is_some_and(|rest| {
        rest.starts_with('/') && !parent.ends_with('/') || parent.ends_with('/') && !rest.is_empty()
    })
}

fn canonical_signing_bytes(claims: &CapabilityTokenClaims) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(TOKEN_DOMAIN_PREFIX);
    let payload = serde_json::to_vec(claims).unwrap_or_default();
    out.extend_from_slice(&payload);
    out
}

impl CapabilityToken {
    pub fn issue(
        sk: &CapabilitySigningKey,
        mut claims: CapabilityTokenClaims,
        now_unix: u64,
    ) -> Result<Self, CapabilityTokenError> {
        claims.owner_bot_slug = claims.owner_bot_slug.trim().to_string();
        claims.subagent_run_id = claims.subagent_run_id.trim().to_string();
        claims.execution_target = claims.execution_target.trim().to_string();
        if claims.owner_bot_slug.is_empty()
            || claims.subagent_run_id.is_empty()
            || claims.execution_target.is_empty()
        {
            return Err(CapabilityTokenError::InvalidClaims(
                "owner_bot_slug, subagent_run_id, and execution_target are required".to_string(),
            ));
        }
        if claims.lease_epoch == 0 {
            return Err(CapabilityTokenError::InvalidClaims(
                "lease_epoch must be >= 1".to_string(),
            ));
        }
        if !is_valid_capability_ttl(claims.issued_at, claims.expires_at) {
            return Err(CapabilityTokenError::InvalidTtl);
        }
        if claims.expires_at <= now_unix {
            return Err(CapabilityTokenError::ExpiredOrNotYetValid);
        }
        claims.allowed_actions = normalize_actions(&claims.allowed_actions)?;
        claims.allowed_paths = normalize_paths(&claims.allowed_paths)?;
        let msg = canonical_signing_bytes(&claims);
        let sig = sk.0.sign(&msg);
        Ok(Self {
            claims,
            signature_hex: hex_encode(&sig.to_bytes()),
        })
    }

    pub fn token_sha256(&self) -> String {
        let mut buf = canonical_signing_bytes(&self.claims);
        buf.push(b'.');
        buf.extend_from_slice(self.signature_hex.as_bytes());
        sha256_hex(&buf)
    }

    pub fn matches_sha256(&self, expected_hex: &str) -> bool {
        let actual = self.token_sha256();
        constant_time_eq(
            actual.as_bytes(),
            expected_hex.trim().to_ascii_lowercase().as_bytes(),
        )
    }

    pub fn verify(
        &self,
        vk: &CapabilityVerifyingKey,
        now_unix: u64,
        expected_lease_epoch: u64,
    ) -> Result<(), CapabilityTokenError> {
        let sig_bytes =
            hex_decode(&self.signature_hex).ok_or(CapabilityTokenError::InvalidSignature)?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| CapabilityTokenError::InvalidSignature)?;
        let sig = Signature::from_bytes(&sig_arr);
        let msg = canonical_signing_bytes(&self.claims);
        vk.0.verify_strict(&msg, &sig)
            .map_err(|_| CapabilityTokenError::InvalidSignature)?;
        if !is_valid_capability_ttl(self.claims.issued_at, self.claims.expires_at) {
            return Err(CapabilityTokenError::InvalidTtl);
        }
        if now_unix < self.claims.issued_at || now_unix >= self.claims.expires_at {
            return Err(CapabilityTokenError::ExpiredOrNotYetValid);
        }
        if !is_lease_epoch_fenced(self.claims.lease_epoch, expected_lease_epoch) {
            return Err(CapabilityTokenError::LeaseEpochMismatch);
        }
        Ok(())
    }

    pub fn verify_action_and_path(
        &self,
        vk: &CapabilityVerifyingKey,
        now_unix: u64,
        expected_lease_epoch: u64,
        action: &str,
        path: Option<&str>,
    ) -> Result<(), CapabilityTokenError> {
        self.verify(vk, now_unix, expected_lease_epoch)?;
        let clean_action = action.trim().to_ascii_lowercase();
        if !self
            .claims
            .allowed_actions
            .iter()
            .any(|a| a == &clean_action)
        {
            return Err(CapabilityTokenError::ActionDenied(clean_action));
        }
        if let Some(raw_path) = path {
            let norm = normalize_cap_path(raw_path)
                .map_err(|_| CapabilityTokenError::PathDenied(raw_path.to_string()))?;
            let allowed = self
                .claims
                .allowed_paths
                .iter()
                .any(|parent| path_is_within(&norm, parent));
            if !allowed {
                return Err(CapabilityTokenError::PathDenied(norm));
            }
        }
        Ok(())
    }

    /// Monotonically narrow a parent token; rejects ANY widening attempt.
    pub fn attenuate(
        &self,
        sk: &CapabilitySigningKey,
        req: AttenuationRequest,
        now_unix: u64,
    ) -> Result<Self, CapabilityTokenError> {
        let vk = sk.verifying_key();
        self.verify(&vk, now_unix, self.claims.lease_epoch)?;

        if let Some(ref bot) = req.owner_bot_slug {
            if bot.trim() != self.claims.owner_bot_slug {
                return Err(CapabilityTokenError::WideningRejected(
                    "owner_bot_slug cannot change during attenuation".to_string(),
                ));
            }
        }
        if let Some(ref run_id) = req.subagent_run_id {
            if run_id.trim() != self.claims.subagent_run_id {
                return Err(CapabilityTokenError::WideningRejected(
                    "subagent_run_id cannot change during attenuation".to_string(),
                ));
            }
        }
        if let Some(epoch) = req.lease_epoch {
            if epoch != self.claims.lease_epoch {
                return Err(CapabilityTokenError::WideningRejected(
                    "lease_epoch cannot change during attenuation".to_string(),
                ));
            }
        }

        let child_actions = match req.allowed_actions {
            Some(ref list) => {
                let norm = normalize_actions(list)?;
                for act in &norm {
                    if !self.claims.allowed_actions.iter().any(|p| p == act) {
                        return Err(CapabilityTokenError::WideningRejected(format!(
                            "action '{act}' is not permitted by parent token"
                        )));
                    }
                }
                norm
            }
            None => self.claims.allowed_actions.clone(),
        };

        let child_paths = match req.allowed_paths {
            Some(ref list) => {
                let norm = normalize_paths(list)?;
                for p in &norm {
                    if !self
                        .claims
                        .allowed_paths
                        .iter()
                        .any(|parent| path_is_within(p, parent))
                    {
                        return Err(CapabilityTokenError::WideningRejected(format!(
                            "path '{p}' is outside parent allowed_paths"
                        )));
                    }
                }
                norm
            }
            None => self.claims.allowed_paths.clone(),
        };

        let child_expires = req.expires_at.unwrap_or(self.claims.expires_at);
        if !is_attenuated_expiry_valid(self.claims.expires_at, child_expires, now_unix) {
            return Err(CapabilityTokenError::WideningRejected(
                "expires_at cannot exceed parent expiry or MAX_CAPABILITY_TOKEN_TTL_SECS"
                    .to_string(),
            ));
        }

        let child_claims = CapabilityTokenClaims {
            owner_bot_slug: self.claims.owner_bot_slug.clone(),
            subagent_run_id: self.claims.subagent_run_id.clone(),
            role: self.claims.role,
            execution_target: self.claims.execution_target.clone(),
            allowed_actions: child_actions,
            allowed_paths: child_paths,
            lease_epoch: self.claims.lease_epoch,
            issued_at: now_unix,
            expires_at: child_expires,
            parent_token_sha256: Some(self.token_sha256()),
        };
        let msg = canonical_signing_bytes(&child_claims);
        let sig = sk.0.sign(&msg);
        Ok(Self {
            claims: child_claims,
            signature_hex: hex_encode(&sig.to_bytes()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> CapabilitySigningKey {
        CapabilitySigningKey::from_seed([0x42u8; 32])
    }

    fn base_claims(now: u64) -> CapabilityTokenClaims {
        CapabilityTokenClaims {
            owner_bot_slug: "coder-bot".to_string(),
            subagent_run_id: "sub_abc123".to_string(),
            role: SubagentRole::Coder,
            execution_target: "local_worktree".to_string(),
            allowed_actions: vec!["read".into(), "search".into(), "write".into()],
            allowed_paths: vec!["/repo/src".into(), "C:\\work\\proj\\src".into()],
            lease_epoch: 3,
            issued_at: now,
            expires_at: now + 600,
            parent_token_sha256: None,
        }
    }

    #[test]
    fn issue_verify_and_reject_tamper_expiry_and_wrong_epoch() {
        let sk = test_key();
        let vk = sk.verifying_key();
        let now = 1_700_000_000;
        let tok = CapabilityToken::issue(&sk, base_claims(now), now).unwrap();

        assert!(tok.verify(&vk, now + 10, 3).is_ok());
        assert!(tok.matches_sha256(&tok.token_sha256()));
        assert!(!tok.matches_sha256("0000"));

        // Action & segment-safe path checks (including Windows backslash normalization).
        assert!(tok
            .verify_action_and_path(&vk, now + 1, 3, "read", Some("/repo/src/lib.rs"))
            .is_ok());
        assert!(tok
            .verify_action_and_path(&vk, now + 1, 3, "read", Some("C:/work/proj/src/main.rs"))
            .is_ok());
        assert_eq!(
            tok.verify_action_and_path(&vk, now + 1, 3, "read", Some("/repo/src2/lib.rs")),
            Err(CapabilityTokenError::PathDenied(
                "/repo/src2/lib.rs".to_string()
            ))
        );
        assert_eq!(
            tok.verify_action_and_path(&vk, now + 1, 3, "exec", None),
            Err(CapabilityTokenError::ActionDenied("exec".to_string()))
        );

        // Tampered claim fails Ed25519 strict verification.
        let mut tampered = tok.clone();
        tampered.claims.allowed_actions.push("exec".to_string());
        assert_eq!(
            tampered.verify(&vk, now + 1, 3),
            Err(CapabilityTokenError::InvalidSignature)
        );

        // Wrong epoch fails fencing check.
        assert_eq!(
            tok.verify(&vk, now + 1, 4),
            Err(CapabilityTokenError::LeaseEpochMismatch)
        );

        // Expired token fails.
        assert_eq!(
            tok.verify(&vk, now + 600, 3),
            Err(CapabilityTokenError::ExpiredOrNotYetValid)
        );

        // TTL > 900s rejected on issue.
        let mut too_long = base_claims(now);
        too_long.expires_at = now + MAX_CAPABILITY_TOKEN_TTL_SECS + 1;
        assert_eq!(
            CapabilityToken::issue(&sk, too_long, now),
            Err(CapabilityTokenError::InvalidTtl)
        );
    }

    #[test]
    fn attenuate_narrows_monotonically_and_rejects_every_widening() {
        let sk = test_key();
        let vk = sk.verifying_key();
        let now = 1_700_000_000;
        let parent = CapabilityToken::issue(&sk, base_claims(now), now).unwrap();

        let child = parent
            .attenuate(
                &sk,
                AttenuationRequest {
                    allowed_actions: Some(vec!["read".into()]),
                    allowed_paths: Some(vec!["/repo/src/mod".into()]),
                    expires_at: Some(now + 120),
                    ..Default::default()
                },
                now + 5,
            )
            .unwrap();
        assert_eq!(
            child.claims.parent_token_sha256.as_deref(),
            Some(parent.token_sha256().as_str())
        );
        assert!(child
            .verify_action_and_path(&vk, now + 10, 3, "read", Some("/repo/src/mod/a.rs"))
            .is_ok());
        assert!(child
            .verify_action_and_path(&vk, now + 10, 3, "write", Some("/repo/src/mod/a.rs"))
            .is_err());

        // Widening: new action
        assert!(matches!(
            parent.attenuate(
                &sk,
                AttenuationRequest {
                    allowed_actions: Some(vec!["read".into(), "exec".into()]),
                    ..Default::default()
                },
                now + 5
            ),
            Err(CapabilityTokenError::WideningRejected(_))
        ));

        // Widening: sibling prefix path
        assert!(matches!(
            parent.attenuate(
                &sk,
                AttenuationRequest {
                    allowed_paths: Some(vec!["/repo/src-other".into()]),
                    ..Default::default()
                },
                now + 5
            ),
            Err(CapabilityTokenError::WideningRejected(_))
        ));

        // Widening: parent dir path
        assert!(matches!(
            parent.attenuate(
                &sk,
                AttenuationRequest {
                    allowed_paths: Some(vec!["/repo".into()]),
                    ..Default::default()
                },
                now + 5
            ),
            Err(CapabilityTokenError::WideningRejected(_))
        ));

        // Traversal path rejected
        assert!(parent
            .attenuate(
                &sk,
                AttenuationRequest {
                    allowed_paths: Some(vec!["/repo/src/../secrets".into()]),
                    ..Default::default()
                },
                now + 5
            )
            .is_err());

        // Widening: extended TTL
        assert!(matches!(
            parent.attenuate(
                &sk,
                AttenuationRequest {
                    expires_at: Some(now + 601),
                    ..Default::default()
                },
                now + 5
            ),
            Err(CapabilityTokenError::WideningRejected(_))
        ));

        // Widening: epoch / bot / run change
        assert!(matches!(
            parent.attenuate(
                &sk,
                AttenuationRequest {
                    lease_epoch: Some(4),
                    ..Default::default()
                },
                now + 5
            ),
            Err(CapabilityTokenError::WideningRejected(_))
        ));
        assert!(matches!(
            parent.attenuate(
                &sk,
                AttenuationRequest {
                    owner_bot_slug: Some("other-bot".into()),
                    ..Default::default()
                },
                now + 5
            ),
            Err(CapabilityTokenError::WideningRejected(_))
        ));
        assert!(matches!(
            parent.attenuate(
                &sk,
                AttenuationRequest {
                    subagent_run_id: Some("sub_other".into()),
                    ..Default::default()
                },
                now + 5
            ),
            Err(CapabilityTokenError::WideningRejected(_))
        ));
    }
}
