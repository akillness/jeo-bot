//! The answer to a chat message that the team may have taken.

use super::{sanitize_task_for_ui_with_home, scrub_ui_text_with_workspaces};
use jeo_bot_bots::ChatOutcome;
use jeo_bot_store::BotHome;
use jeo_bot_types::{BotConfig, DelegationRun};
use serde_json::{json, Map, Value};

/// Folders of the owner's bots, which must not reach the browser in full.
fn private_paths(bots: &[BotConfig]) -> Vec<String> {
    bots.iter()
        .flat_map(|b| [Some(b.workspace.clone()), b.coding_workspace.clone()])
        .flatten()
        .filter(|p| !p.trim().is_empty())
        .collect()
}

/// A run for the browser.
fn run_json(run: &DelegationRun, paths: &[String]) -> Value {
    let mut run = run.clone();
    let items = run.items.iter_mut();
    let of_items = items.flat_map(|i| [Some(&mut i.prompt), i.result.as_mut(), i.error.as_mut()]);
    let own = [
        Some(&mut run.request),
        run.result.as_mut(),
        run.error.as_mut(),
    ];
    for text in own.into_iter().chain(of_items).flatten() {
        *text = scrub_ui_text_with_workspaces(text, paths);
    }
    json!(run)
}

/// The answer to a chat message: 201 `{task}`, or 202 `{run}` when the team took it.
pub(crate) fn chat_outcome_json(
    home: &BotHome,
    outcome: &ChatOutcome,
) -> (u16, &'static str, Map<String, Value>) {
    let mut payload = Map::new();
    match outcome {
        ChatOutcome::Task { task, notice } => {
            payload.insert(
                "task".to_string(),
                sanitize_task_for_ui_with_home(home, task),
            );
            if let Some(notice) = notice {
                payload.insert("notice".to_string(), json!(notice));
            }
            (201, "Created", payload)
        }
        ChatOutcome::Run(run) => {
            let paths = private_paths(&home.list_bots().unwrap_or_default());
            payload.insert("run".to_string(), run_json(run, &paths));
            (202, "Accepted", payload)
        }
    }
}
