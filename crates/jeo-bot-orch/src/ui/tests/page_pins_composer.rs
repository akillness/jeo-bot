//! Pins of the message field, see `page_static::body`.

use super::page_static::has;

#[test]
fn the_message_field_shows_and_edits_the_open_session() {
    // The composer shows and edits the open session, and never posts a redacted workspace.
    has("syncSelectors", "composerMode()");
    has("syncSelectors", "sess.thinking");
    has("updateComposerConfig", "updateSession(sess.id, patch)");
    has("submitPrompt", "ws !== defaultWs");
    has("submitPrompt", "defaultCodingWorkspace(bot)");
    has("defaultCodingWorkspace", "sess.workspace");

    // An archived session is read-only.
    has("submitPrompt", "sessionArchivedReadOnly");
}
