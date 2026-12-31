//! Word matching between a request and the worker cards. No I/O, no model.
//!
//! A hit is always recorded with the words of the card, never with those of the request, so
//! nothing a person wrote ends up in a stored route.

use crate::skill_router::{
    extract_raw_tokens, has_cjk, is_approval_only, normalize_term, split_script_boundaries,
    tokenize_parts, STOPWORDS,
};
use jeo_bot_jev::clip_head_tail;
use jeo_bot_store::{is_hangul_char, strip_ko_particle};
use jeo_bot_types::{team_templates, RequestLang, TeamWorker};
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// Lowest score that counts as a match.
pub const GATE: f64 = 0.30;
/// Scores less than this apart are equal; load decides between them.
pub const NEAR_TIE: f64 = 0.10;
/// Weight of the word that names the job, and of a matched phrase.
const ACTION: f64 = 2.0;
/// 코드리뷰 matches the skill 리뷰, "translation" matches "translate".
const W_HEAD: f64 = 0.80;
/// 코드리뷰 matches the skill 코드.
const W_MOD: f64 = 0.50;
/// A word of the bot's own description, which counts only when the bot has no skills.
const W_ABOUT: f64 = 0.60;
/// A word of `title` or `use_when`.
const W_TEXT: f64 = 0.25;
const W_WEAK: f64 = 0.50;
/// What is left of a score when `avoid_when` matches.
const AVOID: f64 = 0.30;
/// Words that say little about who should do the job.
const WEAK_WORDS: [&str; 7] = ["check", "write", "make", "fix", "확인", "정리", "작성"];
/// Korean nouns that end like a verb which joins two jobs ("조사하고").
const NOT_A_JOIN: [&str; 8] = [
    "말고", "광고", "보고", "신고", "참고", "경고", "창고", "재고",
];
/// What follows a noun that is used as a verb: "검토해 주세요", "검토할 수 있어?".
const VERB_SYLLABLES: [char; 7] = ['하', '해', '했', '할', '한', '합', '함'];
/// What follows a noun that is asked for without a space: "요약좀", "번역부탁드려요".
const ASKED_FOR: [&str; 4] = ["좀", "부탁", "바랍", "바람"];
/// How a Korean request ends: "비교해 줘", "검토 부탁드립니다".
const KO_ASKS: [&str; 16] = [
    "줘",
    "줘요",
    "줘라",
    "주세요",
    "주십시오",
    "줄래",
    "줄래요",
    "봐",
    "봐요",
    "좀",
    "부탁",
    "부탁해",
    "부탁해요",
    "부탁드려요",
    "부탁드립니다",
    "바랍니다",
];
/// How any other Korean sentence ends, or a request without a verb: "뭐가 나아?", "가격 비교".
/// An English sentence may end with such a word too, so it counts less.
const KO_ENDS: [&str; 33] = [
    "요",
    "죠",
    "까",
    "다",
    "해",
    "야",
    "냐",
    "지",
    "워",
    "어",
    "아",
    "래",
    "것",
    "자",
    "해라",
    "주라",
    "주셈",
    "바람",
    "비교",
    "요약",
    "정리",
    "추천",
    "번역",
    "리뷰",
    "검토",
    "분석",
    "설명",
    "장단점",
    "차이",
    "차이점",
    "가격",
    "방법",
    "사용법",
];
/// Small words that make a sentence English. Written with a capital letter they may belong to a
/// name.
const ENGLISH: [&str; 68] = [
    "a",
    "an",
    "the",
    "to",
    "is",
    "are",
    "was",
    "be",
    "of",
    "in",
    "on",
    "at",
    "as",
    "for",
    "with",
    "and",
    "or",
    "by",
    "from",
    "me",
    "my",
    "you",
    "your",
    "it",
    "its",
    "this",
    "that",
    "these",
    "how",
    "what",
    "when",
    "where",
    "who",
    "why",
    "then",
    "if",
    "not",
    "do",
    "does",
    "did",
    "can",
    "will",
    "would",
    "should",
    "have",
    "has",
    "like",
    "near",
    "about",
    "after",
    "before",
    "into",
    "between",
    "called",
    "says",
    "said",
    "saying",
    "write",
    "wrote",
    "reads",
    "spell",
    "pronounce",
    "means",
    "meaning",
    "word",
    "phrase",
    "translation",
    "please",
];
/// How an English request begins. "Make, Zapier 비교해 줘" does not: there it is a name.
const ENGLISH_STARTS: [&str; 39] = [
    "add",
    "answer",
    "can",
    "change",
    "check",
    "compare",
    "conjugate",
    "could",
    "create",
    "define",
    "draft",
    "email",
    "explain",
    "find",
    "fix",
    "give",
    "learn",
    "list",
    "make",
    "name",
    "our",
    "please",
    "practice",
    "read",
    "rename",
    "replace",
    "reply",
    "send",
    "set",
    "show",
    "spell",
    "summarize",
    "teach",
    "tell",
    "there",
    "update",
    "use",
    "we",
    "write",
];
/// Thanks and greetings the approval words do not cover.
const SMALL_TALK: [&str; 24] = [
    "you",
    "bye",
    "cool",
    "great",
    "nice",
    "perfect",
    "awesome",
    "고마워",
    "고마워요",
    "고맙습니다",
    "감사",
    "감사해요",
    "감사합니다",
    "수고",
    "수고했어",
    "수고했어요",
    "수고하셨습니다",
    "안녕",
    "안녕하세요",
    "반가워",
    "반가워요",
    "ㅇㅋ",
    "ㅇㅇ",
    "오케이",
];

