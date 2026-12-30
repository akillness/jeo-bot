//! `route-worker`: ask JEV which bot of a hosted team should take a request or the items of a
//! plan. The answer is evidence. The team router decides what it is worth, and without an
//! answer it does exactly what it does without JEV.

use super::*;
use jeo_bot_policy::REDACTED_LINE_MARKER;
use jeo_bot_types::scrub_host_paths;
use std::borrow::Cow;
use std::time::Duration;

/// "No helper clearly fits", as an option id and in answers.
pub const JEV_NONE: &str = "none";
/// Longest wait for an answer; chat stands still meanwhile.
pub const ROUTE_WORKER_DEADLINE: Duration = Duration::from_millis(300);
/// Units in one call.
pub const ROUTE_WORKER_MAX_UNITS: usize = 8;
/// Bots offered for one unit, besides `none`.
pub const ROUTE_WORKER_MAX_OPTIONS: usize = 16;
/// Fixed, because it travels as a header.
const SESSION_ID: &str = "team-route";
const REQUEST_HEAD_CHARS: usize = 1_500;
const REQUEST_TAIL_CHARS: usize = 500;
const ITEM_CHARS: usize = 400;
const OPTION_CHARS: usize = 80;

/// A bot JEV may pick. Only `about` is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteWorkerOption {
    pub slug: String,
    /// "title - use when", in the owner's words.
    pub about: String,
}

/// A request, or one planned item, that needs a bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteWorkerUnit {
    pub text: String,
    pub options: Vec<RouteWorkerOption>,
}

#[derive(Debug, Clone, Copy)]
pub struct RouteWorkerAsk<'a> {
    pub units: &'a [RouteWorkerUnit],
    /// The units are items of a plan, not one whole request.
    pub planned: bool,
    /// Also ask whether the request holds several jobs.
    pub parts: bool,
    pub lane: JevPriorityLane,
    pub no_cache: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteWorkerAnswer {
    /// Per unit: probability by slug, plus `JEV_NONE`. Empty for a unit that was left out,
    /// because redaction took all of its text.
    pub who: Vec<BTreeMap<String, f64>>,
    /// Probability that the request holds several jobs, when asked.
    pub parts: Option<f64>,
    /// Time the caller waited.
    pub latency_ms: u64,
    pub tier: JevAttestationTier,
}

/// No usable answer, whatever the cause: no gateway, too slow, garbage, breaker open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteWorkerMiss {
    pub latency_ms: u64,
    /// The one JEV slot was taken, or nothing was left to ask about. That says nothing about
    /// the gateway.
    pub not_asked: bool,
}

