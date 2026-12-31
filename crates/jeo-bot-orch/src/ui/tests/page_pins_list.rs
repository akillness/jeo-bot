//! Pins of the lists of sessions, channels, bots and rooms and of the actions on them, see
//! `page_static::body`.

use super::page_static::{body, has};

#[test]
fn cards_in_use_are_held_and_a_room_that_is_gone_is_left() {
    // Cards are held for editing or an open request, never just because a button has focus.
    for view in ["renderSessionsView", "renderChannelsView"] {
        has(view, "isCardHeld(existing)");
        has(view, "captureActionFocus(");
    }
    has("isCardHeld", "isEditableElement(active)");
    has("renderSessionsView", "state.dirty.sessions = true");
    has("renderChannelsView", "state.dirty.channels = true");
    has("renderAbout", "isCardHeld(dom.pgAbout)");
    has("renderAbout", "state.dirty.page = true");
    has("renderAbout", "reconcileChildren(dom.pgAbout,");
    has("reconcileChildren", "captureActionFocus(container)");

    // A row keeps its place in the list while it is used, and a pressed one is not replaced.
    has("renderChatRows", "isCardHeld(dom.chatRows)");
    has("renderChatRows", "state.dirty.sidebar = true");
    has("renderChatRows", "if (isListInUse())");
    has("renderChatRows", "reconcileChildren(dom.chatRows,");

    // The workspace of an opened session is redacted, so it never becomes the text of the field.
    assert!(!body("openSessionInChat").contains("codingWorkspaceInput.value"));

    // An open room is left with the bot, the session or the room that it belongs to.
    has("switchBot", "leaveRoom()");
    for deletes in ["applyOrchPayload", "deleteSession", "removeRoom"] {
        has(deletes, "leaveRoom()");
    }
    has("postRoomMessage", "body.thinking = sess.thinking");
    has("postRoomMessage", "await reloadActiveRoom()");
    has("createBot", "switchBot(created.slug, false)");
    has("removeBot", "switchBot(state.bots[0].slug, false)");

    // Archived sessions can be opened read-only.
    has(
        "renderSessionsView",
        "loadArchivedSessions({ force: true })",
    );
}