/// A request is read up to here, from both ends: Korean names the job last.
const HEAD_CHARS: usize = 1_500;
const TAIL_CHARS: usize = 500;
/// Different words of a request that are compared with the cards.
const MAX_TERMS: usize = 32;
const TAIL_TERMS: usize = 12;
const MAX_CLAUSES: usize = 24;
/// A bot without skills borrows a starter role that scores at least this much.
const BORROW_FIT: f64 = 0.45;

fn words(text: &str) -> BTreeSet<String> {
    tokenize_parts(text, true, None).into_iter().collect()
}

/// The words of a text in the form the cards use. Finding that form is the slow part of a
/// decision, so a request is read once for phrases and single words.
struct Reading {
    /// Short words and stop words included.
    words: Vec<String>,
    /// Same length: whether `tokenize_parts` keeps the word.
    counts: Vec<bool>,
}

impl Reading {
    fn new(text: &str) -> Self {
        let split = split_script_boundaries(text);
        let parts = split.split(|c: char| !c.is_alphanumeric());
        let (words, counts) = parts
            .filter(|part| !part.is_empty())
            .map(|part| {
                let word = normalize_term(part);
                let stop = |w: &str| STOPWORDS.contains(&w);
                let counts = word.chars().nth(1).is_some()
                    && !stop(&word)
                    && !stop(part.to_lowercase().as_str());
                (word, counts)
            })
            .unzip();
        Self { words, counts }
    }

    /// At most `MAX_TERMS` different words that count, from both ends of a long text.
    fn terms(&self) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        let mut terms: Vec<&str> = self
            .words
            .iter()
            .zip(&self.counts)
            .filter(|(word, counts)| **counts && seen.insert(word.as_str()))
            .map(|(word, _)| word.as_str())
            .collect();
        if terms.len() > MAX_TERMS {
            terms.drain(MAX_TERMS - TAIL_TERMS..terms.len() - TAIL_TERMS);
        }
        terms
    }
}

#[derive(Debug, Clone)]
struct Skill {
    word: String,
    cjk: bool,
    chars: usize,
    /// Bytes of `word` without a final "e": "translate" and "translation" share the rest.
    stem: usize,
    /// As the owner wrote it.
    own: String,
}

impl Skill {
    fn new(word: String, own: &str) -> Self {
        Self {
            cjk: has_cjk(&word),
            chars: word.chars().count(),
            stem: word.strip_suffix('e').unwrap_or(&word).len(),
            word,
            own: own.to_string(),
        }
    }

