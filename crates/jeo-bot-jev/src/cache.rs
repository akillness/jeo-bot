//! Bounded TTL + LRU cache for non-enforcing, non-secret JEV decision responses.

use jeo_bot_policy::{
    canonical_json_string, redact_secrets_and_pii, sha256_hex, JEV_CACHE_MAX_BYTES,
    JEV_CACHE_MAX_ENTRIES, JEV_CACHE_TTL_SECS,
};
use jeo_bot_types::{
    JevAttestationTier, JevBackendKind, JevPriorityLane, JevQuestion, JevRawResponse,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct CacheEntry {
    response: JevRawResponse,
    approx_bytes: usize,
    inserted_at: Instant,
    last_used_seq: u64,
}

#[derive(Debug, Clone)]
pub struct BoundedLruCache {
    max_entries: usize,
    ttl: Duration,
    max_bytes: usize,
    total_bytes: usize,
    next_seq: u64,
    entries: BTreeMap<String, CacheEntry>,
}

impl Default for BoundedLruCache {
    fn default() -> Self {
        Self::new(
            JEV_CACHE_MAX_ENTRIES,
            Duration::from_secs(JEV_CACHE_TTL_SECS),
            JEV_CACHE_MAX_BYTES,
        )
    }
}

impl BoundedLruCache {
    pub fn new(max_entries: usize, ttl: Duration, max_bytes: usize) -> Self {
        Self {
            max_entries,
            ttl,
            max_bytes,
            total_bytes: 0,
            next_seq: 0,
            entries: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn should_cache(
        lane: JevPriorityLane,
        enforce_mode: bool,
        response: &JevRawResponse,
    ) -> bool {
        if lane == JevPriorityLane::P0 && enforce_mode {
            return false;
        }
        if response.tier == JevAttestationTier::OfflineFallback || response.cached {
            return false;
        }
        let Ok(encoded) = serde_json::to_string(response) else {
            return false;
        };
        let report = redact_secrets_and_pii(&encoded);
        report.redacted_lines == 0
            && report.dropped_key_blocks == 0
            && report.scrubbed_urls == 0
            && report.redacted_pii == 0
    }

    pub fn get(&mut self, key: &str) -> Option<JevRawResponse> {
        self.get_at(key, Instant::now())
    }

    pub fn get_at(&mut self, key: &str, now: Instant) -> Option<JevRawResponse> {
        let expired = self
            .entries
            .get(key)
            .is_some_and(|entry| now.saturating_duration_since(entry.inserted_at) >= self.ttl);
        if expired {
            if let Some(removed) = self.entries.remove(key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.approx_bytes);
            }
            return None;
        }

        let seq = self.bump_seq();
        let entry = self.entries.get_mut(key)?;
        entry.last_used_seq = seq;
        let mut resp = entry.response.clone();
        resp.cached = true;
        Some(resp)
    }

    pub fn insert(&mut self, key: String, response: JevRawResponse) -> bool {
        self.insert_at(key, response, Instant::now())
    }

    pub fn insert_at(&mut self, key: String, response: JevRawResponse, now: Instant) -> bool {
        self.prune_expired(now);
        let Ok(encoded) = serde_json::to_string(&response) else {
            return false;
        };
        let approx_bytes = key.len().saturating_add(encoded.len());
        if self.max_entries == 0 || approx_bytes > self.max_bytes {
            return false;
        }

        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.approx_bytes);
        }

        while self.entries.len() >= self.max_entries
            || self.total_bytes.saturating_add(approx_bytes) > self.max_bytes
        {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used_seq)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.approx_bytes);
            }
        }

        let seq = self.bump_seq();
        self.total_bytes = self.total_bytes.saturating_add(approx_bytes);
        self.entries.insert(
            key,
            CacheEntry {
                response,
                approx_bytes,
                inserted_at: now,
                last_used_seq: seq,
            },
        );
        true
    }

    fn prune_expired(&mut self, now: Instant) {
        let ttl = self.ttl;
        let expired_keys: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| now.saturating_duration_since(entry.inserted_at) >= ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in expired_keys {
            if let Some(removed) = self.entries.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.approx_bytes);
            }
        }
    }

    fn bump_seq(&mut self) -> u64 {
        self.next_seq = self.next_seq.wrapping_add(1);
        self.next_seq
    }
}

