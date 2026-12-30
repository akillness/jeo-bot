//! Static checks of the whole page: the parts it is joined from, its texts and its markup.

use super::*;

/// The text of one function of the page script.
///
/// Nothing here runs the script, so the `page_pins_*` tests pin the statements that carry a fix. A
/// pin stands in the file of the topic that its function belongs to.
pub(super) fn body(name: &str) -> &'static str {
    let start = UI_APP_JS
        .find(&format!("function {name}("))
        .unwrap_or_else(|| panic!("{name} must exist in app.js"));
    let len = UI_APP_JS[start..].find("\n  }\n").unwrap();
    &UI_APP_JS[start..start + len]
}

pub(super) fn has(name: &str, needle: &str) {
    assert!(
        body(name).contains(needle),
        "{name} must contain `{needle}`"
    );
}

#[test]
fn the_page_is_joined_from_every_part_in_the_order_of_the_names() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    for (folder, joined) in [("app", UI_APP_JS), ("css", UI_APP_CSS)] {
        let dir = assets.join(folder);
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            // Such as the `.DS_Store` of macOS.
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.sort();
        let listed: Vec<&str> = include_str!("../page_files.rs")
            .split(&format!("\"../../assets/{folder}/"))
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap())
            .collect();
        assert_eq!(listed, names, "page_files.rs and assets/{folder}");
        let text: String = names
            .iter()
            .map(|name| fs::read_to_string(dir.join(name)).unwrap())
            .collect();
        assert!(text == joined, "assets/{folder} is joined differently");
    }
}

/// All parts of the script stand in one function, so a second `function x(` in another part would
/// silently replace the first.
#[test]
fn no_two_functions_of_the_page_have_the_same_name() {
    let mut seen = BTreeSet::new();
    for line in UI_APP_JS.lines() {
        let name = line
            .strip_prefix("  ")
            .map(|line| line.strip_prefix("async ").unwrap_or(line))
            .and_then(|line| line.strip_prefix("function "))
            .and_then(|line| line.split('(').next());
        if let Some(name) = name {
            assert!(seen.insert(name), "function {name} is in the page twice");
        }
    }
    assert!(seen.len() > 300, "only {} functions found", seen.len());
}

#[test]
fn ui_i18n_en_and_ko_have_exact_key_parity_and_no_forbidden_urls() {
    let extract_keys = |block: &str| -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        for line in block.lines() {
            let t = line.trim();
            if let Some((k, _)) = t.split_once(':') {
                if !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    set.insert(k.to_string());
                }
            }
        }
        set
    };
    let en_hdr = "    en: {";
    let ko_hdr = "    ko: {";
    let en_start = UI_APP_JS.find(en_hdr).unwrap() + en_hdr.len();
    let ko_pos = UI_APP_JS.find(ko_hdr).unwrap();
    let ko_start = ko_pos + ko_hdr.len();
    let end_idx = UI_APP_JS[ko_start..].find("\n    }\n  };").unwrap() + ko_start;
    let en_keys = extract_keys(&UI_APP_JS[en_start..ko_pos]);
    let ko_keys = extract_keys(&UI_APP_JS[ko_start..end_idx]);
    assert!(en_keys.contains("providersApiSubhead"));
    assert_eq!(
        en_keys,
        ko_keys,
        "I18N mismatch: en_only={:?} ko_only={:?}",
        en_keys.difference(&ko_keys).collect::<Vec<_>>(),
        ko_keys.difference(&en_keys).collect::<Vec<_>>()
    );
    let checked_js = UI_APP_JS.replace("http://www.w3.org/2000/svg", "");
    assert!(!checked_js.contains("http://"));
    assert!(!checked_js.contains("https://"));
    assert!(!UI_APP_CSS.contains("http://"));
    assert!(!UI_APP_CSS.contains("https://"));
}

#[test]
fn ui_wave5_static_a11y_and_room_bounds_audit() {
    let more_pos = UI_INDEX_HTML
        .find("id=\"mob-nav-more\"")
        .expect("mob-nav-more button must exist");
    let more_tag_end = UI_INDEX_HTML[more_pos..]
        .find('>')
        .expect("mob-nav-more opening tag must close")
        + more_pos;
    let more_tag = &UI_INDEX_HTML[more_pos..=more_tag_end];
    assert!(
        more_tag.contains("aria-controls=\"nav-sidebar\""),
        "mob-nav-more must declare aria-controls=\"nav-sidebar\": {more_tag}"
    );
    assert!(
        more_tag.contains("aria-expanded="),
        "mob-nav-more must declare aria-expanded: {more_tag}"
    );

    for (id, expected_max, expected_val) in [
        ("sc-max-hops", "max=\"20\"", "value=\"4\""),
        ("sc-max-turns", "max=\"64\"", "value=\"12\""),
        ("rc-max-hops", "max=\"20\"", "value=\"4\""),
        ("rc-max-turns", "max=\"64\"", "value=\"12\""),
    ] {
        let needle = format!("id=\"{id}\"");
        let pos = UI_INDEX_HTML
            .find(&needle)
            .unwrap_or_else(|| panic!("{id} must exist in index.html"));
        let end = UI_INDEX_HTML[pos..].find('>').expect("tag must close") + pos;
        let tag = &UI_INDEX_HTML[pos..=end];
        assert!(
            tag.contains(expected_max),
            "{id} missing {expected_max}: {tag}"
        );
        assert!(
            tag.contains(expected_val),
            "{id} missing {expected_val}: {tag}"
        );
    }

    let fn_start = UI_APP_JS
        .find("function buildApiProviderCard(")
        .expect("buildApiProviderCard must exist");
    let fn_end = UI_APP_JS[fn_start..]
        .find("function patchApiProvidersGrid(")
        .expect("patchApiProvidersGrid must follow buildApiProviderCard")
        + fn_start;
    let body = &UI_APP_JS[fn_start..fn_end];
    assert!(
        !body.contains("el(\"label\""),
        "buildApiProviderCard must not emit orphan <label> elements without for="
    );
}
