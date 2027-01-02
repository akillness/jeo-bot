//! Pins of the other pages, see `page_static::body`.

use super::page_static::has;
use super::UI_APP_JS;

#[test]
fn the_page_of_the_tasks_patches_its_confirm_cards_in_place() {
    has("renderTaskList", "syncConfirmCards(dom.tasksConfirmList");
}

/// Every question of JEV can have a mode of its own, and the page JEV names it in words.
#[test]
fn every_question_of_jev_has_a_name() {
    use jeo_bot_types::JevOperation::*;
    let from = UI_APP_JS.find("  const JEV_GATES = [").unwrap();
    let gates = UI_APP_JS[from..].lines().next().unwrap();
    for op in [
        Review,
        GateTool,
        DecideAction,
        Moderate,
        RouteSkills,
        RouteModel,
        RouteWorker,
        RouteIntent,
        Rerank,
        PruneContext,
        EvaluateRun,
        ManageMemory,
        CalibrateJudge,
    ] {
        named("jevAsk", &op.as_str().replace('-', "_"));
        let in_page = gates.contains(&format!("\"{op}\"", op = op.as_str()));
        assert_eq!(in_page, op.is_security_gated(), "{op:?}: {gates}");
    }
}

/// The page has a text for this word of the program, in both languages.
fn named(prefix: &str, word: &str) {
    let key = format!("      {prefix}_{word}: \"");
    assert_eq!(UI_APP_JS.matches(&key).count(), 2, "{key}");
}

/// The page has a text for each of these words, and none for a word that the program cannot send.
fn all_named(prefix: &str, words: &[String]) {
    assert!(!words.is_empty(), "{prefix}");
    for word in words {
        named(prefix, word);
    }
    let start = format!("      {prefix}_");
    for line in UI_APP_JS.lines() {
        let Some(rest) = line.strip_prefix(start.as_str()) else {
            continue;
        };
        let word = rest.split(':').next().unwrap();
        assert!(
            words.iter().any(|w| w == word),
            "{prefix}_{word} is never sent"
        );
    }
}

fn word(value: impl serde::Serialize) -> String {
    let json = serde_json::to_value(value).unwrap();
    json.as_str().unwrap().to_string()
}

/// This crate does not know these lists of the program, so they are read where they stand: each word
/// behind `mark`, between `from` and `to`.
fn words_in(source: &str, from: &str, to: &str, mark: &str) -> Vec<String> {
    let block = source.split_once(from).unwrap().1;
    let block = block.split_once(to).unwrap().0;
    let words = block.split(mark).skip(1);
    words
        .map(|rest| rest.split('"').next().unwrap().to_string())
        .collect()
}

