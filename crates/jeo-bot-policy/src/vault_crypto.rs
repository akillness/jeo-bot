//! Pure-safe authenticated encryption for `vault.enc` (`jeo-authd` Phase 1).
//!
//! Uses only existing primitives (zero new external Cargo deps, zero `unsafe`):
//! - RFC 5869 HKDF-SHA256 key derivation (`enc_key`, `mac_key`)
//! - RFC 8439 ChaCha20 stream cipher (256-bit key, 96-bit nonce derived via HKDF, 32-bit counter)
//! - RFC 2104 HMAC-SHA256 Encrypt-then-MAC with constant-time tag verification BEFORE decryption.
//!
//! Envelope layout: `b"JEOV1" (5) || nonce (32) || tag (32) || ciphertext (N)`.

use crate::router::canonical_url_origin;
use crate::sha256::{constant_time_eq, hex_decode, hmac_sha256, sha256};
use std::collections::BTreeSet;
use thiserror::Error;

pub const VAULT_PBKDF2_ITERATIONS: u32 = 100_000;
pub const VAULT_PBKDF2_SALT: &[u8] = b"jeo-bot:vault-key-pbkdf2:v2";
pub const VAULT_MIN_PASSPHRASE_CHARS: usize = 12;
pub const VAULT_MIN_PASSPHRASE_DISTINCT_CHARS: usize = 6;

pub const VAULT_MAGIC: &[u8; 5] = b"JEOV1";
pub const VAULT_NONCE_LEN: usize = 32;
pub const VAULT_TAG_LEN: usize = 32;
pub const VAULT_HEADER_LEN: usize = VAULT_MAGIC.len() + VAULT_NONCE_LEN + VAULT_TAG_LEN;
pub const MAX_VAULT_SECRET_BYTES: usize = 16 * 1024;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VaultCryptoError {
    #[error("vault envelope truncated or malformed")]
    MalformedEnvelope,
    #[error("vault envelope magic mismatch")]
    BadMagic,
    #[error("vault authentication tag verification failed (tampered or wrong key)")]
    AuthFailed,
    #[error("invalid vault capture input: {0}")]
    InvalidInput(String),
}

/// RFC 5869 HKDF-Extract using HMAC-SHA256.
pub fn hkdf_sha256_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    let eff_salt = if salt.is_empty() { &[0u8; 32] } else { salt };
    hmac_sha256(eff_salt, ikm)
}

/// RFC 5869 HKDF-Expand using HMAC-SHA256.
pub fn hkdf_sha256_expand(prk: &[u8; 32], info: &[u8], out_len: usize) -> Vec<u8> {
    let mut okm = Vec::with_capacity(out_len);
    let mut prev: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while okm.len() < out_len {
        let mut msg = Vec::with_capacity(prev.len() + info.len() + 1);
        msg.extend_from_slice(&prev);
        msg.extend_from_slice(info);
        msg.push(counter);
        let block = hmac_sha256(prk, &msg);
        let take = (out_len - okm.len()).min(32);
        okm.extend_from_slice(&block[..take]);
        prev = block.to_vec();
        counter = counter.wrapping_add(1);
    }
    okm
}

#[inline]
fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(7);
}

fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut init = [0u32; 16];
    init[0] = 0x6170_7865;
    init[1] = 0x3320_646e;
    init[2] = 0x7962_2d32;
    init[3] = 0x6b20_6574;
    for i in 0..8 {
        init[4 + i] =
            u32::from_le_bytes([key[i * 4], key[i * 4 + 1], key[i * 4 + 2], key[i * 4 + 3]]);
    }
    init[12] = counter;
    init[13] = u32::from_le_bytes([nonce[0], nonce[1], nonce[2], nonce[3]]);
    init[14] = u32::from_le_bytes([nonce[4], nonce[5], nonce[6], nonce[7]]);
    init[15] = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]);

    let mut work = init;
    for _ in 0..10 {
        quarter_round(&mut work, 0, 4, 8, 12);
        quarter_round(&mut work, 1, 5, 9, 13);
        quarter_round(&mut work, 2, 6, 10, 14);
        quarter_round(&mut work, 3, 7, 11, 15);
        quarter_round(&mut work, 0, 5, 10, 15);
        quarter_round(&mut work, 1, 6, 11, 12);
        quarter_round(&mut work, 2, 7, 8, 13);
        quarter_round(&mut work, 3, 4, 9, 14);
    }

    let mut out = [0u8; 64];
    for i in 0..16 {
        let w = work[i].wrapping_add(init[i]).to_le_bytes();
        out[i * 4..i * 4 + 4].copy_from_slice(&w);
    }
    out
}

