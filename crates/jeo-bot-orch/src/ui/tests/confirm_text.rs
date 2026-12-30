//! The confirmation of a team item shows the whole brief, so its text needs care on the page.

use super::*;

#[test]
fn a_long_confirmation_keeps_its_lines_and_scrolls() {
    for class in [".confirm-question", ".msg-confirm-note"] {
        assert!(
            UI_APP_JS.contains(&format!("\"{}\"", &class[1..])),
            "{class}"
        );
        let rule = UI_APP_CSS.split_once(&format!("\n{class} {{"));
        let (rule, _) = rule.unwrap().1.split_once('}').unwrap();
        for line in [
            "white-space: pre-wrap;",
            "max-height: ",
            "overflow-y: auto;",
        ] {
            assert!(rule.contains(line), "{class} without {line}");
        }
    }
}

/// The page builds the question from facts. They must name no more than the question did.
#[test]
fn the_facts_of_a_card_are_scrubbed_like_its_question() {
    let folder = "/Users/mina/projects/my-app";
    let task = |card: Value| -> TaskRecord {
        serde_json::from_value(json!({
            "id": 1, "bot_slug": "dalkak", "title": "Fix", "state": "needs_confirm",
            "prompt": format!("Fix {folder}/src/main.rs"), "mode": "agent:codex",
            "confirm_question": format!("May I? {folder}"),
            "execution_options": { "workspace_override": folder, "card": card },
            "created_at": "", "updated_at": "",
        }))
        .unwrap()
    };
    let card = json!({
        "kind": "coding", "title": format!("Fix {folder}/a.rs"), "agent": "codex",
        "folder": ".../my-app", "from_channel": true, "shows_prompt": true,
    });
    let sent = sanitize_task_for_ui_with_workspaces(&task(card), &[]);
    let facts = &sent["confirm_card"];
    assert_eq!(facts["kind"], "coding");
    assert_eq!(facts["agent"], "codex");
    assert_eq!(facts["folder"], ".../my-app");
    assert_eq!(facts["from_channel"], true);
    assert_eq!(facts["model"], Value::Null);
    let text = facts["text"].as_str().unwrap();
    assert!(text.starts_with("Fix ") && text.ends_with("main.rs"));
    for hidden in [facts, &sent["execution_options"], &sent["confirm_question"]] {
        assert!(!hidden.to_string().contains("/Users/mina"), "{hidden}");
    }
    assert_eq!(sent["execution_options"]["card"], Value::Null, "only once");

    // Without the whole text in the question, the facts do not carry it either.
    let card = json!({ "kind": "run", "title": "Fix" });
    let sent = sanitize_task_for_ui_with_workspaces(&task(card), &[]);
    assert_eq!(sent["confirm_card"]["text"], Value::Null);
}

#[test]
fn the_page_knows_every_question_and_every_choice() {
    use jeo_bot_types::ConfirmKind::{Coding, Risky, Run};
    for kind in [Coding, Run, Risky] {
        let kind = json!(kind);
        let key = format!("confirmAsk_{}: ", kind.as_str().unwrap());
        assert_eq!(UI_APP_JS.matches(&key).count(), 2, "{key}");
    }
    for choice in [
        jeo_bot_bots::CONFIRM_OPT_PROCEED,
        jeo_bot_bots::CONFIRM_OPT_DRY_RUN,
        jeo_bot_bots::CONFIRM_OPT_CANCEL,
    ] {
        let key = format!("\"{choice}\": \"confirmOpt");
        assert!(UI_APP_JS.contains(&key), "{choice}");
    }
}
