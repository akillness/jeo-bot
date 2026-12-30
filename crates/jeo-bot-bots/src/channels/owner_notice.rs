//! Tell the owner early why a channel cannot answer.
//!
//! Strangers write in a channel, so its bot may only use an AI that answers without tools
//! (see `jeo_bot_ai::agent_has_toolless_chat`). The engine refuses the others when a message
//! arrives. This check says the same while the channel is set up; it never blocks anything.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_ai::{chat_provider_allowed, AiError};
use jeo_bot_types::{AgentRole, ChannelConfig, CliAgentKind, LoginRouterSnapshot, RequestOrigin};
use serde::Serialize;

/// Why a bot of a channel cannot answer there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelProblem {
    /// `agent_not_allowed` (the bot is set to it), `routes_not_allowed` (all it could choose
    /// from) or `no_provider`.
    pub code: &'static str,
    pub bot: String,
    /// The agents that may not answer strangers, for example `codex`.
    pub agents: Vec<String>,
}

impl ChannelProblem {
    /// What is wrong and what to do, for the terminal.
    pub fn text(&self, channel: &str) -> String {
        let bot = &self.bot;
        let agents = self.agents.join(", ");
        let why = match self.code {
            "no_provider" => {
                return format!(
                    "@{bot} cannot answer in channel '{channel}' yet, because no AI is connected. Connect one: jbs setup"
                )
            }
            "agent_not_allowed" => format!("it is set to {agents}"),
            _ => format!("the only agents it can use are: {agents}"),
        };
        format!(
            "@{bot} cannot answer in channel '{channel}': {why}. Such an agent can read files on this computer, so strangers may not use it. Allowed are claude, pi, jeo and API providers. Change the bot: jbs edit {bot} --agent claude"
        )
    }
}

impl BotOrchestrator {
    /// The first bot of this channel that cannot answer, or `None`. In a room, every member
    /// can be asked. Fast enough for a page: who is signed in comes from the last check.
    pub fn channel_problem(&self, channel: &ChannelConfig) -> Option<ChannelProblem> {
        let last = || Some(chat_agents(&*self.runtime_hub().team.last_logins()?));
        self.find_problem(channel, super::has_any_provider_env(), &last)
    }

    /// The same for the terminal: looks up who is signed in when that matters.
    pub fn channel_problem_now(&self, channel: &ChannelConfig) -> Option<ChannelProblem> {
        let now = || Some(chat_agents(&self.auth_status(false, None)));
        self.find_problem(channel, super::has_any_provider_env(), &now)
    }

    fn find_problem(
        &self,
        channel: &ChannelConfig,
        has_env: bool,
        signed_in: SignedIn,
    ) -> Option<ChannelProblem> {
        let mut bots = vec![channel.bot_slug.clone()];
        if let Some(room) = channel.room_id.as_deref() {
            let room = self.home.open_db().and_then(|db| db.get_room(room)).ok();
            bots.extend(room.into_iter().flat_map(|r| r.members));
        }
        bots.into_iter().find_map(|bot_slug| {
            let asked = ChannelConfig {
                bot_slug,
                ..channel.clone()
            };
            self.bot_problem(&asked, has_env, signed_in)
        })
    }

    /// The channels of a bot that cannot answer, each with its reason.
    pub fn channel_problems_of_bot(&self, slug: &str) -> Vec<(String, ChannelProblem)> {
        let channels = self
            .home
            .open_db()
            .and_then(|db| db.list_channels(None))
            .unwrap_or_default();
        channels
            .iter()
            .filter_map(|ch| Some((ch.name.clone(), self.channel_problem_now(ch)?)))
            .filter(|(_, problem)| problem.bot == slug)
            .collect()
    }

