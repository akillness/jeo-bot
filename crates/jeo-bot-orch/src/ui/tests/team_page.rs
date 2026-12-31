//! Static checks of the Team page: both languages, element ids and plain words.

use super::*;
use jeo_bot_types::{
    Acceptance, DelegationState, JevRuntimeMode, RequestShape, TeamApproval, TeamPlanner,
    TeamRouting,
};

type Strings = std::collections::BTreeMap<String, String>;

fn team_strings(lang: &str) -> Strings {
    strings_of("TEAM_I18N", lang)
}

/// The lines `key: "value",` of one language in one block of strings.
fn strings_of(name: &str, lang: &str) -> Strings {
    let start = UI_APP_JS
        .find(&format!("const {name} = {{"))
        .unwrap_or_else(|| panic!("no block {name}"));
    let block = &UI_APP_JS[start..];
    let block = &block[..block.find("\n  };").expect("team strings must close")];
    let header = format!("\n    {lang}: {{\n");
    let from = block
        .find(&header)
        .unwrap_or_else(|| panic!("no block for {lang}"))
        + header.len();
    let part = &block[from..];
    let part = &part[..part.find("\n    }").expect("language block must close")];
    let mut out = Strings::new();
    for line in part.lines() {
        let line = line.trim().trim_end_matches(',');
        let (key, value) = line
            .split_once(": ")
            .unwrap_or_else(|| panic!("one string per line, please: {line}"));
        assert!(
            value.len() > 2 && value.starts_with('"') && value.ends_with('"'),
            "{lang}.{key} must be a non-empty plain string"
        );
        let twice = out.insert(key.to_string(), value.to_string());
        assert!(twice.is_none(), "{lang}.{key} is defined twice");
    }
    out
}

/// The blocks of strings of the page: `I18N` and one `..._I18N` for each topic.
fn blocks_of_strings() -> Vec<&'static str> {
    UI_APP_JS
        .lines()
        .filter_map(|line| line.strip_prefix("  const ")?.strip_suffix(" = {"))
        .filter(|name| *name == "I18N" || name.ends_with("_I18N"))
        .collect()
}

