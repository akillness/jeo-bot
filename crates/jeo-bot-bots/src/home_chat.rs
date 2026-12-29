//! Per-person Home Chat isolation (`(bot_slug, person_id)`).
//! Refuses `new-chat` when caller is not the owner of that Home Chat.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::BotHomeChat;

impl BotOrchestrator {
    pub fn home_chat_new(
        &self,
        bot_slug: &str,
        person_id: &str,
        caller_actor: &str,
        title: Option<&str>,
    ) -> Result<BotHomeChat, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let person = person_id.trim();
        let actor = caller_actor.trim();
        if person.is_empty() {
            return Err(BotsError::InvalidArg("person_id must not be empty".into()));
        }
        // Strictly refuse non-owners of that Home Chat.
        if !actor.eq_ignore_ascii_case(person) {
            return Err(BotsError::InvalidArg(format!(
                "not_home_chat_owner: caller '{actor}' cannot reset Home Chat owned by '{person}'"
            )));
        }
        let ts = now_iso();
        let chat = BotHomeChat {
            id: format!(
                "hchat_{}",
                random_hex(6).unwrap_or_else(|_| "000000".into())
            ),
            bot_slug: bot_slug.to_string(),
            person_id: person.to_string(),
            title: title
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Home Chat")
                .to_string(),
            is_active: true,
            created_by: actor.to_string(),
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.insert_bot_home_chat(&chat)?;
        Ok(chat)
    }

    pub fn home_chat_list(
        &self,
        bot_slug: Option<&str>,
        person_id: Option<&str>,
        include_all: bool,
    ) -> Result<Vec<BotHomeChat>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_bot_home_chats(bot_slug, person_id, include_all)?)
    }

    /// M22: Caller-scoped home chat listing. Non-owners cannot view other people's chats or `--all`.
    pub fn home_chat_list_for_caller(
        &self,
        bot_slug: Option<&str>,
        authenticated_caller: &str,
        requested_person: Option<&str>,
        include_all: bool,
    ) -> Result<Vec<BotHomeChat>, BotsError> {
        let caller = authenticated_caller.trim();
        let is_owner = caller.eq_ignore_ascii_case("owner");
        if !is_owner {
            if include_all {
                return Err(BotsError::InvalidArg(
                    "not_authorized: only owner may list --all home chats".into(),
                ));
            }
            if let Some(rp) = requested_person.map(str::trim).filter(|s| !s.is_empty()) {
                if !rp.eq_ignore_ascii_case(caller) {
                    return Err(BotsError::InvalidArg(format!(
                        "not_authorized: caller '{caller}' cannot view home chats for '{rp}'"
                    )));
                }
            }
            return self.home_chat_list(bot_slug, Some(caller), false);
        }
        if include_all {
            self.home_chat_list(bot_slug, requested_person, true)
        } else {
            self.home_chat_list(bot_slug, requested_person.or(Some("owner")), false)
        }
    }

    pub fn home_chat_get(&self, id: &str) -> Result<Option<BotHomeChat>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.get_bot_home_chat(id)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::AccessMode;

    #[test]
    fn home_chat_isolates_people_and_refuses_non_owner_reset() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-hc-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        orch.create_bot(CreateBotParams {
            name: "Buddy".into(),
            slug: Some("buddy".into()),
            description: Some("hc".into()),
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

        let owner_chat = orch
            .home_chat_new("buddy", "owner", "owner", Some("Owner main"))
            .unwrap();
        let alice_chat = orch
            .home_chat_new("buddy", "alice", "alice", Some("Alice main"))
            .unwrap();
        assert_ne!(owner_chat.id, alice_chat.id);
        // Non-owner cannot reset owner's Home Chat
        assert!(orch
            .home_chat_new("buddy", "owner", "alice", Some("Hijack"))
            .is_err());

        let owner_list = orch
            .home_chat_list(Some("buddy"), Some("owner"), false)
            .unwrap();
        assert_eq!(owner_list.len(), 1);
        assert_eq!(owner_list[0].id, owner_chat.id);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
