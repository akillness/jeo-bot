//! macOS Keychain backend (`security -i` over stdin, NEVER on argv!) and
//! origin-bound opaque Secret Relay (`jeo_relay_...`) with `revocation_generation`.

use crate::McpError;
use jeo_bot_policy::{canonical_url_origin, ct_eq, hex_encode, sha256_hex};
use jeo_bot_store::{ensure_private_dir, now_iso, write_private_file, BotHome};
use jeo_bot_types::SecretRelayGrantRecord;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

pub const KEYCHAIN_SERVICE: &str = "jeo-bot.mcp.relay";
pub const RELAY_TOKEN_PREFIX: &str = "jeo_relay_";
pub const RELAY_HANDLES_FILENAME: &str = "relay-handles.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityStderrClass {
    Ok,
    ItemNotFound,
    KeychainUnavailableOrDenied,
}

/// Strictly distinguishes `errSecItemNotFound` (missing item) from missing default keychain,
/// locked keychain, or permission denial (`M16`).
pub fn classify_security_stderr(stderr: &str) -> SecurityStderrClass {
    let low = stderr.to_ascii_lowercase();
    if low.contains("could not find keychain")
        || low.contains("default keychain")
        || low.contains("no such keychain")
        || low.contains("interaction is not allowed")
        || low.contains("user interaction is not allowed")
        || low.contains("denied")
        || low.contains("errsecnodefaultkeychain")
        || low.contains("errsecauthfailed")
        || low.contains("errsecinteractionnotallowed")
    {
        return SecurityStderrClass::KeychainUnavailableOrDenied;
    }
    if low.contains("errsecitemnotfound")
        || low.contains("the specified item could not be found in the keychain")
    {
        return SecurityStderrClass::ItemNotFound;
    }
    if low.contains("secerr") || low.contains("error:") || low.contains("could not") {
        return SecurityStderrClass::KeychainUnavailableOrDenied;
    }
    SecurityStderrClass::Ok
}

fn relay_handles_path(home: &BotHome, bot_slug: &str) -> std::path::PathBuf {
    home.bot_dir(bot_slug).join(RELAY_HANDLES_FILENAME)
}

fn load_relay_handles_map(
    home: &BotHome,
    bot_slug: &str,
) -> Result<BTreeMap<String, String>, McpError> {
    let p = relay_handles_path(home, bot_slug);
    if !p.exists() {
        return Ok(BTreeMap::new());
    }
    let meta = fs::symlink_metadata(&p)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(McpError::Policy(
            "relay-handles.json must be a regular file".into(),
        ));
    }
    let raw = fs::read_to_string(&p)?;
    let map: BTreeMap<String, String> = serde_json::from_str(&raw)
        .map_err(|e| McpError::Policy(format!("corrupt relay-handles.json: {e}")))?;
    Ok(map)
}

/// Loads the opaque `jeo_relay_...` handle for `(bot_slug, server_name)` (never raw secrets).
pub fn load_relay_handle(
    home: &BotHome,
    bot_slug: &str,
    server_name: &str,
) -> Result<Option<String>, McpError> {
    let map = load_relay_handles_map(home, bot_slug)?;
    Ok(map.get(server_name).cloned())
}

pub fn save_relay_handle(
    home: &BotHome,
    bot_slug: &str,
    server_name: &str,
    opaque_token: &str,
) -> Result<(), McpError> {
    if !opaque_token.starts_with(RELAY_TOKEN_PREFIX) {
        return Err(McpError::Policy(
            "refusing to store non-opaque relay handle".into(),
        ));
    }
    let mut map = load_relay_handles_map(home, bot_slug)?;
    map.insert(server_name.to_string(), opaque_token.to_string());
    ensure_private_dir(&home.bot_dir(bot_slug))?;
    let bytes = serde_json::to_vec_pretty(&map)?;
    write_private_file(&relay_handles_path(home, bot_slug), &bytes)?;
    Ok(())
}

