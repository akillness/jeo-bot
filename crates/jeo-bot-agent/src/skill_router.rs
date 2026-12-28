use jeo_bot_store::{strip_ko_particle, SkillDocument, SkillFormat};
use std::collections::{BTreeMap, BTreeSet};

const MAX_BODY_INDEX_CHARS: usize = 2000;
const MAX_QUERY_TERMS: usize = 32;

const APPROVAL_WORDS: &[&str] = &[
    "yes",
    "yeah",
    "yep",
    "sure",
    "ok",
    "okay",
    "fine",
    "approve",
    "approved",
    "approval",
    "all",
    "everything",
    "proceed",
    "go",
    "ahead",
    "please",
    "do",
    "it",
    "confirm",
    "confirmed",
    "absolutely",
    "hello",
    "hey",
    "hi",
    "thanks",
    "thank",
    "응",
    "네",
    "예",
    "넵",
    "그래",
    "좋아",
    "좋아요",
    "알겠어",
    "알겠습니다",
    "모두",
    "전부",
    "다",
    "승인",
    "승인해",
    "승인해요",
    "승인합니다",
    "승인해주세요",
    "승인할게요",
    "진행",
    "진행해",
    "진행해요",
    "진행해주세요",
    "해",
    "해요",
    "해줘",
    "해주세요",
    "확인",
    "확인해",
    "확인해요",
    "확인했습니다",
    "부탁해",
    "부탁해요",
];

const STOPWORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "this",
    "that",
    "from",
    "have",
    "has",
    "had",
    "what",
    "when",
    "where",
    "which",
    "who",
    "how",
    "why",
    "are",
    "was",
    "were",
    "can",
    "could",
    "would",
    "should",
    "will",
    "just",
    "please",
    "about",
    "into",
    "over",
    "after",
    "your",
    "our",
    "you",
    "not",
    "but",
    "they",
    "their",
    "them",
    "been",
    "being",
    "than",
    "then",
    "also",
    "more",
    "some",
    "any",
    "its",
    "all",
    "in",
    "to",
    "on",
    "at",
    "is",
    "it",
    "of",
    "an",
    "as",
    "or",
    "by",
    "up",
    "so",
    "we",
    "me",
    "my",
    "do",
    "be",
    "if",
    "go",
    "no",
    "yes",
    "ok",
    "okay",
    "hello",
    "hey",
    "hi",
    "thanks",
    "thank",
    "안녕",
    "하세요",
    "감사",
    "고마워",
    "오늘",
    "지금",
    "해주세요",
    "해줘요",
    "해줘",
    "알려줘",
    "뭐야",
    "어떻게",
    "무엇",
    "그리고",
    "그냥",
    "좀",
    "것",
    "수",
    "등",
    "및",
    "또는",
    "위해",
    "대한",
    "통해",
    "관한",
    "따라",
    "하고",
    "있는",
    "없는",
];

const GENERIC_WORDS: &[&str] = &[
    "check",
    "run",
    "use",
    "make",
    "get",
    "set",
    "show",
    "list",
    "find",
    "help",
    "need",
    "want",
    "tell",
    "give",
    "summarize",
    "something",
    "anything",
    "thing",
    "things",
    "file",
    "files",
    "code",
    "project",
    "tool",
    "tools",
    "skill",
    "skills",
    "확인",
    "실행",
    "사용",
    "요약",
    "설명",
    "방법",
    "작업",
    "파일",
    "코드",
    "도구",
    "스킬",
];

pub trait SkillRouter {
    fn route<'a>(
        &self,
        docs: &'a [SkillDocument],
        user_prompt: &str,
        top_k: usize,
    ) -> Vec<&'a SkillDocument>;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bm25SkillRouter {
    pub k1: f64,
    pub b: f64,
    pub rare_share: f64,
    pub rare_min: usize,
    pub name_share: f64,
    pub coverage_min: f64,
    pub relative_cut: f64,
}

impl Default for Bm25SkillRouter {
    fn default() -> Self {
        Self {
            k1: 1.5,
            b: 0.75,
            rare_share: 0.05,
            rare_min: 3,
            name_share: 0.08,
            coverage_min: 0.5,
            relative_cut: 0.5,
        }
    }
}

pub fn is_cjk_char(c: char) -> bool {
    let cp = c as u32;
    (0x1100..=0x11FF).contains(&cp)
        || (0x3130..=0x318F).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0x3040..=0x30FF).contains(&cp)
        || (0x3400..=0x9FFF).contains(&cp)
}

fn has_cjk(s: &str) -> bool {
    s.chars().any(is_cjk_char)
}

