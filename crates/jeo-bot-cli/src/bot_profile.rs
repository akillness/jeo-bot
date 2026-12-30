//! `--avatar`, `--soul-file` and `--clear` of `jbs create` and `jbs edit`.

use crate::{flag_value, flag_values};
use jeo_bot_bots::EditBotParams;
use jeo_bot_policy::validate_bot_avatar;
use jeo_bot_store::MAX_SOUL_BYTES;
use jeo_bot_types::BOT_AVATAR_IDS;
use std::fs;

const CLEARABLE: &str = "avatar, tools, skills, skills-dirs, provider, agent, role";

/// The picture for `--avatar`, checked before anything is saved.
pub fn avatar(args: &[String]) -> Result<Option<String>, String> {
    let Some(id) = flag_value(args, "--avatar") else {
        return Ok(None);
    };
    let id = id.trim();
    validate_bot_avatar(id)
        .map_err(|_| format!("--avatar takes one of: {}", BOT_AVATAR_IDS.join(", ")))?;
    Ok(Some(id.to_string()))
}

/// The text of the file named by `--soul-file`.
pub fn soul(args: &[String]) -> Result<Option<String>, String> {
    let Some(path) = flag_value(args, "--soul-file") else {
        return Ok(None);
    };
    let failed = |e| format!("cannot read the file for --soul-file: {e}");
    let size = fs::metadata(&path).map_err(failed)?.len();
    if size > MAX_SOUL_BYTES as u64 {
        return Err(format!(
            "the file for --soul-file is larger than {} KiB",
            MAX_SOUL_BYTES / 1024
        ));
    }
    let soul = fs::read_to_string(&path).map_err(failed)?;
    if soul.trim().is_empty() {
        return Err("the file for --soul-file is empty".to_string());
    }
    Ok(Some(soul))
}

/// The part of an edit that comes from `--avatar`, `--soul-file` and `--clear a,b`.
pub fn edits(args: &[String]) -> Result<EditBotParams, String> {
    let mut edit = EditBotParams {
        avatar: avatar(args)?.map(Some),
        soul: soul(args)?,
        ..EditBotParams::default()
    };
    let lists = flag_values(args, "--clear");
    for name in lists.iter().flat_map(|l| l.split(',')).map(str::trim) {
        match name {
            "avatar" => edit.avatar = Some(None),
            "tools" => edit.clear_tools_allow = true,
            "skills" => edit.clear_skills_allow = true,
            "skills-dirs" => edit.clear_skills_dirs = true,
            "provider" => edit.clear_provider = true,
            "agent" => edit.clear_agent = true,
            "role" => edit.clear_role = true,
            _ => return Err(format!("--clear takes any of: {CLEARABLE}")),
        }
        let flag = match name {
            "skills-dirs" => "--skills-dir".to_string(),
            _ => format!("--{name}"),
        };
        if flag_value(args, &flag).is_some() {
            return Err(format!("use either {flag} or --clear {name}"));
        }
    }
    Ok(edit)
}