pub fn remove_relay_handle(
    home: &BotHome,
    bot_slug: &str,
    server_name: &str,
) -> Result<(), McpError> {
    let mut map = load_relay_handles_map(home, bot_slug)?;
    if map.remove(server_name).is_some() {
        ensure_private_dir(&home.bot_dir(bot_slug))?;
        let bytes = serde_json::to_vec_pretty(&map)?;
        write_private_file(&relay_handles_path(home, bot_slug), &bytes)?;
    }
    Ok(())
}

pub trait SecretKeychain: Send + Sync {
    fn is_available(&self) -> bool;
    fn set_secret(&self, account: &str, secret: &str) -> Result<(), McpError>;
    fn get_secret(&self, account: &str) -> Result<Option<String>, McpError>;
    fn delete_secret(&self, account: &str) -> Result<(), McpError>;
}

fn validate_keychain_account(account: &str) -> Result<(), McpError> {
    if account.is_empty()
        || account.len() > 128
        || !account
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
    {
        return Err(McpError::Policy(format!(
            "invalid keychain account identifier '{account}'"
        )));
    }
    Ok(())
}

fn hex_decode(raw: &str) -> Result<Vec<u8>, McpError> {
    let trimmed = raw.trim();
    if trimmed.len() % 2 != 0 {
        return Err(McpError::Protocol("odd-length hex keychain payload".into()));
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let b = trimmed.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let pair = std::str::from_utf8(&b[i..i + 2])
            .map_err(|_| McpError::Protocol("non-UTF8 hex keychain payload".into()))?;
        let val = u8::from_str_radix(pair, 16)
            .map_err(|_| McpError::Protocol("invalid hex digit in keychain payload".into()))?;
        out.push(val);
        i += 2;
    }
    Ok(out)
}

/// Production macOS Keychain backend invoking `/usr/bin/security -i` via stdin only.
/// Secret values are hex-encoded inside stdin so they NEVER appear on argv (`ps`)
/// and cannot inject commands or quotes into `security -i`.
#[derive(Debug, Default)]
pub struct MacOsKeychain;

impl MacOsKeychain {
    #[cfg(target_os = "macos")]
    fn run_security_stdin(&self, cmd_line: &str) -> Result<(String, String), McpError> {
        let mut child = Command::new("/usr/bin/security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| McpError::Unavailable(format!("OS keychain unavailable: {e}")))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(format!("{cmd_line}\nquit\n").as_bytes())
                .map_err(|e| McpError::Unavailable(format!("keychain stdin write failed: {e}")))?;
            stdin
                .flush()
                .map_err(|e| McpError::Unavailable(format!("keychain stdin flush failed: {e}")))?;
        }

        let output = child
            .wait_with_output()
            .map_err(|e| McpError::Unavailable(format!("keychain process wait failed: {e}")))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if !output.status.success() {
            return Err(McpError::Unavailable(format!(
                "security -i exited with {}: {}",
                output.status,
                stderr.trim()
            )));
        }
        Ok((stdout, stderr))
    }
}

