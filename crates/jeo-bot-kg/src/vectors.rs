//! Symmetric `int8_sym` vector codec (1,024 B for 1024-d) and offline 256-d signed
//! Korean-particle-aware hashing embedder (`hash-ngram-v1`).

use crate::{has_cjk, split_script_boundaries, strip_ko_suffix_2pass, KgDb, KgError};
use jeo_bot_store::now_iso;
use jeo_bot_types::{EmbeddingProvider, JevError};
use rusqlite::params;
use std::time::Instant;

pub const HASH_NGRAM_MODEL_ID: &str = "hash-ngram-v1";
pub const HASH_NGRAM_DIM: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedInt8 {
    pub scale: f32,
    pub l2_norm: f32,
    pub bytes: Vec<u8>,
}

pub fn quantize_int8_sym(vec: &[f32]) -> QuantizedInt8 {
    let mut max_abs = 0.0f32;
    let mut norm_sq = 0.0f64;
    for &v in vec {
        let f = if v.is_finite() { v } else { 0.0 };
        max_abs = max_abs.max(f.abs());
        norm_sq += f64::from(f) * f64::from(f);
    }
    let scale = if max_abs > 0.0 { max_abs / 127.0 } else { 1.0 };
    let inv = if max_abs > 0.0 { 1.0 / scale } else { 0.0 };
    let mut bytes = Vec::with_capacity(vec.len());
    for &v in vec {
        let f = if v.is_finite() { v } else { 0.0 };
        let q = (f * inv).round().clamp(-127.0, 127.0) as i8;
        bytes.push(q as u8);
    }
    QuantizedInt8 {
        scale,
        l2_norm: norm_sq.sqrt() as f32,
        bytes,
    }
}

pub fn dequantize_int8_sym(q: &QuantizedInt8) -> Vec<f32> {
    q.bytes
        .iter()
        .map(|&b| f32::from(b as i8) * q.scale)
        .collect()
}

pub fn cosine_f32(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom > 0.0 {
        (dot / denom) as f32
    } else {
        0.0
    }
}

pub fn cosine_int8_sym(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0i64;
    let mut na = 0i64;
    let mut nb = 0i64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xi = i64::from(x as i8);
        let yi = i64::from(y as i8);
        dot += xi * yi;
        na += xi * xi;
        nb += yi * yi;
    }
    let denom = (na as f64).sqrt() * (nb as f64).sqrt();
    if denom > 0.0 {
        (dot as f64 / denom) as f32
    } else {
        0.0
    }
}

pub fn cosine_query_f32_vs_int8(query: &[f32], q_bytes: &[u8], scale: f32) -> f32 {
    if query.len() != q_bytes.len() || query.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut nq = 0.0f64;
    let mut nv = 0.0f64;
    let sc = f64::from(scale);
    for (&qf, &vb) in query.iter().zip(q_bytes.iter()) {
        let xf = f64::from(qf);
        let vf = f64::from(vb as i8) * sc;
        dot += xf * vf;
        nq += xf * xf;
        nv += vf * vf;
    }
    let denom = nq.sqrt() * nv.sqrt();
    if denom > 0.0 {
        (dot / denom) as f32
    } else {
        0.0
    }
}

/// Zero-network deterministic 256-d signed-hashing embedder (`strip_ko_particle` + 3/4-grams).
#[derive(Debug, Default, Clone, Copy)]
pub struct OfflineDeterministicHash;

impl OfflineDeterministicHash {
    pub const fn new() -> Self {
        Self
    }

    pub fn embed_sync(&self, text: &str) -> Vec<f32> {
        let mut vec = vec![0.0f32; HASH_NGRAM_DIM];
        let lower = split_script_boundaries(&text.to_lowercase());

        for raw in lower.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
            let trimmed = raw.trim_matches(|c| c == '-' || c == '_');
            if trimmed.is_empty() {
                continue;
            }
            let stem = strip_ko_suffix_2pass(trimmed);
            add_signed_feature(&mut vec, stem.as_bytes(), 1.5);
            let chars: Vec<char> = stem.chars().collect();
            if has_cjk(stem) && chars.len() >= 2 {
                for w in chars.windows(2) {
                    let s: String = w.iter().collect();
                    add_signed_feature(&mut vec, s.as_bytes(), 0.8);
                }
            }
            for n in [3usize, 4usize] {
                if chars.len() >= n {
                    for w in chars.windows(n) {
                        let s: String = w.iter().collect();
                        add_signed_feature(&mut vec, s.as_bytes(), 0.7);
                    }
                }
            }
        }

        let norm_sq: f64 = vec.iter().map(|&v| f64::from(v) * f64::from(v)).sum();
        let norm = norm_sq.sqrt();
        if norm > 0.0 {
            let inv = (1.0 / norm) as f32;
            for x in &mut vec {
                *x *= inv;
            }
        }
        vec
    }
}