    fn weight(&self, term: &Term) -> f64 {
        if term.word == self.word {
            return 1.0;
        }
        if self.cjk {
            let as_noun = term.noun().map_or(0.0, |noun| self.weight_in(noun));
            return as_noun.max(self.weight_in(&term.word));
        }
        if self.stem >= 4 && term.word.starts_with(&self.word[..self.stem]) {
            W_HEAD
        } else {
            0.0
        }
    }

    /// Korean writes compounds as one word.
    fn weight_in(&self, word: &str) -> f64 {
        if word == self.word {
            1.0
        } else if self.chars < 2 {
            0.0
        } else if word.ends_with(&self.word) {
            W_HEAD
        } else if word.starts_with(&self.word) {
            W_MOD
        } else {
            0.0
        }
    }
}

/// A skill of two or more words.
#[derive(Debug, Clone)]
struct Phrase {
    words: Vec<String>,
    joined: String,
    cjk: bool,
    own: String,
}

impl Phrase {
    fn new(own: &str) -> Self {
        let words = Reading::new(own).words;
        Self {
            // Korean endings stay on: 할 일 must not become 할.
            joined: squeeze(own),
            words,
            cjk: has_cjk(own),
            own: own.to_string(),
        }
    }

    /// Korean puts spaces where it likes, so 할일 is 할 일. English words must follow each
    /// other, or the "look up" in "outlook update" would count.
    fn is_in(&self, text: &FlatText<'_>) -> bool {
        if self.words.is_empty() {
            return false;
        }
        if self.cjk {
            return text.starts.iter().any(|at| {
                text.squeezed
                    .get(*at..)
                    .is_some_and(|rest| rest.starts_with(&self.joined))
            });
        }
        text.words
            .windows(self.words.len())
            .any(|w| w == self.words.as_slice())
            || (self.words.len() > 1 && text.words.contains(&self.joined))
    }
}

/// Lower case, letters and digits only.
fn squeeze(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    squeeze_into(&mut out, text);
    out
}

fn squeeze_into(out: &mut String, text: &str) {
    let letters = text.chars().filter(|c| c.is_alphanumeric());
    out.extend(letters.flat_map(char::to_lowercase));
}

/// A text prepared for phrase matching.
struct FlatText<'a> {
    words: &'a [String],
    squeezed: String,
    /// Where a word begins in `squeezed`.
    starts: Vec<usize>,
}

impl<'a> FlatText<'a> {
    fn new(text: &str, words: &'a [String]) -> Self {
        let mut squeezed = String::with_capacity(text.len());
        let mut starts = Vec::new();
        for word in text.split_whitespace() {
            starts.push(squeezed.len());
            squeeze_into(&mut squeezed, word);
        }
        Self {
            words,
            squeezed,
            starts,
        }
    }
}

struct Term {
    word: String,
    /// Bytes of `word` in front of a Korean verb ending: 검토 in 검토해.
    noun: Option<usize>,
    weak: bool,
}

impl Term {
    fn new(word: String) -> Self {
        let noun = noun_of(&word);
        let is_weak = |w: &str| WEAK_WORDS.contains(&w);
        Self {
            weak: is_weak(&word) || noun.is_some_and(is_weak),
            noun: noun.map(str::len),
            word,
        }
    }

    fn noun(&self) -> Option<&str> {
        self.noun.map(|end| &self.word[..end])
    }

    fn is_in(&self, words: &BTreeSet<String>) -> bool {
        words.contains(&self.word) || self.noun().is_some_and(|noun| words.contains(noun))
    }
}

/// The noun, of two characters or more, in front of a Korean verb ending.
fn noun_of(word: &str) -> Option<&str> {
    if word.is_ascii() {
        return None;
    }
    word.char_indices()
        .skip(2)
        .find(|(at, c)| {
            VERB_SYLLABLES.contains(c) || ASKED_FOR.iter().any(|a| word[*at..].starts_with(a))
        })
        .map(|(at, _)| &word[..at])
}