/// The pages for experts say what the program calls "local_qev_gateway" or "auto_learned" in words.
#[test]
fn what_the_pages_for_experts_show_has_a_name() {
    use jeo_bot_policy::SkillOrigin::*;
    use jeo_bot_types::{JevBackendKind::*, JevGateVerdict, JevPriorityLane};
    let memory = include_str!("../../../../jeo-bot-kg/src/ontology.rs");
    let skills = include_str!("../../../../jeo-bot-kg/src/skills.rs");
    let router = include_str!("../../../../jeo-bot-jev/src/router.rs");
    let answers = include_str!("../../../../jeo-bot-jev/src/ops.rs");
    let gates = include_str!("../../../../jeo-bot-agent/src/cua.rs");
    let text = |word: &str| word.to_string();

    let backends = [
        Api,
        LocalQevGateway,
        LocalDirectLlama,
        GeminiDecision,
        Ollama,
        LmStudio,
        LocalBgeEmbed,
        LocalBgeReranker,
        HarnessSubprocess,
        OfflineFallback,
    ];
    all_named("evWho", &backends.map(|b| text(b.as_str())));

    // A gate answers with a verdict, the look at a finished run with the name of its result.
    let mut said = [
        JevGateVerdict::Permit,
        JevGateVerdict::ProposalOnly,
        JevGateVerdict::NeedsConfirm,
        JevGateVerdict::Reject,
        JevGateVerdict::Unavailable,
    ]
    .map(|v| text(v.as_str()))
    .to_vec();
    let results = answers.split("pub enum JevEvalStatus {").nth(1).unwrap();
    let results = results.split('}').next().unwrap().split_whitespace();
    said.extend(results.map(|name| name.trim_end_matches(',').to_ascii_lowercase()));
    all_named("evSaid", &said);

    let lanes = [
        JevPriorityLane::P0,
        JevPriorityLane::P1,
        JevPriorityLane::P2,
    ];
    all_named("evLane", &lanes.map(|lane| format!("{lane:?}")));
    let links = words_in(router, "let state_s = match state {", "};", "=> \"");
    all_named("evLink", &links);
    all_named(
        "evFrom",
        &[HumanAuthored, ExternalReadonly, AutoLearned].map(word),
    );
    let states = words_in(skills, "pub fn skill_state_str", "\n}\n", "=> \"");
    all_named("evState", &states);

    let mut verdicts = words_in(memory, "impl ConservativeVerdict {", "\n}\n", "=> \"");
    verdicts.push(text("unchecked"));
    all_named("evVerdict", &verdicts);
    all_named(
        "evOdd",
        &words_in(memory, "use ", "#[cfg(test)]", "kind: \""),
    );

    let actions = jeo_bot_types::CuaConfigFile::default().allowed_actions;
    all_named("evDid", &actions);
    let mut stages = words_in(gates, "impl CuaGateStage {", "\n}\n", "=> \"");
    // What was allowed was not refused.
    stages.retain(|stage| stage != "allowed");
    all_named("evWhy", &stages);
}

#[test]
fn details_ask_with_the_same_card_as_the_conversation() {
    has("renderDetailQuestion", "syncConfirmCards(box");
}

#[test]
fn a_skill_is_only_decided_after_the_owner_ticked_the_box() {
    for name in ["submitSkillDecision", "submitSkillRestore"] {
        has(name, "if (!state.evolveOwnerChecks.get(key))");
    }
}

/// The page puts its own sentence in the place of these, so it must know them letter for letter.
#[test]
fn the_page_knows_why_the_program_stops_a_task() {
    let runs = include_str!("../../../../jeo-bot-store/src/team.rs");
    let texts = include_str!("../../../../jeo-bot-bots/src/team_text.rs");
    let tasks = include_str!("../../../../jeo-bot-bots/src/tasks.rs");
    let page = UI_APP_JS.split_once("  function stopReason(").unwrap().1;
    let page = page.split_once("\n  }\n").unwrap().0;
    for (source, word) in [
        (runs, "host bot removed"),
        (runs, "team run ended"),
        (texts, "the team run has ended"),
        (texts, "팀 작업이 이미 끝났습니다"),
        (tasks, "cancelled because JeoBts was stopped"),
        (texts, "JeoBts가 종료되어 취소되었습니다"),
        (texts, "team run cancelled"),
        (texts, "팀 작업이 취소되었습니다"),
        (texts, "every part was cancelled"),
        (texts, "모든 작업이 취소되었습니다"),
        (texts, "취소했습니다"),
        (texts, "취소되었습니다"),
    ] {
        let quoted = format!("\"{word}\"");
        assert!(source.contains(&quoted), "the program: {word}");
        assert!(page.contains(&quoted), "the page: {word}");
    }
    for end in [
        "; a coding task was running, so files may have changed",
        ". 코딩 작업이 진행 중이었으므로 파일이 바뀌었을 수 있습니다",
    ] {
        assert!(texts.contains(&format!("{end}\"")), "the program: {end}");
        assert!(page.contains(&end[2..]), "the page: {end}");
    }
}
