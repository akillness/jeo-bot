//! Tell the owner early why a channel cannot answer.
//!
//! Strangers write in a channel, so its bot may only use an AI that answers without tools
//! (see `jeo_bot_ai::agent_has_toolless_chat`). The engine refuses the others when a message
//! arrives. This check says the same while the channel is set up; it never blocks anything.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_ai::{agent_has_toolless_chat, chat_provider_allowed, AiError};
use jeo_bot_types::{AgentRole, ChannelConfig, CliAgentKind, LoginRouterSnapshot, RequestOrigin};
use serde::Serialize;
use std::cell::OnceCell;

/// Why a bot of a channel cannot answer there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelProblem {
    /// - `agent_not_allowed`: the bot is set to an agent that may not answer strangers.
    /// - `routes_not_allowed`: the same for everything it could choose from.
    /// - `no_routes`: it is set to the router, and the router has nothing to choose from.
    /// - `webhook_needs_ai`: only signed webhooks fail. They must answer at once, so they do not
    ///   look for an AI that is signed in.
    /// - `no_provider`: no AI is connected.
    pub code: &'static str,
    pub bot: String,
    /// The agents that may not answer strangers, for example `codex`.
    pub agents: Vec<String>,
    /// AIs that are connected and may answer here, so the bot only has to be set to one.
    pub ready: Vec<String>,
}

impl ChannelProblem {
    /// What is wrong and what to do, for the terminal.
    fn text(&self, channel: &ChannelConfig) -> String {
        let bot = &self.bot;
        let name = &channel.name;
        let agents = self.agents.join(", ");
        let ai = self.ready.first().map_or("claude", String::as_str);
        // `gemini` is an agent and an API provider, but only the provider can be ready here.
        let is_agent = ai.parse().is_ok_and(agent_has_toolless_chat);
        let flag = if is_agent { "agent" } else { "provider" };
        let fix = format!("jbs edit {bot} --{flag} {ai}");
        let why = match self.code {
            "no_provider" => {
                return format!(
                    "@{bot} cannot answer in channel '{name}' yet, because no AI is connected. Connect one: jbs login"
                )
            }
            "no_routes" => {
                return format!(
                    "@{bot} cannot answer in channel '{name}': it is set to the router, and the router has no AI to choose from. Give the bot one: {fix}"
                )
            }
            "webhook_needs_ai" => {
                let polling = if can_poll(channel) {
                    format!(". Polling works without it: jbs channel listen {name}")
                } else {
                    String::new()
                };
                return format!(
                    "@{bot} cannot answer webhook messages of channel '{name}' yet, because webhooks need a bot with a fixed AI. Choose one: {fix}{polling}"
                );
            }
            "agent_not_allowed" => format!("it is set to {agents}"),
            _ => format!("the only agents it can use are: {agents}"),
        };
        format!(
            "@{bot} cannot answer in channel '{name}': {why}. Such an agent can read files on this computer, so strangers may not use it. Allowed are claude, pi, jeo and API providers. Change the bot: {fix}"
        )
    }
}

/// One warning for a channel: the first problem in full, then who else cannot answer.
fn warning(channel: &ChannelConfig, problems: &[ChannelProblem]) -> Option<String> {
    let (first, rest) = problems.split_first()?;
    let mut text = first.text(channel);
    if !rest.is_empty() {
        let names: Vec<String> = rest.iter().map(|p| format!("@{}", p.bot)).collect();
        text.push_str(&format!(". Also not ready there: {}", names.join(", ")));
    }
    Some(text)
}

/// Messages can arrive by polling, by a signed webhook, by both, or not at all: a channel with
/// only a webhook address sends, so nobody waits for an answer.
fn can_poll(channel: &ChannelConfig) -> bool {
    channel.token_env.is_some() && channel.channel_id.is_some()
}

fn has_signed_webhook(channel: &ChannelConfig) -> bool {
    channel.signing_secret_env.is_some() || channel.public_key_env.is_some()
}

/// What the check needs to know from outside.
struct Check<'a> {
    /// Look at signed webhooks too, not only at polling.
    webhooks: bool,
    /// An API key is in the environment.
    has_env: bool,
    /// The agents that are signed in and can chat, or `None` when nobody has looked yet. Only
    /// called when that matters.
    signed_in: &'a dyn Fn() -> Option<Vec<CliAgentKind>>,
}

impl BotOrchestrator {
    /// The bots of this channel that cannot answer. In a room, every member can be asked. Fast
    /// enough for a page: who is signed in comes from the last check.
    pub fn channel_problems(&self, channel: &ChannelConfig) -> Vec<ChannelProblem> {
        self.problems_from_last_check(channel, true)
    }