    fn bot_problem(
        &self,
        channel: &ChannelConfig,
        has_env: bool,
        signed_in: SignedIn,
    ) -> Option<ChannelProblem> {
        let problem = |code, agents| {
            Some(ChannelProblem {
                code,
                bot: channel.bot_slug.clone(),
                agents,
            })
        };
        match self.validate_channel_live_provider(channel, has_env) {
            Err(BotsError::Ai(AiError::ToollessChatRequired { provider, .. })) => {
                return problem("agent_not_allowed", vec![agent_name(provider)])
            }
            Err(BotsError::Ai(AiError::NoProviderConfigured(_))) => {
                // Signed webhooks need a route or an API key in the environment.
                if channel.signing_secret_env.is_some() || channel.public_key_env.is_some() {
                    return problem("no_provider", Vec::new());
                }
                let saved = self.home.load_provider_credentials().unwrap_or_default();
                if saved.providers.values().any(|p| p.enabled) {
                    return None;
                }
                // While polling, the bot takes an agent that is signed in.
                return match refused_ones(signed_in()?.iter().map(|a| a.provider_name())) {
                    Err(()) => None,
                    Ok(none) if none.is_empty() => problem("no_provider", none),
                    Ok(refused) => problem("routes_not_allowed", refused),
                };
            }
            Err(BotsError::Ai(_)) => return problem("no_provider", Vec::new()),
            // The bot or its settings cannot be read. Other places report that.
            Err(_) => return None,
            Ok(()) => {}
        }
        let bot = self.home.load_bot(&channel.bot_slug).ok()?;
        // A coding bot outside a room only asks the owner, so no agent starts. A bot that is
        // set to one AI does not look at the routes.
        let only_asks = bot.role == Some(AgentRole::Coding) && channel.room_id.is_none();
        if only_asks || bot.provider.as_deref().is_some_and(|p| p != "router") {
            return None;
        }
        let routes = self.home.load_router_config().ok().flatten()?.routes;
        let enabled = routes.iter().filter(|r| r.enabled);
        match refused_ones(enabled.map(|r| r.provider.as_str())) {
            Ok(refused) if !refused.is_empty() => problem("routes_not_allowed", refused),
            _ => None,
        }
    }
}

/// The agents that are signed in and can chat, or `None` when nobody has looked yet.
type SignedIn<'a> = &'a dyn Fn() -> Option<Vec<CliAgentKind>>;

fn chat_agents(logins: &LoginRouterSnapshot) -> Vec<CliAgentKind> {
    let ready = logins
        .agents
        .iter()
        .filter(|a| a.logged_in && a.supports_chat);
    ready.map(|a| a.agent).collect()
}

/// The names of these providers, or an error when a stranger may reach one of them.
fn refused_ones<'a>(providers: impl Iterator<Item = &'a str>) -> Result<Vec<String>, ()> {
    let mut refused = Vec::new();
    for provider in providers {
        if chat_provider_allowed(RequestOrigin::Channel, provider) {
            return Err(());
        }
        let name = agent_name(provider);
        if !refused.contains(&name) {
            refused.push(name);
        }
    }
    Ok(refused)
}