/// What the router knows about one bot, prepared for matching.
#[derive(Debug, Clone, Default)]
pub struct Card {
    pub slug: String,
    skills: Vec<Skill>,
    phrases: Vec<Phrase>,
    about: BTreeSet<String>,
    text: BTreeSet<String>,
    avoid: BTreeSet<String>,
}

impl Card {
    /// `text` is the title and `use_when`. `about`, the bot's own description, counts only
    /// when there are no skills.
    pub fn new(slug: &str, skills: &[String], text: &str, about: &str, avoid: &str) -> Self {
        let mut card = Self {
            slug: slug.to_string(),
            text: words(text),
            avoid: words(avoid),
            ..Self::default()
        };
        for own in skills {
            if own.split_whitespace().count() > 1 {
                card.phrases.push(Phrase::new(own));
                continue;
            }
            for word in tokenize_parts(own, false, None) {
                card.skills.push(Skill::new(word, own));
            }
        }
        if skills.is_empty() {
            card.about = words(about);
        }
        card.avoid
            .retain(|w| !card.skills.iter().any(|s| s.word == *w));
        card
    }

    /// The card of a roster entry, and the starter role whose skills it borrows because it
    /// has none of its own. `name` and `description` are those of the bot.
    pub fn of_worker(
        worker: &TeamWorker,
        name: &str,
        description: &str,
    ) -> (Self, Option<&'static str>) {
        let role = worker
            .skills
            .is_empty()
            .then(|| borrowed_role(&format!("{name}\n{}\n{description}", worker.title)))
            .flatten();
        let skills = role.map_or(worker.skills.as_slice(), |r| r.skills.as_slice());
        let text = format!("{}\n{}", worker.title, worker.use_when);
        let card = Self::new(&worker.slug, skills, &text, description, &worker.avoid_when);
        (card, role.map(|r| r.id))
    }
}

/// A starter bot and its card.
struct Role {
    id: &'static str,
    skills: Vec<String>,
}

fn starters() -> &'static (Vec<Role>, Vec<Card>) {
    static STARTERS: OnceLock<(Vec<Role>, Vec<Card>)> = OnceLock::new();
    STARTERS.get_or_init(|| {
        // The first template leads the team; its words would fit everybody.
        team_templates()
            .iter()
            .skip(1)
            .map(|t| {
                let worker = t.to_worker();
                let card = Card::of_worker(&worker, t.name_en, t.description).0;
                let role = Role {
                    id: t.id,
                    skills: worker.skills,
                };
                (role, card)
            })
            .unzip()
    })
}

/// The starter role a description clearly fits.
fn borrowed_role(description: &str) -> Option<&'static Role> {
    let (roles, cards) = starters();
    let ranked = score_with(cards, description, &[], 1.0);
    let [best, second, ..] = ranked.as_slice() else {
        return None;
    };
    let clear = best.fit >= BORROW_FIT && best.fit - second.fit >= NEAR_TIE;
    roles.iter().find(|r| clear && r.id == best.slug)
}

/// How well one bot fits a text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scored {
    pub slug: String,
    /// 0.0 to below 1.0; see `GATE`.
    pub fit: f64,
    /// A skill matched, or for a bot without skills its description, by more than a weak word.
    pub strong: bool,
    /// Skills that matched, as the owner wrote them.
    pub skill_hits: Vec<String>,
    /// Words of the title, `use_when` or description that matched.
    pub text_hits: Vec<String>,
}

/// Score every card, best first. `skills` are the ones the planner named for this item; each
/// is worth a plain word.
pub fn score(cards: &[Card], text: &str, skills: &[String]) -> Vec<Scored> {
    score_with(cards, text, skills, ACTION)
}

