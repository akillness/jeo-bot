//! Pins of live updates, keys and clicks, see `page_static::body`.

use super::page_static::has;

#[test]
fn live_updates_reload_what_is_open_and_a_press_ends_everywhere() {
    has("handleSseJson", "reloadActiveRoom()");
    has("handleSseJson", "selectTask(state.selectedTaskId)");
    has("applySnapshot", "switchBot(next, false)");

    // Model lists load for the chat view.
    has("setActiveView", "next === \"jev\" || next === \"chat\"");

    // A press ends on keyup and on a context menu too, and only a field's focusout flushes:
    // a rebuilt card's button also loses focus, which would render in a loop.
    has("bindEvents", "e.key === \" \" ? e.target : null");
    has(
        "bindEvents",
        "[\"pointerup\", \"pointercancel\", \"keyup\", \"contextmenu\", \"change\"]",
    );
    has(
        "bindEvents",
        "if (isEditableElement(e.target)) flushHeldCards();",
    );
}
