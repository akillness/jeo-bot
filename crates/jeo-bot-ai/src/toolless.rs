//! The no-tool rule for chat.
//!
//! Chat adapters differ in what the CLI agent may do while it answers. `claude`, `pi` and
//! `jeo chat` are started with their tools switched off, and API providers have none.
//! `codex`, `agy`, `gemini` and `opencode` only offer a read-only or plan mode: the agent
//! can still open files of this machine and put them in its answer. That is fine for the
//! owner and not for a stranger, so prompts whose
//! [`RequestOrigin::requires_toolless_chat`] is true may only reach the first group.

use crate::{AiError, ChatRequest};
use jeo_bot_types::{CliAgentKind, RequestOrigin};

/// Whether the chat adapter of this agent runs without any tools.
pub const fn agent_has_toolless_chat(agent: CliAgentKind) -> bool {
    matches!(
        agent,
        CliAgentKind::Claude | CliAgentKind::Pi | CliAgentKind::Jeo
    )
}

/// Whether a provider name (`"codex-cli"`, `"openai"`, ...) answers chat without tools.
pub fn provider_has_toolless_chat(provider: &str) -> bool {
    match CliAgentKind::from_provider_name(provider) {
        Some(agent) => agent_has_toolless_chat(agent),
        // API providers and the mock get text only.
        None => !provider.ends_with("-cli"),
    }
}

/// Whether this provider may answer chat from this origin.
pub fn chat_provider_allowed(origin: RequestOrigin, provider: &str) -> bool {
    !origin.requires_toolless_chat() || provider_has_toolless_chat(provider)
}

