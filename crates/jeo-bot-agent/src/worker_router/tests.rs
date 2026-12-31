use super::words::Card;
use super::*;
use jeo_bot_types::{team_templates, RequestLang, RouteRule};
use std::time::Instant;
use JevRuntimeMode::{Advisory, Enforce, Off, Shadow};

fn worker(slug: &str) -> TeamWorker {
    TeamWorker {
        slug: slug.into(),
        ..TeamWorker::default()
    }
}

fn team(slugs: &[&str]) -> TeamConfigFile {
    TeamConfigFile {
        enabled: true,
        host_slug: Some("jeo".into()),
        workers: slugs.iter().map(|s| worker(s)).collect(),
        ..TeamConfigFile::default()
    }
}

fn starter_team() -> TeamConfigFile {
    let mut cfg = team(&[]);
    cfg.workers = team_templates()
        .iter()
        .skip(1)
        .map(|t| t.to_worker())
        .collect();
    cfg
}

fn cards(cfg: &TeamConfigFile) -> Vec<Card> {
    cfg.workers
        .iter()
        .map(|w| Card::of_worker(w, "", "").0)
        .collect()
}

fn state(state: WorkerState, active: u32, until: Option<i64>, last: Option<i64>) -> WorkerNow {
    WorkerNow {
        health: WorkerHealth {
            state,
            active,
            failures_in_a_row: 0,
            until,
            last_used_at: last,
        },
        may_code: false,
        blocked: String::new(),
    }
}

type Now = BTreeMap<String, WorkerNow>;

/// Everybody is ready; who may code follows the roster.
fn all_ready(cfg: &TeamConfigFile) -> Now {
    cfg.workers
        .iter()
        .map(|w| {
            let mut now = state(WorkerState::Ready, 0, None, None);
            now.may_code = w.allow_coding && w.enabled;
            (w.slug.clone(), now)
        })
        .collect()
}

fn fits(list: &[(&str, f64)]) -> Vec<Scored> {
    list.iter()
        .map(|(slug, fit)| Scored {
            slug: slug.to_string(),
            fit: *fit,
            strong: *fit > 0.0,
            skill_hits: if *fit > 0.0 { vec!["x".into()] } else { vec![] },
            text_hits: vec![],
        })
        .collect()
}

fn answer(who: &[(&str, f64)], calibrated: bool) -> JevUnit {
    JevUnit {
        who: who.iter().map(|(s, p)| (s.to_string(), *p)).collect(),
        tier: if calibrated {
            "validated"
        } else {
            "unvalidated"
        }
        .into(),
        calibrated,
        latency_ms: 7,
    }
}

fn text(text: &str) -> Unit {
    Unit {
        text: text.into(),
        ..Unit::default()
    }
}

/// One decision with everything that can be varied.
struct Case<'a> {
    cfg: &'a TeamConfigFile,
    now: &'a Now,
    scores: Vec<Scored>,
    jev: Option<JevUnit>,
    mode: JevRuntimeMode,
    tried: Vec<String>,
    host_ready: bool,
}

impl<'a> Case<'a> {
    fn new(cfg: &'a TeamConfigFile, now: &'a Now, scores: &[(&str, f64)]) -> Self {
        Self {
            cfg,
            now,
            scores: fits(scores),
            jev: None,
            mode: Off,
            tried: vec![],
            host_ready: true,
        }
    }

    fn jev(mut self, jev: JevUnit, mode: JevRuntimeMode) -> Self {
        (self.jev, self.mode) = (Some(jev), mode);
        self
    }

    fn tried(mut self, tried: &[&str]) -> Self {
        self.tried = tried.iter().map(|s| s.to_string()).collect();
        self
    }

    fn without_host(mut self) -> Self {
        self.host_ready = false;
        self
    }

    fn pick(&self, unit: &Unit) -> RoutePick {
        let ctx = RouteCtx {
            cfg: self.cfg,
            now: self.now,
            host_ready: self.host_ready,
            scores: &self.scores,
            jev: self.jev.as_ref(),
            mode: self.mode,
            tried: &self.tried,
        };
        choose(&ctx, unit)
    }
}

fn name(pick: &RoutePick) -> &str {
    match &pick.target {
        RouteTarget::Worker(slug) => slug,
        RouteTarget::Host => "host",
        RouteTarget::Nobody => "nobody",
    }
}

fn note(pick: &RoutePick) -> &str {
    pick.reason.jev.as_ref().map_or("", |j| j.note.as_str())
}

/// Bot, source and JEV note.
fn brief(pick: &RoutePick) -> (&str, &str, &str) {
    (name(pick), &pick.reason.source, note(pick))
}

// ---- words -------------------------------------------------------------------------------

fn best(cards: &[Card], text: &str) -> Scored {
    score(cards, text, &[]).remove(0)
}

#[test]
fn everyday_requests_find_their_bot() {
    let cards = cards(&starter_team());
    for (text, slug) in [
        ("경쟁사 자료를 조사해서 비교해줘", "nubi"),
        ("Please debug this script", "dalkak"),
        ("이번 주 일정이랑 마감 계획 세워줘", "jaekkak"),
        ("회의록 요약 부탁해", "memo"),
        ("research해줘", "nubi"),
        ("이 코드 고쳐줘", "dalkak"),
        ("Please summarize this", "memo"),
        ("코드리뷰 부탁해", "kkom"),
        ("Plan the review", "jaekkak"),
    ] {
        let got = best(&cards, text);
        assert_eq!(got.slug, slug, "{text}: {got:?}");
        assert!(
            got.fit >= GATE && got.fit < 1.0 && got.strong,
            "{text}: {got:?}"
        );
        assert!(!got.skill_hits.is_empty());
    }
    // "building" contains "ui", which is not a request for the designer.
    assert!(best(&cards, "the building is tall").fit < GATE);
}

#[test]
fn hits_are_the_owners_words_not_the_requests() {
    let cards = cards(&starter_team());
    let got = best(&cards, "translation of the SECRETNAME paragraph, please");
    assert_eq!(
        (got.slug.as_str(), &got.skill_hits[..]),
        ("tok", &["translate".to_string()][..])
    );
    let got = best(&cards, "SECRETNAME 코드리뷰");
    assert_eq!(got.skill_hits, ["코드 리뷰"]);
}

#[test]
fn phrases_match_whole_words_in_order_and_korean_without_spaces() {
    let card = |skill: &str| vec![Card::new("a", &[skill.to_string()], "", "", "")];
    let hit = |skill: &str, text: &str| best(&card(skill), text).fit > 0.6;
    assert!(hit("look up", "Look up the visa rules") && hit("look up", "look-up the rules"));
    assert!(!hit("look up", "Outlook update failed") && !hit("look up", "look what is up"));
    assert!(hit("code review", "codereview please") && hit("unit test", "all unit tests fail"));
    assert!(hit("할 일", "할일 정리") && hit("할 일", "오늘 할 일이 많아"));
    assert!(!hit("할 일", "확인할 일정이 없어"), "starts inside a word");
}

#[test]
fn what_the_owner_excludes_does_not_count() {
    assert_eq!(drop_negated("번역 말고 요약만 해줘"), "요약만 해줘");
    assert_eq!(
        drop_negated("Don\u{2019}t write code, just compare"),
        "just compare"
    );
    assert_eq!(drop_negated("instead of a mail, call"), "instead call");
    assert_eq!(drop_negated("No, review it"), "review it");
    assert_eq!(drop_negated("Why not? Fix the bug"), "Why Fix the bug");
    let cards = cards(&starter_team());
    assert_eq!(best(&cards, "번역 말고 요약만 해줘").slug, "memo");
    assert_eq!(best(&cards, "광고 문구 번역해줘").slug, "tok");

    // `avoid_when` lowers a score, but never for one of the bot's own skills.
    let skills = ["mail".to_string()];
    let plain = [Card::new("a", &skills, "", "", "")];
    let avoid = [Card::new("a", &skills, "", "", "legal mail")];
    let fit = |cards: &[Card], text| best(cards, text).fit;
    assert!(fit(&avoid, "legal mail") < fit(&plain, "legal mail"));
    assert_eq!(fit(&avoid, "mail them"), fit(&plain, "mail them"));
}

/// "코드를 리뷰해줘" and "코드를 리뷰해 주세요" ask for the same thing.
#[test]
fn korean_nouns_used_as_verbs_name_the_job() {
    let cards = cards(&starter_team());
    let plain = best(&cards, "코드를 리뷰해줘");
    assert_eq!(plain.slug, "kkom");
    for ending in [
        "해 주세요",
        "해주세요",
        "해주시겠어요?",
        "해 줄래?",
        "해봐",
        "하세요",
        "하자",
        "할 수 있어?",
        "한 다음 알려줘",
        "좀 해줘",
        "부탁드려요",
        "바랍니다",
    ] {
        let got = best(&cards, &format!("코드를 리뷰{ending}"));
        assert_eq!((got.slug, got.fit), ("kkom".into(), plain.fit), "{ending}");
    }
    assert_eq!(best(&cards, "일정을 요약해 주세요").slug, "memo");
    // A weak word stays weak.
    let fit = |text: &str| best(&cards, text).fit;
    assert_eq!(fit("이거 확인해 주세요"), fit("이거 확인해줘"));
    // In a compound the noun is still only its head.
    let own = [Card::new("a", &["검토".to_string()], "", "", "")];
    let fit = |text: &str| best(&own, text).fit;
    assert_eq!(fit("코드검토해 주세요"), fit("코드검토"));
    assert!(fit("코드검토해 주세요") < fit("검토해 주세요"));
    // The bot's own description and what it should not get are read the same way.
    let plain = [Card::new("a", &[], "", "요리 번역", "")];
    assert!(best(&plain, "번역해 주세요").fit >= GATE);
    let avoid = [Card::new("a", &[], "", "요리 번역", "번역")];
    assert!(best(&avoid, "번역해 주세요").fit < best(&plain, "번역해 주세요").fit);
}

