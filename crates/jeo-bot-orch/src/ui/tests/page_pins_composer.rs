//! Pins of the message field, see `page_static::body`.

use super::page_static::has;

#[test]
fn the_message_field_shows_and_edits_the_open_session() {
    // The lists show and edit the open session, else the choice that stands beside the typed text.
    has("syncSelectors", "chosenOptions()");
    has("chosenOptions", "mode: sess.mode, thinking: sess.thinking");
    has("chosenOptions", "draftOf(currentChatKey())");
    has(
        "updateComposerConfig",
        "updateSession(sess.id, patch, true)",
    );
    // A redacted workspace is never posted.
    has("submitPrompt", "ws !== defaultWs");
    has("submitPrompt", "defaultCodingWorkspace(bot)");
    has("defaultCodingWorkspace", "sess.workspace");

    // An archived session is read-only.
    has("submitPrompt", "sessionArchivedReadOnly");
}

#[test]
fn nothing_goes_to_a_channel_without_a_click() {
    has("submitPrompt", "if (mine.post && !clicked) return;");
    has("bindComposer", "openChoices().post) return;");
}
