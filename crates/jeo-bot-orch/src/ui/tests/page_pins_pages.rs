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

fn word(value: impl serde::Serialize) -> String {
    let json = serde_json::to_value(value).unwrap();
    json.as_str().unwrap().to_string()
}

/// The pages for experts say what the program calls "local_qev_gateway" or "auto_learned" in words.
#[test]
fn what_the_pages_for_experts_show_has_a_name() {
    use jeo_bot_policy::SkillOrigin::*;
    use jeo_bot_types::{JevBackendKind::*, JevGateVerdict, JevPriorityLane};
    for backend in [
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
    ] {
        named("evWho", backend.as_str());
    }
    for verdict in [
        JevGateVerdict::Permit,
        JevGateVerdict::ProposalOnly,
        JevGateVerdict::NeedsConfirm,
        JevGateVerdict::Reject,
        JevGateVerdict::Unavailable,
    ] {
        named("evSaid", verdict.as_str());
    }
    for lane in [
        JevPriorityLane::P0,
        JevPriorityLane::P1,
        JevPriorityLane::P2,
    ] {
        named("evLane", &format!("{lane:?}"));
    }
    for origin in [HumanAuthored, ExternalReadonly, AutoLearned] {
        named("evFrom", &word(origin));
    }
    for action in jeo_bot_types::CuaConfigFile::default().allowed_actions {
        named("evDid", &action);
    }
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
