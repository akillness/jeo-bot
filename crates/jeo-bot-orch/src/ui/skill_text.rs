//! The text of a skill, for the person who has to say yes to it.

use super::hosting::{remote_may_post, Caller};
use super::reader::UiStream;
use super::{map_evolve_error, sanitize_and_redact_text, write_ui_json_scrub};
use jeo_bot_bots::BotOrchestrator;
use jeo_bot_policy::clean_written_text;
use jeo_bot_store::BotHome;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) const ROUTE: &str = "/api/ui/evolve/skills/text";
/// What nobody reads on a page. A bot takes at most 64 KiB of a skill.
const MAX_BYTES: usize = 256 * 1024;

/// `GET ?bot=&skill=`: all files of the skill and the fingerprint of just these texts, so that the
/// page can see whether they are the ones that a yes would be for.
pub(super) fn handle(
    home: &BotHome,
    stream: &UiStream,
    query: &BTreeMap<String, String>,
    caller: &Caller,
    server_token: &str,
) -> Result<(), std::io::Error> {
    // Masks secrets, like every other answer.
    let answer = |status: u16, reason: &str, body: &Value| {
        write_ui_json_scrub(stream, status, reason, body, &[], Some(server_token))
    };
    let may_decide = caller.is_owner()
        || remote_may_post(
            "/api/ui/evolve/skills/decision",
            caller.device_id.as_deref(),
        );
    if !may_decide {
        let error = json!({
            "error": "owner_session_required",
            "message": "The text of a skill is shown on the computer that runs JeoBts: open the local address there and sign in with the token.",
        });
        return answer(403, "Forbidden", &error);
    }
    let given = |key: &str| query.get(key).map_or("", |v| v.trim());
    let orch = BotOrchestrator::new(home.clone());
    let (found, files) = match orch.evolve_skill_files(given("bot"), given("skill")) {
        Ok(read) => read,
        Err(err) => {
            let (status, reason, msg) = map_evolve_error(err);
            return answer(status, reason, &json!({ "error": msg }));
        }
    };
    let size: usize = files.iter().flat_map(|f| &f.text).map(String::len).sum();
    let too_long = size > MAX_BYTES;
    let shown = files.iter().filter(|_| !too_long).map(|file| {
        let raw = file.text.as_deref().unwrap_or("").replace("\r\n", "\n");
        let text = clean_written_text(&raw);
        // What can stay in a text for the form of a Han character or of a Persian word.
        let form =
            |c| matches!(c, '\u{200C}' | '\u{FE00}'..='\u{FE02}' | '\u{E0100}'..='\u{E01EF}');
        json!({
            "name": file.name,
            "is_text": file.text.is_some(),
            // Characters that nobody sees, but a bot reads.
            "hidden": text != raw || text.contains(form),
            // Words that a bot reads and this answer leaves out.
            "masked": sanitize_and_redact_text(&text, Some(server_token)) != text,
            "text": text,
        })
    });
    let body = json!({
        "on_disk_sha256": found.on_disk_sha256,
        "too_long": too_long,
        "files": shown.collect::<Vec<_>>(),
    });
    answer(200, "OK", &body)
}