#[test]
fn skills_named_by_the_planner_count_like_a_plain_word() {
    let cards = cards(&starter_team());
    let fit = |skills: &[&str]| {
        let skills: Vec<String> = skills.iter().map(|s| s.to_string()).collect();
        let ranked = score(&cards, "Look at the numbers", &skills);
        (ranked[0].slug.clone(), ranked[0].fit)
    };
    assert!(fit(&[]).1 < GATE);
    let (slug, with) = fit(&["proofread"]);
    assert_eq!(slug, "kkom");
    assert!((with - 0.5).abs() < 0.01, "{with}");
}

#[test]
fn long_requests_are_read_from_both_ends() {
    let cards = cards(&starter_team());
    let filler = "가나다라 마바사아 ".repeat(1_500);
    let got = best(&cards, &format!("{filler} 이 내용을 요약해줘"));
    assert_eq!(got.slug, "memo");
    assert!(got.fit >= GATE);
    let many: String = (0..60).map(|i| format!("wort{i} ")).collect();
    assert_eq!(best(&cards, &format!("{many} 요약해줘")).slug, "memo");
}

#[test]
fn language_small_talk_and_lists() {
    assert_eq!(request_lang("이 PR 리뷰해줘"), RequestLang::Ko);
    assert_eq!(
        request_lang("Translate 안녕 into French please"),
        RequestLang::Other
    );
    assert_eq!(request_lang("東京 旅行"), RequestLang::Other);
    assert_eq!(request_lang("123"), RequestLang::Other);
    for t in [
        "ok",
        "고마워!",
        "ㅇㅋ",
        "ok thanks",
        "고마워 수고했어",
        "안녕하세요",
        "Thank you",
    ] {
        assert!(is_small_talk(t), "{t}");
    }
    for t in ["", "요약해줘", "ok summarize it", "너는 누구야?"] {
        assert!(!is_small_talk(t), "{t}");
    }
    assert_eq!(
        list_items("1. a\n 2) b\n- c\n* d\n• e\n-f\n3.\n2026. x"),
        ["a", "b", "c", "d", "e"]
    );
    assert_eq!(list_items("1.조사\n2.요약"), ["조사", "요약"]);
    assert!(list_items("1.5 GB is too much\n2.0 is out\n12.30 회의").is_empty());
    let pasted = "```ls```\nExplain this:\n```diff\n- old\n- new\n```\n- short";
    assert_eq!(list_items(pasted), ["short"]);
    assert!(!has_content_words("hello", 2) && !has_content_words("research this", 2));
    assert!(has_content_words("견적서 봐줘", 2) && !has_content_words("리뷰, 리뷰", 2));
}

#[test]
fn a_korean_request_full_of_foreign_names_is_korean() {
    for text in [
        // It ends like a request or a question.
        "Notion, Obsidian, Apple Notes 비교해 줘",
        "Notion, Obsidian, Apple Notes, Google Keep 비교해줘!! 🙏",
        "MacBook Air, ThinkPad X1 Carbon, Dell XPS 중에 뭐가 좋아? ㅎㅎ",
        "GitHub Copilot, Cursor, Claude Code, Codex 어느 게 나을까",
        "Slack, Microsoft Teams, Google Chat 가격 알려 주세요 ㅠㅠ",
        "Kubernetes, Docker Swarm, HashiCorp Nomad 차이가 뭐예요~",
        "Stable Diffusion, Midjourney, Ideogram 비교 부탁드립니다.",
        "Visual Studio Code, IntelliJ IDEA, Xcode 비교",
        "Google Translate, DeepL, Microsoft Translator 비교해 줘",
        "Q3 roadmap for Project Phoenix.docx 요약좀",
        // A name or an error message may be made of English words.
        "How to Win Friends and Influence People 요약해 줘",
        "The Lord of the Rings: The Return of the King 줄거리 알려 줘",
        "TypeError: undefined is not a function (evaluating 'x.map') 고쳐 줘",
        "next.js app router with trpc and prisma 예제 만들어 줘",
        // A particle hangs on a foreign word.
        "Python으로 fibonacci generator benchmark script",
        "TypeScript, JavaScript, WebAssembly와 Rust performance benchmark",
        "GitHub에서는 pull request, GitLab에서는 merge request",
        // An address says nothing about the language.
        "이 글 요약해 줘 https://example.com/blog/how-to-write-a-good-changelog",
        "https://example.com/blog/how-to-write-a-good-changelog 번역",
        // The request comes first, and then a foreign text.
        "이 글을 번역해 줘:\n\nThe quick brown fox jumps over the lazy dog near the bank.",
        "왜 이런지 알려 주세요\nerror[E0382]: borrow of moved value: `config` in main.rs",
        "비교해 줘: Notion, Obsidian, Apple Notes, Google Keep",
        "좀 비교해 줘 (Notion, Obsidian, Apple Notes, Google Keep)",
        "이 에러 고쳐 줘 TypeError: undefined is not a function (evaluating 'x.map')",
        "이 PR 리뷰해 줘. Focus on security, performance, error handling and tests",
        "이거 요약해 줘 - The Lord of the Rings: The Return of the King",
        "안녕하세요!\nNotion, Obsidian, Apple Notes, Google Keep 비교 부탁드려요\n- price\n- platform",
        // What stands in quotation marks is not the request, unless there is nothing else.
        "이 문장 번역해 줘 \"I would like to say thank you to all of my friends\"",
        "\u{201C}To be or not to be\u{201D} 무슨 뜻이야?",
        "\"봄날이다\", 'Dynamite', \"What are you waiting for\" 줄거리 말고 뜻만 알려 줘",
        "\"Notion, Obsidian, Apple Notes 비교해 줘\"",
        "13\" MacBook Air, 15\" MacBook Air, ThinkPad X1 Carbon 비교해 줘",
        // Without a verb, in the way of a chat, and with a polite word at the end.
        "Notion, Obsidian, Apple Notes, Google Keep 장단점",
        "MacBook Air M4, ThinkPad X1 Carbon 가격",
        "Notion, Obsidian, Apple Notes 비교 바람",
        "Notion, Obsidian, Apple Notes 비교해라",
        "Notion, Obsidian, Apple Notes 비교해 줘 please",
        "Notion, Obsidian, Apple Notes 비교해 줘. 감사합니다!",
        "Make, Zapier, IFTTT, Power Automate 비교해 줘",
        // As before: many Korean letters.
        "이 PR 리뷰해줘",
        "회의 녹취록 요약",
    ] {
        assert_eq!(request_lang(text), RequestLang::Ko, "{text}");
    }
    for text in [
        "Translate 안녕 into French please",
        "What does 안녕 mean?",
        "How do I say 사랑해",
        "How do I say 도와주세요 in a polite way",
        "How would you write 고마워",
        "Translate into Korean: 안녕하세요",
        "Please translate this sentence into English: 도와주세요",
        "Can you explain the meaning of 사랑해?",
        "What is the difference between 은 and 는?",
        "What is the polite form of 도와줘",
        "Rename the button in the settings dialog to 저장해요",
        "Reply to the customer with \"지금 확인해 주세요\"",
        "Fix the label \"Submit을 누르세요\" in the settings form and add tests for the English version",
        "Compare the texts 'Python으로 작성' and \"written in Python\" and rewrite both for our readers",
        "The log line says \"Server가 종료됨\" and then the program stops. Why does this happen?",
        "Replace Python으로 작성 with Written in Python in the README file",
        "English translation: 도와주세요",
        "Korean word of the day: 추천",
        "Button text should be 확인해 주세요",
        "change title: 여행 추천",
        "Tell Mina 사랑해",
        "Define 정리",
        "Pronunciation guide 안녕하세요",
        "There is a typo in the menu item 추천",
        "I heard someone shout 도와주세요! What should I have done in this moment?",
        "도와주세요 is what she said to me yesterday. What does that mean in English?",
        "Korean word list: hello, thanks, please, 안녕, 감사, 주세요",
        "Find a good restaurant near 강남역",
        "Recommend three songs like 강남스타일",
        "Write a short poem with the title 사랑해",
        "My teacher wrote 나는 학교에 가요 on the board, is that right?",
        "안녕! Can you help me with my English homework today?",
        "東京 旅行",
        "Notion と Obsidian を比較して",
        "Compare Notion, Obsidian and Apple Notes",
        "https://example.com/요약해-줘",
        "123",
        "ㅋㅋ that was a really good answer",
        "",
    ] {
        assert_eq!(request_lang(text), RequestLang::Other, "{text}");
    }
    // The bot that a Korean request names last gets the job, also behind foreign names.
    let cards = cards(&starter_team());
    let got = best(
        &cards,
        "Zoom, Google Meet, Microsoft Teams 회의 녹취록 요약해 줘",
    );
    assert_eq!(got.slug, "memo");
}

