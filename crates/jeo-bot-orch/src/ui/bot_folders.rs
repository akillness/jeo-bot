//! The two folders of a bot in the editor: the working folder (`workspace`) and the coding folder
//! (`coding_workspace`). Only the owner at this computer sees the paths and may change them;
//! `hosting::remote_may_post` refuses the route for everybody else.

use super::{contains_active_token, parse_optional_opt_string_field};
use jeo_bot_bots::BotsError;
use jeo_bot_policy::{validate_coding_workspace_path, PolicyGateError};
use jeo_bot_store::{BotHome, StoreError};
use jeo_bot_types::{AccessMode, BotConfig};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const WORKING: &str = "workspace";
const CODING: &str = "coding_workspace";

/// Why a folder was not taken. The page has a sentence for each `reason`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FolderError {
    field: &'static str,
    reason: &'static str,
}

impl FolderError {
    pub(crate) fn status(&self) -> (u16, &'static str) {
        match self.reason {
            "full_access" => (403, "Forbidden"),
            _ => (400, "Bad Request"),
        }
    }

    pub(crate) fn payload(&self) -> Value {
        let text = match self.reason {
            "full_access" => {
                "the folders of a full-access bot can only be changed on the command line: jbs edit <slug> --workspace <dir> --coding-workspace <dir>"
            }
            "relative" => "write the whole path, starting with / or ~/",
            "missing" => "this folder does not exist",
            "not_a_folder" => "this is a file, not a folder",
            "empty" => "a bot needs a working folder",
            "token" => "active_ui_token_not_allowed",
            "type" => "a folder must be a text",
            _ => {
                "this folder is protected. Home folders, hidden folders, ~/Library, system folders and the folders of JeoBts are refused"
            }
        };
        json!({ "error": text, "field": self.field, "reason": self.reason })
    }
}

/// The folder changes of one request. A field that is absent stays as it is.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct FolderEdit {
    pub(crate) workspace: Option<PathBuf>,
    /// An empty text clears the coding folder; the bot then codes in its working folder.
    pub(crate) coding_workspace: Option<String>,
}

pub(crate) fn parse(
    home: &BotHome,
    obj: &Value,
    existing: &BotConfig,
    server_token: &str,
) -> Result<FolderEdit, FolderError> {
    let read = |field: &'static str| -> Result<Option<Option<PathBuf>>, FolderError> {
        let refuse = |reason| Err(FolderError { field, reason });
        let raw = match obj.get(field) {
            None => return Ok(None),
            Some(Value::String(s)) if contains_active_token(s, server_token) => {
                return refuse("token")
            }
            Some(_) => match parse_optional_opt_string_field(obj, field, server_token) {
                Ok(text) => text.flatten(),
                Err(_) => return refuse("type"),
            },
        };
        // A full-access bot may work without asking in its stored folder.
        if existing.access_mode == AccessMode::Full {
            return refuse("full_access");
        }
        let Some(raw) = raw else {
            return Ok(Some(None));
        };
        match checked(home, &raw) {
            Ok(path) => Ok(Some(Some(path))),
            Err(reason) => refuse(reason),
        }
    };
    let workspace = match read(WORKING)? {
        Some(None) => {
            return Err(FolderError {
                field: WORKING,
                reason: "empty",
            })
        }
        other => other.flatten(),
    };
    let coding_workspace = read(CODING)?.map(|path| {
        path.map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    Ok(FolderEdit {
        workspace,
        coding_workspace,
    })
}

/// The real path of a folder the bot may work in. Both fields go through the check for coding
/// folders, because a bot without a coding folder codes in its working folder. Links are
/// followed first, so a link to a protected folder is refused like the folder itself.
fn checked(home: &BotHome, raw: &str) -> Result<PathBuf, &'static str> {
    let path = whole_path(raw, user_home().as_deref()).ok_or("relative")?;
    match std::fs::metadata(&path) {
        Err(_) => return Err("missing"),
        Ok(meta) if !meta.is_dir() => return Err("not_a_folder"),
        Ok(_) => {}
    }
    allowed(home, &path).ok_or("protected")
}

fn allowed(home: &BotHome, path: &Path) -> Option<PathBuf> {
    let forbidden = home.forbidden_roots();
    let forbidden: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
    validate_coding_workspace_path(path, &forbidden).ok()
}

pub(super) fn user_home() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    set("HOME")
        .or_else(|| set("USERPROFILE"))
        .map(PathBuf::from)
}