/// The `{name}` placeholders of a string, sorted.
fn placeholders(value: &str) -> Vec<String> {
    let mut found: Vec<String> = value
        .split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name.to_string())
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Every string literal that directly follows `call` in the page script.
fn literals_after(call: &str) -> BTreeSet<String> {
    UI_APP_JS
        .match_indices(call)
        .filter(|(at, _)| {
            // `t("x")`, but not the end of another name such as `format("x")`.
            !UI_APP_JS[..*at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        })
        .filter_map(|(at, _)| UI_APP_JS[at + call.len()..].split_once('"'))
        .map(|(name, _)| name.to_string())
        .collect()
}

#[test]
fn team_strings_exist_in_both_languages_with_the_same_placeholders() {
    let en = team_strings("en");
    let ko = team_strings("ko");
    assert!(en.len() > 300, "only {} strings found", en.len());
    assert_same_strings(&en, &ko);
}

fn assert_same_strings(en: &Strings, ko: &Strings) {
    let en_keys: BTreeSet<_> = en.keys().collect();
    let ko_keys: BTreeSet<_> = ko.keys().collect();
    assert_eq!(
        en_keys,
        ko_keys,
        "only in one language: {:?}",
        en_keys.symmetric_difference(&ko_keys).collect::<Vec<_>>()
    );
    for (key, value) in en {
        assert_eq!(
            placeholders(value),
            placeholders(&ko[key]),
            "{key} has other placeholders in Korean"
        );
    }
}

#[test]
fn the_other_pages_have_the_same_strings_in_both_languages_and_use_no_unknown_one() {
    let blocks = blocks_of_strings();
    for name in ["I18N", "TEAM_I18N", "HOSTING_I18N"] {
        assert!(blocks.contains(&name), "no block {name}");
    }
    // Without these lines the page shows the name of the key, or English on the Korean page.
    for name in blocks.iter().filter(|name| **name != "I18N") {
        for lang in ["en", "ko"] {
            let line = format!("\n  Object.assign(I18N.{lang}, {name}.{lang});\n");
            assert!(UI_APP_JS.contains(&line), "missing:{line}");
        }
    }
    let mut known = BTreeSet::new();
    for name in blocks {
        let en = strings_of(name, "en");
        assert_same_strings(&en, &strings_of(name, "ko"));
        known.extend(en.into_keys());
    }
    let mut used = literals_after("t(\"");
    used.extend(literals_after("tf(\""));
    let unknown: Vec<_> = used
        .iter()
        .filter(|key| match key.ends_with('_') {
            // `t("sessionWrite_" + kind)` builds the rest of the name.
            true => !known.iter().any(|k| k.starts_with(key.as_str())),
            false => !known.contains(*key),
        })
        .collect();
    assert!(unknown.is_empty(), "used but not defined: {unknown:?}");
}

#[test]
fn every_team_string_used_by_the_page_is_defined() {
    let en = team_strings("en");
    let mut used = literals_after("t(\"");
    used.extend(literals_after("tf(\""));
    let ours: Vec<_> = used
        .iter()
        .filter(|key| key.starts_with("team") || key.starts_with("botEdit"))
        // `t("teamRun_" + state)` builds the rest of the name.
        .filter(|key| !key.ends_with('_'))
        .collect();
    assert!(ours.len() > 200, "only {} uses found", ours.len());
    for key in ours {
        assert!(en.contains_key(key), "{key} is used but not defined");
    }
}

/// A text that no part of the page asks for any more is only read by translators.
#[test]
fn no_team_string_is_left_over() {
    let quoted = |name: &str| UI_APP_JS.contains(&format!("\"{name}\""));
    let left: Vec<_> = team_strings("en")
        .into_keys()
        .filter(|key| {
            // `makeTeamPill("teamItem", state)`, `t("teamShare_" + v)` and `t(w[1] + "Hint")`.
            let family = key.split_once('_').map_or(key.as_str(), |(name, _)| name);
            let field = key.trim_end_matches("Hint");
            // The reason of a stop is taken by its name: it is always sent in English.
            let named = UI_APP_JS.contains(&format!("I18N.en.{key}"));
            let quoted_family = quoted(family) || quoted(&format!("{family}_"));
            !(quoted(key) || quoted_family || quoted(field) || named)
        })
        .collect();
    assert!(left.is_empty(), "nobody shows {left:?}");
}

/// `t("teamRun_" + state)`: the names the script puts together from what the server sends.
#[test]
fn every_state_the_server_can_send_has_a_text() {
    let en = team_strings("en");
    let has = |family: &str, value: &str| {
        let key = format!("{family}_{value}");
        assert!(en.contains_key(&key), "{key} is missing");
    };
    for v in DelegationState::ALL {
        has("teamRun", v.as_str());
    }
    for v in Acceptance::ALL {
        has("teamChecks", v.as_str());
    }
    for v in TeamApproval::ALL {
        has("teamApproval", v.as_str());
    }
    for v in TeamRouting::ALL {
        has("teamShare", v.as_str());
    }
    for v in TeamPlanner::ALL {
        has("teamPlanner", v.as_str());
    }
    for v in [RequestShape::Direct, RequestShape::Team] {
        has("teamShape", v.as_str());
    }
    for v in [
        JevRuntimeMode::Shadow,
        JevRuntimeMode::Advisory,
        JevRuntimeMode::Enforce,
    ] {
        has("teamJevMode", v.as_str());
        has("teamJevModeHint", v.as_str());
    }
    for v in [
        "waiting",
        "queued",
        "running",
        "needs_confirm",
        "needs_owner",
        "done",
        "failed",
        "cancelled",
        "skipped",
    ] {
        has("teamItem", v);
    }
    for v in [
        "rerouted",
        "coding_as_text",
        "panic",
        "unknown_suggestion",
        "nobody",
    ] {
        has("teamFlag", v);
    }
}

/// Without an AI, the page shows the reason in its own language and a way to connect one.
#[test]
fn the_page_knows_the_words_for_no_ai() {
    use jeo_bot_ai::AiError;
    use jeo_bot_bots::{NOT_ROUTED, NO_AI};
    let not_routed = "the router does not use";
    let error = AiError::NoProviderConfigured(String::new()).to_string();
    assert!(error.contains(NO_AI), "{error}");
    let error = AiError::NotRouted("codex-cli").to_string();
    assert!(error.contains(not_routed) && NOT_ROUTED.contains(not_routed));
    assert!(!error.contains(NO_AI) && !NOT_ROUTED.contains(NO_AI));
    for part in [
        format!("text.indexOf(\"{NO_AI}\") >= 0 || text.indexOf(\"연결된 AI가 없습니다\") >= 0) return [\"teamNoAi\""),
        format!("text.indexOf(\"{not_routed}\") >= 0 || text.indexOf(\"라우터가 연결된 AI를 쓰지 않습니다\") >= 0) return [\"teamNotRouted\""),
        format!("\"{}\": \"teamReasonNoAi\"", NO_AI.to_lowercase()),
        format!("\"{}\": \"teamReasonNotRouted\"", NOT_ROUTED.to_lowercase()),
        "if (task.error_text) botBubble.appendChild(makeErrorNote(task.error_text));".into(),
        "note.appendChild(connectAiButton(\"team-connect-ai\", noAi[1]));".into(),
    ] {
        assert!(UI_APP_JS.contains(&part), "{part} is missing");
    }
    // The text sends the owner to a button, so it has to use its name.
    let labels = values_of("aiDefault");
    for (text, label) in values_of("teamNotRouted").iter().zip(&labels) {
        let named = format!("\\\"{label}\\\"");
        assert!(text.contains(&named), "{label}: {text}");
    }
}

/// The server sends a code for a part whose bot was removed. The page says it in words.
#[test]
fn the_page_knows_the_words_for_a_removed_bot() {
    let code = jeo_bot_store::BOT_REMOVED;
    let note =
        format!("if (error === \"{code}\") return el(\"div\", \"msg-error\", t(\"teamStGone\"));");
    assert!(UI_APP_JS.contains(&note));
    assert_eq!(values_of("teamStGone")[0], "This bot no longer exists");
}

/// The English and the Korean text of a key, as they are written in the page.
fn values_of(key: &str) -> Vec<&'static str> {
    let values: Vec<_> = UI_APP_JS
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix(&format!("{key}: \""))?
                .strip_suffix("\",")
        })
        .collect();
    assert_eq!(values.len(), 2, "{key}: {values:?}");
    values
}