#[test]
fn a_bot_without_skills_borrows_the_role_it_describes() {
    let role = |title: &str, name: &str, about: &str| {
        let mut w = worker("x");
        w.title = title.into();
        Card::of_worker(&w, name, about).1
    };
    assert_eq!(
        role(
            "",
            "Dev",
            "Backend developer who fixes bugs in our Rust services"
        ),
        Some("dalkak")
    );
    assert_eq!(role("", "비서", "프로젝트 일정 관리"), Some("jaekkak"));
    assert_eq!(role("QA reviewer", "", ""), Some("kkom"));
    assert_eq!(role("", "Bob", "A friendly bot"), None);
    assert_eq!(
        role("", "Bob", "Handles mail and the calendar"),
        None,
        "two roles"
    );
    assert_eq!(Card::of_worker(&starter_team().workers[0], "", "").1, None);

    // Nothing to borrow: the description itself counts.
    let mut cook = worker("cook");
    cook.title = "Kitchen".into();
    let (card, role) = Card::of_worker(&cook, "Cook", "Collects dinner recipes");
    assert_eq!(role, None);
    let got = best(
        &[card, Card::of_worker(&worker("b"), "Bob", "Knows trains").0],
        "a recipe for tonight",
    );
    assert_eq!((got.slug.as_str(), got.strong), ("cook", true));
    assert!(got.fit >= GATE && got.skill_hits.is_empty() && got.text_hits == ["recipe"]);
}

// ---- choice ------------------------------------------------------------------------------

#[test]
fn jev_is_bounded() {
    let cfg = team(&["a", "b"]);
    let now = all_ready(&cfg);
    let go = |scores: &[(&str, f64)], jev: Option<JevUnit>, mode| {
        let mut case = Case::new(&cfg, &now, scores);
        (case.jev, case.mode) = (jev, mode);
        case.pick(&text("x"))
    };
    let sure_b = || Some(answer(&[("b", 1.0), ("none", 0.0)], false));
    let job = [("a", 0.667), ("b", 0.0)];
    // The words found the job itself: a fully sure uncalibrated answer cannot move it.
    for mode in [Advisory, Enforce] {
        assert_eq!(
            brief(&go(&job, sure_b(), mode)),
            ("a", "skills", "outvoted")
        );
    }
    // The same answer from a calibrated model is a verdict, but only in strict mode.
    let calibrated = || Some(answer(&[("b", 0.9), ("none", 0.1)], true));
    assert_eq!(
        brief(&go(&job, calibrated(), Enforce)),
        ("b", "jev", "changed_pick")
    );
    assert_eq!(
        brief(&go(&job, calibrated(), Advisory)),
        ("a", "skills", "outvoted")
    );
    // Too close to call is no verdict.
    let close = Some(answer(&[("b", 0.5), ("a", 0.45), ("none", 0.05)], true));
    assert_eq!(name(&go(&job, close, Enforce)), "a");
    // Nobody matched by words: a clear answer finds the bot, a doubtful one the host.
    let nothing = [("a", 0.0), ("b", 0.0)];
    let clear = Some(answer(&[("b", 0.8), ("none", 0.1), ("a", 0.1)], false));
    assert_eq!(
        brief(&go(&nothing, clear, Advisory)),
        ("b", "jev", "changed_pick")
    );
    let doubt = Some(answer(&[("b", 0.5), ("none", 0.3), ("a", 0.2)], false));
    assert_eq!(
        brief(&go(&nothing, doubt, Advisory)),
        ("host", "fallback_host", "outvoted")
    );
    // "Nobody" can send a weak match to the host, and agrees with an empty result.
    let none = || Some(answer(&[("none", 0.9), ("a", 0.05), ("b", 0.05)], false));
    let weak = go(&[("a", 0.35), ("b", 0.0)], none(), Advisory);
    assert_eq!(brief(&weak), ("host", "fallback_host", "changed_pick"));
    assert_eq!(weak.reason.baseline.as_deref(), Some("a"));
    assert!(weak.reason.detail.contains("JEV 90%") && weak.reason.detail.contains("@jeo"));
    assert_eq!(note(&go(&nothing, none(), Advisory)), "agreed");
}

#[test]
fn without_a_usable_answer_the_words_decide_alone() {
    let cfg = team(&["a", "b"]);
    let now = all_ready(&cfg);
    let sure_b = || answer(&[("b", 1.0), ("none", 0.0)], true);
    for fa in 0..=10 {
        for fb in 0..=10 {
            let scores = [("a", f64::from(fa) / 10.0), ("b", f64::from(fb) / 10.0)];
            let alone = Case::new(&cfg, &now, &scores).pick(&text("x"));
            for (jev, mode, expected) in [
                (sure_b(), Off, "unsure"),
                (sure_b(), Shadow, "watched"),
                (JevUnit::unavailable(300), Advisory, "unavailable"),
                (JevUnit::unavailable(300), Enforce, "unavailable"),
                (
                    answer(&[("b", 0.4), ("a", 0.3), ("none", 0.3)], true),
                    Enforce,
                    "unsure",
                ),
                (answer(&[("ghost", 1.0)], true), Enforce, "not_available"),
                (answer(&[("ghost", 1.0)], false), Advisory, "not_available"),
            ] {
                let mut got = Case::new(&cfg, &now, &scores)
                    .jev(jev, mode)
                    .pick(&text("x"));
                assert_eq!(note(&got), expected);
                got.reason.jev = None;
                assert_eq!(got, alone, "{mode:?} {scores:?}");
            }
        }
    }
}

/// The three statements of the design about an answer that is not calibrated.
#[test]
fn the_weight_of_an_uncalibrated_answer() {
    let cfg = team(&["a", "b"]);
    let ready = all_ready(&cfg);
    let mut busy = ready.clone();
    busy.insert("a".into(), state(WorkerState::Busy, 1, None, None));
    // JEV gives `p` to b and the rest to "none", or to the other bot.
    let pick = |now: &Now, fa: f64, fb: f64, p: f64, rest: &str| {
        let jev = answer(&[("b", p), (rest, 1.0 - p)], false);
        let got = Case::new(&cfg, now, &[("a", fa), ("b", fb)])
            .jev(jev, Advisory)
            .pick(&text("x"));
        name(&got).to_string()
    };
    let grid = || (0..=100).map(|i| f64::from(i) / 100.0);
    for p in grid() {
        for rest in ["none", "a"] {
            for f in grid() {
                let got = pick(&ready, f, 1.0 - f, p, rest);
                assert!(["a", "b", "host"].contains(&got.as_str()));
            }
            // 1. Whoever's skill is the job itself never loses to a bot no word speaks for.
            for now in [&ready, &busy] {
                assert_eq!(pick(now, 0.667, 0.0, p, rest), "a", "{p} {rest}");
            }
        }
    }
    // 2. A bot with a match of its own can win, from these word scores on.
    let from = |now: &Now, p: f64| grid().find(|fb| pick(now, 0.667, *fb, p, "none") == "b");
    assert_eq!(from(&ready, 1.0), Some(0.27));
    assert_eq!(from(&ready, 0.8), Some(0.37));
    assert_eq!(from(&ready, 0.6), Some(0.47));
    assert_eq!(from(&busy, 1.0), Some(0.07));
    // 3. If no bot has a match, JEV needs 60 to 75%.
    let needs = |rest: &str| grid().find(|p| pick(&ready, 0.0, 0.0, *p, rest) == "b");
    assert_eq!(needs("a"), Some(0.6));
    assert_eq!(needs("none"), Some(0.75));
}

#[test]
fn the_second_best_of_jev_counts_once_the_best_was_tried() {
    let cfg = team(&["a", "b", "c"]);
    let now = all_ready(&cfg);
    let split = answer(&[("a", 0.5), ("b", 0.47), ("none", 0.03)], true);
    let case = |jev: &JevUnit, tried: &[&str]| {
        Case::new(&cfg, &now, &[])
            .jev(jev.clone(), Enforce)
            .tried(tried)
            .pick(&text("x"))
    };
    let got = case(&split, &["a"]);
    assert_eq!(brief(&got), ("b", "jev", "changed_pick"));
    let evidence = got.reason.jev.as_ref().unwrap();
    assert_eq!((evidence.pick.as_deref(), evidence.p), (Some("b"), 0.47));
    assert_eq!(evidence.who, split.who, "the whole answer is kept");
    assert_eq!(JevUnit::from_evidence(evidence), split);
    // An answer that was all about the first bot says nothing about the others.
    let one = answer(&[("a", 0.9), ("b", 0.05), ("none", 0.05)], true);
    assert_eq!(
        brief(&case(&one, &["a"])),
        ("host", "fallback_host", "not_available")
    );
}

