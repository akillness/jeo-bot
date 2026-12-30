//! Proxy-only key: what other apps get instead of `daemon.token`.
//!
//! `daemon.token` is the owner credential (it can confirm tasks and change settings). Editors
//! and SDKs that only need the OpenAI/Anthropic compatible endpoints get this key, which is
//! accepted on `GET /v1/models`, `POST /v1/chat/completions` and `POST /v1/messages` only.

use crate::{OrchError, MIN_NON_LOOPBACK_TOKEN_LEN};
use jeo_bot_policy::constant_time_eq;
use jeo_bot_store::{random_hex, write_private_file, BotHome};
use std::fs;
use std::path::PathBuf;

pub const PROXY_KEY_FILE: &str = "proxy.token";

/// `proxy.token`, next to `daemon.token`.
pub fn proxy_key_path(home: &BotHome) -> PathBuf {
    home.token_path().with_file_name(PROXY_KEY_FILE)
}

fn read_proxy_key(home: &BotHome) -> Result<Option<String>, OrchError> {
    let path = proxy_key_path(home);
    let meta = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !meta.file_type().is_file() {
        return Err(OrchError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "proxy.token must be a regular file",
        )));
    }
    let key = fs::read_to_string(&path)?.trim().to_string();
    Ok((key.len() >= MIN_NON_LOOPBACK_TOKEN_LEN).then_some(key))
}

pub fn load_or_create_proxy_key(home: &BotHome) -> Result<String, OrchError> {
    match read_proxy_key(home)? {
        Some(key) => Ok(key),
        None => rotate_proxy_key(home),
    }
}

/// Replace the key. A running server reads the file on every use, so the old key stops working
/// at once.
pub fn rotate_proxy_key(home: &BotHome) -> Result<String, OrchError> {
    // Reject a symlink or directory in place of the file instead of writing through it.
    read_proxy_key(home)?;
    let key = random_hex(32)?;
    write_private_file(&proxy_key_path(home), key.as_bytes())?;
    Ok(key)
}

pub(crate) fn matches(home: &BotHome, candidate: &str) -> bool {
    read_proxy_key(home)
        .ok()
        .flatten()
        .is_some_and(|key| constant_time_eq(candidate.as_bytes(), key.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_created_on_demand_kept_private_and_rotated() {
        let base =
            std::env::temp_dir().join(format!("jeo-bot-proxy-key-{}", random_hex(6).unwrap()));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        assert!(!matches(&home, ""));
        let first = load_or_create_proxy_key(&home).unwrap();
        assert_eq!(load_or_create_proxy_key(&home).unwrap(), first);
        assert_ne!(crate::load_or_create_token(&home, None).unwrap(), first);
        assert!(matches(&home, &first));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(proxy_key_path(&home))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let second = rotate_proxy_key(&home).unwrap();
        assert!(matches(&home, &second));
        assert!(!matches(&home, &first), "rotation ends the old key");
        #[cfg(unix)]
        {
            let target = base.join("elsewhere");
            fs::write(&target, "x".repeat(64)).unwrap();
            fs::remove_file(proxy_key_path(&home)).unwrap();
            std::os::unix::fs::symlink(&target, proxy_key_path(&home)).unwrap();
            assert!(!matches(&home, &"x".repeat(64)));
            assert!(rotate_proxy_key(&home).is_err());
            assert_eq!(fs::read_to_string(&target).unwrap(), "x".repeat(64));
        }
        let _ = fs::remove_dir_all(base);
    }
}