/// One batched call for all units. Ids are neutral and handed out in hashed order, so that no
/// bot is always first; slugs, mentions and paths never leave the process.
pub fn jev_route_worker(
    router: &JevRouter,
    ask: &RouteWorkerAsk<'_>,
    deadline: Instant,
) -> Result<RouteWorkerAnswer, RouteWorkerMiss> {
    let started = Instant::now();
    let waited = || started.elapsed().as_millis() as u64;
    let mut questions = BTreeMap::new();
    let mut slugs: Vec<Option<BTreeMap<String, &str>>> = Vec::with_capacity(ask.units.len());
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for (i, unit) in ask.units.iter().take(ROUTE_WORKER_MAX_UNITS).enumerate() {
        let number = i + 1;
        let private = private_text(&unit.text);
        if !says_something(&private) {
            slugs.push(None);
            continue;
        }
        let (criteria, ids) = neutral_options(unit);
        let instructions = if ask.planned {
            format!("Which helper should do item {number}? Choose none if no helper clearly fits.")
        } else {
            "Which helper should do this request? Choose none if no helper clearly fits."
                .to_string()
        };
        questions.insert(
            format!("who_{number}"),
            JevQuestion::Choice {
                instructions,
                criteria,
            },
        );
        slugs.push(Some(ids));
        let text = if ask.planned {
            private.chars().take(ITEM_CHARS).collect()
        } else {
            clip_head_tail(&private, REQUEST_HEAD_CHARS, REQUEST_TAIL_CHARS).into_owned()
        };
        texts.insert(number.to_string(), text);
    }
    if texts.is_empty() {
        return Err(RouteWorkerMiss {
            latency_ms: waited(),
            not_asked: true,
        });
    }
    if ask.parts {
        questions.insert(
            "parts".to_string(),
            JevQuestion::Noul {
                instructions: "Does the request contain two or more separate jobs that \
                               different helpers should do?"
                    .to_string(),
                criteria: None,
            },
        );
    }
    let state = if ask.planned {
        json!({ "items": texts })
    } else {
        json!({ "request": texts.values().next() })
    };
    let ctx = JevCallContext {
        op: JevOperation::RouteWorker,
        lane: ask.lane,
        deadline,
        session_id: SESSION_ID,
        no_cache: ask.no_cache,
        enforce_mode: false,
    };
    let digest = sha256_hex(state.to_string().as_bytes());
    let outcome = router.decide(&state, &questions, &ctx, &digest);
    let miss = RouteWorkerMiss {
        latency_ms: waited(),
        not_asked: outcome.shed,
    };
    let response = &outcome.response;
    // The offline heuristic answers in place of a gateway that failed. It knows nothing about
    // bots, so its answer must not count.
    let made_up = outcome.fallback_used
        || outcome.shed
        || response.backend == JevBackendKind::OfflineFallback
        || matches!(
            response.tier,
            JevAttestationTier::OfflineFallback | JevAttestationTier::Mock
        );
    if made_up {
        return Err(miss);
    }
    let mut who = Vec::with_capacity(slugs.len());
    for (i, ids) in slugs.iter().enumerate() {
        let Some(ids) = ids else {
            who.push(BTreeMap::new());
            continue;
        };
        let Some(JevAnswer::Choice { probabilities, .. }) =
            response.answers.get(&format!("who_{}", i + 1))
        else {
            return Err(miss);
        };
        let by_slug = probabilities.iter().filter_map(|(id, p)| {
            let slug = if id == JEV_NONE {
                JEV_NONE
            } else {
                ids.get(id)?
            };
            Some((slug.to_string(), *p))
        });
        who.push(by_slug.collect());
    }
    let parts = match response.answers.get("parts") {
        Some(JevAnswer::Noul { probability, .. }) => Some(*probability),
        _ if ask.parts => return Err(miss),
        _ => None,
    };
    Ok(RouteWorkerAnswer {
        who,
        parts,
        latency_ms: miss.latency_ms,
        tier: response.tier,
    })
}

type Criteria = BTreeMap<String, Option<String>>;

/// The options as JEV sees them, and which id stands for which bot.
fn neutral_options(unit: &RouteWorkerUnit) -> (Criteria, BTreeMap<String, &str>) {
    let mut order: Vec<(String, &RouteWorkerOption)> = unit
        .options
        .iter()
        .filter(|o| o.slug != JEV_NONE)
        .map(|o| {
            let key = sha256_hex(format!("{}\n{}", unit.text, o.slug).as_bytes());
            (key, o)
        })
        .collect();
    order.sort_by(|a, b| a.0.cmp(&b.0));
    order.truncate(ROUTE_WORKER_MAX_OPTIONS);
    let mut criteria = Criteria::new();
    let mut ids = BTreeMap::new();
    for (i, (_, option)) in order.iter().enumerate() {
        let id = format!("w{:02}", i + 1);
        let about = private_text(&option.about);
        let about: String = about.chars().take(OPTION_CHARS).collect();
        criteria.insert(id.clone(), Some(about));
        ids.insert(id, option.slug.as_str());
    }
    criteria.insert(
        JEV_NONE.to_string(),
        Some("No helper clearly fits".to_string()),
    );
    (criteria, ids)
}

/// Text that may leave the process: secrets and personal data redacted, no mentions, and
/// paths cut down to their file type, which can matter for the choice.
fn private_text(text: &str) -> String {
    let clean = sanitize_for_storage_and_display(text);
    let mut out = String::with_capacity(clean.len());
    let mut rest = clean.as_str();
    while !rest.is_empty() {
        let start = rest.len() - rest.trim_start().len();
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let bare = rest[..end].trim_start_matches(|c: char| "([{\"'`<".contains(c));
        if bare.len() > 1 && bare.starts_with('@') {
            out.push_str("@someone");
            rest = &rest[end..];
        } else if looks_like_a_path(bare) {
            let from = end - bare.len();
            let end = path_end(rest, from, end);
            let path = rest[from..end].trim_end_matches(|c: char| !c.is_alphanumeric());
            out.push_str("[path]");
            if let Some((_, kind)) = path.rsplit_once('.') {
                if kind.len() <= 5 && kind.chars().all(|c| c.is_ascii_alphanumeric()) {
                    out.push('.');
                    out.push_str(kind);
                }
            }
            rest = &rest[end..];
        } else {
            out.push_str(&rest[..end]);
            rest = &rest[end..];
        }
    }
    // Paths in the middle of a word.
    scrub_host_paths(&out)
}