/// RFC 8439 ChaCha20 XOR stream cipher.
pub fn chacha20_apply_keystream(
    key: &[u8; 32],
    nonce: &[u8; 12],
    initial_counter: u32,
    data: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut counter = initial_counter;
    for chunk in data.chunks(64) {
        let ks = chacha20_block(key, counter, nonce);
        for (b, k) in chunk.iter().zip(ks.iter()) {
            out.push(b ^ k);
        }
        counter = counter.wrapping_add(1);
    }
    out
}

fn derive_subkeys(master_key: &[u8; 32], nonce_32: &[u8; 32]) -> ([u8; 32], [u8; 32], [u8; 12]) {
    let prk = hkdf_sha256_extract(nonce_32, master_key);
    let mat = hkdf_sha256_expand(&prk, b"jeo-bot-vault-v1-keys", 76);
    let mut enc_key = [0u8; 32];
    let mut mac_key = [0u8; 32];
    let mut stream_nonce = [0u8; 12];
    enc_key.copy_from_slice(&mat[0..32]);
    mac_key.copy_from_slice(&mat[32..64]);
    stream_nonce.copy_from_slice(&mat[64..76]);
    (enc_key, mac_key, stream_nonce)
}

fn compute_mac(mac_key: &[u8; 32], nonce_32: &[u8; 32], aad: &[u8], ciphertext: &[u8]) -> [u8; 32] {
    let mut msg =
        Vec::with_capacity(VAULT_MAGIC.len() + VAULT_NONCE_LEN + 8 + aad.len() + ciphertext.len());
    msg.extend_from_slice(VAULT_MAGIC);
    msg.extend_from_slice(nonce_32);
    msg.extend_from_slice(&(aad.len() as u64).to_be_bytes());
    msg.extend_from_slice(aad);
    msg.extend_from_slice(ciphertext);
    hmac_sha256(mac_key, &msg)
}

/// Encrypt-then-MAC (`HKDF-SHA256` + `ChaCha20` + `HMAC-SHA256`).
pub fn vault_seal(
    master_key: &[u8; 32],
    nonce_32: &[u8; 32],
    aad: &[u8],
    plaintext: &[u8],
) -> Vec<u8> {
    let (enc_key, mac_key, stream_nonce) = derive_subkeys(master_key, nonce_32);
    let ciphertext = chacha20_apply_keystream(&enc_key, &stream_nonce, 1, plaintext);
    let tag = compute_mac(&mac_key, nonce_32, aad, &ciphertext);

    let mut out = Vec::with_capacity(VAULT_HEADER_LEN + ciphertext.len());
    out.extend_from_slice(VAULT_MAGIC);
    out.extend_from_slice(nonce_32);
    out.extend_from_slice(&tag);
    out.extend_from_slice(&ciphertext);
    out
}

/// Verifies HMAC-SHA256 in constant time BEFORE decrypting ciphertext.
pub fn vault_open(
    master_key: &[u8; 32],
    aad: &[u8],
    blob: &[u8],
) -> Result<Vec<u8>, VaultCryptoError> {
    if blob.len() < VAULT_HEADER_LEN {
        return Err(VaultCryptoError::MalformedEnvelope);
    }
    if &blob[0..5] != VAULT_MAGIC {
        return Err(VaultCryptoError::BadMagic);
    }
    let mut nonce_32 = [0u8; 32];
    nonce_32.copy_from_slice(&blob[5..37]);
    let tag = &blob[37..69];
    let ciphertext = &blob[69..];

    let (enc_key, mac_key, stream_nonce) = derive_subkeys(master_key, &nonce_32);
    let expected = compute_mac(&mac_key, &nonce_32, aad, ciphertext);
    if !constant_time_eq(tag, &expected) {
        return Err(VaultCryptoError::AuthFailed);
    }
    Ok(chacha20_apply_keystream(
        &enc_key,
        &stream_nonce,
        1,
        ciphertext,
    ))
}

