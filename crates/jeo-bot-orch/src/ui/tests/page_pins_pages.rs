//! Pins of the other pages, see `page_static::body`.

use super::page_static::has;

#[test]
fn the_page_of_the_tasks_patches_its_confirm_cards_in_place() {
    has("renderTaskList", "syncConfirmCards(dom.tasksConfirmList");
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
