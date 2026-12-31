//! How a JeoBts shows to which home it belongs, before anybody sends it a token.
//!
//! The name in `/healthz` proves nothing: on a shared computer the program of somebody else can
//! take the port and say it too. So who asks sends random digits along, and the answer to them
//! needs `daemon.token` of the same home. Every JeoBts of the home can give it, also one that was
//! started with another token. The port is part of the answer: else a program on one port could
//! pass the question on to the real JeoBts on another.

use crate::{load_or_create_token, MIN_NON_LOOPBACK_TOKEN_LEN};
use jeo_bot_policy::{constant_time_eq, hex_encode, hmac_sha256};
use jeo_bot_store::BotHome;
use std::fs;
use std::io::ErrorKind;

const CONTEXT: &str = "jeobts who answers v1";

/// Where to ask. `nonce` is `random_hex(32)`, a new one for every question. A JeoBts of this
/// version answers with a `proof` beside its name.
pub fn question(nonce: &str) -> String {
    format!("/healthz?nonce={nonce}")
}

/// What `daemon.token` holds. A short one was chosen by the owner and could be guessed from a
/// proof, so it is no key.
fn key(home: &BotHome) -> Option<String> {
    let path = home.token_path();
    // Looked at before it is read: a pipe would never end.
    let meta = fs::symlink_metadata(&path).ok()?;
    let key = meta.is_file().then(|| fs::read_to_string(&path).ok())??;
    let key = key.trim();
    (key.len() >= MIN_NON_LOOPBACK_TOKEN_LEN).then(|| key.to_string())
}

/// Can a JeoBts of `home` prove at all that it is one?
pub fn has_key(home: &BotHome) -> bool {
    key(home).is_some()
}

/// Every JeoBts makes the key when it starts, because a question from anybody must not change a
/// file. What the owner has put there stays as it is.
pub(crate) fn make_key(home: &BotHome) {
    let there = fs::symlink_metadata(home.token_path());
    if there.is_err_and(|e| e.kind() == ErrorKind::NotFound) {
        // Without a key there is no proof, and `jbs mobile` says why.
        let _ = load_or_create_token(home, None);
    }
}

/// What a JeoBts of `home` answers that listens on 127.0.0.1:`port`.
pub fn home_proof(home: &BotHome, port: u16, nonce: &str) -> Option<String> {
    if nonce.len() != 64 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let message = format!("{CONTEXT}\n{port}\n{nonce}");
    let proof = hmac_sha256(key(home)?.as_bytes(), message.as_bytes());
    Some(hex_encode(&proof))
}

/// Can only a JeoBts of `home` on `port` have said that?
pub fn is_home_proof(home: &BotHome, port: u16, nonce: &str, said: &str) -> bool {
    home_proof(home, port, nonce)
        .is_some_and(|proof| constant_time_eq(proof.as_bytes(), said.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::random_hex;

    #[test]
    fn a_proof_is_good_for_one_home_one_port_and_one_question() {
        let base = std::env::temp_dir().join(format!("jbs-proof-{}", random_hex(6).unwrap()));
        let [ours, other] = ["ours", "other"].map(|name| {
            let home = BotHome::new(base.join(name));
            home.init().unwrap();
            make_key(&home);
            home
        });
        let nonce = random_hex(32).unwrap();
        let proof = home_proof(&ours, 4789, &nonce).unwrap();
        assert!(is_home_proof(&ours, 4789, &nonce, &proof));
        assert!(!is_home_proof(&other, 4789, &nonce, &proof));
        assert!(!is_home_proof(&ours, 4790, &nonce, &proof));
        let next = random_hex(32).unwrap();
        assert!(!is_home_proof(&ours, 4789, &next, &proof));
        for said in ["", &proof[1..]] {
            assert!(!is_home_proof(&ours, 4789, &nonce, said), "{said}");
        }
        // It is no way to get something else signed, and it does not give the key away.
        for odd in ["", "1", &nonce[1..], &format!("{nonce}0"), &"g".repeat(64)] {
            assert_eq!(home_proof(&ours, 4789, odd), None, "{odd}");
        }
        assert_ne!(proof, load_or_create_token(&ours, None).unwrap());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_question_changes_no_file() {
        let base = std::env::temp_dir().join(format!("jbs-key-{}", random_hex(6).unwrap()));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let nonce = random_hex(32).unwrap();
        let says = || home_proof(&home, 4789, &nonce);
        let path = home.token_path();
        assert_eq!((says(), path.exists()), (None, false));
        // Too short for a key, but it opens the JeoBts of the owner, so nobody replaces it.
        let own = "my-own-token-20-long";
        fs::write(&path, own).unwrap();
        make_key(&home);
        assert_eq!((says(), has_key(&home)), (None, false));
        assert_eq!(fs::read_to_string(&path).unwrap(), own);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        make_key(&home);
        assert_eq!(says(), None);
        fs::remove_dir(&path).unwrap();

        // Of many that start at the same moment, all use the file of the first.
        let tokens: Vec<String> = std::thread::scope(|all| {
            let starts = [(); 8].map(|()| all.spawn(|| load_or_create_token(&home, None).unwrap()));
            starts.map(|start| start.join().unwrap()).into()
        });
        assert_eq!(tokens, vec![fs::read_to_string(&path).unwrap(); 8]);
        assert!(says().is_some());
        let files = fs::read_dir(&home.root).unwrap().flatten();
        let names = files.map(|file| file.file_name().into_string().unwrap());
        let left: Vec<_> = names.filter(|name| name.starts_with("daemon")).collect();
        assert_eq!(left, ["daemon.token"]);
        let _ = fs::remove_dir_all(base);
    }
}
