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
/// How a Korean request ends: "비교해 줘", "검토 부탁드립니다", "요약".
const KO_ASKS: [&str; 24] = [
    "줘",
    "줘요",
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
    "바랍니다",
    "부탁드립니다",
    "비교",
    "요약",
    "정리",
    "추천",
    "번역",
    "리뷰",
    "검토",
    "분석",
    "설명",
];
/// How any other Korean sentence ends: "뭐가 나아?", "어떤 게 좋을까".
const KO_SAYS: [&str; 13] = [
    "요", "죠", "까", "다", "해", "야", "냐", "지", "워", "어", "아", "래", "것",
];
/// Small words that make a sentence English. Written with a capital letter they may belong to a
/// name.
const ENGLISH: [&str; 40] = [
    "a",
    "an",
    "the",
    "to",
    "is",
    "are",
    "was",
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
    "this",
    "that",
    "how",
    "what",
    "do",
    "does",
    "can",
    "would",
    "like",
    "near",
    "about",
    "called",
    "write",
    "spell",
    "pronounce",
    "means",
    "saying",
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
/// names or with a foreign text below it is Korean: "Notion, Obsidian, Apple Notes 비교해 줘".
/// "How do I say 사랑해" is not: there the Korean words are only what the question is about.
pub fn request_lang(text: &str) -> RequestLang {
    // An address says nothing about the language.
    let letters = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count();
    let hangul = |w: &str| w.chars().filter(|c| is_hangul_char(*c)).count();
    let (mut all, mut korean) = (0usize, 0usize);
    for word in text.split_whitespace().filter(|w| !w.contains("://")) {
        all += letters(word);
        korean += hangul(word);
    }
    let first_line = text.trim().lines().next().unwrap_or("");
    let is_korean = korean > 0
        && (korean * 10 >= all * 3
            || Sentence::new(text).is_korean()
            || Sentence::new(first_line).asks_in_korean());
    if is_korean {
        RequestLang::Ko
    } else {
        RequestLang::Other
    }
}

/// The words of a sentence without signs, for a look at how it is built.
struct Sentence<'a> {
    words: Vec<&'a str>,
    /// It ends inside quotation marks.
    quoted: bool,
}

impl<'a> Sentence<'a> {
    fn new(text: &'a str) -> Self {
        // Addresses, emoji and ㅎㅎ may follow the last word.
        let is_sign = |c: char| !c.is_alphanumeric() || matches!(c, 'ㄱ'..='ㆎ');
        let mut words: Vec<&str> = text.split_whitespace().collect();
        words.retain(|w| !w.contains("://") && !w.chars().all(is_sign));
        let quoted = words.last().is_some_and(|w| {
            let end = w.trim_end_matches(is_sign).len();
            w[end..].contains(['"', '\'', '`', '\u{201D}', '\u{2019}'])
        });
        for word in &mut words {
            *word = word.trim_matches(is_sign);
        }
        Self { words, quoted }
    }

    /// "Translate ...", "How do I say ...".
    fn is_about_words(&self) -> bool {
        let names_it = |w: &str| matches!(w, "translate" | "say");
        self.words.iter().any(|w| names_it(w))
            || self
                .words
                .first()
                .is_some_and(|w| names_it(&w.to_lowercase()))
    }

    fn ends_with(&self, endings: &[&str]) -> bool {
        !self.quoted
            && !self.is_about_words()
            && self
                .words
                .last()
                .is_some_and(|w| endings.iter().any(|e| w.ends_with(e)))
    }

    /// The request may follow an English title or error message, but not a word such as "to",
    /// which needs the Korean words for itself.
    fn asks_in_korean(&self) -> bool {
        let foreign = self
            .words
            .iter()
            .rev()
            .find(|w| !w.contains(is_hangul_char));
        self.ends_with(&KO_ASKS) && foreign.is_none_or(|w| !ENGLISH.contains(w))
    }

    fn is_korean(&self) -> bool {
        // "Python으로", "GitHub에서는".
        let has_particle = |w: &&str| {
            let name = strip_ko_particle(strip_ko_particle(w));
            name.len() < w.len() && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        };
        self.asks_in_korean()
            || (self.ends_with(&KO_SAYS) && !self.words.iter().any(|w| ENGLISH.contains(w)))
            || (!self.is_about_words() && self.words.iter().any(has_particle))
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
