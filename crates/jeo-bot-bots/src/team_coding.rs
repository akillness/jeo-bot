//! Which coding agent changes files for a bot, and with which model. A bot may chat through
//! an API and code through a CLI, so neither the model nor the health of its chat side says
//! anything about its coding side.

use crate::{AskOptions, BotOrchestrator};
use jeo_bot_ai::{default_route_for_provider, ProviderKind};
use jeo_bot_policy::clamp_task_title;
use jeo_bot_types::{
    parse_execution_mode, redact_workspace_display, BotConfig, CliAgentKind, ExecutionMode,
    RouterProfile, TeamWorker,
};
use std::str::FromStr;

/// The model to ask a coding agent for; `None` = its own default.
pub(crate) fn coding_model(bot: &BotConfig, ask: &AskOptions) -> Option<String> {
    let chat = bot.provider.as_deref().filter(|p| *p != "router");
    let agent = ask.agent.or(bot.agent);
    let fits = chat.is_none_or(|provider| {
        CliAgentKind::from_provider_name(provider)
            .is_some_and(|of_chat| agent.is_none_or(|a| a == of_chat))
    });
    // A stored mode like `pinned:openai/gpt-4o-mini` brings the bot's chat model back as if
    // somebody had asked for it.
    let chat_kind = chat.and_then(|p| ProviderKind::from_str(p).ok());
    let from_chat =
        !fits && ask.model == bot.model && chat_kind.is_some() && ask.provider == chat_kind;
    let asked = ask.model.clone().filter(|_| !from_chat);
    let model = asked.or_else(|| bot.model.clone().filter(|_| fits));
    model
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
}

/// How a coding item of a team is run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CodingChoice {
    /// `None`: whichever agent is signed in when the item starts.
    pub(crate) agent: Option<CliAgentKind>,
    pub(crate) model: Option<String>,
    profile: RouterProfile,
}

impl CodingChoice {
    pub(crate) fn of(worker: &TeamWorker, bot: &BotConfig) -> Self {
        let cli = CliAgentKind::from_provider_name;
        let mode = worker
            .mode
            .as_deref()
            .and_then(|m| parse_execution_mode(m).ok());
        let own = bot.agent.or_else(|| bot.provider.as_deref().and_then(cli));
        let mut profile = RouterProfile::Coding;
        let (agent, asked) = match mode {
            Some(ExecutionMode::Agent { agent, model }) => (Some(agent), model),
            Some(ExecutionMode::Router { profile: wanted }) => {
                profile = wanted;
                (bot.agent, None)
            }
            Some(ExecutionMode::Pinned { provider, model }) => match cli(&provider) {
                Some(agent) => (Some(agent), model),
                None => (own, None),
            },
            Some(ExecutionMode::Auto) | None => (own, None),
        };
        let ask = AskOptions {
            agent,
            model: asked,
            ..AskOptions::default()
        };
        Self {
            agent,
            model: coding_model(bot, &ask),
            profile,
        }
    }

    pub(crate) fn mode(&self) -> ExecutionMode {
        match self.agent {
            Some(agent) => ExecutionMode::Agent {
                agent,
                model: self.model.clone(),
            },
            None => ExecutionMode::Router {
                profile: self.profile,
            },
        }
    }
}

impl BotOrchestrator {
    /// `choice` with the agent and the model that a confirmation card names, from what is known
    /// already: asking the CLIs takes seconds, and the coordinator must not wait. What the card
    /// names is what runs, so the mode of the task comes from here too.
    pub(crate) fn named_coding_choice(
        &self,
        choice: CodingChoice,
        bot: &BotConfig,
    ) -> CodingChoice {
        let (agent, model) = self.known_coding_agent(&choice, bot);
        CodingChoice {
            agent,
            model,
            ..choice
        }
    }