/// RFC 2898 PBKDF2-HMAC-SHA256 key derivation (pure safe Rust).
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32, dk_len: usize) -> Vec<u8> {
    let iters = iterations.max(1);
    let blocks = dk_len.div_ceil(32);
    let mut dk = Vec::with_capacity(blocks * 32);
    for block_idx in 1..=(blocks as u32) {
        let mut msg = Vec::with_capacity(salt.len() + 4);
        msg.extend_from_slice(salt);
        msg.extend_from_slice(&block_idx.to_be_bytes());
        let mut u = hmac_sha256(password, &msg);
        let mut t = u;
        for _ in 1..iters {
            u = hmac_sha256(password, &u);
            for (tb, ub) in t.iter_mut().zip(u.iter()) {
                *tb ^= *ub;
            }
        }
        dk.extend_from_slice(&t);
    }
    dk.truncate(dk_len);
    dk
}

/// M-3: Derives the legacy Pass-1 (`6ff72491`) vault master key from `JEO_BOT_VAULT_KEY`
/// so existing Pass-1 single-SHA-256 passphrase vaults open and transparently re-encrypt.
pub fn derive_legacy_pass1_vault_key(raw: &str) -> Result<[u8; 32], VaultCryptoError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(VaultCryptoError::InvalidInput(
            "JEO_BOT_VAULT_KEY must not be empty".into(),
        ));
    }
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        if let Some(bytes) = hex_decode(trimmed) {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok(key);
            }
        }
    }
    Ok(sha256(format!("jeo-vault-key-v1:{trimmed}").as_bytes()))
}

pub type ExistingVaultKeyDerivation = ([u8; 32], Option<[u8; 32]>, Option<String>);

/// M-4: Opens/manages an EXISTING vault with any non-empty `JEO_BOT_VAULT_KEY` so upgrading
/// never locks out existing Pass-1 (`hunter2`, `aaaaaaaaaaaa`, repeated-byte hex) or Pass-2
/// (`aaaaaaaaaaaa`) vaults. Returns `(primary_key, legacy_pass1_key, weak_key_warning)`.
/// For NEW vault creation or key rotation, use strict `derive_vault_key_from_passphrase`.
pub fn derive_existing_vault_key_from_passphrase(
    raw: &str,
) -> Result<ExistingVaultKeyDerivation, VaultCryptoError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(VaultCryptoError::InvalidInput(
            "JEO_BOT_VAULT_KEY must not be empty".into(),
        ));
    }
    let warning = derive_vault_key_from_passphrase(trimmed).err().map(|e| {
        format!("legacy or weak vault key in use ({e}); consider rotating to a strong key")
    });
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        if let Some(bytes) = hex_decode(trimmed) {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok((key, None, warning));
            }
        }
    }
    let dk = pbkdf2_hmac_sha256(
        trimmed.as_bytes(),
        VAULT_PBKDF2_SALT,
        VAULT_PBKDF2_ITERATIONS,
        32,
    );
    let mut primary = [0u8; 32];
    primary.copy_from_slice(&dk);
    let legacy = sha256(format!("jeo-vault-key-v1:{trimmed}").as_bytes());
    let legacy_opt = (legacy != primary).then_some(legacy);
    Ok((primary, legacy_opt, warning))
}