pub fn split_script_boundaries(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    let mut prev: Option<char> = None;
    for c in input.chars() {
        if let Some(p) = prev {
            let p_ascii = p.is_ascii_alphanumeric();
            let c_ascii = c.is_ascii_alphanumeric();
            let p_cjk = is_cjk_char(p);
            let c_cjk = is_cjk_char(c);
            if (p_ascii && c_cjk) || (p_cjk && c_ascii) {
                out.push(' ');
            }
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

pub fn strip_ko_suffix(token: &str) -> &str {
    const SUFFIXES: &[&str] = &[
        "해주세요",
        "해줘요",
        "합니다",
        "해줘",
        "에서",
        "으로",
        "에게",
        "한테",
        "까지",
        "부터",
        "처럼",
        "보다",
        "하고",
        "이랑",
        "이나",
        "해서",
        "하게",
        "하는",
        "하기",
        "하면",
        "했어",
        "어줘",
        "아줘",
        "줘",
        "을",
        "를",
        "이",
        "가",
        "은",
        "는",
        "의",
        "에",
        "로",
        "와",
        "과",
        "도",
        "만",
        "랑",
    ];
    for suffix in SUFFIXES {
        if let Some(stem) = token.strip_suffix(suffix) {
            if stem.chars().count() >= 2 {
                return stem;
            }
        }
    }
    strip_ko_particle(token)
}

pub fn fold_english_plural(token: &str) -> &str {
    if token.len() >= 4
        && token.is_ascii()
        && token.bytes().all(|b| b.is_ascii_lowercase())
        && token.ends_with('s')
        && !token.ends_with("ss")
        && !token.ends_with("us")
        && !token.ends_with("is")
        && !token.ends_with("os")
    {
        &token[..token.len() - 1]
    } else {
        token
    }
}

fn normalize_term(raw: &str) -> String {
    let lower = raw.to_lowercase();
    let stripped = strip_ko_suffix(&lower);
    fold_english_plural(stripped).to_string()
}

fn extract_raw_tokens(text: &str) -> Vec<String> {
    let split = split_script_boundaries(text);
    split
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .map(|tok| tok.trim_matches(|c| c == '-' || c == '_').to_lowercase())
        .filter(|tok| !tok.is_empty())
        .collect()
}

fn is_approval_only(raw_tokens: &[String]) -> bool {
    !raw_tokens.is_empty()
        && raw_tokens.iter().all(|tok| {
            let stripped = strip_ko_suffix(tok);
            APPROVAL_WORDS.contains(&tok.as_str()) || APPROVAL_WORDS.contains(&stripped)
        })
}

fn tokenize_parts(text: &str, drop_stopwords: bool, limit: Option<usize>) -> Vec<String> {
    let split = split_script_boundaries(text);
    let mut out = Vec::new();
    for part in split.split(|c: char| !c.is_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let lower = part.to_lowercase();
        let norm = normalize_term(&lower);
        if norm.chars().count() < 2 {
            continue;
        }
        if drop_stopwords
            && (STOPWORDS.contains(&lower.as_str()) || STOPWORDS.contains(&norm.as_str()))
        {
            continue;
        }
        out.push(norm);
        if let Some(max) = limit {
            if out.len() >= max {
                break;
            }
        }
    }
    out
}

struct IndexedDoc<'a> {
    doc: &'a SkillDocument,
    name_lower: String,
    name_terms: BTreeSet<String>,
    meta_terms: BTreeSet<String>,
    all_terms: BTreeSet<String>,
    name_tf: BTreeMap<String, usize>,
    meta_tf: BTreeMap<String, usize>,
    body_tf: BTreeMap<String, usize>,
    dl: f64,
    is_cjk: bool,
}

impl<'a> IndexedDoc<'a> {
    fn build(doc: &'a SkillDocument) -> Self {
        let name_lower = doc.name.to_lowercase();
        let mut name_tf = BTreeMap::new();
        let mut meta_tf = BTreeMap::new();
        let mut body_tf = BTreeMap::new();
        let mut name_terms = BTreeSet::new();
        let mut meta_terms = BTreeSet::new();
        let mut all_terms = BTreeSet::new();

        for term in tokenize_parts(&doc.name, false, None) {
            *name_tf.entry(term.clone()).or_insert(0) += 1;
            name_terms.insert(term.clone());
            meta_terms.insert(term.clone());
            all_terms.insert(term);
        }

        let content_slice: String = doc.content.chars().take(MAX_BODY_INDEX_CHARS).collect();
        let is_cjk = has_cjk(&doc.name) || has_cjk(&content_slice);

        for (idx, line) in content_slice.lines().enumerate() {
            let trimmed = line.trim();
            let is_header = idx < 6
                || trimmed.starts_with("N:")
                || trimmed.starts_with("D:")
                || trimmed.starts_with("G:")
                || trimmed.starts_with("U[")
                || trimmed.starts_with("# ");
            for term in tokenize_parts(trimmed, true, None) {
                if is_header {
                    *meta_tf.entry(term.clone()).or_insert(0) += 1;
                    meta_terms.insert(term.clone());
                } else {
                    *body_tf.entry(term.clone()).or_insert(0) += 1;
                }
                all_terms.insert(term);
            }
        }

        let name_len: usize = name_tf.values().sum();
        let meta_len: usize = meta_tf.values().sum();
        let body_len: usize = body_tf.values().sum();
        let dl = (3 * name_len + 2 * meta_len + body_len) as f64;

        Self {
            doc,
            name_lower,
            name_terms,
            meta_terms,
            all_terms,
            name_tf,
            meta_tf,
            body_tf,
            dl,
            is_cjk,
        }
    }
}

struct RankedDoc<'a> {
    doc: &'a SkillDocument,
    named: bool,
    score: f64,
}

impl SkillRouter for Bm25SkillRouter {
    fn route<'a>(
        &self,
        docs: &'a [SkillDocument],
        user_prompt: &str,
        top_k: usize,
    ) -> Vec<&'a SkillDocument> {
        if docs.is_empty() || top_k == 0 || user_prompt.trim().is_empty() {
            return Vec::new();
        }

        let raw_tokens = extract_raw_tokens(user_prompt);
        if is_approval_only(&raw_tokens) {
            return Vec::new();
        }

        let query_terms = tokenize_parts(user_prompt, true, Some(MAX_QUERY_TERMS));
        if query_terms.is_empty() {
            return Vec::new();
        }

        let query_set: BTreeSet<String> = query_terms.into_iter().collect();
        let content_terms: Vec<&String> = query_set
            .iter()
            .filter(|t| !GENERIC_WORDS.contains(&t.as_str()))
            .collect();
        let raw_set: BTreeSet<&str> = raw_tokens.iter().map(String::as_str).collect();

        let indexed: Vec<IndexedDoc<'a>> = docs.iter().map(IndexedDoc::build).collect();
        let n_docs = indexed.len();
        let latin_pop = n_docs;
        let cjk_pop = indexed.iter().filter(|d| d.is_cjk).count();
        let avgdl = (indexed.iter().map(|d| d.dl).sum::<f64>() / n_docs as f64).max(1.0);

        let mut df: BTreeMap<&str, usize> = BTreeMap::new();
        for doc in &indexed {
            for term in &doc.all_terms {
                *df.entry(term.as_str()).or_insert(0) += 1;
            }
        }

        let is_rare = |term: &str, share: f64| -> bool {
            let pop = if has_cjk(term) { cjk_pop } else { latin_pop };
            let limit = self
                .rare_min
                .max((share * pop as f64).floor().max(0.0) as usize);
            let doc_freq = df.get(term).copied().unwrap_or(0);
            doc_freq > 0 && doc_freq <= limit
        };

        let mut qualified: Vec<RankedDoc<'a>> = Vec::new();
        for idx_doc in &indexed {
            let exact_name =
                !idx_doc.name_lower.is_empty() && raw_set.contains(idx_doc.name_lower.as_str());
            if idx_doc.doc.manual_only && !exact_name {
                continue;
            }
            let all_name_rare = !idx_doc.name_terms.is_empty()
                && idx_doc.name_terms.iter().all(|t| query_set.contains(t))
                && idx_doc
                    .name_terms
                    .iter()
                    .any(|t| is_rare(t, self.name_share));
            let named = exact_name || all_name_rare;

            let has_anchor = content_terms.iter().any(|t| {
                (idx_doc.meta_terms.contains(t.as_str()) && is_rare(t, self.rare_share))
                    || (idx_doc.name_terms.contains(t.as_str()) && is_rare(t, self.name_share))
            });
            let has_body_anchor = !has_anchor
                && content_terms.iter().any(|t| {
                    has_cjk(t)
                        && idx_doc.all_terms.contains(t.as_str())
                        && is_rare(t, self.rare_share)
                });
            let coverage = if content_terms.is_empty() {
                0.0
            } else {
                let hits = content_terms
                    .iter()
                    .filter(|t| idx_doc.all_terms.contains(t.as_str()))
                    .count();
                hits as f64 / content_terms.len() as f64
            };

            let qualifies = named
                || (has_anchor && coverage >= self.coverage_min)
                || (has_body_anchor && coverage >= 1.0 - f64::EPSILON);
            if !qualifies {
                continue;
            }

            let mut score = 0.0_f64;
            for qterm in &query_set {
                let tf_n = *idx_doc.name_tf.get(qterm).unwrap_or(&0) as f64;
                let tf_m = *idx_doc.meta_tf.get(qterm).unwrap_or(&0) as f64;
                let tf_b = *idx_doc.body_tf.get(qterm).unwrap_or(&0) as f64;
                let tf = 3.0 * tf_n + 2.0 * tf_m + tf_b;
                if tf <= 0.0 {
                    continue;
                }
                let doc_freq = *df.get(qterm.as_str()).unwrap_or(&0) as f64;
                let idf = (((n_docs as f64 - doc_freq + 0.5) / (doc_freq + 0.5)) + 1.0).ln();
                let denom = tf + self.k1 * (1.0 - self.b + self.b * (idx_doc.dl / avgdl));
                if denom > 0.0 {
                    score += idf * (tf * (self.k1 + 1.0) / denom);
                }
            }

            qualified.push(RankedDoc {
                doc: idx_doc.doc,
                named,
                score,
            });
        }

        if qualified.is_empty() {
            return Vec::new();
        }

        let best_score = qualified.iter().map(|c| c.score).fold(0.0_f64, f64::max);
        let mut kept: Vec<RankedDoc<'a>> = qualified
            .into_iter()
            .filter(|c| c.named || (best_score > 0.0 && c.score >= self.relative_cut * best_score))
            .collect();

        kept.sort_by(|a, b| {
            b.named
                .cmp(&a.named)
                .then_with(|| b.score.total_cmp(&a.score))
                .then_with(|| {
                    let a_toon = u8::from(a.doc.format == SkillFormat::Toon);
                    let b_toon = u8::from(b.doc.format == SkillFormat::Toon);
                    b_toon.cmp(&a_toon)
                })
                .then_with(|| a.doc.name.cmp(&b.doc.name))
        });

        kept.into_iter().take(top_k).map(|c| c.doc).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_doc(name: &str, content: &str) -> SkillDocument {
        let full_chars = content.chars().count();
        SkillDocument {
            name: name.to_string(),
            format: SkillFormat::Toon,
            content: content.to_string(),
            full_chars,
            full_token_weight: full_chars,
            external: false,
            manual_only: false,
        }
    }

    #[test]
    fn bm25_handles_korean_particles_and_script_boundaries() {
        assert_eq!(split_script_boundaries("openspace가"), "openspace 가");
        assert_eq!(split_script_boundaries("rattle로"), "rattle 로");
        assert_eq!(strip_ko_suffix("검증해줘"), "검증");
        assert_eq!(strip_ko_suffix("백업을"), "백업");
        assert_eq!(fold_english_plural("backups"), "backup");
        assert_eq!(fold_english_plural("status"), "status");
        assert_eq!(fold_english_plural("class"), "class");

        let docs = vec![
            mk_doc(
                "rattle-audit",
                "N:rattle-audit\nD:Verify formal Rattle specs and proofs\nG:rattle proof parity\n",
            ),
            mk_doc(
                "sqlite-wal",
                "N:sqlite-wal\nD:Manage SQLite WAL backups and FTS5 indexes\n",
            ),
            mk_doc(
                "docker-ops",
                "N:docker-ops\nD:Inspect container builds and compose stacks\n",
            ),
        ];

        let router = Bm25SkillRouter::default();
        let routed = router.route(&docs, "rattle로 검증해줘", 3);
        assert_eq!(routed.len(), 1);
        assert_eq!(routed[0].name, "rattle-audit");

        let exact = router.route(&docs, "Check rattle-audit parity", 3);
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].name, "rattle-audit");
    }

    #[test]
    fn bm25_short_circuits_approval_phrases() {
        let docs = vec![mk_doc(
            "rattle-audit",
            "N:rattle-audit\nD:Verify formal Rattle specs and proofs\n",
        )];
        let router = Bm25SkillRouter::default();
        for phrase in ["응 진행해줘", "yes approve all", "hello thanks ok"] {
            assert!(
                router.route(&docs, phrase, 3).is_empty(),
                "expected 0 skills for approval phrase '{phrase}'"
            );
        }
    }

    #[test]
    fn bm25_rarity_gate_suppresses_common_term_in_large_catalog() {
        let mut docs: Vec<SkillDocument> = (0..30)
            .map(|i| {
                mk_doc(
                    &format!("service-{i:02}"),
                    &format!("N:service-{i:02}\nD:deploy service {i:02} pipeline\n"),
                )
            })
            .collect();
        docs.push(mk_doc(
            "tf-infra",
            "N:tf-infra\nD:Manage terraform state and remote backends\n",
        ));

        let router = Bm25SkillRouter::default();
        let common = router.route(&docs, "deploy something", 3);
        assert!(common.is_empty(), "common term 'deploy' should abstain");

        let rare = router.route(&docs, "terraform state", 3);
        assert_eq!(rare.len(), 1);
        assert_eq!(rare[0].name, "tf-infra");
    }
}