fn rules_team() -> TeamConfigFile {
    let mut cfg = team(&["dalkak", "kkom", "kkom2", "tok"]);
    cfg.workers[0].allow_coding = true;
    cfg.pools = vec![WorkerPool {
        name: "reviewers".into(),
        workers: vec!["kkom".into(), "kkom2".into()],
        lb: TeamRouting::LeastBusy,
        ..WorkerPool::default()
    }];
    let rule = |name: &str, when: RouteMatch, to: &[&str]| RouteRule {
        name: name.into(),
        when,
        send_to: to.iter().map(|s| s.to_string()).collect(),
        ..RouteRule::default()
    };
    cfg.rules = vec![
        rule(
            "Contracts",
            RouteMatch {
                keywords: vec!["계약서".into(), "Contract".into()],
                ..RouteMatch::default()
            },
            &["reviewers", "@tok"],
        ),
        rule(
            "English mail",
            RouteMatch {
                skills: vec!["email".into()],
                lang: Some(RequestLang::Other),
                ..RouteMatch::default()
            },
            &["@tok"],
        ),
    ];
    cfg
}

#[test]
fn the_owners_rules_come_first() {
    let cfg = rules_team();
    let mut now = all_ready(&cfg);
    let code = [("dalkak", 0.7)];
    // Beats both words and JEV.
    let sure = answer(&[("dalkak", 1.0)], true);
    let got = Case::new(&cfg, &now, &code)
        .jev(sure, Enforce)
        .pick(&text("계약서 코드 봐줘"));
    assert_eq!(brief(&got), ("kkom", "rule", ""));
    assert_eq!(got.reason.rule.as_deref(), Some("Contracts"));
    assert_eq!(got.reason.pool.as_deref(), Some("reviewers"));
    assert_eq!(
        got.reason.candidates[0].slug, "kkom",
        "the pick leads the list"
    );

    let go = |now: &Now, t: &str| Case::new(&cfg, now, &code).pick(&text(t));
    assert_eq!(
        name(&go(&now, "subcontractor code")),
        "dalkak",
        "whole words only"
    );
    assert_eq!(name(&go(&now, "send an email about code")), "tok");
    assert_eq!(
        name(&go(&now, "코드 얘기를 email로 써줘")),
        "dalkak",
        "a Korean request"
    );
    now.get_mut("kkom").unwrap().health.active = 1;
    assert_eq!(name(&go(&now, "contract please")), "kkom2");
    for slug in ["kkom", "kkom2"] {
        now.insert(slug.into(), state(WorkerState::Resting, 0, Some(9), None));
    }
    let got = go(&now, "contract please");
    assert_eq!(
        (name(&got), &got.reason.pool),
        ("tok", &None),
        "the next target"
    );
    now.insert("tok".into(), state(WorkerState::Blocked, 0, None, None));
    assert_eq!(name(&go(&now, "contract please")), "host");

    let mut off = cfg.clone();
    off.rules[0].enabled = false;
    let got = Case::new(&off, &now, &code).pick(&text("contract please"));
    assert_eq!((name(&got), &got.reason.rule), ("dalkak", &None));
}

#[test]
fn a_rule_group_that_shares_by_score_still_gets_its_work() {
    let mut cfg = rules_team();
    cfg.pools[0].lb = TeamRouting::Auto;
    let now = all_ready(&cfg);
    let go = |scores: &[(&str, f64)], jev: Option<JevUnit>| {
        let mut case = Case::new(&cfg, &now, scores);
        (case.jev, case.mode) = (jev, Advisory);
        let got = case.pick(&text("contract please"));
        (name(&got).to_string(), got.reason.source.clone())
    };
    let is = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        go(&[("kkom2", 0.5), ("tok", 0.9)], None),
        is("kkom2", "skills")
    );
    assert_eq!(
        go(&[], None),
        is("kkom", "rule"),
        "the owner chose this group"
    );
    // JEV may pick inside the group; it can neither leave it nor send the work to the host.
    let jev = |who: &[(&str, f64)]| Some(answer(who, false));
    assert_eq!(
        go(&[], jev(&[("kkom2", 0.9), ("none", 0.1)])),
        is("kkom2", "jev")
    );
    assert_eq!(
        go(&[], jev(&[("tok", 0.9), ("none", 0.1)])),
        is("kkom", "rule")
    );
    assert_eq!(go(&[], jev(&[("none", 1.0)])), is("kkom", "rule"));
}

#[test]
fn a_bot_called_none_gets_nothing_from_nobody_fits() {
    let cfg = team(&["a", "none"]);
    let now = all_ready(&cfg);
    for calibrated in [true, false] {
        for mode in [Advisory, Enforce] {
            let nobody = answer(&[("none", 1.0)], calibrated);
            let got = Case::new(&cfg, &now, &[])
                .jev(nobody, mode)
                .pick(&text("x"));
            assert_eq!(brief(&got), ("host", "fallback_host", "agreed"));
        }
    }
}

/// Random teams, rules, states and answers: JEV moves work only inside the group the owner's
/// rules lead to, and no answer is the same as no JEV.
#[test]
fn whatever_jev_says_the_pick_stays_inside_the_rules() {
    let slugs = ["a", "b", "c", "d", "e"];
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut dice = move |sides: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % sides as u64) as usize
    };
    for round in 0..20_000 {
        let mut cfg = team(&slugs[..dice(slugs.len() + 1)]);
        cfg.fallback_to_host = dice(5) > 0;
        cfg.routing = [TeamRouting::Auto, TeamRouting::HostPick][dice(2)];
        let mut now = Now::new();
        let mut group = Vec::new();
        for w in &mut cfg.workers {
            (w.priority, w.allow_coding) = (dice(11) as u8, dice(3) == 0);
            let all = [
                WorkerState::Ready,
                WorkerState::Ready,
                WorkerState::Busy,
                WorkerState::Resting,
                WorkerState::Cooling,
                WorkerState::Blocked,
            ];
            let mut one = state(all[dice(6)], dice(3) as u32, Some(dice(9) as i64), None);
            one.may_code = w.allow_coding;
            now.insert(w.slug.clone(), one);
            if dice(2) == 0 {
                group.push(w.slug.clone());
            }
        }
        let has_rule = !group.is_empty();
        if has_rule {
            cfg.pools = vec![WorkerPool {
                name: "g".into(),
                workers: group.clone(),
                ..WorkerPool::default()
            }];
            cfg.rules = vec![RouteRule {
                name: "R".into(),
                send_to: vec!["g".into()],
                ..RouteRule::default()
            }];
        } else {
            group = cfg.workers.iter().map(|w| w.slug.clone()).collect();
        }
        let scores = slugs.map(|s| (s, [0.0, 0.0, 0.35, 0.5, 0.667, 0.8][dice(6)]));
        let mut who = [("a", 0), ("b", 0), ("c", 0), ("ghost", 0), ("none", 0)];
        who.iter_mut().for_each(|w| w.1 = dice(5) * dice(5));
        let sum = who.iter().map(|w| w.1).sum::<usize>().max(1) as f64;
        let jev = answer(&who.map(|(s, n)| (s, n as f64 / sum)), dice(2) == 0);
        let unit = Unit {
            wants_coding: [None, Some(false), Some(true)][dice(3)],
            suggested: [None, Some("b".into()), Some("ghost".into())][dice(3)].clone(),
            ..text("x")
        };
        let mode = [Advisory, Enforce][dice(2)];
        let tried = &["a", "jeo"][..dice(3)];
        let case = || {
            let mut case = Case::new(&cfg, &now, &scores).tried(tried);
            case.mode = mode;
            case
        };
        let alone = case().pick(&unit);
        let mut missed = case().jev(JevUnit::unavailable(300), mode).pick(&unit);
        missed.reason.jev = None;
        assert_eq!(missed, alone, "round {round}");
        let with = case().jev(jev.clone(), mode).pick(&unit);
        assert_eq!(with, case().jev(jev, mode).pick(&unit), "round {round}");
        for got in [&alone, &with] {
            match &got.target {
                RouteTarget::Worker(slug) => {
                    let worker = &now[slug];
                    assert!(group.contains(slug) && !tried.contains(&slug.as_str()));
                    assert_ne!(worker.health.state, WorkerState::Blocked);
                    assert!(!got.coding || worker.may_code, "round {round}: {got:?}");
                    assert_eq!(&got.reason.candidates[0].slug, slug);
                }
                RouteTarget::Host => assert!(!got.coding && !tried.contains(&"jeo")),
                RouteTarget::Nobody => assert_eq!(alone.target, RouteTarget::Nobody),
            }
        }
        if has_rule && alone.target != with.target {
            assert_ne!(with.target, RouteTarget::Host, "round {round}");
        }
    }
}