impl SecretKeychain for MacOsKeychain {
    fn is_available(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            std::path::Path::new("/usr/bin/security").is_file()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    fn set_secret(&self, account: &str, secret: &str) -> Result<(), McpError> {
        validate_keychain_account(account)?;
        if !self.is_available() {
            return Err(McpError::Unavailable(
                "OS keychain unavailable on this platform (refusing plaintext secret storage)"
                    .into(),
            ));
        }
        #[cfg(target_os = "macos")]
        {
            // Prefix hex payload with "hex:" encoded as pure ASCII hex so stdin contains strictly [0-9a-f].
            let encoded = format!("hex:{}", hex_encode(secret.as_bytes()));
            let line =
                format!("add-generic-password -U -s {KEYCHAIN_SERVICE} -a {account} -w {encoded}");
            let (_stdout, stderr) = self.run_security_stdin(&line)?;
            if classify_security_stderr(&stderr) != SecurityStderrClass::Ok {
                return Err(McpError::Unavailable(format!(
                    "keychain store failed: {}",
                    stderr.trim()
                )));
            }
            // M16: Verify write via read-back instead of trusting stderr alone.
            match self.get_secret(account)? {
                Some(stored) if ct_eq(stored.as_bytes(), secret.as_bytes()) => Ok(()),
                _ => Err(McpError::Unavailable(
                    "keychain write verification read-back failed".into(),
                )),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = secret;
            Err(McpError::Unavailable(
                "OS keychain unavailable on this platform".into(),
            ))
        }
    }

    fn get_secret(&self, account: &str) -> Result<Option<String>, McpError> {
        validate_keychain_account(account)?;
        if !self.is_available() {
            return Err(McpError::Unavailable(
                "OS keychain unavailable on this platform".into(),
            ));
        }
        #[cfg(target_os = "macos")]
        {
            let line = format!("find-generic-password -s {KEYCHAIN_SERVICE} -a {account} -w");
            let (stdout, stderr) = self.run_security_stdin(&line)?;
            match classify_security_stderr(&stderr) {
                SecurityStderrClass::ItemNotFound => return Ok(None),
                SecurityStderrClass::KeychainUnavailableOrDenied => {
                    return Err(McpError::Unavailable(format!(
                        "keychain lookup failed: {}",
                        stderr.trim()
                    )));
                }
                SecurityStderrClass::Ok => {}
            }
            let val = stdout.trim();
            if val.is_empty() {
                return Ok(None);
            }
            if let Some(hex_part) = val.strip_prefix("hex:") {
                let bytes = hex_decode(hex_part)?;
                let decoded = String::from_utf8(bytes)
                    .map_err(|_| McpError::Protocol("keychain secret is not valid UTF-8".into()))?;
                Ok(Some(decoded))
            } else {
                Ok(Some(val.to_string()))
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(McpError::Unavailable(
                "OS keychain unavailable on this platform".into(),
            ))
        }
    }

    fn delete_secret(&self, account: &str) -> Result<(), McpError> {
        validate_keychain_account(account)?;
        if !self.is_available() {
            return Err(McpError::Unavailable(
                "OS keychain unavailable on this platform".into(),
            ));
        }
        #[cfg(target_os = "macos")]
        {
            let line = format!("delete-generic-password -s {KEYCHAIN_SERVICE} -a {account}");
            let (_stdout, stderr) = self.run_security_stdin(&line)?;
            match classify_security_stderr(&stderr) {
                SecurityStderrClass::ItemNotFound | SecurityStderrClass::Ok => Ok(()),
                SecurityStderrClass::KeychainUnavailableOrDenied => Err(McpError::Unavailable(
                    format!("keychain delete failed: {}", stderr.trim()),
                )),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(())
        }
    }
}

/// In-memory trait-based mock backend strictly for unit tests.
#[derive(Clone, Default)]
pub struct MockKeychain {
    available: bool,
    entries: Arc<Mutex<BTreeMap<String, String>>>,
}

impl MockKeychain {
    pub fn available() -> Self {
        Self {
            available: true,
            entries: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    pub fn unavailable() -> Self {
        Self {
            available: false,
            entries: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }
}

impl SecretKeychain for MockKeychain {
    fn is_available(&self) -> bool {
        self.available
    }

    fn set_secret(&self, account: &str, secret: &str) -> Result<(), McpError> {
        validate_keychain_account(account)?;
        if !self.available {
            return Err(McpError::Unavailable(
                "mock keychain unavailable (fail-closed refusal)".into(),
            ));
        }
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn get_secret(&self, account: &str) -> Result<Option<String>, McpError> {
        validate_keychain_account(account)?;
        if !self.available {
            return Err(McpError::Unavailable("mock keychain unavailable".into()));
        }
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(account)
            .cloned())
    }

    fn delete_secret(&self, account: &str) -> Result<(), McpError> {
        validate_keychain_account(account)?;
        if !self.available {
            return Err(McpError::Unavailable("mock keychain unavailable".into()));
        }
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(account);
        Ok(())
    }
}

pub struct SecretRelayManager<K: SecretKeychain = MacOsKeychain> {
    home: BotHome,
    keychain: K,
}

impl SecretRelayManager<MacOsKeychain> {
    pub fn production(home: BotHome) -> Self {
        Self {
            home,
            keychain: MacOsKeychain,
        }
    }
}

impl<K: SecretKeychain> SecretRelayManager<K> {
    pub fn new(home: BotHome, keychain: K) -> Self {
        Self { home, keychain }
    }

    pub fn is_keychain_available(&self) -> bool {
        self.keychain.is_available()
    }

    /// Creates an opaque `jeo_relay_...` token bound strictly to `canonical_url_origin(target_url)`
    /// and the server's current `revocation_generation`. Stores the raw upstream secret ONLY in OS
    /// keychain (never SQLite, never JSON).
    pub fn issue_grant(
        &self,
        bot_slug: &str,
        server_name: &str,
        target_url: &str,
        upstream_secret: &str,
    ) -> Result<(String, SecretRelayGrantRecord), McpError> {
        if !self.keychain.is_available() {
            return Err(McpError::Unavailable(
                "OS keychain unavailable; refusing to persist remote MCP OAuth/secret relay grant"
                    .into(),
            ));
        }
        if upstream_secret.trim().is_empty() {
            return Err(McpError::Policy("upstream secret must not be empty".into()));
        }
        let origin = canonical_url_origin(target_url)
            .ok_or_else(|| McpError::Policy(format!("invalid MCP origin URL '{target_url}'")))?;
        let db = self.home.open_db()?;
        let current_gen = db
            .get_bot_mcp_tool(bot_slug, server_name)?
            .map(|r| r.revocation_generation)
            .unwrap_or(0);
        let grant_id = format!("rly_{}", random_hex_local(6)?);
        let opaque_token = format!("{RELAY_TOKEN_PREFIX}{}", random_hex_local(24)?);
        let token_hash = sha256_hex(opaque_token.as_bytes());
        let keychain_account = format!("{bot_slug}:{server_name}:{grant_id}");

        self.keychain
            .set_secret(&keychain_account, upstream_secret)?;

        let rec = SecretRelayGrantRecord {
            grant_id,
            bot_slug: bot_slug.to_string(),
            server_name: server_name.to_string(),
            pinned_origin: origin,
            token_sha256: token_hash,
            keychain_account: keychain_account.clone(),
            revocation_generation: current_gen,
            revoked: false,
            created_at: now_iso(),
            revoked_at: None,
        };
        if let Err(err) = db.insert_secret_relay_grant(&rec) {
            let _ = self.keychain.delete_secret(&keychain_account);
            return Err(err.into());
        }
        Ok((opaque_token, rec))
    }

    /// Resolves the upstream `Authorization: Bearer <secret>` header ONLY when:
    /// 1. `relay_token` matches the SHA-256 hashed grant (`ct_eq`)
    /// 2. the grant is NOT revoked
    /// 3. `canonical_url_origin(request_url)` EXACTLY equals `grant.pinned_origin`
    /// 4. `grant.revocation_generation` matches the server's current `revocation_generation`.
    pub fn resolve_auth_header_for_origin(
        &self,
        relay_token: &str,
        request_url: &str,
    ) -> Result<String, McpError> {
        if !relay_token.starts_with(RELAY_TOKEN_PREFIX) {
            return Err(McpError::Policy("invalid relay token format".into()));
        }
        let req_origin = canonical_url_origin(request_url)
            .ok_or_else(|| McpError::Policy("invalid target URL for secret relay".into()))?;
        let token_hash = sha256_hex(relay_token.as_bytes());
        let db = self.home.open_db()?;
        let grant = db
            .get_secret_relay_grant_by_token_sha256(&token_hash)?
            .ok_or_else(|| McpError::Policy("relay token not recognized".into()))?;
        if !ct_eq(grant.token_sha256.as_bytes(), token_hash.as_bytes()) {
            return Err(McpError::Policy("relay token hash mismatch".into()));
        }
        if grant.revoked {
            return Err(McpError::Policy("relay token has been revoked".into()));
        }
        if grant.pinned_origin != req_origin {
            return Err(McpError::Policy(format!(
                "relay origin mismatch: pinned '{}', requested '{req_origin}'",
                grant.pinned_origin
            )));
        }
        let current_gen = db
            .get_bot_mcp_tool(&grant.bot_slug, &grant.server_name)?
            .map(|r| r.revocation_generation)
            .unwrap_or(0);
        if grant.revocation_generation != current_gen {
            return Err(McpError::Policy(
                "relay token invalidated by newer revocation_generation".into(),
            ));
        }
        let secret = self
            .keychain
            .get_secret(&grant.keychain_account)?
            .ok_or_else(|| McpError::Unavailable("relay secret missing from keychain".into()))?;
        Ok(format!("Bearer {secret}"))
    }

    /// Immediately revokes all grants for `(bot_slug, server_name)`, increments
    /// `revocation_generation`, and deletes stored secrets from the keychain.
    pub fn revoke_server(&self, bot_slug: &str, server_name: &str) -> Result<u64, McpError> {
        let db = self.home.open_db()?;
        let (next_gen, accounts) = db.revoke_secret_relay_grants(bot_slug, server_name)?;
        drop(db);
        if self.keychain.is_available() {
            for acct in accounts {
                let _ = self.keychain.delete_secret(&acct);
            }
        }
        Ok(next_gen)
    }
}

fn random_hex_local(bytes: usize) -> Result<String, McpError> {
    jeo_bot_store::random_hex(bytes).map_err(McpError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_unavailable_keychain_and_enforces_origin_and_revocation_generation() {
        let base = std::env::temp_dir().join(format!(
            "jeo-relay-{}",
            jeo_bot_store::random_hex(5).unwrap()
        ));
        let home = BotHome::new(base.clone());
        home.init().unwrap();

        // Fail-closed when keychain unavailable
        let unavail = SecretRelayManager::new(home.clone(), MockKeychain::unavailable());
        assert!(matches!(
            unavail.issue_grant("alpha", "srv", "https://mcp.example.com/v1", "sk-secret-1"),
            Err(McpError::Unavailable(_))
        ));

        // Seed bot_mcp_tools row
        let db = home.open_db().unwrap();
        db.upsert_bot_mcp_tool(&jeo_bot_types::BotMcpToolRecord {
            bot_slug: "alpha".into(),
            server_name: "srv".into(),
            transport: "http".into(),
            target: "https://mcp.example.com/v1".into(),
            enabled: true,
            pinned_origin: Some("https://mcp.example.com".into()),
            tool_digests_json: "{}".into(),
            revocation_generation: 0,
            updated_at: now_iso(),
        })
        .unwrap();
        drop(db);

        let mgr = SecretRelayManager::new(home.clone(), MockKeychain::available());
        let (tok, rec) = mgr
            .issue_grant(
                "alpha",
                "srv",
                "https://mcp.example.com/v1",
                "upstream-tok-99",
            )
            .unwrap();
        assert!(tok.starts_with(RELAY_TOKEN_PREFIX));
        assert_eq!(rec.revocation_generation, 0);

        // Exact origin match succeeds
        let hdr = mgr
            .resolve_auth_header_for_origin(&tok, "https://mcp.example.com/other/path")
            .unwrap();
        assert_eq!(hdr, "Bearer upstream-tok-99");

        // Mismatched origin rejected
        assert!(mgr
            .resolve_auth_header_for_origin(&tok, "https://evil.example.com/v1")
            .is_err());

        // Revoke increments generation and immediately invalidates
        let next_gen = mgr.revoke_server("alpha", "srv").unwrap();
        assert_eq!(next_gen, 1);
        assert!(mgr
            .resolve_auth_header_for_origin(&tok, "https://mcp.example.com/v1")
            .is_err());

        // M16: classify_security_stderr distinguishes item-not-found from missing keychain
        assert_eq!(
            classify_security_stderr("The specified item could not be found in the keychain."),
            SecurityStderrClass::ItemNotFound
        );
        assert_eq!(
            classify_security_stderr("A default keychain could not be found."),
            SecurityStderrClass::KeychainUnavailableOrDenied
        );
        assert_eq!(
            classify_security_stderr("User interaction is not allowed."),
            SecurityStderrClass::KeychainUnavailableOrDenied
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