/// `codex-cli` -> `codex`, the name that `jbs edit --agent` takes.
fn agent_name(provider: &str) -> String {
    match CliAgentKind::from_provider_name(provider) {
        Some(agent) => agent.as_str().to_string(),
        None => provider.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::tests::setup_orch;
    use crate::{AddChannelParams, CreateBotParams, EditBotParams, UpdateChannelParams};
    use jeo_bot_types::{AccessMode, ChannelKind, RouterConfig};

    fn add(orch: &BotOrchestrator, room_id: Option<String>) -> ChannelConfig {
        let params = AddChannelParams {
            name: "news".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id,
            webhook_env: None,
            token_env: Some("TEST_NOTICE_TOKEN".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: Some("C777777".into()),
            allowed_channels: Vec::new(),
            allowed_users: Vec::new(),
            require_mention: false,
        };
        orch.channel_add(params).unwrap().channel
    }

    fn give(orch: &BotOrchestrator, bot: &str, provider: &str) {
        let edit = EditBotParams {
            provider: Some(provider.into()),
            ..Default::default()
        };
        orch.edit_bot(bot, edit).unwrap();
    }

    fn routes(orch: &BotOrchestrator, providers: &[&str]) {
        let routes = providers
            .iter()
            .map(|p| jeo_bot_ai::default_route_for_provider(p).unwrap())
            .map(|r| jeo_bot_types::ProviderRouteEntry { enabled: true, ..r })
            .collect();
        let cfg = RouterConfig {
            routes,
            ..Default::default()
        };
        orch.home.save_router_config(&cfg).unwrap();
    }

    /// The problem while these agents are signed in and no key is in the environment.
    fn check(
        orch: &BotOrchestrator,
        channel: &ChannelConfig,
        signed_in: &[CliAgentKind],
    ) -> Option<ChannelProblem> {
        orch.find_problem(channel, false, &|| Some(signed_in.to_vec()))
    }

    #[test]
    fn a_pinned_agent_that_can_read_files_is_named_with_the_way_out() {
        let (base, orch) = setup_orch();
        give(&orch, "ops", "codex-cli");
        // Nothing is blocked: the channel is saved first.
        let channel = add(&orch, None);
        let problem = check(&orch, &channel, &[]).unwrap();
        assert_eq!(problem.code, "agent_not_allowed");
        assert_eq!(
            (problem.bot.as_str(), &*problem.agents),
            ("ops", &["codex".to_string()][..])
        );
        let text = problem.text("news");
        for part in [
            "@ops",
            "'news'",
            "codex",
            "claude, pi, jeo and API providers",
            "jbs edit ops --agent claude",
        ] {
            assert!(text.contains(part), "{part} is missing in: {text}");
        }
        assert_eq!(orch.channel_problems_of_bot("ops").len(), 1);

        give(&orch, "ops", "claude-cli");
        assert_eq!(check(&orch, &channel, &[]), None);
        assert!(orch.channel_problems_of_bot("ops").is_empty());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn automatic_bots_are_checked_against_every_agent_they_could_use() {
        let (base, orch) = setup_orch();
        let channel = add(&orch, None);
        assert_eq!(check(&orch, &channel, &[]).unwrap().code, "no_provider");
        assert_eq!(orch.find_problem(&channel, true, &|| None), None);
        // Nobody has looked who is signed in, so nothing is claimed.
        assert_eq!(orch.find_problem(&channel, false, &|| None), None);
        // While polling, a bot without routes takes an agent that is signed in.
        let codex = check(&orch, &channel, &[CliAgentKind::Codex]).unwrap();
        assert_eq!(
            (codex.code, codex.agents),
            ("routes_not_allowed", vec!["codex".to_string()])
        );
        let both = [CliAgentKind::Codex, CliAgentKind::Claude];
        assert_eq!(check(&orch, &channel, &both), None);
        // A signed webhook looks for routes and keys only.
        let webhook = ChannelConfig {
            signing_secret_env: Some("TEST_NOTICE_SECRET".into()),
            ..channel.clone()
        };
        assert_eq!(check(&orch, &webhook, &both).unwrap().code, "no_provider");

        routes(&orch, &["codex-cli", "gemini-cli"]);
        for provider in [None, Some("router")] {
            if let Some(p) = provider {
                give(&orch, "ops", p);
            }
            let problem = check(&orch, &channel, &[]).unwrap();
            assert_eq!(problem.code, "routes_not_allowed");
            assert_eq!(problem.agents, ["codex", "gemini"]);
        }
        // One allowed agent is enough.
        routes(&orch, &["codex-cli", "claude-cli"]);
        assert_eq!(check(&orch, &channel, &[]), None);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn every_bot_of_a_room_can_be_asked_so_every_bot_is_checked() {
        let (base, orch) = setup_orch();
        orch.create_bot(CreateBotParams {
            name: "helper".into(),
            access_mode: AccessMode::Readonly,
            workspace: base.join("ws"),
            slug: None,
            description: None,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        give(&orch, "ops", "claude-cli");
        give(&orch, "helper", "codex-cli");
        let room = orch
            .room_create("war room", &["ops".into(), "helper".into()], 4, 12)
            .unwrap();
        let channel = add(&orch, Some(room.id));
        assert_eq!(check(&orch, &channel, &[]).unwrap().bot, "helper");

        let alone = UpdateChannelParams {
            room_id: Some(None),
            ..Default::default()
        };
        let channel = orch.channel_update("news", alone).unwrap();
        assert_eq!(check(&orch, &channel, &[]), None);
        let _ = std::fs::remove_dir_all(base);
    }
}