#[test]
fn a_mention_ends_a_rest_but_not_a_block() {
    let cfg = rules_team();
    let mut now = all_ready(&cfg);
    now.insert("kkom".into(), state(WorkerState::Resting, 0, Some(9), None));
    let mut paused = state(WorkerState::Blocked, 0, None, None);
    paused.blocked = "bot is paused".into();
    now.insert("tok".into(), paused);
    let named = |slug: &str, coding: Option<bool>| Unit {
        mention: Some(slug.into()),
        wants_coding: coding,
        ..text("contract")
    };
    let go = |unit: &Unit| Case::new(&cfg, &now, &[]).pick(unit);
    let got = go(&named("kkom", None));
    assert_eq!(
        (name(&got), got.reason.source.as_str()),
        ("kkom", "mention")
    );

    let got = go(&named("tok", None));
    assert_eq!(
        (name(&got), &got.reason.flags[..]),
        ("host", &["rerouted".to_string()][..])
    );
    assert!(
        got.reason.detail.contains("bot is paused"),
        "{}",
        got.reason.detail
    );

    // File changes never go to the host, nor to a bot that may not make them.
    let got = go(&named("tok", Some(true)));
    assert_eq!((name(&got), got.coding), ("nobody", true));
    let got = go(&named("kkom", Some(true)));
    assert_eq!((name(&got), got.coding), ("kkom", false));
    assert_eq!(got.reason.flags, ["coding_as_text"]);
    let got = go(&named("dalkak", Some(true)));
    assert_eq!(
        (name(&got), got.coding, got.reason.flags.len()),
        ("dalkak", true, 0)
    );

    let mut strict = cfg.clone();
    strict.fallback_to_host = false;
    let got = Case::new(&strict, &now, &[]).pick(&named("tok", None));
    assert_eq!(
        (name(&got), &got.reason.flags[..]),
        (
            "nobody",
            &["rerouted".to_string(), "nobody".to_string()][..]
        )
    );
    assert_eq!(got.reason.detail, "@tok: bot is paused");
}

#[test]
fn file_changes_go_to_a_coder_or_to_nobody() {
    let cfg = rules_team();
    let code = Unit {
        wants_coding: Some(true),
        ..text("x")
    };
    let scores = [("kkom", 0.9), ("dalkak", 0.4)];
    let mut now = all_ready(&cfg);
    let got = Case::new(&cfg, &now, &scores).pick(&code);
    assert_eq!(
        (name(&got), got.coding, got.reason.flags.len()),
        ("dalkak", true, 0)
    );
    let kkom = got
        .reason
        .candidates
        .iter()
        .find(|c| c.slug == "kkom")
        .unwrap();
    assert_eq!(
        (kkom.eligible, kkom.reason.as_str()),
        (false, "may not change files")
    );

    // The only coder rests, is paused or was tried: not the host, not another bot.
    let may_code = |s: WorkerState| WorkerNow {
        may_code: true,
        ..state(s, 0, Some(9), None)
    };
    for fallback in [true, false] {
        let mut cfg = cfg.clone();
        cfg.fallback_to_host = fallback;
        for s in [
            WorkerState::Resting,
            WorkerState::Cooling,
            WorkerState::Blocked,
        ] {
            now.insert("dalkak".into(), may_code(s));
            let got = Case::new(&cfg, &now, &scores).pick(&code);
            assert_eq!((name(&got), got.coding), ("nobody", true), "{s}");
        }
        now.insert("dalkak".into(), may_code(WorkerState::Ready));
        let got = Case::new(&cfg, &now, &scores)
            .tried(&["dalkak"])
            .pick(&code);
        assert_eq!(name(&got), "nobody");
    }

    // Nobody on the roster may change files: answer in text.
    let plain = team(&["a"]);
    let got = Case::new(&plain, &all_ready(&plain), &[("a", 0.9)]).pick(&code);
    assert_eq!((name(&got), got.coding), ("a", false));
    assert_eq!(got.reason.flags, ["coding_as_text"]);
}

#[test]
fn load_decides_only_between_near_equals() {
    let mut cfg = team(&["a", "b", "d"]);
    let mut now = all_ready(&cfg);
    let scores = [("a", 0.70), ("b", 0.65), ("d", 0.31)];
    let go = |cfg: &TeamConfigFile, now: &Now| {
        name(&Case::new(cfg, now, &scores).pick(&text(""))).to_string()
    };
    assert_eq!(go(&cfg, &now), "a");
    now.insert("a".into(), state(WorkerState::Busy, 1, None, None));
    assert_eq!(go(&cfg, &now), "b", "nearly as good, and free");
    now.insert("b".into(), state(WorkerState::Busy, 1, None, None));
    assert_eq!(
        go(&cfg, &now),
        "a",
        "never a poor match just because it is free"
    );
    let now = all_ready(&cfg);
    cfg.workers[1].priority = 9;
    assert_eq!(go(&cfg, &now), "b", "the owner prefers b");
}

#[test]
fn sharing_methods() {
    let mut cfg = team(&["a", "b", "d"]);
    let scores = [("a", 0.7)];
    let used: Now = [("a", 30, 0), ("b", 10, 2), ("d", 20, 1)]
        .iter()
        .map(|(slug, at, active)| {
            (
                slug.to_string(),
                state(WorkerState::Ready, *active, None, Some(*at)),
            )
        })
        .collect();
    let hint = |slug: &str| Unit {
        suggested: Some(slug.into()),
        ..text("")
    };
    let go = |cfg: &TeamConfigFile, unit: &Unit| {
        let got = Case::new(cfg, &used, &scores).pick(unit);
        (name(&got).to_string(), got.reason.source.clone())
    };
    let is = |a: &str, b: &str| (a.to_string(), b.to_string());
    cfg.routing = TeamRouting::RoundRobin;
    assert_eq!(go(&cfg, &hint("a")), is("b", "round_robin"));
    cfg.routing = TeamRouting::LeastBusy;
    assert_eq!(go(&cfg, &hint("b")), is("a", "least_busy"));
    cfg.routing = TeamRouting::HostPick;
    assert_eq!(go(&cfg, &hint("d")), is("d", "host_pick"));
    assert_eq!(
        go(&cfg, &text("")),
        is("a", "skills"),
        "no suggestion: as auto"
    );
}

#[test]
fn a_suggestion_is_worth_a_plain_match() {
    let cfg = team(&["a", "b"]);
    let now = all_ready(&cfg);
    let go = |scores: &[(&str, f64)], slug: &str| {
        let unit = Unit {
            suggested: Some(slug.into()),
            ..text("")
        };
        Case::new(&cfg, &now, scores).pick(&unit)
    };
    assert_eq!(brief(&go(&[], "b")), ("b", "plan", ""));
    assert_eq!(
        name(&go(&[("a", 0.5)], "b")),
        "b",
        "wins against a plain word"
    );
    assert_eq!(
        name(&go(&[("a", 0.75)], "b")),
        "a",
        "loses against the job itself"
    );
    // A model cannot bring in a bot from outside the team.
    let got = go(&[("a", 0.5)], "ghost");
    assert_eq!(name(&got), "a");
    assert_eq!(got.reason.flags, ["unknown_suggestion"]);
}

#[test]
fn a_suggestion_decides_a_near_tie_before_the_idle_time() {
    let mut cfg = team(&["a", "b"]);
    let unit = Unit {
        suggested: Some("b".into()),
        ..text("")
    };
    // `b` matches a word less, and one of them has worked last.
    let scores = [("a", 0.67), ("b", 0.5)];
    let used = |a: i64, b: i64| -> Now {
        [("a", a), ("b", b)]
            .map(|(slug, at)| (slug.into(), state(WorkerState::Ready, 0, None, Some(at))))
            .into()
    };
    for now in [all_ready(&cfg), used(9, 1), used(1, 9)] {
        let got = Case::new(&cfg, &now, &scores).pick(&unit);
        assert_eq!(name(&got), "b");
    }
    // Work and the owner's priority still count more.
    let mut busy = all_ready(&cfg);
    busy.insert("b".into(), state(WorkerState::Ready, 1, None, None));
    assert_eq!(name(&Case::new(&cfg, &busy, &scores).pick(&unit)), "a");
    cfg.workers[0].priority = 9;
    let now = all_ready(&cfg);
    assert_eq!(name(&Case::new(&cfg, &now, &scores).pick(&unit)), "a");
}

