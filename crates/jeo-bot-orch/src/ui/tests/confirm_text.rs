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