pub fn build_cache_key(
    op: &str,
    backend: JevBackendKind,
    model: &str,
    state: &Value,
    questions: &BTreeMap<String, JevQuestion>,
) -> String {
    let mut root = Map::new();
    root.insert("op".to_string(), Value::String(op.to_string()));
    root.insert(
        "backend".to_string(),
        Value::String(backend.as_str().to_string()),
    );
    root.insert("model".to_string(), Value::String(model.to_string()));
    root.insert("state".to_string(), state.clone());
    root.insert(
        "questions".to_string(),
        serde_json::to_value(questions).unwrap_or(Value::Null),
    );
    let canonical = canonical_json_string(&Value::Object(root));
    sha256_hex(canonical.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_types::{JevAnswer, JevUsage};
    use serde_json::json;

    fn sample_response(tier: JevAttestationTier, answer_text: &str) -> JevRawResponse {
        let mut answers = BTreeMap::new();
        answers.insert(
            "ok".to_string(),
            JevAnswer::Noul {
                probability: 0.9,
                answer: answer_text.to_string(),
                confidence: 0.9,
            },
        );
        JevRawResponse {
            backend: JevBackendKind::LocalQevGateway,
            served_model: Some("qev-0.8b".to_string()),
            tier,
            answers,
            raw_extra_answer_keys: Vec::new(),
            raw_extra_answers: BTreeMap::new(),
            usage: JevUsage {
                input_tokens: 10,
                output_tokens: 2,
            },
            latency_ms: 5,
            cached: false,
            receipt_sha256: None,
        }
    }

    #[test]
    fn never_caches_p0_enforce_offline_or_secrets() {
        let good = sample_response(JevAttestationTier::LocalCalibrated, "yes");
        assert!(!BoundedLruCache::should_cache(
            JevPriorityLane::P0,
            true,
            &good
        ));
        assert!(BoundedLruCache::should_cache(
            JevPriorityLane::P0,
            false,
            &good
        ));
        assert!(BoundedLruCache::should_cache(
            JevPriorityLane::P1,
            true,
            &good
        ));

        let offline = sample_response(JevAttestationTier::OfflineFallback, "no");
        assert!(!BoundedLruCache::should_cache(
            JevPriorityLane::P2,
            false,
            &offline
        ));

        let mut already_cached = good.clone();
        already_cached.cached = true;
        assert!(!BoundedLruCache::should_cache(
            JevPriorityLane::P1,
            false,
            &already_cached
        ));

        let with_secret = sample_response(
            JevAttestationTier::Validated,
            "token sk-ant-secretvalue1234567890",
        );
        assert!(!BoundedLruCache::should_cache(
            JevPriorityLane::P2,
            false,
            &with_secret
        ));

        let with_pii = sample_response(JevAttestationTier::Validated, "reach me at 010-1234-5678");
        assert!(!BoundedLruCache::should_cache(
            JevPriorityLane::P2,
            false,
            &with_pii
        ));
    }

    #[test]
    fn evicts_lru_on_entry_cap_and_expires_ttl() {
        let mut cache = BoundedLruCache::new(2, Duration::from_secs(60), 1024 * 1024);
        let t0 = Instant::now();
        let resp = sample_response(JevAttestationTier::LocalCalibrated, "yes");

        assert!(cache.insert_at("a".into(), resp.clone(), t0));
        assert!(cache.insert_at("b".into(), resp.clone(), t0));
        // Touch "a" so "b" becomes LRU.
        let hit = cache.get_at("a", t0).expect("hit a");
        assert!(hit.cached);

        assert!(cache.insert_at("c".into(), resp, t0));
        assert_eq!(cache.len(), 2);
        assert!(cache.get_at("b", t0).is_none());
        assert!(cache.get_at("a", t0).is_some());
        assert!(cache.get_at("c", t0).is_some());

        // TTL expiry clears entry.
        let expired_time = t0 + Duration::from_secs(60);
        assert!(cache.get_at("a", expired_time).is_none());
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn evicts_on_byte_cap_and_builds_canonical_key() {
        let resp = sample_response(JevAttestationTier::LocalCalibrated, "yes");
        let single_len = serde_json::to_string(&resp).expect("json").len() + 1;
        let mut cache = BoundedLruCache::new(10, Duration::from_secs(60), single_len * 2);
        let t0 = Instant::now();

        assert!(cache.insert_at("1".into(), resp.clone(), t0));
        assert!(cache.insert_at("2".into(), resp.clone(), t0));
        assert!(cache.insert_at("3".into(), resp, t0));
        assert_eq!(cache.len(), 2);
        assert!(cache.total_bytes() <= single_len * 2);
        assert!(cache.get_at("1", t0).is_none());

        let questions = BTreeMap::new();
        let k1 = build_cache_key(
            "gate-tool",
            JevBackendKind::LocalQevGateway,
            "qev-0.8b",
            &json!({"b": 2, "a": 1}),
            &questions,
        );
        let k2 = build_cache_key(
            "gate-tool",
            JevBackendKind::LocalQevGateway,
            "qev-0.8b",
            &json!({"a": 1, "b": 2}),
            &questions,
        );
        assert_eq!(k1, k2);
        assert_eq!(k1.len(), 64);
    }
}