#[test]
fn an_item_stays_with_the_bot_the_owner_was_shown() {
    let mut cfg = team(&["a", "b", "d"]);
    cfg.workers[2].allow_coding = true;
    let free = all_ready(&cfg);
    let reason = RouteReason {
        source: "skills".into(),
        detail: "@b matches 'x'".into(),
        ..RouteReason::default()
    };
    let stays = |cfg: &TeamConfigFile, now: &Now, unit: &Unit, shown: &str, why: &RouteReason| {
        let case = Case::new(cfg, now, &[("a", 0.9)]);
        let ctx = RouteCtx {
            cfg,
            now,
            host_ready: true,
            scores: &case.scores,
            jev: None,
            mode: Off,
            tried: &[],
        };
        let got = keep_shown(&ctx, unit, shown, why)?;
        assert_eq!(got.reason, *why, "the card says why");
        Some((name(&got).to_string(), got.coding))
    };
    let is = |slug: &str, coding: bool| Some((slug.to_string(), coding));
    let job = text("x");
    assert_eq!(stays(&cfg, &free, &job, "b", &reason), is("b", false));
    assert_eq!(stays(&cfg, &free, &job, "jeo", &reason), is("host", false));
    // Busy, resting or switched off: somebody else may take it.
    for not_free in [
        WorkerState::Busy,
        WorkerState::Resting,
        WorkerState::Cooling,
        WorkerState::Blocked,
    ] {
        let mut now = free.clone();
        now.insert("b".into(), state(not_free, 1, None, None));
        assert_eq!(stays(&cfg, &now, &job, "b", &reason), None, "{not_free:?}");
    }
    assert_eq!(stays(&cfg, &free, &job, "ghost", &reason), None);

    // File changes stay with a bot that may make them, as long as that holds.
    let code = Unit {
        wants_coding: Some(true),
        ..text("x")
    };
    assert_eq!(stays(&cfg, &free, &code, "d", &reason), is("d", true));
    assert_eq!(stays(&cfg, &free, &code, "b", &reason), None);
    assert_eq!(stays(&cfg, &free, &code, "jeo", &reason), None);
    let mut now = free.clone();
    now.insert("d".into(), state(WorkerState::Ready, 0, None, None));
    assert_eq!(stays(&cfg, &now, &code, "d", &reason), None, "text only");
    let mut in_text = reason.clone();
    in_text.flags = vec![FLAG_CODING_AS_TEXT.into()];
    assert_eq!(stays(&cfg, &now, &code, "b", &in_text), is("b", false));
    assert_eq!(stays(&cfg, &free, &code, "b", &in_text), None);

    // Whoever shares by load or in turns decides at the start.
    for (routing, kept) in [
        (TeamRouting::Auto, true),
        (TeamRouting::HostPick, true),
        (TeamRouting::LeastBusy, false),
        (TeamRouting::RoundRobin, false),
    ] {
        cfg.routing = routing;
        let got = stays(&cfg, &free, &job, "b", &reason);
        assert_eq!(got.is_some(), kept, "{routing:?}");
    }
    cfg.routing = TeamRouting::Auto;
    // The host was shown because nobody could take it, and may not step in any more.
    cfg.fallback_to_host = false;
    assert_eq!(stays(&cfg, &free, &job, "jeo", &reason), None);
    // Under a rule only the bots of the rule may do the part.
    let mut ruled = rules_team();
    let now = all_ready(&ruled);
    let contract = text("contract");
    let got = stays(&ruled, &now, &contract, "dalkak", &reason);
    assert_eq!(got, None);
    let got = stays(&ruled, &now, &contract, "tok", &reason);
    assert_eq!(got, is("tok", false));
    // A group still shares its work when the rule names the team or one of its bots after it.
    for then in ["team", "@kkom"] {
        ruled.rules[0].send_to = vec!["reviewers".into(), then.into()];
        let got = stays(&ruled, &now, &contract, "kkom", &reason);
        assert_eq!(got, None, "then {then}");
    }
}

#[test]
fn a_tried_bot_is_not_picked_again_and_neither_is_the_host() {
    let cfg = team(&["a", "b"]);
    let now = all_ready(&cfg);
    let scores = [("a", 0.7), ("b", 0.4)];
    let go = |tried: &[&str]| Case::new(&cfg, &now, &scores).tried(tried).pick(&text("x"));
    let got = go(&["a"]);
    assert_eq!(
        (name(&got), &got.reason.flags[..]),
        ("b", &["rerouted".to_string()][..])
    );
    assert_eq!(name(&go(&["a", "b"])), "host");
    for host in ["host", "jeo"] {
        assert_eq!(name(&go(&["a", "b", host])), "nobody");
    }
    let got = Case::new(&cfg, &now, &[]).without_host().pick(&text("x"));
    assert_eq!(name(&got), "nobody", "the host is paused");
}

#[test]
fn when_everybody_rests() {
    let mut cfg = team(&["a", "b", "d"]);
    let rest: Now = [("a", 30), ("b", 10), ("d", 20)]
        .iter()
        .map(|(s, t)| {
            (
                s.to_string(),
                state(WorkerState::Resting, 0, Some(*t), None),
            )
        })
        .collect();
    let scores = [("a", 0.7)];
    assert_eq!(
        name(&Case::new(&cfg, &rest, &scores).pick(&text(""))),
        "host"
    );
    let got = Case::new(&cfg, &rest, &scores)
        .without_host()
        .pick(&text(""));
    assert_eq!(brief(&got), ("b", "least_bad", ""));
    cfg.fallback_to_host = false;
    let got = Case::new(&cfg, &rest, &scores).pick(&text(""));
    assert_eq!(
        (name(&got), &got.reason.flags[..]),
        ("b", &["panic".to_string()][..])
    );
    // Others are up but do not fit: only the bot that does is woken.
    let mut some = rest.clone();
    some.insert("b".into(), state(WorkerState::Ready, 0, None, None));
    assert_eq!(name(&Case::new(&cfg, &some, &scores).pick(&text(""))), "a");
    assert_eq!(name(&Case::new(&cfg, &some, &[]).pick(&text(""))), "nobody");
}

#[test]
fn the_reason_names_every_candidate_and_no_request_text() {
    let cfg = starter_team();
    let mut now = all_ready(&cfg);
    let mut paused = state(WorkerState::Blocked, 0, None, None);
    paused.blocked = "bot is paused".into();
    now.insert("memo".into(), paused);
    now.insert("kkom".into(), state(WorkerState::Busy, 2, None, None));
    let request = "SECRETNAME 요약하고 검토해줘";
    let cards = cards(&cfg);
    let mut case = Case::new(&cfg, &now, &[]);
    case.scores = score(&cards, request, &[]);
    let got = case.pick(&text(request));
    assert_eq!(name(&got), "kkom", "busy, but the right one");
    assert_eq!(got.reason.candidates.len(), 7);
    let of = |slug: &str| {
        got.reason
            .candidates
            .iter()
            .find(|c| c.slug == slug)
            .unwrap()
    };
    assert_eq!(
        (of("memo").eligible, of("memo").reason.as_str()),
        (false, "bot is paused")
    );
    assert_eq!(
        (of("kkom").eligible, of("kkom").reason.as_str()),
        (true, "busy")
    );
    assert!(
        got.reason.detail.contains("'검토'"),
        "{}",
        got.reason.detail
    );
    assert!(!format!("{got:?}").contains("SECRETNAME"));
}

// ---- health and retry --------------------------------------------------------------------

fn attempt(outcome: AttemptOutcome, at: i64, cool_until: Option<i64>) -> DelegationAttempt {
    DelegationAttempt {
        run_id: "run-1".into(),
        item_id: 1,
        attempt: 1,
        worker_slug: "a".into(),
        lane: "claude:main".into(),
        task_id: None,
        started_at: at - 5,
        ended_at: Some(at),
        outcome: Some(outcome),
        code: None,
        cool_until,
    }
}

#[test]
fn rest_and_cooling() {
    use AttemptOutcome::{BadResult, Ok, Owner, Unavailable, Uncertain};
    let policy = OutlierPolicy::default();
    let (a, b) = (worker("a"), worker("b"));
    let health = |list: &[DelegationAttempt], now| {
        worker_health(&a, "claude:main", 0, false, policy, list, now)
    };
    let bad = |at| attempt(BadResult, at, None);
    assert_eq!(health(&[bad(100)], 101).state, WorkerState::Ready);
    let two = [
        bad(100),
        attempt(Owner, 95, None),
        attempt(Uncertain, 93, None),
        bad(90),
    ];
    let got = health(&two, 101);
    assert_eq!((got.state, got.until), (WorkerState::Resting, Some(220)));
    assert_eq!((got.failures_in_a_row, got.last_used_at), (2, Some(100)));
    let after = health(&two, 220);
    assert_eq!((after.state, after.until), (WorkerState::Ready, None));
    // Longer each time, at most half an hour, and over after one good answer.
    assert_eq!(health(&[bad(300), bad(100), bad(90)], 301).until, Some(540));
    let many: Vec<_> = (0..20).map(|i| bad(1000 - i)).collect();
    assert_eq!(health(&many, 1001).until, Some(2800));
    let better = [attempt(Ok, 400, None), bad(300), bad(100)];
    assert_eq!(health(&better, 401).state, WorkerState::Ready);
    let never = OutlierPolicy {
        failures: 0,
        rest_secs: 120,
    };
    assert_eq!(
        worker_health(&a, "x", 0, false, never, &many, 1001).state,
        WorkerState::Ready
    );

    // Trouble with a login cools everybody who uses it, and nobody else.
    let down = [attempt(Unavailable, 100, Some(160))];
    let got = health(&down, 101);
    assert_eq!(
        (got.state, got.until, got.failures_in_a_row),
        (WorkerState::Cooling, Some(160), 0)
    );
    let b_on = |lane: &str, active, list: &[DelegationAttempt]| {
        worker_health(&b, lane, active, false, policy, list, 101).state
    };
    assert_eq!(b_on("claude:main", 0, &down), WorkerState::Cooling);
    assert_eq!(b_on("codex:main", 0, &down), WorkerState::Ready);
    assert_eq!(b_on("codex:main", 1, &down), WorkerState::Busy);
    let mut auto = down;
    auto[0].lane = AUTO_LANE.into();
    assert_eq!(b_on(AUTO_LANE, 0, &auto), WorkerState::Ready);

    // An attempt that still runs says when the bot was last used, nothing more.
    let open = DelegationAttempt {
        ended_at: None,
        outcome: None,
        ..bad(500)
    };
    let got = health(&[open, bad(100), bad(90)], 101);
    assert_eq!((got.failures_in_a_row, got.last_used_at), (2, Some(495)));
    let blocked = worker_health(&a, "x", 0, true, policy, &two, 101);
    assert_eq!(blocked.state, WorkerState::Blocked);
}