fn score_with(cards: &[Card], text: &str, skills: &[String], action_boost: f64) -> Vec<Scored> {
    let clean = drop_negated(&clip_head_tail(text, HEAD_CHARS, TAIL_CHARS));
    let mut out: Vec<Scored> = cards
        .iter()
        .map(|c| Scored {
            slug: c.slug.clone(),
            ..Scored::default()
        })
        .collect();
    let mut raw = vec![0.0; cards.len()];

    // A matched phrase uses up its words, so "code review" does not also count as "code".
    let reading = Reading::new(&clean);
    let flat = FlatText::new(&clean, &reading.words);
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for (i, card) in cards.iter().enumerate() {
        for phrase in card.phrases.iter().filter(|p| p.is_in(&flat)) {
            raw[i] += action_boost;
            out[i].strong = true;
            push_new(&mut out[i].skill_hits, &phrase.own);
            used.extend(phrase.words.iter().map(String::as_str));
            used.insert(&phrase.joined);
        }
    }
    let seen = reading.terms();
    let mut terms: Vec<Term> = seen
        .iter()
        .map(|w| Term::new(w.to_string()))
        .filter(|t| !used.contains(t.word.as_str()) && !t.noun().is_some_and(|n| used.contains(n)))
        .collect();
    let spoken = terms.len();
    for word in skills.iter().flat_map(|s| tokenize_parts(s, true, None)) {
        let known = used.contains(word.as_str()) || terms.iter().any(|t| t.word == word);
        if !known && terms.len() < spoken + MAX_TERMS {
            terms.push(Term::new(word));
        }
    }

    // Per term and card: the weight, and whether it is only a word of the title or `use_when`.
    let hits: Vec<Vec<Hit<'_>>> = terms
        .iter()
        .map(|t| cards.iter().map(|c| Hit::find(c, t)).collect())
        .collect();
    // Korean puts the job last ("회의 녹취록 요약해줘"), English puts it first ("Plan the
    // review").
    let names_a_job = |i: &usize| !terms[*i].weak && hits[*i].iter().any(Hit::is_skill);
    let action = if !used.is_empty() {
        None
    } else if request_lang(&clean) == RequestLang::Ko {
        (0..spoken).rev().find(names_a_job)
    } else {
        (0..spoken.min(2)).find(names_a_job)
    };
    for (k, term) in terms.iter().enumerate() {
        let knows = hits[k].iter().filter(|h| h.weight > 0.0).count();
        if knows == 0 {
            continue;
        }
        let boost = if Some(k) == action {
            action_boost
        } else if term.weak {
            W_WEAK
        } else {
            1.0
        };
        let rarity = rarity(knows, cards.len());
        for (i, hit) in hits[k].iter().enumerate() {
            match hit.kind {
                HitKind::None => {}
                HitKind::Text => {
                    raw[i] += rarity * hit.weight;
                    push_new(&mut out[i].text_hits, &term.word);
                }
                HitKind::About => {
                    raw[i] += rarity * hit.weight * boost;
                    out[i].strong |= !term.weak;
                    push_new(&mut out[i].text_hits, &term.word);
                }
                HitKind::Skill(own) => {
                    raw[i] += rarity * hit.weight * boost;
                    out[i].strong |= !term.weak;
                    push_new(&mut out[i].skill_hits, own);
                }
            }
        }
    }
    for (i, card) in cards.iter().enumerate() {
        let is_avoided = |w: &&str| {
            card.avoid.contains(*w) || noun_of(w).is_some_and(|n| card.avoid.contains(n))
        };
        if !card.avoid.is_empty() && seen.iter().any(is_avoided) {
            raw[i] *= AVOID;
        }
        out[i].fit = raw[i] / (raw[i] + 1.0);
    }
    out.sort_by(|a, b| b.fit.total_cmp(&a.fit).then_with(|| a.slug.cmp(&b.slug)));
    out
}

/// Scaled so that a word only one worker knows weighs 1.0 in a team of any size.
fn rarity(knows: usize, team: usize) -> f64 {
    let n = team.max(2) as f64;
    (1.0 + n / (1.0 + knows as f64)).ln() / (1.0 + n / 2.0).ln()
}

fn push_new(list: &mut Vec<String>, word: &str) {
    if !list.iter().any(|w| w == word) {
        list.push(word.to_string());
    }
}