/// `~` is spelled out here, because no shell does it for a text from the page.
pub(super) fn whole_path(raw: &str, user_home: Option<&Path>) -> Option<PathBuf> {
    let raw = raw.trim();
    let path = match raw.strip_prefix('~') {
        Some("") => user_home?.to_path_buf(),
        Some(rest) => user_home?.join(rest.strip_prefix(['/', '\\'])?.trim_start_matches('/')),
        None => PathBuf::from(raw),
    };
    path.is_absolute().then_some(path)
}

/// A folder as it was typed on the page, with `~/` spelled out. What is no whole path stays as it
/// is and fails the check that follows.
pub(super) fn typed_folder(raw: &str) -> String {
    whole_path(raw, user_home().as_deref())
        .map_or_else(|| raw.to_string(), |p| p.to_string_lossy().into_owned())
}

/// Why this bot cannot change files where it works now. `none`: it has no project folder, for
/// example a starter bot, whose working folder lies in a hidden folder. `gone`: the folder it was
/// given cannot be used, for example because it was renamed.
pub(crate) fn coding_folder_gap(home: &BotHome, bot: &BotConfig) -> Option<&'static str> {
    if bot.coding_workspace.is_some() {
        return folder_problem(home, bot, CODING).map(|_| "gone");
    }
    if folder_problem(home, bot, WORKING).is_some() {
        return Some("gone");
    }
    allowed(home, Path::new(&bot.workspace))
        .is_none()
        .then_some("none")
}

/// What is wrong with a stored folder. The working folder may be a protected one: the bot chats
/// there, but does not change files.
fn folder_problem(home: &BotHome, bot: &BotConfig, field: &str) -> Option<&'static str> {
    let folder = match field {
        CODING => bot.coding_workspace.as_deref()?,
        _ => &bot.workspace,
    };
    let reason = checked(home, folder).err()?;
    (field == CODING || reason != "protected").then_some(reason)
}

/// What the editor shows. `null` for a remote caller: the paths of this computer stay here.
pub(crate) fn for_editor(home: &BotHome, bot: &BotConfig, is_owner: bool) -> Value {
    if !is_owner {
        return Value::Null;
    }
    json!({
        WORKING: shown(&bot.workspace),
        CODING: bot.coding_workspace.as_deref().map(shown),
        "gap": coding_folder_gap(home, bot),
        "problems": {
            WORKING: folder_problem(home, bot, WORKING),
            CODING: folder_problem(home, bot, CODING),
        },
        "locked": bot.access_mode == AccessMode::Full,
    })
}

/// `~/...` inside the home folder, otherwise the whole path. Both can be typed again.
fn shown(folder: &str) -> String {
    let home = user_home();
    // Stored folders are real paths, the home folder may be reached through a link.
    let real = home.as_ref().and_then(|h| std::fs::canonicalize(h).ok());
    home.iter()
        .chain(&real)
        .find_map(|h| Path::new(folder).strip_prefix(h).ok())
        .map_or_else(
            || folder.to_string(),
            |rest| format!("~/{}", rest.display()),
        )
}

/// Saving a bot checks the stored folders again. If one is gone, say so at the field.
pub(crate) fn stored_folder_error(home: &BotHome, slug: &str, err: &BotsError) -> Option<Value> {
    if !matches!(
        err,
        BotsError::Store(StoreError::Policy(PolicyGateError::InvalidWorkspace(_)))
    ) {
        return None;
    }
    let gone = !Path::new(&home.load_bot(slug).ok()?.workspace).is_dir();
    let error = FolderError {
        field: WORKING,
        reason: if gone { "missing" } else { "protected" },
    };
    Some(error.payload())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_path_must_be_whole() {
        let home = Path::new("/home/mina");
        let whole = |raw: &str| whole_path(raw, Some(home));
        assert_eq!(whole("~"), Some(home.to_path_buf()));
        assert_eq!(whole(" ~/projects/app "), Some(home.join("projects/app")));
        assert_eq!(whole("/srv/app"), Some(PathBuf::from("/srv/app")));
        // `join` would leave the home folder for a second slash.
        assert_eq!(whole("~//etc"), Some(home.join("etc")));
        for raw in ["", "projects/app", "./app", "~tom/app", "../app"] {
            assert_eq!(whole(raw), None, "{raw:?}");
        }
        assert_eq!(whole_path("~/app", None), None);
    }
}
