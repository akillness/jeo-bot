//! Pins of live updates, keys and clicks, see `page_static::body`.

use super::page_static::has;
use super::*;

#[test]
fn live_updates_reload_what_is_open_and_a_press_ends_everywhere() {
    has("handleSseJson", "reloadActiveRoom()");
    has("handleSseJson", "selectTask(state.selectedTaskId)");
    // A bot that is gone takes its open chat with it. A group stays open.
    has("applySnapshot", "leaveGoneBot(chat, next)");
    has(
        "leaveGoneBot",
        "switchBot(next, Boolean(chat) && chat.kind === \"room\")",
    );

    // Model lists load at the start, for the conversation, and again with the page of the AI accounts.
    has("bootstrapSession", "loadProviders(false)");
    assert!(UI_APP_JS.contains("open: function () { loadProviders(false); },"));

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
