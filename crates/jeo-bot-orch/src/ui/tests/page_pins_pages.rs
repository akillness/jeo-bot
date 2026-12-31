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
        let key = format!("      jevAsk_{}: \"", op.as_str().replace('-', "_"));
        assert_eq!(UI_APP_JS.matches(&key).count(), 2, "{key}");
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