/// Refuse the request when its origin may not reach this provider.
pub(crate) fn ensure_chat_provider_allowed(
    req: &ChatRequest,
    provider: &'static str,
) -> Result<(), AiError> {
    if chat_provider_allowed(req.origin, provider) {
        return Ok(());
    }
    let access = req
        .access_mode
        .map(|a| format!(", bot access: {a}"))
        .unwrap_or_default();
    Err(AiError::ToollessChatRequired {
        provider,
        message: format!(
            "it can read files on this computer while it answers, so only the owner may chat with it (prompt from: {}{access}). Give the bot the claude, pi or jeo agent or an API provider to use it in channels",
            req.origin
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AgentLoginManager;
    use jeo_bot_types::AccessMode;

    #[test]
    fn channel_chat_is_refused_before_a_tool_capable_agent_starts() {
        for agent in [
            CliAgentKind::Codex,
            CliAgentKind::Agy,
            CliAgentKind::Gemini,
            CliAgentKind::OpenCode,
        ] {
            for origin in [RequestOrigin::Channel, RequestOrigin::UnauthenticatedHttp] {
                let err = AgentLoginManager::default()
                    .execute_chat(
                        agent,
                        &ChatRequest {
                            origin,
                            access_mode: Some(AccessMode::Readonly),
                            ..ChatRequest::default()
                        },
                    )
                    .unwrap_err();
                assert!(matches!(err, AiError::ToollessChatRequired { .. }), "{err}");
                assert!(err.to_string().contains("readonly"), "{err}");
            }
        }
    }

    #[test]
    fn owner_keeps_every_provider() {
        for origin in [
            RequestOrigin::LocalOwner,
            RequestOrigin::OwnerWebUi,
            RequestOrigin::ApiToken,
        ] {
            assert!(chat_provider_allowed(origin, "codex-cli"), "{origin}");
        }
        for provider in [
            "claude-cli",
            "pi-cli",
            "jeo-cli",
            "openai",
            "ollama",
            "mock",
        ] {
            assert!(chat_provider_allowed(RequestOrigin::Channel, provider));
        }
        assert!(!chat_provider_allowed(RequestOrigin::Channel, "new-cli"));
    }

    #[cfg(unix)]
    mod routing {
        use super::*;
        use crate::{AgentBinaryOverrides, CancelToken, RunControl, SmartRouterProvider};
        use jeo_bot_store::BotHome;
        use jeo_bot_types::{CostTier, ProviderRouteEntry, RouterConfig, RouterProfile};
        use std::collections::BTreeMap;
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::path::PathBuf;
        use std::thread;
        use std::time::{Duration, Instant};

        struct Fixture {
            dir: PathBuf,
            home: BotHome,
            router: SmartRouterProvider,
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.dir);
            }
        }

        fn fixture(name: &str, scripts: &[(CliAgentKind, &str)]) -> Fixture {
            let dir = std::env::temp_dir().join(format!(
                "jeo-bot-toolless-{name}-{}",
                jeo_bot_store::random_hex(6).unwrap()
            ));
            let home = BotHome::new(dir.join("home"));
            home.init().unwrap();
            let mut bins = AgentBinaryOverrides::default();
            let mut logins = BTreeMap::new();
            for (agent, body) in scripts {
                let bin = dir.join(agent.as_str());
                let ran = dir.join(format!("{}.ran", agent.as_str()));
                fs::write(
                    &bin,
                    format!("#!/bin/sh\ntouch '{}'\n{body}\n", ran.display()),
                )
                .unwrap();
                fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
                bins = bins.with_bin(*agent, bin.to_string_lossy());
                logins.insert(*agent, true);
            }
            let router = SmartRouterProvider::new(home.clone())
                .with_test_loopback(true)
                .with_test_env(BTreeMap::new())
                .with_agent_bins(bins)
                .with_test_agent_logins(logins);
            Fixture { dir, home, router }
        }

        fn route(provider: &str, priority: u32) -> ProviderRouteEntry {
            ProviderRouteEntry {
                provider: provider.into(),
                model: "default".into(),
                priority,
                enabled: true,
                cooldown_secs: 60,
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                profiles: vec![RouterProfile::Default],
                api_key_env: None,
                base_url: None,
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            }
        }

        fn config(providers: &[&str]) -> RouterConfig {
            RouterConfig {
                routes: providers
                    .iter()
                    .enumerate()
                    .map(|(i, p)| route(p, 10 * (i as u32 + 1)))
                    .collect(),
                ..RouterConfig::default()
            }
        }

        fn request(origin: RequestOrigin) -> ChatRequest {
            ChatRequest {
                bot_slug: "ops".into(),
                user_prompt: "hi".into(),
                origin,
                timeout_secs: Some(20),
                ..ChatRequest::default()
            }
        }

        #[test]
        fn router_answers_a_channel_with_the_next_allowed_route() {
            let answer = r#"printf '{"type":"item.completed","item":{"type":"agent_message","text":"from codex"}}\n'"#;
            let jeo = "printf 'from jeo'";
            let f = fixture(
                "next",
                &[(CliAgentKind::Codex, answer), (CliAgentKind::Jeo, jeo)],
            );
            let cfg = config(&["codex-cli", "jeo-cli"]);

            let (resp, decision) = f
                .router
                .complete_with_config(&cfg, &request(RequestOrigin::Channel))
                .unwrap();
            assert_eq!(resp.text, "from jeo");
            assert_eq!(decision.selected_provider.as_deref(), Some("jeo-cli"));
            assert!(!f.dir.join("codex.ran").exists());

            // The owner still gets the first route.
            let (resp, _) = f
                .router
                .complete_with_config(&cfg, &request(RequestOrigin::OwnerWebUi))
                .unwrap();
            assert_eq!(resp.text, "from codex");

            // Nothing left: a readable error, and the agent never starts.
            fs::remove_file(f.dir.join("codex.ran")).unwrap();
            let only_codex = config(&["codex-cli"]);
            for dry_run in [false, true] {
                let err = f
                    .router
                    .complete_with_config(
                        &only_codex,
                        &ChatRequest {
                            dry_run,
                            ..request(RequestOrigin::Channel)
                        },
                    )
                    .unwrap_err();
                assert!(matches!(err, AiError::ToollessChatRequired { .. }), "{err}");
            }
            let err = f
                .router
                .complete_explicit_route(&route("codex-cli", 1), &request(RequestOrigin::Channel))
                .unwrap_err();
            assert!(matches!(err, AiError::ToollessChatRequired { .. }), "{err}");
            assert!(!f.dir.join("codex.ran").exists());
        }

        #[test]
        fn a_channel_waits_for_an_allowed_route_instead_of_being_refused() {
            let f = fixture(
                "cooldown",
                &[
                    (CliAgentKind::Codex, "exit 9"),
                    (CliAgentKind::Jeo, "printf 'from jeo'"),
                ],
            );
            let db = f.home.open_db().unwrap();
            for _ in 0..3 {
                db.record_router_failure("jeo-cli", "default@system", "timeout", 1, 600, false)
                    .unwrap();
            }
            // The only allowed route cools down: it is tried, as if it were the only route.
            let (resp, decision) = f
                .router
                .complete_with_config(
                    &config(&["jeo-cli", "codex-cli"]),
                    &request(RequestOrigin::Channel),
                )
                .unwrap();
            assert_eq!(resp.text, "from jeo");
            assert!(decision.candidates[0].in_cooldown, "{decision:?}");
            let refused = &decision.candidates[1];
            assert_eq!(refused.provider, "codex-cli");
            assert!(!refused.available && refused.reason.contains("channel"));

            // Not logged in may change, so this is not the final refusal.
            let err = f
                .router
                .complete_with_config(
                    &config(&["pi-cli", "codex-cli"]),
                    &request(RequestOrigin::Channel),
                )
                .unwrap_err();
            assert!(matches!(err, AiError::Router(_)), "{err}");
            assert!(err.to_string().contains("without tools"), "{err}");
            assert!(!f.dir.join("codex.ran").exists());
        }

        #[test]
        fn cancelled_route_is_not_retried_and_not_held_against_the_provider() {
            let f = fixture(
                "cancel",
                &[
                    (CliAgentKind::Pi, "sleep 30"),
                    (CliAgentKind::Jeo, "printf 'from jeo'"),
                ],
            );
            let token = CancelToken::new();
            let mut req = request(RequestOrigin::LocalOwner);
            req.timeout_secs = Some(60);
            req.control = RunControl::new(token.clone(), None);
            let started = f.dir.join("pi.ran");
            let canceller = thread::spawn(move || {
                let end = Instant::now() + Duration::from_secs(10);
                while !started.exists() && Instant::now() < end {
                    thread::sleep(Duration::from_millis(10));
                }
                token.cancel();
            });
            let err = f
                .router
                .complete_with_config(&config(&["pi-cli", "jeo-cli"]), &req)
                .unwrap_err();
            canceller.join().unwrap();
            assert!(matches!(err, AiError::Cancelled { .. }), "{err}");
            assert!(!f.dir.join("jeo.ran").exists());
            let health = f.home.open_db().unwrap().list_router_health().unwrap();
            assert!(
                health.iter().all(|h| h.consecutive_failures == 0),
                "{health:?}"
            );
        }
    }
}