    /// The same for polling alone, when the owner starts it.
    pub fn channel_polling_problems(&self, channel: &ChannelConfig) -> Vec<ChannelProblem> {
        self.problems_from_last_check(channel, false)
    }

    fn problems_from_last_check(
        &self,
        channel: &ChannelConfig,
        webhooks: bool,
    ) -> Vec<ChannelProblem> {
        let check = Check {
            webhooks,
            has_env: super::has_any_provider_env(),
            signed_in: &|| Some(chat_agents(&*self.runtime_hub().team.last_logins()?)),
        };
        self.find_problems(channel, &check)
    }

    /// For the terminal: a warning for each of these channels where a bot cannot answer.
    pub fn channel_warnings(&self, channels: &[ChannelConfig]) -> Vec<String> {
        self.warnings_now(channels, true, None)
    }

    /// The same before polling starts.
    pub fn channel_polling_warning(&self, channel: &ChannelConfig) -> Option<String> {
        self.warnings_now(std::slice::from_ref(channel), false, None)
            .pop()
    }

    /// The same after a bot was changed, for the channels it answers in. The warning starts
    /// with this bot, or names the others that still cannot answer there.
    pub fn channel_warnings_for_bot(&self, slug: &str) -> Vec<String> {
        let mut channels = self
            .home
            .open_db()
            .and_then(|db| db.list_channels(None))
            .unwrap_or_default();
        channels.retain(|ch| self.bots_of(ch).iter().any(|bot| bot == slug));
        self.warnings_now(&channels, true, Some(slug))
    }

    /// Looks up who is signed in when that matters, once for all channels.
    fn warnings_now(
        &self,
        channels: &[ChannelConfig],
        webhooks: bool,
        first: Option<&str>,
    ) -> Vec<String> {
        let logins = OnceCell::new();
        let look = || Some(chat_agents(&self.auth_status(false, None)));
        let check = Check {
            webhooks,
            has_env: super::has_any_provider_env(),
            signed_in: &|| logins.get_or_init(look).clone(),
        };
        let warn = |channel: &ChannelConfig| {
            let mut problems = self.find_problems(channel, &check);
            problems.sort_by_key(|p| first != Some(p.bot.as_str()));
            warning(channel, &problems)
        };
        channels.iter().filter_map(warn).collect()
    }

    /// Everybody who can be asked in this channel: its bot, and all members of its room.
    fn bots_of(&self, channel: &ChannelConfig) -> Vec<String> {
        let mut bots = vec![channel.bot_slug.clone()];
        if let Some(room) = channel.room_id.as_deref() {
            let room = self.home.open_db().and_then(|db| db.get_room(room)).ok();
            let members = room.into_iter().flat_map(|r| r.members);
            bots.extend(members.filter(|m| *m != channel.bot_slug));
        }
        bots
    }

    fn find_problems(&self, channel: &ChannelConfig, check: &Check) -> Vec<ChannelProblem> {
        if !can_poll(channel) && !has_signed_webhook(channel) {
            return Vec::new();
        }
        let asked = self.bots_of(channel).into_iter();
        asked
            .filter_map(|bot_slug| {
                let asked = ChannelConfig {
                    bot_slug,
                    ..channel.clone()
                };
                self.bot_problem(&asked, check)
            })
            .collect()
    }