/// Derives a 32-byte vault master key from `JEO_BOT_VAULT_KEY` (L3 + L-7):
/// - Accepts exact 64-character hex string directly as 32 bytes (rejects all-identical bytes).
/// - Otherwise requires >= 12 characters with >= 6 distinct characters and stretches via
///   100,000-round PBKDF2-HMAC-SHA256.
pub fn derive_vault_key_from_passphrase(raw: &str) -> Result<[u8; 32], VaultCryptoError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(VaultCryptoError::InvalidInput(
            "JEO_BOT_VAULT_KEY must not be empty".into(),
        ));
    }
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        if let Some(bytes) = hex_decode(trimmed) {
            if bytes.len() == 32 {
                if bytes.iter().all(|&b| b == bytes[0]) {
                    return Err(VaultCryptoError::InvalidInput(
                        "JEO_BOT_VAULT_KEY hex key must not repeat a single byte".into(),
                    ));
                }
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok(key);
            }
        }
    }
    let char_count = trimmed.chars().count();
    if char_count < VAULT_MIN_PASSPHRASE_CHARS {
        return Err(VaultCryptoError::InvalidInput(format!(
            "JEO_BOT_VAULT_KEY passphrase must be >= {VAULT_MIN_PASSPHRASE_CHARS} chars (or 64 hex chars)"
        )));
    }
    let distinct: BTreeSet<char> = trimmed.chars().collect();
    if distinct.len() < VAULT_MIN_PASSPHRASE_DISTINCT_CHARS {
        return Err(VaultCryptoError::InvalidInput(format!(
            "JEO_BOT_VAULT_KEY passphrase must contain at least {VAULT_MIN_PASSPHRASE_DISTINCT_CHARS} distinct characters"
        )));
    }
    let dk = pbkdf2_hmac_sha256(
        trimmed.as_bytes(),
        VAULT_PBKDF2_SALT,
        VAULT_PBKDF2_ITERATIONS,
        32,
    );
    let mut key = [0u8; 32];
    key.copy_from_slice(&dk);
    Ok(key)
}