    fn known_coding_agent(
        &self,
        choice: &CodingChoice,
        bot: &BotConfig,
    ) -> (Option<CliAgentKind>, Option<String>) {
        let logins = self.runtime_hub().team.recent_logins();
        let checked = logins.iter().flat_map(|l| &l.agents).filter(|status| {
            // Only the active account of an agent was looked at.
            let pinned = bot.managed_account.as_ref();
            pinned.is_none() || pinned == status.active_managed_account.as_ref()
        });
        let mut checked = checked.filter(|s| s.logged_in);
        let usual = |agent: CliAgentKind| {
            default_route_for_provider(agent.provider_name()).map(|route| route.model)
        };
        match choice.agent {
            Some(agent) => {
                let known = checked.find(|s| s.agent == agent);
                let own = known.and_then(|s| s.default_model.clone().or_else(|| usual(agent)));
                (Some(agent), choice.model.clone().or(own))
            }
            None => {
                // Routes of the owner, or a model that only some agents have, are looked up
                // at the start.
                let free =
                    choice.model.is_none() && matches!(self.home.load_router_config(), Ok(None));
                let first = checked.find(|s| free && s.supports_coding);
                let named = first.and_then(|s| {
                    let model = s.default_model.clone().or_else(|| usual(s.agent))?;
                    Some((Some(s.agent), Some(model)))
                });
                named.unwrap_or((None, choice.model.clone()))
            }
        }
    }
}

/// How a card names an agent that is not known yet.
const LATER: &str = "the coding agent that is signed in when it starts";

/// How a card names the agent and the model.
pub(crate) fn agent_words(agent: Option<CliAgentKind>, model: Option<&str>) -> String {
    match (agent, model) {
        (Some(agent), Some(model)) => format!("{agent}/{model}"),
        (Some(agent), None) => format!("{agent} with its default model"),
        (None, Some(model)) => format!("{LATER} with {model}"),
        (None, None) => LATER.to_string(),
    }
}

/// The first line of a card that asks whether a bot may change files.
pub(crate) fn coding_question(bot: &str, agent: &str, workspace: &str, title: &str) -> String {
    let workspace = redact_workspace_display(workspace);
    let title = clamp_task_title(title);
    format!("Confirm coding execution for @{bot} using {agent} in workspace {workspace}: {title}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestrate::tests::TempOrch;

    #[test]
    fn the_chat_model_of_an_api_never_reaches_a_coding_agent() {
        let t = TempOrch::with_team("coding-model");
        let mut bot = t.orch.show_bot("dalkak").unwrap();
        bot.agent = Some(CliAgentKind::Codex);
        let mut model = |provider: Option<&str>, own: &str, ask: AskOptions| {
            bot.provider = provider.map(str::to_string);
            bot.model = Some(own.to_string());
            coding_model(&bot, &ask)
        };
        let ask = |provider: Option<ProviderKind>, model: Option<&str>| AskOptions {
            provider,
            model: model.map(str::to_string),
            ..AskOptions::default()
        };
        let openai = Some("openai");
        let some = |m: &str| Some(m.to_string());
        assert_eq!(model(openai, "gpt-4o-mini", ask(None, None)), None);
        // A task that was read back from the database: `pinned:openai/gpt-4o-mini`.
        let stored = || ask(Some(ProviderKind::OpenAi), Some("gpt-4o-mini"));
        assert_eq!(model(openai, "gpt-4o-mini", stored()), None);
        // What somebody asked for counts.
        let asked = ask(None, Some("gpt-5.4"));
        assert_eq!(model(openai, "gpt-4o-mini", asked), some("gpt-5.4"));
        assert_eq!(model(None, "gpt-5.4", ask(None, None)), some("gpt-5.4"));
        let codex = Some("codex-cli");
        assert_eq!(model(codex, "gpt-5.4", ask(None, None)), some("gpt-5.4"));
        let claude = Some("claude-cli");
        assert_eq!(model(claude, "claude-opus-4-6", ask(None, None)), None);
    }
}
