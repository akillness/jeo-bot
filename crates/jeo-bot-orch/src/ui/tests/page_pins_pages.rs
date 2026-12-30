//! Pins of the other pages, see `page_static::body`.

use super::page_static::has;

#[test]
fn the_page_of_the_tasks_patches_its_confirm_cards_in_place() {
    has("renderTaskList", "syncConfirmCards(dom.tasksConfirmList");
}