/// `team_http.rs` shows that a part moves on without its run. A page that compares only the
/// runs would keep a card with "Needs your OK" after the owner answered it elsewhere.
#[test]
fn a_run_card_is_compared_part_by_part() {
    let from = UI_APP_JS.find("  function runStamp(run) {").unwrap();
    let keep = &UI_APP_JS[from..from
        + UI_APP_JS[from..]
            .find("async function loadWholeRun")
            .unwrap()];
    assert!(keep.contains("item.updated_at > last"), "{keep}");
    assert!(keep.contains("[item.state, item.attempt, item.updated_at"));
    assert!(!keep.contains("known.updated_at > run.updated_at"));
    assert!(!keep.contains("full.updated_at >= run.updated_at"));
    // Both lists of runs, the live one and that of the page, go the same way.
    assert_eq!(UI_APP_JS.matches("runs.forEach(keepListedRun)").count(), 2);
}

/// A set is `{}` in JSON whatever is in it. The list of starter bots was once compared that way,
/// so a second tick was not taken over and the wrong bots were added.
#[test]
fn parts_of_the_page_are_compared_by_what_is_in_their_sets() {
    let calls: Vec<&str> = UI_APP_JS
        .lines()
        .filter(|line| line.trim_start().starts_with("renderTeamPart(\"team-"))
        .collect();
    assert!(calls.len() > 8, "{calls:?}");
    for call in calls {
        for set in ["starters", "busy", "open", "runs", "fullRuns"] {
            for part in call.split(&format!("teamUi.{set}")).skip(1) {
                assert!(
                    part.starts_with(".has(") || part.starts_with(" || [0])"),
                    "a set or map is compared as a whole: {call}"
                );
            }
        }
    }
}

#[test]
fn korean_texts_read_like_korean() {
    for (key, value) in team_strings("ko") {
        // Both forms of a particle at once, "undo" for "cancel this run", and "host bot X bot".
        for odd in [
            "이(가)",
            "은(는)",
            "을(를)",
            "실행 취소",
            "대표 봇 {bot} 봇",
        ] {
            assert!(!value.contains(odd), "ko.{key} says '{odd}': {value}");
        }
    }
}

#[test]
fn team_words_are_plain() {
    for lang in ["en", "ko"] {
        for (key, value) in team_strings(lang) {
            let lower = value.to_lowercase();
            for word in [
                "envoy",
                "cluster",
                "endpoint",
                "worker",
                "upstream",
                "outlier",
                "eject",
                "워커",
                "클러스터",
                "엔드포인트",
                "라우팅",
                "업스트림",
            ] {
                assert!(!lower.contains(word), "{lang}.{key} says '{word}': {value}");
            }
            for name in placeholders(&value) {
                assert!(
                    name.bytes().all(|b| b.is_ascii_lowercase()),
                    "{lang}.{key} has an odd placeholder {{{name}}}"
                );
            }
        }
    }
}

#[test]
fn every_element_the_team_script_needs_is_in_the_page_once() {
    let mut wanted = literals_after("byId(\"");
    wanted.retain(|id| id.starts_with("team-") || id.starts_with("bot-editor"));
    wanted.extend(["nav-team", "view-team"].map(String::from));
    assert!(wanted.len() > 20, "only {} ids found", wanted.len());
    for id in wanted {
        // A few elements are made by the script itself.
        if UI_APP_JS.contains(&format!(".id = \"{id}\"")) {
            continue;
        }
        let count = UI_INDEX_HTML.matches(&format!("id=\"{id}\"")).count();
        assert_eq!(count, 1, "#{id} must be in index.html exactly once");
    }
    let mut seen = BTreeSet::new();
    for (at, _) in UI_INDEX_HTML.match_indices(" id=\"") {
        let id = UI_INDEX_HTML[at + 5..].split('"').next().unwrap();
        assert!(seen.insert(id), "id {id} is used twice in index.html");
    }
}
