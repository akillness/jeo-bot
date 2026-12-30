//! Pure-Rust FIPS 180-4 SHA-256, RFC 2104 HMAC-SHA256, and constant-time comparison.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const INITIAL: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

#[inline(always)]
fn compress_block(state: &mut [u32; 8], chunk: &[u8; 64]) {
    let mut w = [0u32; 16];
    for (slot, c) in w.iter_mut().zip(chunk.chunks_exact(4)) {
        *slot = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    macro_rules! rnd {
        ($a:ident,$b:ident,$c:ident,$d:ident,$e:ident,$f:ident,$g:ident,$h:ident,$k:expr,$w:expr) => {
            let s1 = $e.rotate_right(6) ^ $e.rotate_right(11) ^ $e.rotate_right(25);
            let ch = (($f ^ $g) & $e) ^ $g;
            let t1 = $h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add($k)
                .wrapping_add($w);
            let s0 = $a.rotate_right(2) ^ $a.rotate_right(13) ^ $a.rotate_right(22);
            let maj = ($a & ($b | $c)) | ($b & $c);
            $d = $d.wrapping_add(t1);
            $h = t1.wrapping_add(s0.wrapping_add(maj));
        };
    }
    macro_rules! sched {
        ($i:expr) => {{
            let w15 = w[($i + 1) & 15];
            let w2 = w[($i + 14) & 15];
            let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
            let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
            let nv = w[$i & 15]
                .wrapping_add(s0)
                .wrapping_add(w[($i + 9) & 15])
                .wrapping_add(s1);
            w[$i & 15] = nv;
            nv
        }};
    }

    rnd!(a, b, c, d, e, f, g, h, K[0], w[0]);
    rnd!(h, a, b, c, d, e, f, g, K[1], w[1]);
    rnd!(g, h, a, b, c, d, e, f, K[2], w[2]);
    rnd!(f, g, h, a, b, c, d, e, K[3], w[3]);
    rnd!(e, f, g, h, a, b, c, d, K[4], w[4]);
    rnd!(d, e, f, g, h, a, b, c, K[5], w[5]);
    rnd!(c, d, e, f, g, h, a, b, K[6], w[6]);
    rnd!(b, c, d, e, f, g, h, a, K[7], w[7]);
    rnd!(a, b, c, d, e, f, g, h, K[8], w[8]);
    rnd!(h, a, b, c, d, e, f, g, K[9], w[9]);
    rnd!(g, h, a, b, c, d, e, f, K[10], w[10]);
    rnd!(f, g, h, a, b, c, d, e, K[11], w[11]);
    rnd!(e, f, g, h, a, b, c, d, K[12], w[12]);
    rnd!(d, e, f, g, h, a, b, c, K[13], w[13]);
    rnd!(c, d, e, f, g, h, a, b, K[14], w[14]);
    rnd!(b, c, d, e, f, g, h, a, K[15], w[15]);

    let mut base = 16usize;
    while base < 64 {
        let ks = &K[base..base + 16];
        let w0 = sched!(0);
        rnd!(a, b, c, d, e, f, g, h, ks[0], w0);
        let w1 = sched!(1);
        rnd!(h, a, b, c, d, e, f, g, ks[1], w1);
        let w2 = sched!(2);
        rnd!(g, h, a, b, c, d, e, f, ks[2], w2);
        let w3 = sched!(3);
        rnd!(f, g, h, a, b, c, d, e, ks[3], w3);
        let w4 = sched!(4);
        rnd!(e, f, g, h, a, b, c, d, ks[4], w4);
        let w5 = sched!(5);
        rnd!(d, e, f, g, h, a, b, c, ks[5], w5);
        let w6 = sched!(6);
        rnd!(c, d, e, f, g, h, a, b, ks[6], w6);
        let w7 = sched!(7);
        rnd!(b, c, d, e, f, g, h, a, ks[7], w7);
        let w8 = sched!(8);
        rnd!(a, b, c, d, e, f, g, h, ks[8], w8);
        let w9 = sched!(9);
        rnd!(h, a, b, c, d, e, f, g, ks[9], w9);
        let w10 = sched!(10);
        rnd!(g, h, a, b, c, d, e, f, ks[10], w10);
        let w11 = sched!(11);
        rnd!(f, g, h, a, b, c, d, e, ks[11], w11);
        let w12 = sched!(12);
        rnd!(e, f, g, h, a, b, c, d, ks[12], w12);
        let w13 = sched!(13);
        rnd!(d, e, f, g, h, a, b, c, ks[13], w13);
        let w14 = sched!(14);
        rnd!(c, d, e, f, g, h, a, b, ks[14], w14);
        let w15 = sched!(15);
        rnd!(b, c, d, e, f, g, h, a, ks[15], w15);
        base += 16;
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

struct Sha256Hasher {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256Hasher {
    fn new() -> Self {
        Self {
            state: INITIAL,
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                compress_block(&mut self.state, &self.buf);
                self.buf_len = 0;
            }
        }
        let chunks = data.chunks_exact(64);
        let rem = chunks.remainder();
        for chunk in chunks {
            if let Ok(arr) = <&[u8; 64]>::try_from(chunk) {
                compress_block(&mut self.state, arr);
            }
        }
        if !rem.is_empty() {
            self.buf[..rem.len()].copy_from_slice(rem);
            self.buf_len = rem.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            compress_block(&mut self.state, &self.buf);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        compress_block(&mut self.state, &self.buf);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

/// Zero-copy streaming FIPS 180-4 SHA-256 (zero heap allocation).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256Hasher::new();
    h.update(data);
    h.finalize()
}

/// Zero-copy streaming SHA-256 hex digest of `prefix || ":" || body`.
pub fn sha256_colon_pair_hex(prefix: &[u8], body: &[u8]) -> String {
    let mut h = Sha256Hasher::new();
    h.update(prefix);
    h.update(b":");
    h.update(body);
    hex_encode(&h.finalize())
}

pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block_key = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha256(key);
        block_key[..32].copy_from_slice(&hashed);
    } else {
        block_key[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0u8; 64];
    let mut opad = [0u8; 64];
    for i in 0..64 {
        ipad[i] = block_key[i] ^ 0x36;
        opad[i] = block_key[i] ^ 0x5c;
    }

    let mut inner = Sha256Hasher::new();
    inner.update(&ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256Hasher::new();
    outer.update(&opad);
    outer.update(&inner_hash);
    outer.finalize()
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

pub fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex_encode(&sha256(data))
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let max_len = a.len().max(b.len());
    let mut diff: u8 = (a.len() ^ b.len()) as u8;
    for i in 0..max_len {
        let ba = if i < a.len() { a[i] } else { 0 };
        let bb = if i < b.len() { b[i] } else { 0 };
        diff |= std::hint::black_box(ba ^ bb);
    }
    if a.len() != b.len() {
        return false;
    }
    std::hint::black_box(diff) == 0
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    constant_time_eq(a, b)
}

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Pure-Rust RFC 4648 standard Base64 encoder (zero unsafe, zero external crates).
pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0usize;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        out.push(B64_TABLE[(b0 >> 2) as usize] as char);
        out.push(B64_TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < input.len() {
            out.push(B64_TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(B64_TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Pure-Rust RFC 4648 standard Base64 decoder accepting padded or unpadded input.
/// Rejects whitespace, illegal characters, and invalid trailing lengths.
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let trimmed = match (bytes.last(), bytes.len().checked_sub(2).map(|i| bytes[i])) {
        (Some(b'='), Some(b'=')) => &bytes[..bytes.len() - 2],
        (Some(b'='), _) => &bytes[..bytes.len() - 1],
        _ => bytes,
    };
    if trimmed.contains(&b'=') || trimmed.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((trimmed.len() * 3) / 4);
    let mut i = 0usize;
    while i < trimmed.len() {
        let v0 = b64_val(trimmed[i])?;
        let v1 = b64_val(*trimmed.get(i + 1)?)?;
        out.push((v0 << 2) | (v1 >> 4));
        if let Some(&c2) = trimmed.get(i + 2) {
            let v2 = b64_val(c2)?;
            out.push((v1 << 4) | (v2 >> 2));
            if let Some(&c3) = trimmed.get(i + 3) {
                let v3 = b64_val(c3)?;
                out.push((v2 << 6) | v3);
            }
        }
        i += 4;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nist_sha256_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rfc4231_hmac_sha256_vectors() {
        // Test Case 1
        let key1 = [0x0bu8; 20];
        assert_eq!(
            hex_encode(&hmac_sha256(&key1, b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // Test Case 2
        assert_eq!(
            hex_encode(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test Case 3
        let key3 = [0xaau8; 20];
        let data3 = [0xddu8; 50];
        assert_eq!(
            hex_encode(&hmac_sha256(&key3, &data3)),
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"
        );
        // Test Case 4
        let key4 = hex_decode("0102030405060708090a0b0c0d0e0f10111213141516171819").unwrap();
        let data4 = [0xcdu8; 50];
        assert_eq!(
            hex_encode(&hmac_sha256(&key4, &data4)),
            "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b"
        );
    }

    #[test]
    fn hex_decode_rejects_invalid_and_odd() {
        assert_eq!(hex_decode("0aFf"), Some(vec![0x0a, 0xff]));
        assert_eq!(hex_decode("0af"), None);
        assert_eq!(hex_decode("zzzz"), None);
    }

    #[test]
    fn constant_time_eq_checks_exact_match() {
        assert!(constant_time_eq(b"secret-token", b"secret-token"));
        assert!(ct_eq(b"secret-token", b"secret-token"));
        assert!(!constant_time_eq(b"secret-token", b"secret-tokeN"));
        assert!(!constant_time_eq(b"short", b"longer-value"));
    }

    #[test]
    fn rfc4648_base64_vectors() {
        for (plain, enc) in [
            (b"".as_slice(), ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(plain), enc);
            assert_eq!(base64_decode(enc).as_deref(), Some(plain));
        }
        assert_eq!(
            base64_decode("Zm9vYmFy").as_deref(),
            Some(b"foobar".as_slice())
        );
        assert_eq!(base64_decode("Zm9vYg").as_deref(), Some(b"foob".as_slice()));
        assert_eq!(base64_decode("a"), None);
        assert_eq!(base64_decode("Z=8="), None);
        assert_eq!(base64_decode("****"), None);
    }
}
