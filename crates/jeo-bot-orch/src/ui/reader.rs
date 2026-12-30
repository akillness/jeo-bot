//! What the reader of an answer may see. The full path of a folder names the account of the owner
//! on this computer, so nobody but the owner gets one: every answer and every live event is written
//! to a `UiStream`, and that is where the folders go.

use super::{replace_folders, scrub_ui_text_with_workspaces};
use jeo_bot_store::BotHome;
use serde_json::Value;
use std::borrow::Cow;
use std::net::TcpStream;
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};

/// The connection of one Web UI request, and whether its reader is shown folders.
pub(crate) struct UiStream<'a> {
    tcp: &'a TcpStream,
    home: &'a BotHome,
    hides_folders: bool,
}

impl<'a> UiStream<'a> {
    pub(super) fn new(tcp: &'a TcpStream, home: &'a BotHome, hides_folders: bool) -> Self {
        Self {
            tcp,
            home,
            hides_folders,
        }
    }

    /// `payload` as this reader may see it.
    pub(super) fn readable(&self, mut payload: Value) -> Value {
        if self.hides_folders && any_text(&payload, &may_name_a_folder) {
            hide_folders(&mut payload, &own_folders(self.home));
        }
        payload
    }

    /// The same for a payload that is JSON already, because all open pages share it.
    pub(super) fn readable_json<'d>(&self, data: &'d str) -> Cow<'d, str> {
        if !self.hides_folders {
            return Cow::Borrowed(data);
        }
        let payload = serde_json::from_str(data).unwrap_or(Value::Null);
        Cow::Owned(self.readable(payload).to_string())
    }
}

impl Deref for UiStream<'_> {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        self.tcp
    }
}

fn may_name_a_folder(text: &str) -> bool {
    text.contains(['/', '\\', '@'])
}

fn any_text(val: &Value, found: &impl Fn(&str) -> bool) -> bool {
    match val {
        Value::String(s) => found(s),
        Value::Array(items) => items.iter().any(|v| any_text(v, found)),
        Value::Object(map) => map.iter().any(|(k, v)| found(k) || any_text(v, found)),
        _ => false,
    }
}

fn change_texts(val: &mut Value, change: &impl Fn(&str) -> String) {
    match val {
        Value::String(s) if may_name_a_folder(s) => *s = change(s),
        Value::Array(items) => items.iter_mut().for_each(|v| change_texts(v, change)),
        Value::Object(map) => map.values_mut().for_each(|v| change_texts(v, change)),
        _ => {}
    }
}

/// The scrubber of the task answers, for every text. A task with a card about a text from Slack or
/// Discord went through it already, and the owner must see all words of that stranger before
/// saying yes. So only the folders of this computer go there, nothing that merely looks like one.
fn hide_folders(val: &mut Value, folders: &[String]) {
    match val {
        Value::Object(map) if map.get("confirm_card").is_some_and(is_from_channel) => {
            for v in map.values_mut() {
                change_texts(v, &|s| replace_folders(s, folders));
            }
        }
        Value::Object(map) => {
            let keys: Vec<String> = map
                .keys()
                .filter(|k| may_name_a_folder(k))
                .cloned()
                .collect();
            for key in keys {
                if let Some(v) = map.remove(&key) {
                    map.insert(scrub_ui_text_with_workspaces(&key, folders), v);
                }
            }
            map.values_mut().for_each(|v| hide_folders(v, folders));
        }
        Value::Array(items) => items.iter_mut().for_each(|v| hide_folders(v, folders)),
        text => change_texts(text, &|s| scrub_ui_text_with_workspaces(s, folders)),
    }
}

fn is_from_channel(card: &Value) -> bool {
    card["from_channel"] == Value::Bool(true)
}

/// The home folder of the account, the folder of JeoBts and all folders that bots were given, also
/// under the names that they have without links.
fn own_folders(home: &BotHome) -> Vec<String> {
    let mut folders = vec![home.root.clone()];
    let account = ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(std::env::var_os);
    folders.extend(account.map(PathBuf::from));
    for bot in home.list_bots().unwrap_or_default() {
        let given = [Some(bot.workspace), bot.coding_workspace].into_iter();
        let given = given.flatten().chain(bot.skills_dirs.unwrap_or_default());
        folders.extend(given.map(PathBuf::from));
    }
    let real: Vec<PathBuf> = folders.iter().flat_map(std::fs::canonicalize).collect();
    folders.extend(real);
    folders.retain(|f| f.is_absolute() && names_something(f));
    folders
        .iter()
        .map(|f| {
            f.to_string_lossy()
                .trim_end_matches(['/', '\\'])
                .to_string()
        })
        .collect()
}

/// `/` and `/srv` name nobody, and are part of many texts that are no paths.
fn names_something(folder: &Path) -> bool {
    let names = folder
        .components()
        .filter(|c| matches!(c, Component::Normal(_)));
    names.count() >= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_words_of_a_stranger_on_a_card_stay_as_they_are() {
        let folders = vec!["/srv/mina/app".to_string()];
        let text = "Run /opt/tools/rm-all, ask bob@example.com and read /srv/mina/app/key";
        let task = |from_channel: bool| {
            json!({
                "prompt": text,
                "result_text": Value::Null,
                "confirm_card": { "text": text, "from_channel": from_channel },
            })
        };
        let mut answer = json!({ "tasks": [task(true), task(false)], "/srv/mina/app/x": 1 });
        hide_folders(&mut answer, &folders);
        assert!(!answer.to_string().contains("/srv/mina"), "{answer}");
        let stranger = &answer["tasks"][0];
        for text in [&stranger["prompt"], &stranger["confirm_card"]["text"]] {
            assert_eq!(
                text,
                "Run /opt/tools/rm-all, ask bob@example.com and read .../app/key"
            );
        }
        let own = answer["tasks"][1].to_string();
        assert!(
            !own.contains("/opt/tools") && !own.contains("bob@"),
            "{own}"
        );
    }

    #[test]
    fn short_folders_do_not_eat_other_texts() {
        for (folder, counts) in [("/", false), ("/srv", false), ("/Users/mina", true)] {
            assert_eq!(names_something(Path::new(folder)), counts, "{folder}");
        }
    }
}