#[test]
fn retry_limits() {
    use AttemptOutcome::{BadResult, Ok, Owner, Unavailable, Uncertain};
    let again = |attempts, max, run, items| may_retry(BadResult, false, attempts, max, run, items);
    assert!(again(1, 1, 3, 3) && may_retry(Unavailable, false, 1, 1, 3, 3));
    assert!(!again(2, 1, 3, 3));
    assert!(
        !may_retry(BadResult, true, 1, 2, 1, 3),
        "files may have changed"
    );
    for outcome in [Ok, Owner, Uncertain] {
        assert!(!may_retry(outcome, false, 1, 2, 1, 3));
    }
    // The run has a limit of its own: 3 items, 5 attempts.
    assert!(again(1, 2, 4, 3) && !again(1, 2, 5, 3));
    // No retries at all, and two retries even for a run of one item.
    assert!(!again(1, 0, 1, 1) && !again(1, 0, 3, 8));
    assert!(again(1, 2, 1, 1) && again(2, 2, 2, 1) && !again(3, 2, 3, 1));
}

#[test]
fn a_run_never_gets_more_rights_than_the_team_has_today() {
    let mut run = rules_team();
    (run.max_parallel, run.max_retries) = (3, 1);
    let mut today = run.clone();
    assert_eq!(stricter_config(&run, &today), run);
    today.workers.retain(|w| w.slug != "tok");
    today.workers[0].allow_coding = false;
    today.workers[1].enabled = false;
    today.max_parallel = 1;
    today.approval = TeamApproval::EveryItem;
    today.jev_mode = Shadow;
    assert_eq!(stricter_config(&run, &today).effective_jev_mode(), Shadow);
    today.jev_mode = Off;
    let got = stricter_config(&run, &today);
    assert!(!got.worker("dalkak").unwrap().allow_coding);
    assert!(!got.worker("kkom").unwrap().enabled && got.worker("kkom2").unwrap().enabled);
    assert!(!got.worker("tok").unwrap().enabled);
    assert_eq!(
        (got.max_parallel, got.approval),
        (1, TeamApproval::EveryItem)
    );
    assert_eq!(got.effective_jev_mode(), Off);
    // Rights that were added since the run began do not count either.
    let mut generous = run.clone();
    generous.workers[1].allow_coding = true;
    generous.max_retries = 2;
    generous.jev_mode = Enforce;
    assert_eq!(stricter_config(&run, &generous), run);
}

// ---- gate --------------------------------------------------------------------------------

struct Gate {
    cfg: TeamConfigFile,
    now: Now,
    host_ready: bool,
}

impl Gate {
    fn new(cfg: TeamConfigFile) -> Self {
        Self {
            now: all_ready(&cfg),
            cfg,
            host_ready: true,
        }
    }

    fn decide(
        &self,
        text: &str,
        mentions: &[&str],
        jev: Option<(JevUnit, Option<f64>)>,
    ) -> (GatePlan, GateDecision) {
        let ctx = RouteCtx {
            cfg: &self.cfg,
            now: &self.now,
            host_ready: self.host_ready,
            scores: &[],
            jev: None,
            mode: self.cfg.effective_jev_mode(),
            tried: &[],
        };
        let mentions: Vec<String> = mentions.iter().map(|s| s.to_string()).collect();
        let plan = plan_gate(&ctx, &cards(&self.cfg), text, &mentions);
        let (unit, parts) = jev.map_or((None, None), |(unit, parts)| (Some(unit), parts));
        let ctx = RouteCtx {
            jev: unit.as_ref(),
            ..ctx
        };
        let decision = finish_gate(&ctx, &plan, parts);
        (plan, decision)
    }

    /// Shape, source and pick as short text.
    fn say(&self, text: &str, mentions: &[&str], jev: Option<(JevUnit, Option<f64>)>) -> String {
        let (_, d) = self.decide(text, mentions, jev);
        let pick = d.route.as_ref().map_or("-", |r| {
            if r.source == "fallback_host" {
                "host"
            } else {
                r.candidates[0].slug.as_str()
            }
        });
        format!("{} {} {pick}", d.shape, d.source)
    }
}

#[test]
fn the_gate_step_by_step() {
    let g = Gate::new(starter_team());
    for (text, mentions, expected) in [
        ("고마워!", &[][..], "direct small_talk -"),
        ("이거 봐줘", &["kkom"][..], "single mention kkom"),
        ("이거 봐줘", &["kkom", "tok"][..], "team mention -"),
        ("1. 시장 조사\n2. 요약", &[][..], "team list -"),
        (
            "견적서 검토해주고 거래처에 답장도 써줘",
            &[][..],
            "team several_jobs -",
        ),
        ("review this\ndraft a reply", &[][..], "team several_jobs -"),
        ("번역 말고 요약해줘", &[][..], "single one_job memo"),
        ("오늘 기분 어때?", &[][..], "direct nobody_matches host"),
    ] {
        assert_eq!(g.say(text, mentions, None), expected, "{text}");
    }
    assert_eq!(g.decide("오늘 기분 어때?", &[], None).1.parts, None);
}

#[test]
fn the_gate_and_the_owners_rules() {
    let mut cfg = starter_team();
    let rule = |name: &str, when: RouteMatch, to: &str| RouteRule {
        name: name.into(),
        when,
        send_to: vec![to.into()],
        ..RouteRule::default()
    };
    let keyword = |k: &str| RouteMatch {
        keywords: vec![k.into()],
        ..RouteMatch::default()
    };
    cfg.rules = vec![
        rule(
            "Files",
            RouteMatch {
                wants_coding: Some(false),
                ..RouteMatch::default()
            },
            "@pixel",
        ),
        rule("Contracts", keyword("계약"), "@kkom"),
        rule("Weather", keyword("날씨"), "host"),
        rule("Rest", RouteMatch::default(), "@tok"),
    ];
    let g = Gate::new(cfg);
    // Nobody knows yet whether files must change, so the first rule stays out of it.
    assert_eq!(g.say("계약 건 좀 봐줘", &[], None), "single rule kkom");
    assert_eq!(g.say("내일 날씨 알려줘", &[], None), "direct rule host");
    // The default rule picks the bot once there is work, but makes none out of a chat.
    assert_eq!(g.say("이 글 요약해줘", &[], None), "single one_job tok");
    // The same for a group that shares by score, although no word speaks for its members.
    let mut shared = Gate::new(g.cfg.clone());
    shared.cfg.pools = vec![WorkerPool {
        name: "rest".into(),
        workers: vec!["tok".into(), "pixel".into()],
        ..WorkerPool::default()
    }];
    shared.cfg.rules[3].send_to = vec!["rest".into()];
    assert_eq!(
        shared.say("이 글 요약해줘", &[], None),
        "single one_job pixel"
    );
    assert_eq!(
        shared.say("오늘 기분 어때?", &[], None),
        "direct nobody_matches host"
    );
    assert_eq!(
        g.say("오늘 기분 어때?", &[], None),
        "direct nobody_matches -"
    );
}

#[test]
fn jev_can_drop_a_plan_or_change_a_pick_but_never_add_a_plan() {
    let mut g = Gate::new(starter_team());
    let who = |who: &[(&str, f64)]| answer(who, false);
    let two_jobs = "자료 조사해서 정리하고 보고 메일도 써줘";
    let (plan, _) = g.decide(two_jobs, &[], None);
    assert!(plan.wants_plan() && plan.ask_parts && plan.ask.len() == 7);
    let tok = who(&[("tok", 0.7), ("none", 0.3)]);
    let one = Some((tok.clone(), Some(0.15)));
    assert!(g.say(two_jobs, &[], one).starts_with("single jev "));
    assert_eq!(
        g.say(two_jobs, &[], Some((tok.clone(), Some(0.21)))),
        "team several_jobs -"
    );
    assert_eq!(
        g.say(two_jobs, &[], Some((JevUnit::unavailable(9), None))),
        "team several_jobs -"
    );
    // A list or two named bots are the owner's own words; JEV is not even asked.
    let list = "1. 시장 조사\n2. 요약";
    assert!(g.decide(list, &[], None).0.ask.is_empty());
    assert_eq!(
        g.say(list, &[], Some((tok.clone(), Some(0.0)))),
        "team list -"
    );
    assert_eq!(
        g.say("해줘", &["tok", "memo"], Some((tok.clone(), Some(0.0)))),
        "team mention -"
    );

    let chat = "이 문장 좀 봐줄래";
    let (plan, _) = g.decide(chat, &[], None);
    assert_eq!((plan.ask.len(), plan.ask_parts), (7, false));
    let sure = who(&[("kkom", 0.88), ("none", 0.09)]);
    assert_eq!(
        g.say(chat, &[], Some((sure.clone(), Some(0.99)))),
        "single jev kkom"
    );
    assert_eq!(
        g.say(chat, &[], Some((who(&[("none", 0.9)]), None))),
        "direct nobody_matches host"
    );
    // "Nobody" takes a weak match away from the team.
    assert_eq!(
        g.say("make it shorter", &[], None),
        "direct nobody_matches host"
    );
    let aside = "My neighbour asked about a summary of everything";
    assert_eq!(g.say(aside, &[], None), "single one_job memo");
    assert_eq!(
        g.say(aside, &[], Some((who(&[("none", 1.0)]), None))),
        "direct jev host"
    );

    // Off, watch only, a mention, too few words, another sharing method: no question.
    for (mode, asked) in [(Off, 0), (Shadow, 7), (Advisory, 7), (Enforce, 7)] {
        g.cfg.jev_mode = mode;
        assert_eq!(g.decide(chat, &[], None).0.ask.len(), asked, "{mode:?}");
    }
    assert!(g.decide(chat, &["kkom"], None).0.ask.is_empty());
    assert!(g.decide("hello", &[], None).0.ask.is_empty());
    g.cfg.routing = TeamRouting::LeastBusy;
    assert!(g.decide(chat, &[], None).0.ask.is_empty());
    // Sharing by turns names somebody for everything, which is no reason to delegate a chat.
    assert_eq!(g.say(chat, &[], None), "direct nobody_matches -");
}