/// Where the path ends that starts at `from` and whose first word ends at `end`. Quoted paths
/// and those with escaped spaces go on after it.
fn path_end(text: &str, from: usize, mut end: usize) -> usize {
    let quote = text[..from].chars().next_back();
    if let Some(quote) = quote.filter(|c| "\"'`".contains(*c)) {
        let close = text[from..].find([quote, '\n']).map(|at| from + at);
        if let Some(close) = close.filter(|at| text[*at..].starts_with(quote)) {
            return close + quote.len_utf8();
        }
    }
    while text[..end].ends_with('\\') && text[end..].starts_with(' ') {
        let next = &text[end + 1..];
        end += 1 + next.find(char::is_whitespace).unwrap_or(next.len());
    }
    end
}

/// Redaction can take a whole line. An answer about what is left would be a guess.
fn says_something(private: &str) -> bool {
    private
        .replace(REDACTED_LINE_MARKER, "")
        .contains(char::is_alphanumeric)
}

fn looks_like_a_path(word: &str) -> bool {
    let unix = word.starts_with("~/")
        || word.starts_with("./")
        || word.starts_with("../")
        || word.starts_with("file:")
        || (word.starts_with('/') && word[1..].contains('/'));
    let b = word.as_bytes();
    let windows = b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    unix || windows || word.starts_with("\\\\")
}