impl EmbeddingProvider for OfflineDeterministicHash {
    fn model_id(&self) -> &str {
        HASH_NGRAM_MODEL_ID
    }

    fn dim(&self) -> usize {
        HASH_NGRAM_DIM
    }

    fn embed(&self, text: &str, _deadline: Instant) -> Result<Vec<f32>, JevError> {
        Ok(self.embed_sync(text))
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn add_signed_feature(vec: &mut [f32], feat: &[u8], weight: f32) {
    let h = fnv1a_64(feat);
    let idx = (h as usize) % vec.len();
    let sign = if (h >> 63) & 1 == 0 { 1.0 } else { -1.0 };
    vec[idx] += sign * weight;
}

impl KgDb {
    pub fn upsert_vector(
        &self,
        target_kind: &str,
        target_id: &str,
        bot_slug: &str,
        model_id: &str,
        vec: &[f32],
        content_hash: &str,
    ) -> Result<(), KgError> {
        if vec.is_empty() || vec.len() > 4096 {
            return Err(KgError::InvalidArg(format!(
                "vector dim {} outside 1..=4096",
                vec.len()
            )));
        }
        let q = quantize_int8_sym(vec);
        let ts = now_iso();
        self.conn.execute(
            "INSERT INTO kg_vectors(target_kind, target_id, bot_slug, model_id, dim, quantization, scale, l2_norm, vec_blob, content_hash, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'int8_sym', ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(target_kind, target_id, model_id) DO UPDATE SET
               dim = excluded.dim,
               quantization = excluded.quantization,
               scale = excluded.scale,
               l2_norm = excluded.l2_norm,
               vec_blob = excluded.vec_blob,
               content_hash = excluded.content_hash,
               updated_at = excluded.updated_at",
            params![
                target_kind,
                target_id,
                bot_slug,
                model_id,
                vec.len() as i64,
                q.scale,
                q.l2_norm,
                q.bytes,
                content_hash,
                ts
            ],
        )?;
        Ok(())
    }

    pub fn delete_vectors_for_target(
        &self,
        target_kind: &str,
        target_id: &str,
    ) -> Result<usize, KgError> {
        Ok(self.conn.execute(
            "DELETE FROM kg_vectors WHERE target_kind = ?1 AND target_id = ?2",
            params![target_kind, target_id],
        )?)
    }

    pub fn scan_top_k_vectors(
        &self,
        bot_slug: &str,
        target_kind: &str,
        model_id: &str,
        query_vec: &[f32],
        top_k: usize,
    ) -> Result<Vec<(String, f32)>, KgError> {
        if top_k == 0 || query_vec.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT target_id, dim, scale, vec_blob FROM kg_vectors
             WHERE bot_slug = ?1 AND target_kind = ?2 AND model_id = ?3",
        )?;
        let rows = stmt.query_map(params![bot_slug, target_kind, model_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, f64>(2)? as f32,
                r.get::<_, Vec<u8>>(3)?,
            ))
        })?;
        let mut scored = Vec::new();
        for row in rows {
            let (target_id, dim, scale, blob) = row?;
            if dim as usize != query_vec.len() || blob.len() != query_vec.len() {
                continue;
            }
            let sim = cosine_query_f32_vs_int8(query_vec, &blob, scale);
            if sim > 0.0 && sim.is_finite() {
                scored.push((target_id, sim));
            }
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored.truncate(top_k);
        Ok(scored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_hash_matches_two_char_korean_nouns_inside_compounds_and_mixed_script() {
        let embedder = OfflineDeterministicHash::new();

        // 2-char Korean noun matches inside compound and with compound particles.
        let q = embedder.embed_sync("서울");
        let compound = embedder.embed_sync("서울역에서는");
        assert!(cosine_f32(&q, &compound) > 0.15);

        // Mixed ASCII <-> Hangul splits boundaries cleanly so ASCII term matches standalone.
        let api_only = embedder.embed_sync("api");
        let mixed = embedder.embed_sync("API서버에서");
        assert!(cosine_f32(&api_only, &mixed) > 0.25);

        // Pure ASCII vector remains bit-identical to original 3/4-gram-only hashing formula.
        let mut expected = vec![0.0f32; HASH_NGRAM_DIM];
        for tok in ["widget", "parser"] {
            add_signed_feature(&mut expected, tok.as_bytes(), 1.5);
            let chars: Vec<char> = tok.chars().collect();
            for n in [3usize, 4usize] {
                for w in chars.windows(n) {
                    let s: String = w.iter().collect();
                    add_signed_feature(&mut expected, s.as_bytes(), 0.7);
                }
            }
        }
        let norm = expected
            .iter()
            .map(|&v| f64::from(v) * f64::from(v))
            .sum::<f64>()
            .sqrt();
        for x in &mut expected {
            *x *= (1.0 / norm) as f32;
        }
        let actual = embedder.embed_sync("Widget Parser");
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected.iter()) {
            assert_eq!(a.to_bits(), b.to_bits());
        }
    }
}
