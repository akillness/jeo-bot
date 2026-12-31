//! Messages of the program that lead to a page of the Web UI name it as the page itself does.

use super::*;
use jeo_bot_ai::AiError;
use std::path::Path;

/// Names that the page had once.
const OLD: [&str; 4] = [
    "Providers & JEV",
    "프로바이더 · JEV",
    "Devices & hosting",
    "기기 · 호스팅",
];

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() && name != "tests" {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn messages_name_the_pages_as_the_page_does() {
    let page_says = |key: &str, words: &str| {
        let line = format!("      {key}: \"{words}\",");
        assert!(UI_APP_JS.contains(&line), "{line}");
    };
    for (key, en, ko) in [
        ("navSettings", "Settings", "설정"),
        ("navPhone", "Use on your phone", "휴대폰에서 쓰기"),
        ("pageAi", "AI accounts", "AI 계정"),
        ("pageHosting", "Other ways to connect", "다른 연결 방법"),
    ] {
        page_says(key, en);
        page_says(key, ko);
    }
    for error in [
        AiError::NoProviderConfigured(String::new()),
        AiError::NotRouted("codex-cli"),
    ] {
        let error = error.to_string();
        assert!(error.contains("Settings > AI accounts"), "{error}");
    }
    assert!(hosting::NO_PUBLIC_ADDRESS
        .contains("\"Use on your phone\", then \"Other ways to connect\""));
}

#[test]
fn no_message_uses_an_old_name_of_a_page() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for krate in std::fs::read_dir(crates).unwrap().flatten() {
        let src = krate.path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    assert!(files.len() > 50, "{} files", files.len());
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for name in OLD {
            assert!(!text.contains(name), "{} in {}", name, file.display());
        }
    }
}
