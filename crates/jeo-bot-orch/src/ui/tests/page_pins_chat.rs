//! Pins of the conversation, see `page_static::body`.

use super::page_static::has;

#[test]
fn the_chat_leaves_a_room_and_patches_its_thread_in_place() {
    // Leaving a room also drops a load that is still in flight for it.
    has("leaveRoom", "state.roomFetchSeq += 1");

    // Archived sessions can be opened read-only.
    has("getSessionById", "state.archivedSessions");

    // Confirm cards and thread turns are patched in place.
    has("renderThread", "syncConfirmCards(inner");
    has("renderThread", "reconcileChildren(dom.threadList");
    has("renderRoomThread", "reconcileChildren(dom.threadList");
    has("renderRoomThread", "captureActionFocus(dom.roomStatusBar)");
}