/// Validates host-only credential capture fields and normalizes optional `origin_pin`.
pub fn validate_vault_capture_input(
    kind: &str,
    scope: &str,
    origin_pin: Option<&str>,
    secret: &str,
) -> Result<Option<String>, VaultCryptoError> {
    let k = kind.trim();
    if k.is_empty()
        || k.len() > 64
        || !k
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(VaultCryptoError::InvalidInput(
            "kind must be 1..=64 safe ASCII characters".into(),
        ));
    }
    let sc = scope.trim();
    if sc.is_empty() || sc.len() > 128 || sc.chars().any(|c| c.is_ascii_control() || c == '\0') {
        return Err(VaultCryptoError::InvalidInput(
            "scope must be 1..=128 non-control characters".into(),
        ));
    }
    if secret.is_empty() || secret.len() > MAX_VAULT_SECRET_BYTES || secret.contains('\0') {
        return Err(VaultCryptoError::InvalidInput(
            "secret must be non-empty, <= 16 KiB, and contain no NUL bytes".into(),
        ));
    }
    let normalized_origin = match origin_pin.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let orig = canonical_url_origin(raw).ok_or_else(|| {
                VaultCryptoError::InvalidInput(
                    "origin_pin must be a valid http:// or https:// origin".into(),
                )
            })?;
            Some(orig)
        }
        None => None,
    };
    Ok(normalized_origin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256::{hex_decode, hex_encode};

    #[test]
    fn rfc5869_hkdf_sha256_case1() {
        let ikm = [0x0bu8; 22];
        let salt = hex_decode("000102030405060708090a0b0c").unwrap();
        let info = hex_decode("f0f1f2f3f4f5f6f7f8f9").unwrap();
        let prk = hkdf_sha256_extract(&salt, &ikm);
        let okm = hkdf_sha256_expand(&prk, &info, 42);
        assert_eq!(
            hex_encode(&okm),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );
    }

    #[test]
    fn rfc8439_chacha20_block_vector() {
        let key: [u8; 32] = (0u8..32).collect::<Vec<_>>().try_into().unwrap();
        let nonce: [u8; 12] = [
            0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x4a, 0x00, 0x00, 0x00, 0x00,
        ];
        let block = chacha20_block(&key, 1, &nonce);
        assert_eq!(hex_encode(&block[..8]), "10f1e7e4d13b5915");
        assert_eq!(hex_encode(&block[56..64]), "cbd083e8a2503c4e");
    }

    #[test]
    fn vault_seal_open_roundtrip_and_tamper_detection() {
        let key = [0x42u8; 32];
        let nonce = [0x11u8; 32];
        let aad = b"jeo-bot:vault:v1";
        let plain = b"{\"api_key\":\"super-secret-value\"}";
        let sealed = vault_seal(&key, &nonce, aad, plain);
        assert!(!sealed.windows(12).any(|w| w == b"super-secret"));
        let opened = vault_open(&key, aad, &sealed).unwrap();
        assert_eq!(opened, plain);

        // Wrong key & wrong AAD fail closed
        let bad_key = [0x43u8; 32];
        assert_eq!(
            vault_open(&bad_key, aad, &sealed),
            Err(VaultCryptoError::AuthFailed)
        );
        assert_eq!(
            vault_open(&key, b"other-aad", &sealed),
            Err(VaultCryptoError::AuthFailed)
        );

        // Flip every region
        for idx in [0, 6, 40, sealed.len() - 1] {
            let mut tampered = sealed.clone();
            tampered[idx] ^= 0x01;
            assert!(
                vault_open(&key, aad, &tampered).is_err(),
                "byte {idx} undetected"
            );
        }
    }

    #[test]
    fn existing_weak_passphrase_and_hex_allowed_while_new_creation_rejects_m4() {
        let rep_hex = "aa".repeat(32);
        for weak in ["hunter2", "aaaaaaaaaaaa", rep_hex.as_str()] {
            assert!(
                derive_vault_key_from_passphrase(weak).is_err(),
                "new vault creation must reject weak key '{weak}'"
            );
            let (primary, legacy, warning) = derive_existing_vault_key_from_passphrase(weak)
                .expect("existing vault opener must accept legacy weak key");
            assert!(warning.is_some(), "expected weak key warning for '{weak}'");
            if weak.len() == 64 {
                assert!(legacy.is_none());
                assert_eq!(primary, [0xaau8; 32]);
            } else {
                assert!(legacy.is_some());
                assert_eq!(
                    legacy.unwrap(),
                    derive_legacy_pass1_vault_key(weak).unwrap()
                );
            }
        }
        assert!(derive_existing_vault_key_from_passphrase("   ").is_err());
    }

    #[test]
    fn pbkdf2_hmac_sha256_vector_and_passphrase_strength() {
        // Known PBKDF2-HMAC-SHA256 vector (password="password", salt="salt", c=1, dkLen=32)
        let dk1 = pbkdf2_hmac_sha256(b"password", b"salt", 1, 32);
        assert_eq!(
            hex_encode(&dk1),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        // Short passphrase rejected; strong passphrase derives deterministically; 64-hex direct
        assert!(derive_vault_key_from_passphrase("short").is_err());
        assert!(derive_vault_key_from_passphrase("").is_err());
        let k_a = derive_vault_key_from_passphrase("correct-horse-battery-staple").unwrap();
        let k_b = derive_vault_key_from_passphrase("correct-horse-battery-staple").unwrap();
        assert_eq!(k_a, k_b);
        let hex64 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let k_hex = derive_vault_key_from_passphrase(hex64).unwrap();
        assert_eq!(hex_encode(&k_hex), hex64);
        // L-7: Reject low-entropy repeated passphrases & all-identical hex keys.
        assert!(derive_vault_key_from_passphrase("aaaaaaaaaaaa").is_err());
        assert!(derive_vault_key_from_passphrase("abababababab").is_err());
        assert!(derive_vault_key_from_passphrase(&"0".repeat(64)).is_err());
        // M-3: Legacy Pass-1 single-SHA-256 key helper differs from PBKDF2.
        let legacy = derive_legacy_pass1_vault_key("correct-horse-battery-staple").unwrap();
        assert_ne!(legacy, k_a);
    }
}