#[test]
fn work_that_may_change_files_is_planned_first() {
    let mut cfg = starter_team();
    cfg.workers[1].allow_coding = true;
    let mut g = Gate::new(cfg);
    assert_eq!(
        g.say("이 버그 고쳐줘", &[], None),
        "team may_change_files dalkak"
    );
    assert_eq!(
        g.say("이거 봐줘", &["dalkak"], None),
        "team may_change_files dalkak"
    );
    assert_eq!(g.say("이 글 요약해줘", &[], None), "single one_job memo");
    g.cfg.planner = TeamPlanner::Rules;
    assert_eq!(g.say("이 버그 고쳐줘", &[], None), "single one_job dalkak");
}

#[test]
fn the_gate_when_bots_cannot_work() {
    let mut g = Gate::new(starter_team());
    let block = |g: &mut Gate, slug: &str| {
        let mut now = state(WorkerState::Blocked, 0, None, None);
        now.blocked = "bot is paused".into();
        g.now.insert(slug.into(), now);
    };
    block(&mut g, "memo");
    let (_, d) = g.decide("이거 요약", &["memo"], None);
    assert_eq!(
        (d.shape, d.source.as_str()),
        (RequestShape::Direct, "mention")
    );
    assert_eq!(
        d.route.unwrap().flags,
        ["rerouted"],
        "the owner gets a notice"
    );
    assert_eq!(
        g.say("이거 요약해줘", &[], None),
        "direct nobody_matches host"
    );
    let two = &["memo", "tok"];
    assert_eq!(g.say("이거 요약", two, None), "team mention -");
    block(&mut g, "tok");
    // The host answers in any case, and the route names every bot that is out and why.
    for host_steps_in in [true, false] {
        g.cfg.fallback_to_host = host_steps_in;
        for (named, detail) in [
            (&["memo"][..], "@memo: bot is paused, so @jeo answers"),
            (
                &two[..],
                "@memo: bot is paused, @tok: bot is paused, so @jeo answers",
            ),
            (
                &[],
                "the best match @memo cannot take it now (bot is paused), so @jeo answers",
            ),
        ] {
            let (_, d) = g.decide("이거 요약", named, None);
            assert_eq!(d.shape, RequestShape::Direct);
            let route = d.route.unwrap();
            assert_eq!(route.source, "fallback_host");
            assert_eq!(route.detail, detail);
            let rerouted: &[&str] = if named.is_empty() { &[] } else { &["rerouted"] };
            assert_eq!(route.flags, rerouted);
        }
        let route = g.decide("비밀스러운 부탁 하나 들어줄래", &[], None).1.route;
        let detail = route.unwrap().detail;
        assert_eq!(detail, "no worker matches, so @jeo answers");
    }
    g.cfg.fallback_to_host = true;
    for w in g.cfg.workers.clone() {
        block(&mut g, &w.slug);
    }
    for text in ["1. 조사\n2. 요약", "조사하고 메일 써줘", "요약해줘"] {
        assert_eq!(
            g.say(text, &[], None),
            "direct nobody_matches host",
            "{text}"
        );
    }
}

// ---- evaluation sets ---------------------------------------------------------------------

/// Right, answered by the host instead, wrong bot.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Tally(usize, usize, usize);

impl Tally {
    fn add(self, o: Self) -> Self {
        Self(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }

    fn right_pct(self) -> usize {
        self.0 * 100 / (self.0 + self.1 + self.2)
    }

    fn wrong_pct(self) -> usize {
        (self.2 * 100).div_ceil(self.0 + self.1 + self.2)
    }
}

/// Run one set through the whole gate. `role` turns a slug into the name the set uses.
fn evaluate(
    cfg: &TeamConfigFile,
    cards: &[Card],
    role: &dyn Fn(&str) -> String,
    set: &str,
) -> Tally {
    let now = all_ready(cfg);
    let ctx = RouteCtx {
        cfg,
        now: &now,
        host_ready: true,
        scores: &[],
        jev: None,
        mode: Off,
        tried: &[],
    };
    let mut tally = Tally::default();
    for (expected, request) in set.lines().filter_map(|l| l.split_once('\t')) {
        let request = request.replace("\\n", "\n");
        let mentions: Vec<String> = cfg
            .workers
            .iter()
            .filter(|w| request.contains(&format!("@{}", role(&w.slug))))
            .map(|w| w.slug.clone())
            .collect();
        let plan = plan_gate(&ctx, cards, &request, &mentions);
        let decision = finish_gate(&ctx, &plan, None);
        let got = match decision.shape {
            RequestShape::Direct => "host".to_string(),
            RequestShape::Team => "team".to_string(),
            RequestShape::Single => role(&decision.route.unwrap().candidates[0].slug),
        };
        if expected.split('|').any(|e| e == got) {
            tally.0 += 1;
        } else if got == "host" {
            tally.1 += 1;
            println!("  to host, expected {expected}: {request}");
        } else {
            tally.2 += 1;
            println!("  WRONG {got}, expected {expected}: {request}");
        }
    }
    tally
}

#[test]
fn word_rules_reach_the_agreed_accuracy() {
    let set = |name: &str| TEAM_ROUTE_SETS.iter().find(|s| s.0 == name).unwrap().1;
    let cfg = starter_team();
    let starter_cards = cards(&cfg);
    let run = |name: &str| {
        let t = evaluate(&cfg, &starter_cards, &|s| s.to_string(), set(name));
        println!("starter bots, set {name}: {t:?}");
        t
    };
    let ab = run("A").add(run("B"));
    assert_eq!(ab.0 + ab.1 + ab.2, 76);
    assert!(ab.right_pct() >= 90 && ab.wrong_pct() <= 3, "{ab:?}");
    let c = run("C");
    assert!(c.right_pct() >= 55 && c.wrong_pct() <= 10, "{c:?}");

    // Own bots with one line of description and nothing else.
    let own = [
        ("scout", "nubi", "시장과 경쟁사 조사 담당"),
        (
            "dev",
            "dalkak",
            "Backend developer who fixes bugs in our Rust services",
        ),
        ("editor", "kkom", "글 검토와 교정을 맡아요"),
        ("mailer", "tok", "Handles customer emails and replies"),
        ("pm", "jaekkak", "프로젝트 일정 관리"),
        ("scribe", "memo", "Meeting notes and summaries"),
        ("artist", "pixel", "UI 디자이너"),
    ];
    let cfg = team(&own.map(|o| o.0));
    let own_cards: Vec<Card> = cfg
        .workers
        .iter()
        .zip(own)
        .map(|(w, (slug, role, about))| {
            let (card, borrowed) = Card::of_worker(w, slug, about);
            assert_eq!(borrowed, Some(role), "{slug}");
            card
        })
        .collect();
    let role = |slug: &str| {
        let known = own.iter().find(|o| o.0 == slug);
        known.map_or(slug, |o| o.1).to_string()
    };
    let run = |name: &str| {
        let t = evaluate(&cfg, &own_cards, &role, set(name));
        println!("own bots, set {name}: {t:?}");
        t
    };
    let ab = run("A").add(run("B"));
    run("C");
    assert!(ab.right_pct() >= 85, "{ab:?}");
}

#[test]
fn one_decision_takes_less_than_two_milliseconds() {
    let mut cfg = team(&[]);
    for i in 0..16 {
        let t = &team_templates()[1 + i % 7];
        let mut w = t.to_worker();
        w.slug = format!("{}{i}", t.id);
        cfg.workers.push(w);
    }
    let now = all_ready(&cfg);
    let cards = cards(&cfg);
    let ctx = RouteCtx {
        cfg: &cfg,
        now: &now,
        host_ready: true,
        scores: &[],
        jev: None,
        mode: Off,
        tried: &[],
    };
    // Real sentences, all different.
    let long: String = TEAM_ROUTE_SETS
        .iter()
        .flat_map(|(_, set)| set.lines())
        .filter_map(|line| line.split_once('\t'))
        .flat_map(|(_, request)| [request, ". "])
        .collect();
    let long: String = long.chars().take(2_000).collect();
    for (label, text) in [
        ("short", "이 코드 리뷰해줘"),
        ("2,000 characters", long.as_str()),
    ] {
        let mut times: Vec<_> = (0..21)
            .map(|_| {
                let start = Instant::now();
                let plan = plan_gate(&ctx, &cards, text, &[]);
                std::hint::black_box(finish_gate(&ctx, &plan, None));
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        println!(
            "one decision, 16 workers, {label}: fastest {:?}, median {:?}",
            times[0], times[10]
        );
        // The limit is for release builds. The fastest run counts, because other programs
        // only ever add time; a debug build just must not take forever.
        let limit = if cfg!(debug_assertions) { 500 } else { 2 };
        assert!(times[0].as_millis() < limit, "{label}: {:?}", times[0]);
    }
}
