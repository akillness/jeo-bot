//! Pins of the list of chats, of page "about", of the pages that add something and of the actions on
//! them, see `page_static::body`.

use super::page_static::{body, has};

#[test]
fn cards_in_use_are_held_and_a_room_that_is_gone_is_left() {
    // Cards are held for editing or an open request, never just because a button has focus.
    has("renderSessionsView", "isCardHeld(existing)");
    has("renderSessionsView", "reconcileChildren(dom.sessionsGrid,");
    has("renderSessionsView", "isInUse(dom.sessionsGrid)");
    has("isCardHeld", "isEditableElement(active)");
    has("renderSessionsView", "state.dirty.sessions = true");
    has("renderChannelsView", "reconcileChildren(dom.channelsGrid,");
    has("renderAbout", "if (isAboutInUse())");
    has("isAboutInUse", "isCardHeld(dom.pgAbout)");
    has("isAboutInUse", "[data-busy]");
    has("renderAbout", "state.dirty.page = true");
    has("renderAbout", "reconcileChildren(dom.pgAbout,");
    has("reconcileChildren", "captureActionFocus(container)");

    // A row keeps its place in the list while it is used, and a pressed one is not replaced.
    has("renderChatRows", "isCardHeld(dom.chatRows)");
    has("renderChatRows", "state.dirty.sidebar = true");
    has("renderChatRows", "if (isInUse(dom.chatRows))");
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

#[test]
fn what_a_paired_phone_may_not_do_is_not_drawn_for_it() {
    // The server refuses these for a paired device, see `remote_may_post`.
    for (card, control) in [
        ("buildSessionCard", "makeLossRow(\"session-delete:\""),
        ("buildFleetRoomCard", "makeLossRow(\"room-remove:\""),
        ("buildChannelCard", "buildListening(ch, busyWith)"),
        ("buildChannelCard", "makeActRow(\"channel-poll:\""),
        ("buildChannelCard", "buildChannelMore(ch, onceWith)"),
        ("buildChannelProblem", "makeButton(\"channel-fix:\""),
        ("buildChannelProblem", "makeButton(\"channel-edit-now:\""),
        ("buildIngress", "makeButton(\"ingress-address\""),
    ] {
        let code = body(card);
        let at = code.find(control).expect("the control is there");
        let guard = code[..at].rfind("if (state.isOwner)").expect("a guard");
        // Nothing else is closed between the question and the control.
        assert!(
            !code[guard..at].contains("\n    }\n"),
            "{card} draws {control} for everybody"
        );
    }
    has("buildFleetBotCard", "if (!state.isOwner) return card;");
}
