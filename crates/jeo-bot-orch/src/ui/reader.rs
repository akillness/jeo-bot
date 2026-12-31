//! What the reader of an answer may see. The full path of a folder names the account of the owner
//! on this computer, so nobody but the owner gets one: every answer and every live event is written
//! to a `UiStream`, and that is where the folders go.

use super::once::Answer;
use super::{replace_folders, scrub_ui_text_with_workspaces};
use jeo_bot_store::BotHome;
use serde_json::Value;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::net::TcpStream;
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

/// The connection of one Web UI request, and whether its reader is shown folders.
pub(crate) struct UiStream<'a> {
    tcp: &'a TcpStream,
    home: &'a BotHome,
    hides_folders: bool,
    /// The answer, for a request that may come a second time.
    answer: RefCell<Option<Answer>>,
    keeps_answer: Cell<bool>,
}

impl<'a> UiStream<'a> {
    pub(super) fn new(tcp: &'a TcpStream, home: &'a BotHome, hides_folders: bool) -> Self {
        Self {
            tcp,
            home,
            hides_folders,
            answer: RefCell::new(None),
            keeps_answer: Cell::new(false),
        }
    }

    pub(super) fn keep_answer(&self) {
        self.keeps_answer.set(true);
    }

    pub(super) fn answered(&self, status: u16, reason: &str, body: &[u8]) {
        if self.keeps_answer.get() {
            *self.answer.borrow_mut() = Some(Answer {
                status,
                reason: reason.to_string(),
                body: body.to_vec(),
            });
        }
    }

    pub(super) fn take_answer(&self) -> Option<Answer> {
        self.answer.borrow_mut().take()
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

/// `text` for somebody who is not at this computer, for example for everybody in a channel.
pub(crate) fn without_folders(home: &BotHome, text: &str) -> String {
    folder_scrubber(home)(text)
}

/// `without_folders` for many texts: it reads the settings of every bot, but only once.
pub(super) fn folder_scrubber(home: &BotHome) -> impl Fn(&str) -> String {
    let folders = own_folders(home);
    move |text| scrub_ui_text_with_workspaces(text, &folders)
}

/// The folder of JeoBts and all folders that bots were given, also under the names that they have
/// without links. `replace_folders` knows the home folder of the account by itself.
fn own_folders(home: &BotHome) -> Vec<String> {
    let mut folders = vec![home.root.clone()];
    for bot in home.list_bots().unwrap_or_default() {
        let given = [Some(bot.workspace), bot.coding_workspace].into_iter();
        let given = given.flatten().chain(bot.skills_dirs.unwrap_or_default());
        folders.extend(given.map(PathBuf::from));
    }
    all_names(folders)
}

/// The home folder of the account, under all its names. Its last part is the account itself, so
/// `replace_home` writes `~` for the whole of it.
pub(super) fn account_homes() -> &'static [String] {
    static HOMES: OnceLock<Vec<String>> = OnceLock::new();
    HOMES.get_or_init(|| {
        let homes = ["HOME", "USERPROFILE"]
            .into_iter()
            .filter_map(std::env::var_os);
        all_names(homes.map(PathBuf::from).collect())
    })
}

fn all_names(mut folders: Vec<PathBuf>) -> Vec<String> {
    let real: Vec<PathBuf> = folders.iter().flat_map(std::fs::canonicalize).collect();
    folders.extend(real);
    folders.retain(|f| f.is_absolute() && names_something(f));
    let mut names: Vec<String> = folders
        .iter()
        .map(|f| {
            f.to_string_lossy()
                .trim_end_matches(['/', '\\'])
                .to_string()
        })
        .collect();
    names.sort_by_key(|f| std::cmp::Reverse(f.len()));
    names.dedup();
    names
}

/// `~` for each of `homes`, longest first, but not for the start of a longer name:
/// `/Users/mina` is no part of `/Users/minako`.
pub(super) fn replace_home(raw: &str, homes: &[String]) -> String {
    let mut out = raw.to_string();
    for home in homes {
        let mut from = 0;
        while let Some(at) = out[from..].find(home.as_str()).map(|at| from + at) {
            let mut after = out[at + home.len()..].chars();
            let goes_on = match after.next() {
                Some('.') => after.next().is_some_and(char::is_alphanumeric),
                next => next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-')),
            };
            if goes_on {
                from = at + home.len();
            } else {
                out.replace_range(at..at + home.len(), "~");
                from = at + 1;
            }
        }
    }
    out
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
    fn the_home_folder_never_shows_the_name_of_the_account() {
        let homes = ["/nfs/disk/mina", "/home/corp/mina"].map(String::from);
        for (text, shown) in [
            ("cannot open /home/corp/mina/a.txt", "cannot open ~/a.txt"),
            ("in /nfs/disk/mina.", "in ~."),
            (
                "PATH=/x:/home/corp/mina:/nfs/disk/mina/bin",
                "PATH=/x:~:~/bin",
            ),
            (r#"{"cwd":"/nfs/disk/mina"}"#, r#"{"cwd":"~"}"#),
            (
                "/nfs/disk/minako /nfs/disk/mina.kim /nfs/disk/mina-2/x /nfs/disk/mina_",
                "/nfs/disk/minako /nfs/disk/mina.kim /nfs/disk/mina-2/x /nfs/disk/mina_",
            ),
        ] {
            assert_eq!(replace_home(text, &homes), shown);
        }
    }

    #[test]
    fn a_home_folder_behind_a_link_is_known_under_both_names() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-orch-homes-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let real = base.join("disk/mina");
        std::fs::create_dir_all(&real).unwrap();
        #[cfg(unix)]
        {
            let link = base.join("mina");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let homes = all_names(vec![link.clone()]);
            for folder in [&link, &real.canonicalize().unwrap()] {
                assert_eq!(
                    replace_home(&format!("{}/x", folder.display()), &homes),
                    "~/x"
                );
            }
        }
        // The scrubber of the task answers uses them, whatever folders the task has.
        for home in account_homes() {
            assert_eq!(
                scrub_ui_text_with_workspaces(&format!("{home}/x"), &[]),
                "~/x"
            );
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn short_folders_do_not_eat_other_texts() {
        for (folder, counts) in [("/", false), ("/srv", false), ("/Users/mina", true)] {
            assert_eq!(names_something(Path::new(folder)), counts, "{folder}");
        }
    }
}
