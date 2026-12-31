//! Pins of the conversation, see `page_static::body`.

use super::page_static::has;

#[test]
fn the_chat_leaves_a_room_and_patches_its_thread_in_place() {
    // Leaving a room also drops a load that is still in flight for it.
    has("leaveRoom", "state.roomFetchSeq += 1");

    // Archived sessions can be opened read-only.
    has("getSessionById", "state.archivedSessions");

    // The question stands once, at its message.
    has("renderThread", "buildTaskTurn(");
    has("buildTaskTurn", "buildTaskAnswer(");
    has("buildTaskAnswer", "buildConfirmCard(");

    // The messages are patched in place, and what is under a finger stays.
    has("renderThread", "drawThread(");
    has("renderRoomThread", "drawThread(");
    has("drawThread", "reconcileChildren(dom.threadList");
    has("drawThread", "state.pressedTarget");
    has("renderRoomThread", "captureActionFocus(dom.roomStatusBar)");
}
