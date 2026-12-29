//! Code-enforced read-only Look-Around runner & suggestions store.
//! Executes allowlisted commands strictly via `Command::new(prog).args(&argv)` (never `/bin/sh -c`).

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    build_minimal_subprocess_env, redact_secrets, validate_bot_suggestion,
    validate_look_around_command, validate_look_around_config, SUGGESTION_DEFAULT_SHOWN,
    SUGGESTION_MAX_PER_RUN,
};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::{BotSuggestion, BotSuggestionStatus, LookAroundConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookAroundRunReport {
    pub bot_slug: String,
    pub commands_run: usize,
    pub commands_refused: Vec<String>,
    pub suggestions_created: Vec<BotSuggestion>,
}

impl BotOrchestrator {
    pub fn look_around_show(&self, bot_slug: &str) -> Result<LookAroundConfig, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let db = self.home.open_db()?;
        Ok(db.get_look_around_config(bot_slug)?)
    }

    pub fn look_around_set(
        &self,
        bot_slug: &str,
        cfg: &LookAroundConfig,
    ) -> Result<LookAroundConfig, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        validate_look_around_config(cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let db = self.home.open_db()?;
        db.set_look_around_config(bot_slug, cfg)?;
        Ok(cfg.clone())
    }

    pub fn look_around_run(
        &self,
        bot_slug: &str,
        extra_commands: &[String],
        dry_run: bool,
    ) -> Result<LookAroundRunReport, BotsError> {
        let bot = self.show_bot(bot_slug)?;
        let cfg = self.look_around_show(bot_slug)?;
        let mut cmds = cfg.commands.clone();
        cmds.extend(extra_commands.iter().cloned());
        if cmds.is_empty() {
            cmds.push("jeo-bot item list --json".to_string());
        }

        let mut commands_run = 0usize;
        let mut commands_refused = Vec::new();
        let mut suggestions_created = Vec::new();
        let base_env: BTreeMap<String, String> = std::env::vars().collect();
        let child_env = build_minimal_subprocess_env(&base_env);
        let db = self.home.open_db()?;

        for raw_cmd in cmds {
            let argv = match validate_look_around_command(&raw_cmd) {
                Ok(v) => v,
                Err(e) => {
                    commands_refused.push(format!("{raw_cmd}: {e}"));
                    continue;
                }
            };
            commands_run += 1;
            if suggestions_created.len() >= SUGGESTION_MAX_PER_RUN {
                continue;
            }
            let summary = if dry_run {
                format!("dry-run read-only scan: {}", argv.join(" "))
            } else {
                let mut c = Command::new(&argv[0]);
                c.args(&argv[1..])
                    .env_clear()
                    .envs(&child_env)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                if std::path::Path::new(&bot.workspace).is_dir() {
                    c.current_dir(&bot.workspace);
                }
                match c.output() {
                    Ok(out) => {
                        let txt = String::from_utf8_lossy(&out.stdout);
                        let trimmed = redact_secrets(txt.trim()).text;
                        let snippet: String = trimmed.chars().take(240).collect();
                        if snippet.is_empty() {
                            format!("Completed read-only check: {}", argv.join(" "))
                        } else {
                            snippet
                        }
                    }
                    Err(e) => format!("Read-only check unavailable ({}): {e}", argv[0]),
                }
            };
            let title: String = format!("Review: {}", argv[..argv.len().min(3)].join(" "))
                .chars()
                .take(80)
                .collect();
            let why: String = summary.chars().take(400).collect();
            let ask: String = format!(
                "Follow up on read-only observation from `{}`{}",
                argv.join(" "),
                if cfg.focus.trim().is_empty() {
                    String::new()
                } else {
                    format!(" (focus: {})", cfg.focus.trim())
                }
            )
            .chars()
            .take(2000)
            .collect();
            if validate_bot_suggestion(&title, &why, &ask).is_ok() {
                let ts = now_iso();
                let s = BotSuggestion {
                    id: format!("sug_{}", random_hex(6).unwrap_or_else(|_| "000000".into())),
                    bot_slug: bot_slug.to_string(),
                    source: argv[0].clone(),
                    title,
                    why,
                    ask,
                    status: BotSuggestionStatus::Pending,
                    created_at: ts.clone(),
                    updated_at: ts,
                };
                db.insert_bot_suggestion(&s)?;
                suggestions_created.push(s);
            }
        }

        Ok(LookAroundRunReport {
            bot_slug: bot_slug.to_string(),
            commands_run,
            commands_refused,
            suggestions_created,
        })
    }

    pub fn suggestions_list(
        &self,
        bot_slug: Option<&str>,
        status: Option<BotSuggestionStatus>,
        show_all: bool,
    ) -> Result<(Vec<BotSuggestion>, usize), BotsError> {
        let db = self.home.open_db()?;
        let all = db.list_bot_suggestions(bot_slug, status, 200)?;
        let total = all.len();
        let shown = if show_all {
            all
        } else {
            all.into_iter().take(SUGGESTION_DEFAULT_SHOWN).collect()
        };
        Ok((shown, total))
    }

    pub fn suggestion_set_status(
        &self,
        id: &str,
        status: BotSuggestionStatus,
    ) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.update_bot_suggestion_status(id, status)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::{AccessMode, LookAroundCadence};

    #[test]
    fn look_around_blocks_injection_and_persists_suggestions() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-la-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        orch.create_bot(CreateBotParams {
            name: "Scout".into(),
            slug: Some("scout".into()),
            description: Some("la".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();

        let cfg = LookAroundConfig {
            on: true,
            every: LookAroundCadence::TwiceDaily,
            weekdays_only: true,
            focus: "Check PRs".into(),
            commands: vec!["git status".into()],
        };
        orch.look_around_set("scout", &cfg).unwrap();
        assert_eq!(orch.look_around_show("scout").unwrap().focus, "Check PRs");

        // Unsafe shell command refused
        let rep = orch
            .look_around_run(
                "scout",
                &[
                    "git status | sh".into(),
                    "gh pr list -X POST".into(),
                    "jeo-bot bot list --json".into(),
                    "jeo-bot item list --json".into(),
                    "jeo-bot worktree ps --json".into(),
                    "jeo-bot webhooks list --json".into(),
                ],
                true,
            )
            .unwrap();
        assert_eq!(rep.commands_refused.len(), 2);
        assert_eq!(rep.suggestions_created.len(), 5);
        let (shown, total) = orch.suggestions_list(Some("scout"), None, false).unwrap();
        assert_eq!(shown.len(), 3);
        assert_eq!(total, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