/// The first `head` and the last `tail` characters of a text that is longer than both.
pub fn clip_head_tail(text: &str, head: usize, tail: usize) -> Cow<'_, str> {
    let chars = text.chars().count();
    if chars <= head + tail {
        return Cow::Borrowed(text);
    }
    let at = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    let (front, back) = (&text[..at(head)], &text[at(chars - tail)..]);
    Cow::Owned(format!("{front} ... {back}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{JevClient, OfflineFallbackClient, PriorityBulkhead};
    use jeo_bot_types::{JevError, JevHealthStatus};
    use serde_json::Value;

    /// State, questions and session id of a call.
    type Sent = (Value, BTreeMap<String, JevQuestion>, String);

    /// Answers every choice with the option whose text contains `wants`, and keeps what it
    /// was sent.
    struct Fake {
        wants: &'static str,
        tier: JevAttestationTier,
        skip_parts: bool,
        seen: Mutex<Vec<Sent>>,
    }

    impl Fake {
        fn new(wants: &'static str, tier: JevAttestationTier) -> Arc<Self> {
            Arc::new(Self {
                wants,
                tier,
                skip_parts: false,
                seen: Mutex::new(Vec::new()),
            })
        }
    }

    impl JevClient for Fake {
        fn kind(&self) -> JevBackendKind {
            JevBackendKind::LocalQevGateway
        }

        fn driver_name(&self) -> &'static str {
            "fake"
        }

        fn choice_cap(&self) -> usize {
            24
        }

        fn max_state_chars(&self) -> usize {
            24_000
        }

        fn supports_batch(&self) -> bool {
            true
        }

        fn attestation_eligible(&self) -> bool {
            true
        }

        fn decide(
            &self,
            state: &Value,
            questions: &BTreeMap<String, JevQuestion>,
            ctx: &JevCallContext<'_>,
        ) -> Result<JevRawResponse, JevError> {
            assert_eq!(ctx.op, JevOperation::RouteWorker);
            let entry = (state.clone(), questions.clone(), ctx.session_id.to_string());
            self.seen.lock().unwrap().push(entry);
            let answers = questions
                .iter()
                .filter(|(id, _)| !(self.skip_parts && *id == "parts"))
                .map(|(id, q)| {
                    let answer = match q {
                        JevQuestion::Choice { criteria, .. } => {
                            let hit = |t: &Option<String>| {
                                t.as_ref().is_some_and(|t| t.contains(self.wants))
                            };
                            let choice = criteria.iter().find(|(_, t)| hit(t));
                            let choice = choice.map_or(JEV_NONE, |(id, _)| id).to_string();
                            let rest = 0.2 / (criteria.len() - 1) as f64;
                            let probabilities = criteria
                                .keys()
                                .map(|k| (k.clone(), if *k == choice { 0.8 } else { rest }))
                                .collect();
                            JevAnswer::Choice {
                                choice,
                                probabilities,
                                confidence: 0.7,
                            }
                        }
                        _ => JevAnswer::Noul {
                            probability: 0.1,
                            answer: "no".into(),
                            confidence: 0.9,
                        },
                    };
                    (id.clone(), answer)
                })
                .collect();
            Ok(JevRawResponse {
                backend: self.kind(),
                served_model: Some("fake".into()),
                tier: self.tier,
                answers,
                usage: JevUsage::default(),
                latency_ms: 1,
                cached: false,
                receipt_sha256: None,
            })
        }

        fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
            JevHealthStatus {
                ok: true,
                backend: self.kind(),
                served_model: None,
                latency_ms: 0,
                detail: None,
            }
        }
    }

    fn unit(text: &str, options: &[(&str, &str)]) -> RouteWorkerUnit {
        RouteWorkerUnit {
            text: text.into(),
            options: options
                .iter()
                .map(|(slug, about)| RouteWorkerOption {
                    slug: slug.to_string(),
                    about: about.to_string(),
                })
                .collect(),
        }
    }

    const TEAM: [(&str, &str); 3] = [
        ("kkom", "Reviewer - Something finished needs checking"),
        ("nubi", "Researcher - Facts are needed"),
        ("tok", "Messenger - Words have to reach another person"),
    ];

    fn ask(units: &[RouteWorkerUnit], planned: bool, parts: bool) -> RouteWorkerAsk<'_> {
        RouteWorkerAsk {
            units,
            planned,
            parts,
            lane: JevPriorityLane::P1,
            no_cache: false,
        }
    }

    fn soon() -> Instant {
        Instant::now() + ROUTE_WORKER_DEADLINE
    }

    #[test]
    fn asks_once_with_neutral_ids_and_maps_the_answer_back() {
        let fake = Fake::new("Reviewer", JevAttestationTier::Unvalidated);
        let router = JevRouter::new(vec![fake.clone()]);
        let text = "Please look at /Users/mina/deals/offer.pdf and C:\\deals\\b.docx with \
                    @kkom, mail mina@example.com\nkey sk-ant-api03-SUPERSECRETVALUE123456";
        let units = [unit(text, &TEAM)];
        let got = jev_route_worker(&router, &ask(&units, false, true), soon()).unwrap();
        assert_eq!(got.parts, Some(0.1));
        assert_eq!(got.tier, JevAttestationTier::Unvalidated);
        assert_eq!(got.who.len(), 1);
        assert_eq!(got.who[0]["kkom"], 0.8);
        let mut keys: Vec<&str> = got.who[0].keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["kkom", "none", "nubi", "tok"]);

        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "one batched call");
        let (state, questions, session) = &seen[0];
        assert_eq!(session, "team-route");
        let sent = format!("{state} {}", serde_json::to_string(questions).unwrap());
        for private in [
            "kkom",
            "nubi",
            "tok\"",
            "mina",
            "deals",
            "offer",
            "SUPERSECRET",
        ] {
            assert!(!sent.contains(private), "{private} was sent: {sent}");
        }
        assert!(
            sent.contains("[path].pdf") && sent.contains("[path].docx"),
            "{sent}"
        );
        assert!(sent.contains("@someone"));
        let ids: Vec<&String> = match &questions["who_1"] {
            JevQuestion::Choice { criteria, .. } => criteria.keys().collect(),
            _ => panic!("a choice"),
        };
        assert_eq!(ids, ["none", "w01", "w02", "w03"]);
    }

    #[test]
    fn no_bot_is_always_first() {
        let first = |text: &str| {
            let unit = unit(text, &TEAM);
            let (_, ids) = neutral_options(&unit);
            ids["w01"].to_string()
        };
        let seen: std::collections::BTreeSet<String> =
            (0..40).map(|i| first(&format!("request {i}"))).collect();
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(first("same"), first("same"));
    }

    #[test]
    fn a_plan_is_one_call_with_one_question_per_item() {
        let fake = Fake::new("Messenger", JevAttestationTier::Validated);
        let router = JevRouter::new(vec![fake.clone()]);
        let long = format!("Mail: {}", "write it ".repeat(100));
        let units: Vec<_> = (0..8).map(|_| unit(&long, &TEAM)).collect();
        let got = jev_route_worker(&router, &ask(&units, true, false), soon()).unwrap();
        assert_eq!((got.who.len(), got.parts), (8, None));
        assert!(got.who.iter().all(|w| w["tok"] == 0.8));
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let items = seen[0].0["items"].as_object().unwrap();
        assert_eq!(items.len(), 8);
        assert_eq!(items["8"].as_str().unwrap().chars().count(), 400);
        match &seen[0].1["who_8"] {
            JevQuestion::Choice { instructions, .. } => assert!(instructions.contains("item 8")),
            _ => panic!("a choice"),
        }
    }

    #[test]
    fn made_up_and_incomplete_answers_are_misses() {
        let units = [unit("review this text", &TEAM)];
        let asked = ask(&units, false, true);
        let none: Vec<Arc<dyn JevClient>> = vec![];
        let offline: Vec<Arc<dyn JevClient>> = vec![Arc::new(OfflineFallbackClient::new())];
        let mock: Vec<Arc<dyn JevClient>> = vec![Fake::new("Reviewer", JevAttestationTier::Mock)];
        let partial: Vec<Arc<dyn JevClient>> = vec![Arc::new(Fake {
            wants: "Reviewer",
            tier: JevAttestationTier::Unvalidated,
            skip_parts: true,
            seen: Mutex::new(Vec::new()),
        })];
        for clients in [none, offline, mock, partial] {
            let miss = jev_route_worker(&JevRouter::new(clients), &asked, soon()).unwrap_err();
            assert!(!miss.not_asked);
        }

        // The one slot is taken: give up at once.
        let fake = Fake::new("Reviewer", JevAttestationTier::Unvalidated);
        let router = JevRouter::with_options(
            vec![fake.clone()],
            Arc::new(OfflineFallbackClient::new()),
            PriorityBulkhead::default(),
            crate::BoundedLruCache::default(),
            Duration::from_millis(350),
        );
        let slot = router
            .bulkhead()
            .try_acquire(JevPriorityLane::P1, soon())
            .unwrap();
        let miss = jev_route_worker(&router, &asked, soon()).unwrap_err();
        assert!(miss.not_asked && miss.latency_ms < 200, "{miss:?}");
        assert!(fake.seen.lock().unwrap().is_empty());
        drop(slot);
        assert!(jev_route_worker(&router, &asked, soon()).is_ok());
    }

    #[test]
    fn long_texts_keep_both_ends() {
        assert_eq!(clip_head_tail("짧은 글", 3, 2), "짧은 글");
        assert_eq!(clip_head_tail("가나다라마바사", 3, 2), "가나다 ... 바사");
        assert_eq!(private_text("and/or 1/2 a.b"), "and/or 1/2 a.b");
        assert_eq!(private_text("(~/a/b.rs)\n./x"), "[path].rs\n[path]");
        assert_eq!(private_text("/Volumes/Work/plan.md 요약"), "[path].md 요약");
        assert_eq!(private_text("in:/Users/mina/x"), "in:~/x");
    }

    #[test]
    fn paths_with_spaces_are_cut_as_a_whole() {
        for (text, sent) in [
            (
                "\"/Users/mina/My Deals/big plan.pdf\" 요약",
                "[path].pdf 요약",
            ),
            ("'/Volumes/Work Disk/a.md'를 봐줘", "[path].md를 봐줘"),
            ("/Users/mina/My\\ Deals/x.pdf 요약", "[path].pdf 요약"),
            // No closing quote on this line: only the first word is known to be the path.
            ("'/tmp/a b\nit's fine", "[path] b\nit's fine"),
            ("ends with /tmp/a\\", "ends with [path]"),
            ("ends with /tmp/a\\ ", "ends with [path]"),
            (" \n two  spaces ", " \n two  spaces "),
        ] {
            assert_eq!(private_text(text), sent, "{text}");
        }
    }

    /// One line with a key in it is left out as a whole, and nobody can pick a helper for
    /// nothing.
    #[test]
    fn what_redaction_took_is_not_asked_about() {
        let fake = Fake::new("Reviewer", JevAttestationTier::Unvalidated);
        let router = JevRouter::new(vec![fake.clone()]);
        let secret = || unit("요약해줘 password: hunter2hunter2", &TEAM);
        let miss = jev_route_worker(&router, &ask(&[secret()], false, true), soon());
        assert!(miss.unwrap_err().not_asked);
        let none = jev_route_worker(&router, &ask(&[], true, false), soon());
        assert!(none.unwrap_err().not_asked);
        assert!(fake.seen.lock().unwrap().is_empty());

        let units = [secret(), unit("check the report", &TEAM)];
        let got = jev_route_worker(&router, &ask(&units, true, false), soon()).unwrap();
        assert!(got.who[0].is_empty());
        assert_eq!(got.who[1]["kkom"], 0.8);
        let seen = fake.seen.lock().unwrap();
        let (state, questions, _) = &seen[0];
        assert_eq!(state["items"], json!({"2": "check the report"}));
        assert_eq!(questions.keys().collect::<Vec<_>>(), ["who_2"]);
    }
}