    fn bot_problem(&self, channel: &ChannelConfig, check: &Check) -> Option<ChannelProblem> {
        let problem = |code, agents, ready| {
            Some(ChannelProblem {
                code,
                bot: channel.bot_slug.clone(),
                agents,
                ready,
            })
        };
        match self.validate_channel_live_provider(channel, check.has_env) {
            Err(BotsError::Ai(AiError::ToollessChatRequired { provider, .. })) => {
                return problem("agent_not_allowed", vec![agent_name(provider)], Vec::new())
            }
            Err(BotsError::Ai(err)) => {
                let Connected {
                    known,
                    ready,
                    refused,
                } = self.connected(check);
                if known && ready.is_empty() {
                    let code = match refused.is_empty() {
                        true => "no_provider",
                        false => "routes_not_allowed",
                    };
                    return problem(code, refused, ready);
                }
                return match err {
                    // While polling, the bot takes a connected AI by itself.
                    AiError::NoProviderConfigured(_) => {
                        let webhook = check.webhooks && has_signed_webhook(channel);
                        problem("webhook_needs_ai", Vec::new(), ready).filter(|_| webhook)
                    }
                    _ => problem("no_routes", Vec::new(), ready),
                };
            }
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
        let (allowed, refused) = split_allowed(enabled.map(|r| r.provider.as_str()));
        if refused.is_empty() || !allowed.is_empty() {
            return None;
        }
        problem("routes_not_allowed", refused, self.connected(check).ready)
    }

    /// The AIs that are connected on this computer, whether or not a bot uses them.
    fn connected(&self, check: &Check) -> Connected {
        let saved = self.home.load_provider_credentials().unwrap_or_default();
        let saved = saved.providers.iter().filter(|(_, p)| p.enabled);
        let agents = (check.signed_in)();
        let names = agents.iter().flatten().map(|a| a.provider_name());
        let (ready, refused) = split_allowed(names.chain(saved.map(|(name, _)| name.as_str())));
        Connected {
            known: agents.is_some(),
            ready,
            refused,
        }
    }
}

struct Connected {
    /// Somebody has looked who is signed in.
    known: bool,
    /// These may answer strangers.
    ready: Vec<String>,
    /// These may not.
    refused: Vec<String>,
}

fn chat_agents(logins: &LoginRouterSnapshot) -> Vec<CliAgentKind> {
    let ready = logins
        .agents
        .iter()
        .filter(|a| a.logged_in && a.supports_chat);
    ready.map(|a| a.agent).collect()
}

/// The names of the providers that strangers may reach, and of those they may not.
fn split_allowed<'a>(providers: impl Iterator<Item = &'a str>) -> (Vec<String>, Vec<String>) {
    let (mut allowed, mut refused) = (Vec::new(), Vec::new());
    for provider in providers {
        let list = match chat_provider_allowed(RequestOrigin::Channel, provider) {
            true => &mut allowed,
            false => &mut refused,
        };
        let name = agent_name(provider);
        if !list.contains(&name) {
            list.push(name);
        }
    }
    (allowed, refused)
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

    fn add_helper(orch: &BotOrchestrator, workspace: std::path::PathBuf) {
        orch.create_bot(CreateBotParams {
            name: "helper".into(),
            access_mode: AccessMode::Readonly,
            workspace,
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

    /// The first problem while these agents are signed in and no key is in the environment.
    fn check(
        orch: &BotOrchestrator,
        channel: &ChannelConfig,
        signed_in: &[CliAgentKind],
    ) -> Option<ChannelProblem> {
        let check = Check {
            webhooks: true,
            has_env: false,
            signed_in: &|| Some(signed_in.to_vec()),
        };
        orch.find_problems(channel, &check).into_iter().next()
    }

    fn webhook(channel: &ChannelConfig) -> ChannelConfig {
        ChannelConfig {
            signing_secret_env: Some("TEST_NOTICE_SECRET".into()),
            ..channel.clone()
        }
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
        let text = problem.text(&channel);
        for part in [
            "@ops",
            "'news'",
            "codex",
            "claude, pi, jeo and API providers",
            "jbs edit ops --agent claude",
        ] {
            assert!(text.contains(part), "{part} is missing in: {text}");
        }
        assert_eq!(orch.channel_warnings_for_bot("ops"), [text]);

        give(&orch, "ops", "claude-cli");
        assert_eq!(check(&orch, &channel, &[]), None);
        assert!(orch.channel_warnings_for_bot("ops").is_empty());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn automatic_bots_are_checked_against_every_agent_they_could_use() {
        let (base, orch) = setup_orch();
        let channel = add(&orch, None);
        let problem = check(&orch, &channel, &[]).unwrap();
        assert_eq!(problem.code, "no_provider");
        // `jbs setup` stops when it was run before.
        let text = problem.text(&channel);
        assert!(text.ends_with("Connect one: jbs login"), "{text}");
        let blind = |has_env| Check {
            webhooks: true,
            has_env,
            signed_in: &|| None,
        };
        assert_eq!(orch.find_problems(&channel, &blind(true)), []);
        // Nobody has looked who is signed in, so nothing is claimed.
        assert_eq!(orch.find_problems(&channel, &blind(false)), []);
        // While polling, a bot without routes takes an agent that is signed in.
        let codex = check(&orch, &channel, &[CliAgentKind::Codex]).unwrap();
        assert_eq!(
            (codex.code, codex.agents),
            ("routes_not_allowed", vec!["codex".to_string()])
        );
        let both = [CliAgentKind::Codex, CliAgentKind::Claude];
        assert_eq!(check(&orch, &channel, &both), None);

        routes(&orch, &["codex-cli", "gemini-cli"]);
        for provider in [None, Some("router")] {
            if let Some(p) = provider {
                give(&orch, "ops", p);
            }
            let problem = check(&orch, &channel, &[]).unwrap();
            assert_eq!(problem.code, "routes_not_allowed");
            assert_eq!(problem.agents, ["codex", "gemini"]);
            assert!(problem.ready.is_empty());
            // Pi is there, so the bot only has to be set to it.
            let ready = check(&orch, &channel, &[CliAgentKind::Pi]).unwrap();
            assert_eq!((ready.code, &*ready.ready[0]), ("routes_not_allowed", "pi"));
            assert!(ready.text(&channel).ends_with("jbs edit ops --agent pi"));
        }
        // One allowed agent is enough.
        routes(&orch, &["codex-cli", "claude-cli"]);
        assert_eq!(check(&orch, &channel, &[]), None);
        // The router has nothing to choose from, whoever is signed in.
        routes(&orch, &[]);
        assert_eq!(check(&orch, &channel, &both).unwrap().code, "no_routes");
        assert_eq!(check(&orch, &channel, &[]).unwrap().code, "no_provider");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_webhook_needs_a_fixed_ai_but_polling_does_not() {
        let (base, orch) = setup_orch();
        let both = webhook(&add(&orch, None));
        let claude = [CliAgentKind::Codex, CliAgentKind::Claude];
        assert_eq!(check(&orch, &both, &[]).unwrap().code, "no_provider");
        let problem = check(&orch, &both, &claude).unwrap();
        assert_eq!(problem.code, "webhook_needs_ai", "an AI is connected");
        assert_eq!(problem.ready, ["claude"]);
        let text = problem.text(&both);
        assert!(text.contains("jbs edit ops --agent claude"), "{text}");
        assert!(text.contains("Polling works"), "{text}");
        assert!(!text.contains("no AI is connected"), "{text}");
        let alone = ChannelConfig {
            channel_id: None,
            ..both.clone()
        };
        assert!(!problem.text(&alone).contains("Polling"));

        // `channel listen` only polls, so the webhook does not matter to it.
        let polling = Check {
            webhooks: false,
            has_env: false,
            signed_in: &|| Some(claude.to_vec()),
        };
        assert_eq!(orch.find_problems(&both, &polling), []);
        give(&orch, "ops", "claude-cli");
        assert_eq!(check(&orch, &both, &claude), None);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_channel_that_only_sends_needs_no_answer() {
        let (base, orch) = setup_orch();
        give(&orch, "ops", "codex-cli");
        let channel = add(&orch, None);
        let sends = ChannelConfig {
            webhook_env: Some("TEST_NOTICE_WEBHOOK".into()),
            token_env: None,
            ..channel
        };
        assert_eq!(check(&orch, &sends, &[]), None);
        assert!(check(&orch, &webhook(&sends), &[]).is_some());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn every_bot_of_a_room_can_be_asked_so_every_bot_is_checked() {
        let (base, orch) = setup_orch();
        add_helper(&orch, base.join("ws"));
        give(&orch, "ops", "claude-cli");
        give(&orch, "helper", "codex-cli");
        let room = orch
            .room_create("war room", &["ops".into(), "helper".into()], 4, 12)
            .unwrap();
        let channel = add(&orch, Some(room.id));
        assert_eq!(check(&orch, &channel, &[]).unwrap().bot, "helper");

        // The bot that was changed comes first, whatever its place in the room is.
        give(&orch, "ops", "codex-cli");
        for (changed, other) in [("ops", "helper"), ("helper", "ops")] {
            let warnings = orch.channel_warnings_for_bot(changed);
            assert_eq!(warnings.len(), 1);
            let text = &warnings[0];
            assert!(text.starts_with(&format!("@{changed} cannot")), "{text}");
            assert!(text.ends_with(&format!("ready there: @{other}")), "{text}");
        }
        // Repairing one bot does not hide the other.
        give(&orch, "ops", "claude-cli");
        let left = orch.channel_warnings_for_bot("ops");
        assert!(left[0].starts_with("@helper cannot"), "{left:?}");

        let alone = UpdateChannelParams {
            room_id: Some(None),
            ..Default::default()
        };
        let channel = orch.channel_update("news", alone).unwrap();
        assert_eq!(check(&orch, &channel, &[]), None);
        // It no longer answers there.
        assert!(orch.channel_warnings_for_bot("helper").is_empty());
        let _ = std::fs::remove_dir_all(base);
    }
}