enum HitKind<'a> {
    None,
    Skill(&'a str),
    About,
    Text,
}

struct Hit<'a> {
    weight: f64,
    kind: HitKind<'a>,
}

impl<'a> Hit<'a> {
    fn find(card: &'a Card, term: &Term) -> Self {
        let mut best = Self {
            weight: 0.0,
            kind: HitKind::None,
        };
        for skill in &card.skills {
            let weight = skill.weight(term);
            if weight > best.weight {
                best = Self {
                    weight,
                    kind: HitKind::Skill(&skill.own),
                };
            }
        }
        if best.weight == 0.0 && term.is_in(&card.about) {
            best = Self {
                weight: W_ABOUT,
                kind: HitKind::About,
            };
        } else if best.weight == 0.0 && term.is_in(&card.text) {
            best = Self {
                weight: W_TEXT,
                kind: HitKind::Text,
            };
        }
        best
    }

    fn is_skill(&self) -> bool {
        matches!(self.kind, HitKind::Skill(_) | HitKind::About)
    }
}

/// Whether a text has at least `least` words that could tell which bot is meant.
pub fn has_content_words(text: &str, least: usize) -> bool {
    let clean = drop_negated(&clip_head_tail(text, HEAD_CHARS, TAIL_CHARS));
    let mut seen = BTreeSet::new();
    clean.split_whitespace().any(|word| {
        seen.extend(words(word));
        seen.len() >= least
    })
}

/// `Ko` when at least 30% of the letters are Hangul, and also when a request full of foreign
/// names, or with a foreign text beside it, is Korean: "Notion, Obsidian, Apple Notes 비교해 줘".
/// "How do I say 사랑해" is not: there the Korean words are only what the question is about. In
/// doubt it is `Other`, because the bots are then told to use the language of the request, and
/// with `Ko` they have to answer in Korean.
pub fn request_lang(text: &str) -> RequestLang {
    let is_korean = text.contains(is_hangul_char)
        && (is_mostly_korean(text.split_whitespace()) || {
            let own = without_quotes(text);
            let mut lines = own.lines();
            let first = lines.find(|l| !l.trim().is_empty() && !is_small_talk(l));
            Sentence::new(&own).is_korean()
                || first.is_some_and(|line| Sentence::new(line).asks_in_korean())
        });
    if is_korean {
        RequestLang::Ko
    } else {
        RequestLang::Other
    }
}

/// An address says nothing about the language.
fn is_mostly_korean<'a>(words: impl Iterator<Item = &'a str>) -> bool {
    let (mut all, mut korean) = (0usize, 0usize);
    for word in words.filter(|w| !w.contains("://")) {
        all += word.chars().filter(|c| c.is_alphabetic()).count();
        korean += word.chars().filter(|c| is_hangul_char(*c)).count();
    }
    korean > 0 && korean * 10 >= all * 3
}

/// The text without what stands in quotation marks, because that is only what it is about.
/// A text that is one quotation stays.
fn without_quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        // Not the sign in "don't" or 13".
        let opens = |(at, c): &(usize, char)| {
            matches!(c, '"' | '\'' | '`' | '\u{201C}' | '\u{2018}')
                && !rest[..*at].ends_with(char::is_alphanumeric)
        };
        let Some((at, open)) = rest.char_indices().find(opens) else {
            break;
        };
        let close = match open {
            '\u{201C}' => '\u{201D}',
            '\u{2018}' => '\u{2019}',
            same => same,
        };
        let inner = &rest[at + open.len_utf8()..];
        let behind = inner
            .match_indices(close)
            .map(|(i, sign)| &inner[i + sign.len()..])
            .find(|behind| !behind.starts_with(|c: char| c.is_ascii_alphanumeric()));
        let Some(behind) = behind else { break };
        out.push_str(&rest[..at]);
        rest = behind;
    }
    out.push_str(rest);
    if out.contains(char::is_alphabetic) {
        out
    } else {
        text.to_string()
    }
}

struct Word<'a> {
    bare: &'a str,
    /// The sign behind it.
    sign: Option<char>,
}

