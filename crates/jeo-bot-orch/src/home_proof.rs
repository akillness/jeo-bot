//! How a JeoBts shows to which home it belongs, before anybody sends it a token.
//!
//! The name in `/healthz` proves nothing: on a shared computer the program of somebody else can
//! take the port and say it too. So who asks sends random digits along, and the answer to them
//! needs `daemon.token` of the same home. Every JeoBts of the home can give it, also one that was
//! started with another token. The port is part of the answer: else a program on one port could
//! pass the question on to the real JeoBts on another.

use crate::load_or_create_token;
use jeo_bot_policy::{constant_time_eq, hex_encode, hmac_sha256};
use jeo_bot_store::BotHome;

const CONTEXT: &str = "jeobts who answers v1";

/// Where to ask. `nonce` is `random_hex(32)`, a new one for every question. A JeoBts of this
/// version answers with a `proof` beside its name.
pub fn question(nonce: &str) -> String {
    format!("/healthz?nonce={nonce}")
}

/// What a JeoBts of `home` answers that listens on 127.0.0.1:`port`.
pub fn home_proof(home: &BotHome, port: u16, nonce: &str) -> Option<String> {
    if nonce.len() != 64 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    // Always a long random one. A token that the owner chose could be guessed from the answer.
    let key = load_or_create_token(home, None).ok()?;
    let message = format!("{CONTEXT}\n{port}\n{nonce}");
    Some(hex_encode(&hmac_sha256(key.as_bytes(), message.as_bytes())))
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
        let _ = std::fs::remove_dir_all(base);
    }
}