impl Word<'_> {
    fn is_korean(&self) -> bool {
        self.bare.contains(is_hangul_char)
    }

    fn is_english(&self) -> bool {
        ENGLISH.contains(&self.bare)
    }

    fn ends_with(&self, endings: &[&str]) -> bool {
        endings.iter().any(|e| self.bare.ends_with(e))
    }
}

/// The words of a sentence, for a look at how it is built.
struct Sentence<'a>(Vec<Word<'a>>);

impl<'a> Sentence<'a> {
    fn new(text: &'a str) -> Self {
        // Also numbers, emoji and ㅎㅎ.
        let is_sign = |c: char| !c.is_alphabetic() || matches!(c, 'ㄱ'..='ㆎ');
        let mut words: Vec<Word<'a>> = Vec::new();
        for raw in text.split_whitespace() {
            if raw.contains("://") || raw.starts_with('@') {
                continue;
            }
            let bare = raw.trim_matches(is_sign);
            if let Some(before) = words.last_mut().filter(|_| raw.starts_with(is_sign)) {
                before.sign = before.sign.or(raw.chars().next());
            }
            if !bare.is_empty() {
                let sign = raw.chars().next_back().filter(|c| is_sign(*c));
                words.push(Word { bare, sign });
            }
        }
        // "please" and "고마워" say nothing about the rest.
        while words.last().is_some_and(|w| {
            let word = w.bare.to_lowercase();
            SMALL_TALK.contains(&word.as_str())
                || matches!(word.as_str(), "please" | "thanks" | "thank" | "asap")
        }) {
            words.pop();
        }
        Self(words)
    }

    /// "Translate ...", "Tell Mina ...", "How do I say ...".
    fn is_about_words(&self) -> bool {
        let starts = |w: &Word<'_>| {
            w.sign != Some(',') && ENGLISH_STARTS.contains(&w.bare.to_lowercase().as_str())
        };
        let names_it = |w: &Word<'_>| matches!(w.bare, "translate" | "say");
        self.0.first().is_some_and(starts) || self.0.iter().any(names_it)
    }

    /// The Korean words at the end may follow an English title or error message. They are only
    /// what an English sentence is about behind a colon or a word such as "to".
    fn ends_in_korean(words: &[Word<'_>], endings: &[&str]) -> bool {
        let foreign = words.iter().rev().find(|w| !w.is_korean());
        words.last().is_some_and(|w| w.ends_with(endings))
            && foreign.is_none_or(|w| w.sign != Some(':') && !w.is_english())
    }

    /// "비교해 줘: Notion, Obsidian", "이 PR 리뷰해 줘 (small one)".
    fn asks_first(&self) -> bool {
        let words = &self.0;
        let ends = |i: &usize| {
            let next = words.get(i + 1);
            words[*i].ends_with(&KO_ASKS)
                && (words[*i].sign.is_some() || next.is_some_and(|w| !w.is_korean()))
        };
        (0..words.len()).find(ends).is_some_and(|i| {
            let is_whole = words[i].sign.is_some_and(|c| c != ',')
                || (i > 0 && words.get(i + 1).is_some_and(|w| !w.is_english()));
            is_whole
                && Self::ends_in_korean(&words[..=i], &KO_ASKS)
                && is_mostly_korean(words[..=i].iter().map(|w| w.bare))
        })
    }

    fn asks_in_korean(&self) -> bool {
        !self.is_about_words() && (Self::ends_in_korean(&self.0, &KO_ASKS) || self.asks_first())
    }

    fn is_korean(&self) -> bool {
        // "Python으로", "GitHub에서는".
        let has_particle = |w: &Word<'_>| {
            let name = strip_ko_particle(strip_ko_particle(w.bare));
            name.len() < w.bare.len() && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        };
        self.asks_in_korean()
            || (!self.is_about_words()
                && !self.0.iter().any(Word::is_english)
                && (Self::ends_in_korean(&self.0, &KO_ENDS) || self.0.iter().any(has_particle)))
    }
}

/// Remove what the owner says not to do: "번역 말고", "don't write code".
pub fn drop_negated(text: &str) -> String {
    const KO: [&str; 5] = ["말고", "빼고", "없이", "제외하고", "대신"];
    const EN: [&str; 6] = ["don't", "dont", "not", "without", "never", "no"];
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut keep = vec![true; words.len()];
    for (i, word) in words.iter().enumerate() {
        let bare = word
            .replace('\u{2019}', "'")
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
            .to_lowercase();
        if KO.contains(&bare.as_str()) {
            keep[i] = false;
            if i > 0 {
                keep[i - 1] = false;
            }
        } else if KO.iter().any(|k| bare.ends_with(k)) {
            keep[i] = false;
        }
        let instead_of = bare == "of" && i > 0 && words[i - 1].eq_ignore_ascii_case("instead");
        if EN.contains(&bare.as_str()) || instead_of {
            // "No, translate it" excludes nothing.
            for j in i..words.len().min(i + 3) {
                keep[j] = false;
                if ends_a_clause(words[j]) {
                    break;
                }
            }
        }
    }
    let kept: Vec<&str> = words
        .iter()
        .zip(&keep)
        .filter(|(_, keep)| **keep)
        .map(|(word, _)| *word)
        .collect();
    kept.join(" ")
}

fn ends_a_clause(word: &str) -> bool {
    word.ends_with([',', '.', ';', '!', '?'])
}

/// "ok", "고마워": nothing to delegate.
pub fn is_small_talk(text: &str) -> bool {
    let mut words = text
        .split_whitespace()
        .flat_map(extract_raw_tokens)
        .peekable();
    words.peek().is_some()
        && words
            .all(|w| SMALL_TALK.contains(&w.as_str()) || is_approval_only(std::slice::from_ref(&w)))
}

/// The numbered or bulleted lines of a text. Those of a pasted code block are not a list of
/// jobs.
pub fn list_items(text: &str) -> Vec<String> {
    let mut in_code = false;
    text.lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let fence = |mark| line.starts_with(mark) && !line[3..].contains(mark);
            if fence("```") || fence("~~~") {
                in_code = !in_code;
                return None;
            }
            if in_code {
                return None;
            }
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            let rest = if (1..=2).contains(&digits) {
                let rest = line[digits..].strip_prefix(['.', ')'])?;
                // "1.5 GB" and "12.30 meeting" start with a number, not with a list mark.
                if rest.starts_with(|c: char| c.is_ascii_digit()) {
                    return None;
                }
                rest
            } else {
                ["- ", "* ", "• "]
                    .iter()
                    .find_map(|mark| line.strip_prefix(mark))?
            };
            Some(rest.trim().to_string()).filter(|r| !r.is_empty())
        })
        .collect()
}

fn clauses(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        for word in drop_negated(line).split_whitespace() {
            let bare = word.trim_end_matches(|c: char| !c.is_alphanumeric());
            if matches!(
                bare.to_lowercase().as_str(),
                "and" | "then" | "그리고" | "그다음"
            ) {
                out.push(std::mem::take(&mut current));
                continue;
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
            let joins = bare.ends_with('고')
                && bare.chars().count() >= 3
                && !NOT_A_JOIN.iter().any(|w| bare.ends_with(w));
            if joins || ends_a_clause(word) {
                out.push(std::mem::take(&mut current));
            }
        }
        out.push(std::mem::take(&mut current));
    }
    out.retain(|c| !c.trim().is_empty());
    out.truncate(MAX_CLAUSES);
    out
}

/// The best bot of every part of a text, each by a skill of its own. Two or more mean that
/// the request holds several jobs.
pub fn bots_by_part(cards: &[Card], text: &str) -> BTreeSet<String> {
    clauses(&clip_head_tail(text, HEAD_CHARS, TAIL_CHARS))
        .iter()
        .filter_map(|part| score(cards, part, &[]).into_iter().next())
        .filter(|best| best.fit >= GATE && best.strong)
        .map(|best| best.slug)
        .collect()
}
