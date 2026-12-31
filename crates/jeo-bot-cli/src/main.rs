#![forbid(unsafe_code)]

mod auth;
mod bot_profile;
mod evolve;
mod host;
mod mobile;
mod provider;
mod team;
mod team_chat;
mod tui;

use jeo_bot_bots::{
    estimate_tokens, probe_claude_cli, turns_of_task, AddChannelParams, AddRouteParams, AskOptions,
    BotOrchestrator, ChannelListenOptions, ChatMessage, CreateBotParams, EditBotParams,
    ProviderKind, SubmitTaskOptions, TaskExecutor, DEFAULT_BOT,
};
use jeo_bot_orch::{
    list_backends, orch_status, probe_tmux, serve_ui_with, serve_with, HostOptions, ServeConfig,
    UiServeConfig, DEFAULT_HOST, DEFAULT_PORT, DEFAULT_UI_PORT,
};
use jeo_bot_policy::{
    run_policy_verification, validate_cli_agent_name, CHANNEL_POLL_MIN_INTERVAL_SECS,
    DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS, RATTLE_UPSTREAM_COMMIT,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    parse_execution_mode, AccessMode, AgentRole, BotConfig, ChannelEnvStatus, ChannelKind,
    CostTier, DeliveryMode, ExecutionMode, OrchBackendKind, RouterProfile, RoutingStrategy,
    ScheduleKind, ScheduleRun, TaskActivityEvent, TaskRecord, TaskState, ThinkingLevel,
};
use serde_json::json;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What to do after `jbs init`.
const NEXT_STEPS: &str = "Next steps:
  1. Connect an AI:         jbs login
  2. Add the starter team:  jbs team templates install --all
                            jbs team enable
  3. Open the page:         jbs ui
  4. Use it on your phone:  jbs mobile";
/// What `setup` and `router init` say without any AI. They write router.json themselves, which
/// `--no-sync` leaves to them.
const CONNECT_AN_AI: &str = "No OAuth or API providers configured yet. Configure either an OAuth CLI agent (`jbs auth login <agy|claude|codex|jeo|gemini|opencode|pi> --no-sync`) or an API/local provider (`jbs provider set <openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm> --model <id> [--api-key-stdin | --api-key-env <VAR> | --local]`), or pass `--providers <list>`.";
/// Per-bot REPL history limits; the token cap leaves room in a 32k-context local model.
const REPL_HISTORY_MAX_MESSAGES: usize = 40;
const REPL_HISTORY_MAX_TOKENS: usize = 16_000;

const TUI_BOOL_FLAGS: &[&str] = &[
    "-h",
    "--help",
    "--live",
    "--dry-run",
    "--plain",
    "--no-tui",
    "--json",
    "--confirm-owner",
];
const TUI_VALUE_FLAGS: &[&str] = &[
    "--bot",
    "--provider",
    "--agent",
    "--role",
    "--account",
    "--workspace",
    "--profile",
    "--model",
    "--thinking",
    "--claude-config-dir",
    "--timeout-secs",
    "--skills-dir",
    "--mock-reply",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !reader_is_gone(info.payload()) {
            hook(info);
        }
    }));
    match std::panic::catch_unwind(|| run(&args)) {
        Ok(Ok(())) => {}
        // `writeln!` gives back what `println!` panics with.
        Ok(Err(err)) if err == "Broken pipe (os error 32)" => {}
        Ok(Err(err)) => {
            // Without a text the command has said itself what is left to do.
            if !err.is_empty() {
                eprintln!("error: {err}");
            }
            std::process::exit(1);
        }
        Err(panic) if reader_is_gone(&*panic) => {}
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// `jbs tasks list | head` closes the pipe before everything is printed, and `println!` then
/// panics. The reader has got what it wanted, so this is no error.
fn reader_is_gone(panic: &(dyn Any + Send)) -> bool {
    let text = panic.downcast_ref::<String>().map_or("", String::as_str);
    text.starts_with("failed printing to std") && text.contains("Broken pipe")
}

fn run(args: &[String]) -> Result<(), String> {
    run_in(BotHome::new(BotHome::resolve_default()), args)
}

fn run_in(home: BotHome, args: &[String]) -> Result<(), String> {
    let orch = BotOrchestrator::new(home.clone());

    let Some(cmd) = args.first().map(String::as_str) else {
        let (bot, opts) = default_repl_target(&orch);
        return launch_interactive(&orch, bot.as_deref(), opts, false, false);
    };
    if cmd == "--plain" || cmd == "--no-tui" {
        validate_flags(args, &["--plain", "--no-tui"], &[])?;
        let (bot, opts) = default_repl_target(&orch);
        return launch_interactive(
            &orch,
            bot.as_deref(),
            opts,
            has_flag(args, "--plain"),
            has_flag(args, "--no-tui"),
        );
    }
    let rest = &args[1..];
    // These have a longer help of their own.
    if wants_help(rest) && !matches!(cmd, "tui" | "team" | "mobile") {
        if let Some(help) = command_help(cmd) {
            println!("{help}");
            return Ok(());
        }
    }

    match cmd {
        "-v" | "--version" | "version" => {
            println!("JeoBts v{VERSION}");
            Ok(())
        }
        "-h" | "--help" | "help" => {
            match rest.first().map(String::as_str) {
                Some("tui") => print_tui_help(),
                Some("team") => return team::handle_team(&orch, &["help".to_string()]),
                Some("mobile") => return mobile::handle_mobile(&home, &["--help".to_string()]),
                Some(topic) => {
                    let help = command_help(topic).ok_or_else(|| {
                        format!("unknown command '{topic}'. Run `jbs --help` for usage.")
                    })?;
                    println!("{help}");
                }
                None => println!("{}", help_text()),
            }
            Ok(())
        }
        "tui" => {
            validate_flags(rest, TUI_BOOL_FLAGS, TUI_VALUE_FLAGS)?;
            if wants_help(rest) {
                print_tui_help();
                return Ok(());
            }
            let (default_bot, default_opts) = default_repl_target(&orch);
            let explicit_bot = named_bot(&orch, rest)?;
            let bot = explicit_bot.as_deref().or(default_bot.as_deref());
            let mut opts = parse_ask_options(rest)?;
            if has_flag(rest, "--live") {
                opts.dry_run = false;
            } else if has_flag(rest, "--dry-run") {
                opts.dry_run = true;
            } else if explicit_bot.is_none() {
                opts.dry_run = default_opts.dry_run;
            } else {
                opts.dry_run = bot.is_none();
            }
            launch_interactive(
                &orch,
                bot,
                opts,
                has_flag(rest, "--plain"),
                has_flag(rest, "--no-tui"),
            )
        }
        "chat" => {
            validate_flags(
                rest,
                &[
                    "--live",
                    "--dry-run",
                    "--plain",
                    "--no-tui",
                    "--json",
                    "--confirm-owner",
                ],
                &[
                    "--bot",
                    "--provider",
                    "--agent",
                    "--role",
                    "--account",
                    "--workspace",
                    "--profile",
                    "--model",
                    "--thinking",
                    "--claude-config-dir",
                    "--timeout-secs",
                    "--skills-dir",
                    "--mock-reply",
                ],
            )?;
            let bot = named_bot(&orch, rest)?.or_else(|| orch.default_bot());
            let mut opts = parse_ask_options(rest)?;
            opts.dry_run = !has_flag(rest, "--live") && (opts.dry_run || bot.is_none());
            launch_interactive(&orch, bot.as_deref(), opts, true, true)
        }
        "doctor" => {
            validate_flags(rest, &["--json"], &["--claude-config-dir"])?;
            let json_out = has_flag(rest, "--json");
            let policy = run_policy_verification();
            let tmux = probe_tmux();
            let claude_cfg = flag_value(rest, "--claude-config-dir");
            let claude_cli = probe_claude_cli(claude_cfg.as_deref());
            let login_snap = orch.auth_status(false, claude_cfg.as_deref());
            let bots = orch.list_bots().unwrap_or_default();
            let status = orch_status(&home, None);
            let router_st = orch.router_status(false, 0, claude_cfg.as_deref()).ok();
            let router_configured = router_st.as_ref().is_some_and(|s| s.configured);
            let router_available_routes = router_st.as_ref().map_or(0, |s| s.available_routes);
            let (api_providers, credentials_vault_error) = match orch.try_list_api_providers(false)
            {
                Ok(list) => (list, None),
                Err(e) => (
                    Vec::new(),
                    Some(
                        jeo_bot_policy::redact_secrets(&e.to_string())
                            .text
                            .replace('@', "(at)"),
                    ),
                ),
            };
            let credentials_vault_ok = credentials_vault_error.is_none();
            let configured_api_provider_count =
                api_providers.iter().filter(|p| p.available).count();
            let safe_api_providers: Vec<serde_json::Value> = api_providers
                .iter()
                .map(|p| {
                    json!({
                        "provider": p.provider,
                        "kind": p.kind,
                        "configured": p.configured,
                        "available": p.available,
                        "auth_source": p.auth_source,
                        "has_stored_key": p.has_stored_key,
                        "api_key_env": p.api_key_env,
                        "env_key_present": p.env_key_present,
                        "default_model": p.default_model,
                    })
                })
                .collect();
            // Strictly omit account emails / '@' labels from doctor output (privacy + npm-cli invariant).
            let safe_agents: Vec<serde_json::Value> = login_snap
                .agents
                .iter()
                .map(|st| {
                    let avail_models = st.models.iter().filter(|m| m.available).count();
                    let rem = st.remediation.as_deref().map(|r| r.replace('@', "(at)"));
                    json!({
                        "agent": st.agent.as_str(),
                        "installed": st.installed,
                        "version": st.version,
                        "logged_in": st.logged_in,
                        "cli_session_logged_in": st.cli_session_logged_in,
                        "auth_source": st.auth_source.as_str(),
                        "available_model_count": avail_models,
                        "default_model": st.default_model,
                        "active_managed_account": st.active_managed_account,
                        "managed_account_count": st.managed_accounts.len().saturating_sub(1),
                        "orca_account_count": st.orca_accounts.len(),
                        "remediation": rem,
                    })
                })
                .collect();
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "version": VERSION,
                        "home": home.root.to_string_lossy(),
                        "db_path": home.db_path().to_string_lossy(),
                        "bot_count": bots.len(),
                        "tmux_available": tmux,
                        "claude_cli_available": claude_cli.available,
                        "claude_cli_version": claude_cli.version,
                        "claude_cli_logged_in": claude_cli.logged_in,
                        "claude_cli_auth_method": claude_cli.auth_method,
                        "claude_cli_supports_effort": claude_cli.supports_effort,
                        "orca_available": login_snap.orca_available,
                        "logged_in_agent_count": login_snap.logged_in_agents.len(),
                        "available_agent_model_count": login_snap.total_available_models,
                        "agents": safe_agents,
                        "api_providers": safe_api_providers,
                        "configured_api_provider_count": configured_api_provider_count,
                        "credentials_vault_ok": credentials_vault_ok,
                        "credentials_vault_error": credentials_vault_error,
                        "router_configured": router_configured,
                        "router_available_routes": router_available_routes,
                        "orch_backend": status.resolved.as_str(),
                        "standalone": true,
                        "policy_all_passed": policy.all_passed,
                        "rattle_upstream_commit": RATTLE_UPSTREAM_COMMIT,
                        "rattle_compiler_executed": false,
                    }))
                    .unwrap()
                );
            } else {
                println!("JeoBts v{VERSION} doctor");
                println!("  Home:           {}", home.root.display());
                println!("  SQLite WAL DB:  {}", home.db_path().display());
                println!("  Bots:           {}", bots.len());
                println!(
                    "  Router:         {} ({} available route(s))",
                    if router_configured {
                        "configured"
                    } else {
                        "not configured"
                    },
                    router_available_routes
                );
                println!(
                    "  Orca bridge:    {}",
                    if login_snap.orca_available {
                        "connected"
                    } else {
                        "unavailable"
                    }
                );
                println!(
                    "  OAuth agents:   {} logged-in, {} model(s) ready",
                    login_snap.logged_in_agents.len(),
                    login_snap.total_available_models
                );
                for st in &login_snap.agents {
                    if !st.installed && !st.logged_in && st.orca_accounts.is_empty() {
                        continue;
                    }
                    let avail = st.models.iter().filter(|m| m.available).count();
                    println!(
                        "    - [OAuth] {:<10} installed={} logged_in={} account={} models={} orca_accts={}",
                        st.agent.as_str(),
                        st.installed,
                        st.logged_in,
                        st.active_managed_account.as_deref().unwrap_or("system"),
                        avail,
                        st.orca_accounts.len()
                    );
                }
                println!(
                    "  API/Local:      {} ready / {} supported",
                    configured_api_provider_count,
                    api_providers.len()
                );
                if let Some(ref verr) = credentials_vault_error {
                    println!("  Creds vault:    ERROR: {verr}");
                }
                for p in &api_providers {
                    let tag = if p.kind == "local" {
                        "[Local]"
                    } else {
                        "[API]"
                    };
                    println!(
                        "    - {:<7} {:<10} available={} auth={} stored_key={} model={}",
                        tag,
                        p.provider,
                        p.available,
                        p.auth_source,
                        p.has_stored_key,
                        p.default_model
                    );
                }
                println!(
                    "  tmux:           {}",
                    if tmux {
                        "available"
                    } else {
                        "not found (headless fallback)"
                    }
                );
                println!(
                    "  Orch backend:   {} (standalone native runtime)",
                    status.resolved.as_str()
                );
                println!(
                    "  Policy mirror:  {}",
                    if policy.all_passed { "PASS" } else { "FAIL" }
                );
                println!(
                    "  Rattle core:    specs pinned to {} (compiler not run on this host)",
                    RATTLE_UPSTREAM_COMMIT
                );
            }
            if !policy.all_passed {
                return Err("policy mirror self-checks failed".to_string());
            }
            Ok(())
        }
        "init" => {
            validate_flags(rest, &["--json"], &[])?;
            orch.init().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "home": home.root.to_string_lossy(),
                        "db": home.db_path().to_string_lossy()
                    }))
                    .unwrap()
                );
            } else {
                println!("JeoBts is ready in {}\n\n{NEXT_STEPS}", home.root.display());
            }
            Ok(())
        }
        "create" => handle_bot_create(&orch, rest),
        "list" => handle_bot_list(&orch, rest),
        "show" => handle_bot_show(&orch, rest),
        "edit" => handle_bot_edit(&orch, rest),
        "rm" | "remove" => handle_bot_rm(&orch, rest),
        "bot" => {
            let sub = rest.first().map(String::as_str).unwrap_or("list");
            let sub_rest = if rest.is_empty() { rest } else { &rest[1..] };
            match sub {
                "create" | "new" => handle_bot_create(&orch, sub_rest),
                "list" | "ls" => handle_bot_list(&orch, sub_rest),
                "show" => handle_bot_show(&orch, sub_rest),
                "edit" => handle_bot_edit(&orch, sub_rest),
                "rm" | "remove" => handle_bot_rm(&orch, sub_rest),
                other => Err(format!(
                    "unknown bot subcommand '{other}' (expected: create, list, show, edit, rm)"
                )),
            }
        }
        "auth" | "agents" => auth::handle_auth(&orch, rest),
        "provider" | "providers" => provider::handle_provider(&orch, rest),
        "login" => provider::handle_login(&orch, rest),
        "logout" => provider::handle_logout(&orch, rest),
        "account" | "accounts" => auth::handle_account(&orch, rest),
        "code" => auth::handle_code(&orch, rest),
        "ask" => {
            validate_flags(
                rest,
                &["--dry-run", "--confirm-owner", "--json"],
                &[
                    "--provider",
                    "--agent",
                    "--role",
                    "--account",
                    "--workspace",
                    "--profile",
                    "--model",
                    "--thinking",
                    "--claude-config-dir",
                    "--timeout-secs",
                    "--skills-dir",
                    "--mock-reply",
                ],
            )?;
            let pos = bot_first(rest);
            if pos.len() < 2 {
                return Err("usage: jbs ask <bot> <prompt> [--thinking auto|off|low|medium|high|max] [--dry-run] [--json]".to_string());
            }
            let opts = parse_ask_options(rest)?;
            let _turn_guard = orch.enter_interactive_turn_guard();
            let resp = orch
                .ask(&pos[0], &pos[1..].join(" "), &opts)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&resp).unwrap());
            } else {
                println!("{}", resp.text);
            }
            Ok(())
        }
        "tasks" => handle_tasks(&orch, rest),
        "setup" => handle_setup(&orch, rest),
        "router" => handle_router(&orch, rest),
        "room" => handle_room(&orch, rest),
        "channel" => handle_channel(&orch, rest),
        "schedule" => handle_schedule(&orch, rest),
        "memory" => handle_memory(&orch, rest),
        "mcp" => handle_mcp(&orch, rest),
        "team" => team::handle_team(&orch, rest),
        "evolve" => evolve::handle_evolve(&orch, rest),
        "orch" => handle_orch(&home, rest),
        "ui" => {
            validate_flags(
                rest,
                &["--dry-run", "--no-executor", "--allow-non-loopback"],
                &[
                    "--bot",
                    "--host",
                    "--port",
                    "--token-env",
                    "--token-file",
                    "--public-origin",
                    "--rate-limit",
                ],
            )?;
            host::load_service_env(&home)?;
            let host = flag_value(rest, "--host").unwrap_or_else(|| DEFAULT_HOST.to_string());
            let port = flag_value(rest, "--port")
                .map(|s| s.parse::<u16>().map_err(|_| format!("invalid port '{s}'")))
                .transpose()?
                .unwrap_or(DEFAULT_UI_PORT);
            let rate_limit_per_min = flag_value(rest, "--rate-limit")
                .map(|s| {
                    s.parse::<u32>()
                        .map_err(|_| format!("invalid rate limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(120);
            let bot = bot_flag(rest);
            if let Some(ref slug) = bot {
                if orch.show_bot(slug).is_err() {
                    return Err(format!(
                        "bot '@{slug}' not found; run `jbs list` to see available bots or `{}` to create it",
                        to_create(&orch, Some(slug))
                    ));
                }
            }
            let token = host::token_from_args(rest, |path| {
                eprintln!("Auth token is read from {}", path.display());
                host::token_from_file(&home, path)
            })?;
            let cfg = UiServeConfig {
                host,
                port,
                bot,
                token,
                token_env_name: flag_value(rest, "--token-env"),
                dry_run: has_flag(rest, "--dry-run"),
                no_executor: has_flag(rest, "--no-executor"),
                allow_non_loopback: has_flag(rest, "--allow-non-loopback"),
                rate_limit_per_min,
            };
            let options = HostOptions {
                public_origin: flag_value(rest, "--public-origin"),
                shutdown: host::stop_flag()?,
            };
            serve_ui_with(home, cfg, options).map_err(|e| e.to_string())
        }
        "serve" => {
            validate_flags(
                rest,
                &["--allow-non-loopback", "--ui"],
                &[
                    "--host",
                    "--port",
                    "--token",
                    "--rate-limit",
                    "--public-origin",
                ],
            )?;
            let host = flag_value(rest, "--host").unwrap_or_else(|| DEFAULT_HOST.to_string());
            let port = flag_value(rest, "--port")
                .map(|s| s.parse::<u16>().map_err(|_| format!("invalid port '{s}'")))
                .transpose()?
                .unwrap_or(DEFAULT_PORT);
            let rate_limit_per_min = flag_value(rest, "--rate-limit")
                .map(|s| {
                    s.parse::<u32>()
                        .map_err(|_| format!("invalid rate limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(60);
            let cfg = ServeConfig {
                host,
                port,
                token: flag_value(rest, "--token"),
                rate_limit_per_min,
                allow_non_loopback: has_flag(rest, "--allow-non-loopback"),
                enable_ui: has_flag(rest, "--ui"),
            };
            let options = HostOptions {
                public_origin: flag_value(rest, "--public-origin"),
                shutdown: host::stop_flag()?,
            };
            let channels = orch.channel_list().unwrap_or_default();
            let channels: Vec<_> = channels.into_iter().map(|s| s.channel).collect();
            warn(orch.channel_warnings(&channels));
            serve_with(home, cfg, options).map_err(|e| e.to_string())
        }
        "mobile" => mobile::handle_mobile(&home, rest),
        "service" => host::handle_service(&home, rest),
        "proxy-key" => host::handle_proxy_key(&home, rest),
        "import" => {
            validate_flags(rest, &["--dry-run", "--json"], &["--source"])?;
            let source = flag_value(rest, "--source").map(PathBuf::from);
            let dry_run = has_flag(rest, "--dry-run");
            let report = orch
                .import_bots(source.as_deref(), dry_run)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!(
                    "Import complete (dry_run={}): {} source(s), {} imported",
                    report.dry_run,
                    report.sources.len(),
                    report.imported.len()
                );
                for bot in report.imported.iter().filter_map(|s| orch.show_bot(s).ok()) {
                    println!("  {}", called(&bot));
                }
            }
            Ok(())
        }
        "policy" => {
            let (sub, policy_rest) = match rest.first().map(String::as_str) {
                Some("verify") => ("verify", &rest[1..]),
                Some(s) if s.starts_with('-') => ("verify", rest),
                Some(other) => (other, &rest[1..]),
                None => ("verify", rest),
            };
            if sub != "verify" {
                return Err(format!(
                    "unknown policy subcommand '{sub}' (expected: verify)"
                ));
            }
            validate_flags(policy_rest, &["--json"], &[])?;
            let report = run_policy_verification();
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!("Policy verification ({})", report.verification_mode);
                for c in &report.checks {
                    println!(
                        "  [{}] {:<15} {}",
                        if c.passed { "PASS" } else { "FAIL" },
                        c.crate_name,
                        c.detail
                    );
                }
                println!("Rattle upstream commit: {}", report.rattle_upstream_commit);
                println!(
                    "Rattle compiler executed: {}",
                    report.rattle_compiler_executed
                );
            }
            if !report.all_passed {
                return Err("one or more policy checks failed".to_string());
            }
            Ok(())
        }
        other => Err(format!(
            "unknown command '{other}'. Run `jbs --help` for usage."
        )),
    }
}

fn handle_channel(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "add" => {
            validate_flags(
                rest,
                &["--require-mention", "--no-require-mention", "--json"],
                &[
                    "--kind",
                    "--bot",
                    "--room",
                    "--webhook-env",
                    "--token-env",
                    "--signing-secret-env",
                    "--public-key-env",
                    "--channel-id",
                    "--allowed-channels",
                    "--allowed-users",
                ],
            )?;
            let name = first_positional(rest).ok_or_else(|| {
                "usage: jbs channel add <name> --kind discord|slack --bot <slug> [options]"
                    .to_string()
            })?;
            let kind_s = flag_value(rest, "--kind")
                .ok_or_else(|| "channel add requires --kind discord|slack".to_string())?;
            let kind = ChannelKind::from_str(&kind_s)?;
            let bot_slug =
                bot_flag(rest).ok_or_else(|| "channel add requires --bot <slug>".to_string())?;
            let req_yes = has_flag(rest, "--require-mention");
            let req_no = has_flag(rest, "--no-require-mention");
            if req_yes && req_no {
                return Err(
                    "pass only one of --require-mention or --no-require-mention".to_string()
                );
            }
            let require_mention = !req_no;
            let parse_csv = |flag: &str| -> Vec<String> {
                flag_value(rest, flag)
                    .map(|s| {
                        s.split(',')
                            .map(|v| v.trim().to_string())
                            .filter(|v| !v.is_empty())
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let summary = orch
                .channel_add(AddChannelParams {
                    name,
                    kind,
                    bot_slug,
                    room_id: flag_value(rest, "--room"),
                    webhook_env: flag_value(rest, "--webhook-env"),
                    token_env: flag_value(rest, "--token-env"),
                    signing_secret_env: flag_value(rest, "--signing-secret-env"),
                    public_key_env: flag_value(rest, "--public-key-env"),
                    channel_id: flag_value(rest, "--channel-id"),
                    allowed_channels: parse_csv("--allowed-channels"),
                    allowed_users: parse_csv("--allowed-users"),
                    require_mention,
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap());
            } else {
                println!(
                    "Added {} channel '{}' -> bot '{}' (require_mention={})",
                    summary.channel.kind,
                    summary.channel.name,
                    summary.channel.bot_slug,
                    summary.channel.require_mention
                );
                print_channel_env_status(&summary.channel, &summary.env_status);
            }
            warn(orch.channel_warnings(&[summary.channel]));
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &[])?;
            let channels = orch.channel_list().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "channels": channels })).unwrap()
                );
            } else if channels.is_empty() {
                println!("No channels configured.");
            } else {
                for s in channels {
                    println!(
                        "{:<18} {:<8} bot={:<14} env=[{}]",
                        s.channel.name,
                        s.channel.kind.as_str(),
                        s.channel.bot_slug,
                        format_env_badges(&s.channel, &s.env_status)
                    );
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &[])?;
            let name = first_positional(rest)
                .ok_or_else(|| "usage: jbs channel show <name> [--json]".to_string())?;
            let summary = orch.channel_show(&name).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap());
            } else {
                println!(
                    "Channel '{}' ({}) -> bot={}",
                    summary.channel.name, summary.channel.kind, summary.channel.bot_slug
                );
                if let Some(ref room) = summary.channel.room_id {
                    println!("  Room:             {room}");
                }
                if let Some(ref cid) = summary.channel.channel_id {
                    println!("  Channel ID:       {cid}");
                }
                println!("  Require mention:  {}", summary.channel.require_mention);
                if let Some(ref cur) = summary.cursor {
                    println!("  Cursor:           {cur}");
                }
                print_channel_env_status(&summary.channel, &summary.env_status);
            }
            Ok(())
        }
        "remove" | "rm" => {
            validate_flags(rest, &["--json"], &[])?;
            let name = first_positional(rest)
                .ok_or_else(|| "usage: jbs channel remove <name> [--json]".to_string())?;
            let removed = orch.channel_remove(&name).map_err(|e| e.to_string())?;
            if !removed {
                return Err(format!("channel '{name}' not found"));
            }
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "removed": name })).unwrap()
                );
            } else {
                println!("Removed channel '{name}'");
            }
            Ok(())
        }
        "test" => {
            validate_flags(rest, &["--dry-run", "--json"], &["--message"])?;
            let name = first_positional(rest).ok_or_else(|| {
                "usage: jbs channel test <name> [--message '...'] [--dry-run] [--json]".to_string()
            })?;
            let msg = flag_value(rest, "--message");
            let res = orch
                .channel_test(&name, msg.as_deref(), has_flag(rest, "--dry-run"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Channel test '{}' ({}, dry_run={}): transport={} chunks_sent={} payloads={} redacted={}",
                    res.channel,
                    res.kind,
                    res.dry_run,
                    res.transport,
                    res.chunks_sent,
                    res.payloads.len(),
                    res.redacted_lines
                );
            }
            Ok(())
        }
        "send" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &["--message", "--thread-ts"],
            )?;
            let name = first_positional(rest).ok_or_else(|| {
                "usage: jbs channel send <name> --message '...' [--thread-ts TS] [--dry-run] [--json]"
                    .to_string()
            })?;
            let message = flag_value(rest, "--message")
                .ok_or_else(|| "channel send requires --message '...'".to_string())?;
            let thread_ts = flag_value(rest, "--thread-ts");
            let res = orch
                .channel_send(
                    &name,
                    &message,
                    thread_ts.as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Sent to '{}' ({}, dry_run={}): transport={} chunks_sent={} payloads={} redacted={}",
                    res.channel,
                    res.kind,
                    res.dry_run,
                    res.transport,
                    res.chunks_sent,
                    res.payloads.len(),
                    res.redacted_lines
                );
            }
            Ok(())
        }
        "listen" => {
            validate_flags(
                rest,
                &["--once", "--dry-run", "--json"],
                &[
                    "--interval-secs",
                    "--max-polls",
                    "--provider",
                    "--profile",
                    "--model",
                    "--claude-config-dir",
                    "--timeout-secs",
                    "--skills-dir",
                    "--mock-reply",
                ],
            )?;
            let name = first_positional(rest).ok_or_else(|| {
                "usage: jbs channel listen <name> [--once] [--interval-secs N] [--max-polls N] [--dry-run] [--provider ...] [--model ...] [--json]"
                    .to_string()
            })?;
            let interval_secs = flag_value(rest, "--interval-secs")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --interval-secs '{s}'"))
                })
                .transpose()?
                .unwrap_or(CHANNEL_POLL_MIN_INTERVAL_SECS);
            let max_polls = flag_value(rest, "--max-polls")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --max-polls '{s}'"))
                })
                .transpose()?;
            let dry_run = has_flag(rest, "--dry-run");
            let ask_opts = parse_ask_options(rest)?;
            // A dry run asks no AI, and `--provider` replaces the one of the bot.
            if !dry_run && ask_opts.provider.is_none() {
                if let Ok(summary) = orch.channel_show(&name) {
                    warn(orch.channel_polling_warning(&summary.channel));
                }
            }
            let report = orch
                .channel_listen(
                    &name,
                    &ChannelListenOptions {
                        once: has_flag(rest, "--once"),
                        interval_secs,
                        max_polls,
                        dry_run,
                        ask_opts,
                    },
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!(
                    "Channel listen '{}' ({}): polls={} seen={} processed={} skipped={} replies_sent={} cursor={}",
                    report.channel,
                    report.kind,
                    report.polls,
                    report.messages_seen,
                    report.messages_processed,
                    report.messages_skipped,
                    report.replies_sent,
                    report.cursor.as_deref().unwrap_or("-")
                );
                if report.first_poll && !report.dry_run {
                    println!(
                        "This was the first check of the channel, so older messages got no answer. New ones will."
                    );
                }
            }
            Ok(())
        }
        other => Err(format!("unknown channel subcommand '{other}'")),
    }
}

/// For example that the bot of a channel cannot answer strangers, before one writes.
fn warn(warnings: impl IntoIterator<Item = String>) {
    for text in warnings {
        eprintln!("warning: {text}");
    }
}

fn format_env_badges(ch: &jeo_bot_types::ChannelConfig, st: &ChannelEnvStatus) -> String {
    let mut parts = Vec::new();
    for (name, flag) in [
        (&ch.webhook_env, st.webhook_env_set),
        (&ch.token_env, st.token_env_set),
        (&ch.signing_secret_env, st.signing_secret_env_set),
        (&ch.public_key_env, st.public_key_env_set),
    ] {
        if let Some(n) = name {
            parts.push(format!(
                "{n}={}",
                if flag == Some(true) { "set" } else { "missing" }
            ));
        }
    }
    parts.join(", ")
}

fn print_channel_env_status(ch: &jeo_bot_types::ChannelConfig, st: &ChannelEnvStatus) {
    let entries = [
        ("webhook_env", &ch.webhook_env, st.webhook_env_set),
        ("token_env", &ch.token_env, st.token_env_set),
        (
            "signing_secret_env",
            &ch.signing_secret_env,
            st.signing_secret_env_set,
        ),
        ("public_key_env", &ch.public_key_env, st.public_key_env_set),
    ];
    for (label, name, flag) in entries {
        if let Some(env_name) = name {
            println!(
                "  {:<18} {} ({})",
                format!("{label}:"),
                env_name,
                if flag == Some(true) { "set" } else { "missing" }
            );
        }
    }
}

fn handle_room(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "create" => {
            validate_flags(
                rest,
                &["--json"],
                &["--members", "--max-hops", "--max-turns"],
            )?;
            let name = first_positional(rest)
                .ok_or_else(|| "usage: jbs room create <name> --members a,b [--max-hops 4] [--max-turns 12] [--json]".to_string())?;
            let members: Vec<String> = flag_value(rest, "--members")
                .map(|s| {
                    s.split(',')
                        .map(|m| bot_name(m.trim()))
                        .filter(|m| !m.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let max_hops = flag_value(rest, "--max-hops")
                .map(|s| {
                    s.parse::<u32>()
                        .map_err(|_| format!("invalid --max-hops '{s}'"))
                })
                .transpose()?
                .unwrap_or(DEFAULT_ROOM_MAX_HOPS);
            let max_turns = flag_value(rest, "--max-turns")
                .map(|s| {
                    s.parse::<u32>()
                        .map_err(|_| format!("invalid --max-turns '{s}'"))
                })
                .transpose()?
                .unwrap_or(DEFAULT_ROOM_MAX_TURNS);
            let room = orch
                .room_create(&name, &members, max_hops, max_turns)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&room).unwrap());
            } else {
                println!(
                    "Created room '{}' ({}) with members {:?}",
                    room.id, room.name, room.members
                );
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &[])?;
            let rooms = orch.room_list().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "rooms": rooms })).unwrap()
                );
            } else if rooms.is_empty() {
                println!("No rooms found.");
            } else {
                for r in rooms {
                    println!(
                        "{:<16} {:<16} hops={} turns={} stopped={} members={}",
                        r.id,
                        r.name,
                        r.max_hops,
                        r.max_turns,
                        r.stopped_through_seq,
                        r.members.join(",")
                    );
                }
            }
            Ok(())
        }
        "post" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &[
                    "--sender",
                    "--provider",
                    "--profile",
                    "--model",
                    "--claude-config-dir",
                    "--timeout-secs",
                    "--skills-dir",
                    "--mock-reply",
                ],
            )?;
            let pos = positionals(rest);
            if pos.len() < 2 {
                return Err("usage: jbs room post <room_id> <message> [--sender human] [--dry-run] [--mock-reply bot=text] [--json]".to_string());
            }
            let sender = flag_value(rest, "--sender").unwrap_or_else(|| "human".to_string());
            let opts = parse_ask_options(rest)?;
            let out = orch
                .room_post(&pos[0], &sender, &pos[1..].join(" "), &opts)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            } else {
                let said = &out.human_message;
                let nobody_called = out.handoffs.is_empty();
                let label = format!("[#{} {}]: ", said.sequence, said.sender);
                println!("{}", tui::render::question_text(&label, &said.text));
                for m in out.bot_messages {
                    let label = format!("[#{} {} hop={}]: ", m.sequence, m.sender, m.hop);
                    println!("{}", tui::render::question_text(&label, &m.text));
                }
                for h in out.handoffs {
                    if h.status != jeo_bot_types::HandoffStatus::Done {
                        let label = format!("  handoff -> {} status={} ", h.to_bot, h.status);
                        let error = h.error.unwrap_or_default();
                        println!("{}", tui::render::question_text(&label, &error));
                    }
                }
                if out.shared_names.is_empty() && !nobody_called {
                    return Ok(());
                }
                let rooms = orch.room_list().map_err(|e| e.to_string())?;
                let room = rooms.into_iter().find(|r| r.id == pos[0]);
                let members = room.map(|r| r.members).unwrap_or_default();
                let members: Vec<_> = members.iter().flat_map(|m| orch.show_bot(m)).collect();
                for name in &out.shared_names {
                    let same = members.iter().filter(|b| is_named(b, name));
                    let slugs: Vec<_> = same.map(|b| format!("@{}", b.slug)).collect();
                    println!(
                        "{} have the name {}, so it called nobody. Use the short name.",
                        slugs.join(" and "),
                        tui::render::written_text(name)
                    );
                }
                if out.shared_names.is_empty() {
                    let members: Vec<_> = members.iter().map(called).collect();
                    println!(
                        "No bot was called, so nobody answers. Name a member: {}",
                        members.join(", ")
                    );
                }
            }
            Ok(())
        }
        "history" => {
            validate_flags(rest, &["--json"], &["--limit"])?;
            let room_id = first_positional(rest).ok_or_else(|| {
                "usage: jbs room history <room_id> [--limit 50] [--json]".to_string()
            })?;
            let limit: usize = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(50);
            let (room, messages, handoffs) = orch
                .room_history(&room_id, limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "room": room,
                        "messages": messages,
                        "handoffs": handoffs,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Room {} ({}) stopped_through_seq={}",
                    room.id, room.name, room.stopped_through_seq
                );
                for m in messages {
                    let label = format!("  [#{} {} hop={}]: ", m.sequence, m.sender, m.hop);
                    println!("{}", tui::render::question_text(&label, &m.text));
                }
            }
            Ok(())
        }
        "stop" => {
            validate_flags(rest, &["--json"], &[])?;
            let room_id = first_positional(rest)
                .ok_or_else(|| "usage: jbs room stop <room_id> [--json]".to_string())?;
            let stopped = orch.room_stop(&room_id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&stopped).unwrap());
            } else {
                println!(
                    "Stopped room {} through seq {} (cancelled {} handoff(s))",
                    stopped.room_id, stopped.stopped_through_seq, stopped.cancelled_handoffs
                );
            }
            Ok(())
        }
        other => Err(format!("unknown room subcommand '{other}'")),
    }
}

/// How many lines of an answer `jbs schedule list` shows.
const LISTED_ANSWER_LINES: usize = 3;

/// When a schedule ran and how it went: `2026-12-31 09:00 UTC, done`.
///
/// `asks` is the task that the run left for the owner's OK, as it is now.
fn run_state(run: &ScheduleRun, asks: Option<&TaskRecord>) -> String {
    let at = run.started_at.get(..16).unwrap_or(&run.started_at);
    let state = match run.status.as_str() {
        "ok" => "done",
        "quiet" => "done, nothing to report",
        "error" => "failed",
        "needs_confirm" => match asks.map(|task| task.state) {
            Some(TaskState::NeedsConfirm) => "waits for your OK",
            _ => "asked for your OK",
        },
        other => other,
    };
    let sent = match run.delivery_status.as_deref() {
        Some("channel_error" | "missing_channel_target") => ", not sent to the channel",
        _ => "",
    };
    format!("{} UTC, {state}{sent}", at.replace('T', " "))
}

/// The answer of a run, or why there is none. A bot with nothing to report sends a code word.
fn run_text(run: &ScheduleRun, asks: Option<&TaskRecord>) -> String {
    if let Some(task) = asks {
        return match task.state {
            TaskState::NeedsConfirm => how_to_answer(task.id),
            state => format!(
                "Task #{} is {}. See: jbs tasks show {0}",
                task.id,
                state.as_str()
            ),
        };
    }
    let text = run.error.as_ref().or(run.output.as_ref());
    let text = text.filter(|_| run.status != "quiet");
    tui::render::written_text(text.map_or("", String::as_str).trim())
}

/// Where a task that waits for the owner's OK gets it.
fn how_to_answer(task: u64) -> String {
    format!(
        "Task #{task}: answer on the page (jbs ui), or allow it with: jbs tasks confirm {task} 1"
    )
}

fn handle_schedule(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "add" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--bot",
                    "--name",
                    "--prompt",
                    "--cron",
                    "--every-ms",
                    "--once-at",
                    "--delivery",
                    "--channel",
                    "--webhook-env",
                    "--webhook",
                ],
            )?;
            let slug = bot_flag(rest)
                .ok_or_else(|| "usage: jbs schedule add --bot <slug> --name <n> --prompt <p> [--cron <expr> | --every-ms <ms> | --once-at <iso>]".to_string())?;
            let name = flag_value(rest, "--name").unwrap_or_else(|| "scheduled-task".to_string());
            let prompt = flag_value(rest, "--prompt")
                .ok_or_else(|| "schedule add requires --prompt".to_string())?;
            let cron_expr = flag_value(rest, "--cron");
            let every_ms = flag_value(rest, "--every-ms")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --every-ms '{s}'"))
                })
                .transpose()?;
            let once_at = flag_value(rest, "--once-at");
            let kind = if cron_expr.is_some() {
                ScheduleKind::Cron
            } else if every_ms.is_some() {
                ScheduleKind::Interval
            } else if once_at.is_some() {
                ScheduleKind::Once
            } else {
                return Err("specify one of --cron, --every-ms, or --once-at".to_string());
            };
            let delivery_mode = flag_value(rest, "--delivery")
                .map(|s| DeliveryMode::from_str(&s))
                .transpose()?
                .unwrap_or(DeliveryMode::OnChange);
            let delivery_target = flag_value(rest, "--channel")
                .or_else(|| flag_value(rest, "--webhook-env"))
                .or_else(|| flag_value(rest, "--webhook"));
            let rule = orch
                .schedule_add(
                    &slug,
                    &name,
                    kind,
                    cron_expr.as_deref(),
                    every_ms,
                    once_at.as_deref(),
                    &prompt,
                    delivery_mode,
                    delivery_target.as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rule).unwrap());
            } else {
                println!("Added schedule rule '{}' for bot '{}'", rule.id, rule.slug);
                let target = rule.delivery_target.as_deref().unwrap_or_default();
                let place = match rule.delivery_mode {
                    DeliveryMode::Slack => format!("go to Slack ({target})"),
                    DeliveryMode::Discord => format!("go to Discord ({target})"),
                    _ => "stay on this computer".to_string(),
                };
                println!(
                    "Its answers {place}. Read the last one with: jbs schedule show {}",
                    rule.id
                );
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = bot_flag(rest);
            let rules = orch
                .schedule_list(bot.as_deref())
                .map_err(|e| e.to_string())?;
            let last_run = |id: &str| {
                let runs = orch.schedule_runs(id, 1).map_err(|e| e.to_string())?;
                Ok::<_, String>(runs.into_iter().next())
            };
            if has_flag(rest, "--json") {
                let mut listed = Vec::new();
                for rule in &rules {
                    let mut entry = json!(rule);
                    entry["last_run"] = json!(last_run(&rule.id)?);
                    listed.push(entry);
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "rules": listed })).unwrap()
                );
            } else if rules.is_empty() {
                println!("No schedule rules configured.");
            } else {
                for r in rules {
                    println!(
                        "{:<16} {:<14} {:<9} enabled={} {}",
                        r.id,
                        r.slug,
                        r.schedule_kind.as_str(),
                        r.enabled,
                        r.name
                    );
                    let Some(run) = last_run(&r.id)? else {
                        println!("  No run yet.");
                        continue;
                    };
                    let asks = orch.schedule_run_task(&run).map_err(|e| e.to_string())?;
                    println!("  Last run: {}", run_state(&run, asks.as_ref()));
                    let text = run_text(&run, asks.as_ref());
                    let lines: Vec<&str> = text
                        .lines()
                        .filter(|line| !line.trim().is_empty())
                        .collect();
                    let mut cut = lines.len() > LISTED_ANSWER_LINES;
                    for line in lines.iter().take(LISTED_ANSWER_LINES) {
                        let line = line.trim_end();
                        let start: String = line.chars().take(100).collect();
                        let more = if start.len() < line.len() { "…" } else { "" };
                        cut |= !more.is_empty();
                        let line = format!("{start}{more}");
                        println!("{}", tui::render::question_text("  | ", &line));
                    }
                    if cut {
                        println!("  All of it: jbs schedule show {}", r.id);
                    }
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &["--limit"])?;
            let usage = "usage: jbs schedule show <id> [--limit <runs>] [--json]";
            let id = first_positional(rest).ok_or(usage)?;
            let limit = flag_value(rest, "--limit").map(|n| n.parse::<usize>());
            let limit = limit.transpose().map_err(|_| usage)?.unwrap_or(1).max(1);
            let rules = orch.schedule_list(None).map_err(|e| e.to_string())?;
            let rule = rules.into_iter().find(|r| r.id == id);
            let rule = rule.ok_or_else(|| format!("no schedule '{id}'. See: jbs schedule list"))?;
            let runs = orch.schedule_runs(&id, limit).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                let shown = json!({ "rule": rule, "runs": runs });
                println!("{}", serde_json::to_string_pretty(&shown).unwrap());
                return Ok(());
            }
            let name = tui::render::written_text(&rule.name);
            println!("{}  {name} (@{})", rule.id, rule.slug);
            println!("{}", tui::render::question_text("Prompt: ", &rule.prompt));
            if runs.is_empty() {
                println!("\nNo run yet.");
            }
            for run in &runs {
                let asks = orch.schedule_run_task(run).map_err(|e| e.to_string())?;
                let state = run_state(run, asks.as_ref());
                match run_text(run, asks.as_ref()).as_str() {
                    "" => println!("\n{state}"),
                    text => println!("\n{state}:\n{text}"),
                }
            }
            Ok(())
        }
        "tick" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &[
                    "--provider",
                    "--profile",
                    "--model",
                    "--claude-config-dir",
                    "--timeout-secs",
                    "--skills-dir",
                    "--mock-reply",
                ],
            )?;
            let opts = parse_ask_options(rest)?;
            let report = orch.schedule_tick(&opts, None).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!(
                    "Scheduler tick: ran={} deferred={} skipped_leased={}",
                    report.ran, report.deferred, report.skipped_leased
                );
                for run in &report.runs {
                    let asks = orch.schedule_run_task(run).map_err(|e| e.to_string())?;
                    if let Some(task) = asks {
                        println!(
                            "@{} waits for your OK. {}",
                            run.slug,
                            how_to_answer(task.id)
                        );
                    }
                }
            }
            Ok(())
        }
        "remove" | "rm" => {
            validate_flags(rest, &["--json"], &[])?;
            let id = first_positional(rest)
                .ok_or_else(|| "usage: jbs schedule remove <id>".to_string())?;
            let removed = orch.schedule_remove(&id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": removed, "id": id })).unwrap()
                );
            } else {
                println!(
                    "{}",
                    if removed {
                        format!("Removed rule '{id}'")
                    } else {
                        format!("Rule '{id}' not found")
                    }
                );
            }
            Ok(())
        }
        other => Err(format!("unknown schedule subcommand '{other}'")),
    }
}

fn handle_memory(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "add" => {
            validate_flags(rest, &["--force", "--json"], &["--source", "--tags"])?;
            let pos = bot_first(rest);
            if pos.len() < 2 {
                return Err("usage: jbs memory add <bot> <fact...> [--source user] [--tags a,b] [--force] [--json]".to_string());
            }
            let source = flag_value(rest, "--source").unwrap_or_else(|| "user".to_string());
            let tags: Vec<String> = flag_value(rest, "--tags")
                .map(|s| {
                    s.split(',')
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let entry = orch
                .memory_add(
                    &pos[0],
                    &source,
                    &pos[1..].join(" "),
                    &tags,
                    has_flag(rest, "--force"),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&entry).unwrap());
            } else {
                println!("Saved memory '{}' for bot '{}'", entry.id, entry.bot_slug);
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &["--bot", "--limit"])?;
            let bot = bot_flag(rest);
            let limit: usize = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(50);
            let entries = orch
                .memory_list(bot.as_deref(), limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "memories": entries })).unwrap()
                );
            } else {
                for m in entries {
                    println!("{:<16} [{}] {}", m.id, m.bot_slug, m.content);
                }
            }
            Ok(())
        }
        "search" => {
            validate_flags(rest, &["--json"], &["--bot", "--limit"])?;
            let query = first_positional(rest).ok_or_else(|| {
                "usage: jbs memory search <query> [--bot <slug>] [--json]".to_string()
            })?;
            let bot = bot_flag(rest);
            let limit: usize = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(20);
            let entries = orch
                .memory_search(&query, bot.as_deref(), limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "memories": entries })).unwrap()
                );
            } else {
                for m in entries {
                    println!("{:<16} [{}] {}", m.id, m.bot_slug, m.content);
                }
            }
            Ok(())
        }
        "forget" => {
            validate_flags(rest, &["--json"], &[])?;
            let id = first_positional(rest)
                .ok_or_else(|| "usage: jbs memory forget <id>".to_string())?;
            let report = orch.memory_forget_report(&id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": report.removed,
                        "id": id,
                        "removed_count": report.state_db_removed_count,
                        "additional_removed": report.additional_state_db_removed,
                    }))
                    .unwrap()
                );
            } else if report.removed {
                if report.additional_state_db_removed > 0 {
                    println!(
                        "Forgot memory '{id}' (removed {} matching state.db fact(s), including {} additional)",
                        report.state_db_removed_count,
                        report.additional_state_db_removed
                    );
                } else {
                    println!("Forgot memory '{id}'");
                }
            } else {
                println!("Memory '{id}' not found");
            }
            Ok(())
        }
        "stats" => {
            validate_flags(rest, &["--json"], &[])?;
            let slug = first_bot(rest)
                .ok_or_else(|| "usage: jbs memory stats <bot> [--json]".to_string())?;
            let stats = orch.memory_stats(&slug).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&stats).unwrap());
            } else {
                println!("Memory stats for '{}'", stats.bot_slug);
                println!(
                    "  Core (MEMORY.md):  {} line(s), {} char(s), ~{} tok (cap={} lines / {} chars)",
                    stats.core_lines,
                    stats.core_chars,
                    stats.core_estimated_tokens,
                    stats.core_line_cap,
                    stats.core_budget_chars
                );
                println!(
                    "  Recall (FTS5):     {} entry(ies), ~{} tok",
                    stats.recall_entries, stats.recall_estimated_tokens
                );
                println!(
                    "  Archival (md):     {} file(s) ({}), {} line(s), {} byte(s)",
                    stats.archival_files.len(),
                    if stats.archival_files.is_empty() {
                        "none".to_string()
                    } else {
                        stats.archival_files.join(", ")
                    },
                    stats.archival_lines,
                    stats.archival_bytes
                );
                println!("  Tombstones (14d):  {}", stats.tombstone_count);
            }
            Ok(())
        }
        "compact" => {
            validate_flags(rest, &["--json"], &["--keep"])?;
            let slug = first_bot(rest).ok_or_else(|| {
                "usage: jbs memory compact <bot> [--keep <n>] [--json]".to_string()
            })?;
            let keep = flag_value(rest, "--keep")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --keep '{s}'"))
                })
                .transpose()?
                .unwrap_or(20);
            let result = orch
                .memory_compact(&slug, keep)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&result).unwrap());
            } else {
                println!(
                    "Compacted '{}' memory: kept={} archived={} indexed_recall={} skipped_forgotten={} archive={}",
                    result.bot_slug,
                    result.kept_core_lines,
                    result.archived_lines,
                    result.indexed_recall_entries,
                    result.skipped_forgotten,
                    result.archive_path
                );
            }
            Ok(())
        }
        other => Err(format!("unknown memory subcommand '{other}'")),
    }
}

fn handle_mcp(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" => {
            validate_flags(rest, &["--json"], &[])?;
            let slug =
                first_bot(rest).ok_or_else(|| "usage: jbs mcp list <bot> [--json]".to_string())?;
            let servers = orch.mcp_list(&slug).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "servers": servers })).unwrap()
                );
            } else if servers.is_empty() {
                println!("No MCP servers configured for bot '{slug}'.");
            } else {
                for s in servers {
                    println!(
                        "{:<20} {:<6} enabled={} allowed={}",
                        s.name, s.transport, s.enabled, s.allowed_for_bot
                    );
                }
            }
            Ok(())
        }
        "check" => {
            validate_flags(rest, &["--json"], &[])?;
            let slug =
                first_bot(rest).ok_or_else(|| "usage: jbs mcp check <bot> [--json]".to_string())?;
            let servers = orch.mcp_list(&slug).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({ "ok": true, "bot": slug, "servers": servers })
                    )
                    .unwrap()
                );
            } else {
                println!(
                    "Validated {} MCP server(s) for bot '{slug}'.",
                    servers.len()
                );
            }
            Ok(())
        }
        "call" => {
            validate_flags(rest, &["--json", "--confirm-owner"], &["--args-json"])?;
            let pos = bot_first(rest);
            if pos.len() != 3 {
                return Err(
                    "usage: jbs mcp call <bot> <server> <tool> [--args-json <json>] [--confirm-owner] [--json]"
                        .to_string(),
                );
            }
            let args_val: serde_json::Value = match flag_value(rest, "--args-json") {
                Some(raw) => {
                    let v: serde_json::Value = serde_json::from_str(&raw)
                        .map_err(|e| format!("invalid --args-json: {e}"))?;
                    if !v.is_object() {
                        return Err("--args-json must be a JSON object".to_string());
                    }
                    v
                }
                None => json!({}),
            };
            let _turn_guard = orch.enter_interactive_turn_guard();
            let result = orch
                .mcp_call_tool(
                    &pos[0],
                    &pos[1],
                    &pos[2],
                    &args_val,
                    has_flag(rest, "--confirm-owner"),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&result).unwrap());
            } else {
                println!("{}", result);
            }
            Ok(())
        }
        other => Err(format!("unknown mcp subcommand '{other}'")),
    }
}

fn handle_orch(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "status" => {
            validate_flags(rest, &["--json"], &["--backend"])?;
            let requested = flag_value(rest, "--backend")
                .map(|s| OrchBackendKind::from_str(&s))
                .transpose()?;
            let status = orch_status(home, requested);
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&status).unwrap());
            } else {
                println!("=== JeoBts Orchestrator ===");
                println!("Home: {}", status.home);
                println!("Backend: {} -> {}", status.configured, status.resolved);
                println!(
                    "tmux: {}",
                    if status.tmux_available {
                        "available"
                    } else {
                        "missing"
                    }
                );
                println!("Mode: standalone native orchestrator");
                println!("Bots: {} | Rooms: {}", status.bot_count, status.room_count);
            }
            Ok(())
        }
        "backends" => {
            validate_flags(rest, &["--json"], &[])?;
            let backends = list_backends();
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "backends": backends })).unwrap()
                );
            } else {
                for b in backends {
                    println!(
                        "{:<10} available={:<5} opt_in_only={:<5} {}",
                        b.kind.as_str(),
                        b.available,
                        b.opt_in_only,
                        b.description
                    );
                }
            }
            Ok(())
        }
        other => Err(format!("unknown orch subcommand '{other}'")),
    }
}

/// Bot and options for a bare `jbs`: live chat with the default bot, or a dry run without a
/// bot when there is none yet.
fn default_repl_target(orch: &BotOrchestrator) -> (Option<String>, AskOptions) {
    let bot = orch.default_bot();
    let opts = AskOptions {
        dry_run: bot.is_none(),
        ..Default::default()
    };
    (bot, opts)
}

/// In-memory REPL conversation, kept separately for each bot and dropped on exit.
#[derive(Default)]
struct ReplHistory {
    turns: BTreeMap<String, Vec<ChatMessage>>,
    /// Bots whose turns go back to text of people in a channel.
    after_channel_text: BTreeSet<String>,
}

impl ReplHistory {
    fn turns(&self, slug: &str) -> Vec<ChatMessage> {
        self.turns.get(slug).cloned().unwrap_or_default()
    }

    fn has_channel_text(&self, slug: &str) -> bool {
        self.after_channel_text.contains(slug)
    }

    /// Go on from what was said, unless the message goes back to another task (`/followup`).
    fn go_on(&self, slug: &str, opts: &mut AskOptions) {
        if opts.history.is_empty() {
            opts.history = self.turns(slug);
        }
    }

    /// Adds one exchange, then drops the oldest exchanges beyond the limits. The newest
    /// exchange is always kept.
    fn record(&mut self, slug: &str, prompt: &str, reply: &str) {
        let turns = self.turns.entry(slug.to_string()).or_default();
        for (role, content) in [("user", prompt), ("assistant", reply)] {
            turns.push(ChatMessage {
                role: role.to_string(),
                content: content.to_string(),
            });
        }
        let mut tokens: usize = turns.iter().map(|m| estimate_tokens(&m.content)).sum();
        let mut drop = 0;
        while turns.len() - drop > 2
            && (turns.len() - drop > REPL_HISTORY_MAX_MESSAGES || tokens > REPL_HISTORY_MAX_TOKENS)
        {
            tokens -= turns[drop..drop + 2]
                .iter()
                .map(|m| estimate_tokens(&m.content))
                .sum::<usize>();
            drop += 2;
        }
        turns.drain(..drop);
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

fn compute_mode_and_thinking(
    orch: &BotOrchestrator,
    bot_slug: &str,
    opts: &AskOptions,
) -> (ExecutionMode, ThinkingLevel, String) {
    let bot = orch.show_bot(bot_slug).ok();
    let has_router = orch.home.load_router_config().ok().flatten().is_some();
    let mode = match opts.provider {
        Some(ProviderKind::Router) => ExecutionMode::Router {
            profile: opts.router_profile.unwrap_or_default(),
        },
        Some(p) => {
            let m = opts
                .model
                .clone()
                .or_else(|| bot.as_ref().and_then(|b| b.model.clone()));
            ExecutionMode::pinned(p.as_str(), m)
        }
        None => {
            let bot_provider = bot
                .as_ref()
                .and_then(|b| b.provider.as_deref())
                .and_then(|p| ProviderKind::from_str(p).ok());
            match bot_provider {
                Some(ProviderKind::Router) => ExecutionMode::Router {
                    profile: opts.router_profile.unwrap_or_default(),
                },
                Some(p) => {
                    let m = opts
                        .model
                        .clone()
                        .or_else(|| bot.as_ref().and_then(|b| b.model.clone()));
                    ExecutionMode::pinned(p.as_str(), m)
                }
                None if has_router => ExecutionMode::Router {
                    profile: opts.router_profile.unwrap_or_default(),
                },
                None => ExecutionMode::Auto,
            }
        }
    };
    let (thinking, src) = if let Some(lvl) = opts.thinking {
        (lvl, "session")
    } else if let Some(lvl) = bot.as_ref().and_then(|b| b.thinking) {
        (lvl, "bot")
    } else {
        let g = orch
            .home
            .load_router_config()
            .ok()
            .flatten()
            .map(|c| c.default_thinking)
            .unwrap_or(ThinkingLevel::Auto);
        (g, "global")
    };
    (mode, thinking, src.to_string())
}

/// The command that creates a bot. `setup` also writes the routes, so it stops when there are some.
fn to_create(orch: &BotOrchestrator, slug: Option<&str>) -> String {
    match (orch.home.router_config_path().exists(), slug) {
        (true, slug) => format!(
            "jbs create {} --provider router",
            slug.unwrap_or(DEFAULT_BOT)
        ),
        (false, Some(slug)) => format!("jbs setup --default-bot {slug}"),
        (false, None) => "jbs setup".to_string(),
    }
}

/// What to do when there is no bot to talk to.
fn no_bot_yet(orch: &BotOrchestrator) -> String {
    format!(
        "There is no bot yet. Run `{}` in your project folder to create one, or `jbs team templates install --all` for the starter team.",
        to_create(orch, None)
    )
}

/// The bot of `--bot`, if there is one of that name.
fn named_bot(orch: &BotOrchestrator, args: &[String]) -> Result<Option<String>, String> {
    let Some(slug) = bot_flag(args) else {
        return Ok(None);
    };
    if orch.show_bot(&slug).is_err() {
        return Err(format!(
            "bot '@{slug}' not found; run `jbs list` to see available bots or `{}` to create it",
            to_create(orch, Some(&slug))
        ));
    }
    Ok(Some(slug))
}

fn launch_interactive(
    orch: &BotOrchestrator,
    bot: Option<&str>,
    opts: AskOptions,
    plain: bool,
    no_tui: bool,
) -> Result<(), String> {
    let use_tui = tui::should_use_tui(
        io::stdin().is_terminal(),
        io::stdout().is_terminal(),
        plain,
        no_tui,
    );
    if use_tui {
        run_tui_session(orch, bot, opts)
    } else {
        match bot {
            Some(slug) if opts.dry_run => {
                println!("Test chat with @{slug} (--dry-run): every answer is sample text")
            }
            Some(slug) => println!("Chatting live with @{slug}"),
            None => println!("{}", no_bot_yet(orch)),
        }
        run_repl(orch, bot, opts)
    }
}

/// The bots that Ctrl+B goes through. A paused one would end the round.
fn bots_to_talk_to(orch: &BotOrchestrator) -> Vec<String> {
    let bots = orch.list_bots().unwrap_or_default().into_iter();
    bots.filter(|b| !b.paused).map(|b| b.slug).collect()
}

/// The bot of that slug, or why nobody can talk to it. Bots may have been added, removed, paused
/// or resumed in another window, so Ctrl+B gets a new round.
fn bot_to_switch_to(
    orch: &BotOrchestrator,
    app: &mut tui::TuiApp,
    slug: &str,
) -> Result<BotConfig, String> {
    app.available_bots = bots_to_talk_to(orch);
    match orch.show_bot(slug) {
        Ok(bot) if bot.paused => Err(format!("Bot '@{}' is paused; resume it first", bot.slug)),
        Ok(bot) => Ok(bot),
        Err(_) => Err(format!("Unknown bot '@{slug}'")),
    }
}

fn refresh_tui_memory(orch: &BotOrchestrator, app: &mut tui::TuiApp) {
    if let Ok(stats) = orch.memory_stats(&app.active_bot) {
        app.memory_core_lines = stats.core_lines;
        app.memory_recall_count = stats.recall_entries;
        app.token_saved_pct = None;
    }
}

fn apply_tui_account_switch(
    orch: &BotOrchestrator,
    app: &mut tui::TuiApp,
    default_opts: &mut AskOptions,
    agent: jeo_bot_types::CliAgentKind,
    account: &str,
) {
    match orch.account_select(jeo_bot_bots::AccountSelectParams {
        agent,
        account: account.to_string(),
        model: None,
        role: None,
        claude_config_dir: default_opts.claude_config_dir.clone(),
    }) {
        Ok(sel) => {
            let snap = orch.auth_status(true, default_opts.claude_config_dir.as_deref());
            app.apply_agents_snapshot(snap);
            // M3: Never store a per-agent account selection as a global override across
            // other agents; `account_select` already persists the active account per agent.
            app.managed_account = None;
            default_opts.managed_account = None;
            app.notice = Some(format!(
                "Switched {} account -> {} ({})",
                agent.as_str(),
                sel.selected_account,
                sel.label
            ));
        }
        Err(e) => {
            app.notice = Some(format!("Account switch failed: {e}"));
        }
    }
}

fn run_tui_session(
    orch: &BotOrchestrator,
    default_bot: Option<&str>,
    mut default_opts: AskOptions,
) -> Result<(), String> {
    if let Some(slug) = default_bot {
        if orch.show_bot(slug).is_err() {
            return Err(format!(
                "bot '@{slug}' not found; run `jbs list` to see available bots or `{}` to create it",
                to_create(orch, Some(slug))
            ));
        }
    }
    let active_bot = default_bot
        .map(str::to_string)
        .unwrap_or_else(|| DEFAULT_BOT.to_string());
    let bot_exists = orch.show_bot(&active_bot).is_ok();
    if !bot_exists {
        default_opts.dry_run = true;
    }

    let (mode, thinking, thinking_src) =
        compute_mode_and_thinking(orch, &active_bot, &default_opts);
    if matches!(mode, ExecutionMode::Router { .. })
        && default_opts
            .model
            .as_deref()
            .is_some_and(|m| !m.trim().is_empty())
    {
        return Err(
            "--model cannot be combined with router mode; use --profile <default|fast|coding|reasoning|cheap|local> or pin a provider with --provider <name>".to_string(),
        );
    }
    let mut app = tui::TuiApp::new(
        active_bot.clone(),
        default_opts.dry_run,
        mode,
        thinking,
        thinking_src,
    );
    app.available_bots = bots_to_talk_to(orch);
    let agents_snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
    let api_providers = orch.list_api_providers(false);
    let rcfg = orch.home.load_router_config().ok().flatten();
    app.apply_providers_snapshot(agents_snap, api_providers, rcfg.as_ref());
    if let Ok(bot) = orch.show_bot(&active_bot) {
        if let Some(r) = bot.role {
            app.role = r;
        }
        app.coding_workspace = bot.coding_workspace.clone().or(Some(bot.workspace));
    }
    refresh_tui_memory(orch, &mut app);
    if !bot_exists {
        app.notice = Some(no_bot_yet(orch));
    }

    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<TaskActivityEvent>();
    let exec = TaskExecutor::start_with_options(
        BotOrchestrator::new(orch.home.clone()),
        Some(ev_tx),
        default_opts.dry_run,
    )
    .map_err(|e| e.to_string())?;
    let mut last_seen_event_id = orch
        .home
        .open_db()
        .ok()
        .and_then(|db| db.latest_task_event_id().ok())
        .unwrap_or(0);
    if let Ok(existing) = exec.list_tasks(None, None, 50) {
        app.replace_tasks(existing);
    }
    if let Ok(ov) = orch.evolve_overview(Some(&app.active_bot)) {
        app.evolve_overview = Some(ov);
    }
    let init_snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
    let init_api = orch.list_api_providers(false);
    let init_rcfg = orch.home.load_router_config().ok().flatten();
    app.apply_providers_snapshot(init_snap, init_api, init_rcfg.as_ref());
    app.managed_account = default_opts.managed_account.clone();
    let mut last_evolve_wm = orch.evolve_poll_watermark();

    let mut chat = team_chat::TuiChat::default();
    let res = tui::run_tui_loop_with_term(&mut app, ev_rx, |action, app, term| match action {
        tui::TuiAction::SubmitPrompt { prompt } => {
            if orch.show_bot(&app.active_bot).is_err() {
                app.notice = Some(format!(
                    "Bot '@{}' does not exist; run `{}` first",
                    app.active_bot,
                    to_create(orch, Some(&app.active_bot))
                ));
                return Ok(());
            }
            let mut ask = default_opts.clone();
            if app.managed_account.is_some() {
                ask.managed_account = app.managed_account.clone();
            }
            ask.thinking = if app.thinking_source == "session" {
                Some(app.thinking)
            } else {
                None
            };
            chat.submit(orch, &exec, app, (prompt, ask))
        }
        tui::TuiAction::FollowUp { task_id, prompt } => {
            let mut ask = default_opts.clone();
            ask.thinking = if app.thinking_source == "session" {
                Some(app.thinking)
            } else {
                None
            };
            let task = exec
                .submit_task(
                    &app.active_bot,
                    &prompt,
                    SubmitTaskOptions {
                        ask,
                        mode: Some(app.mode.clone()),
                        title: None,
                        parent_task_id: Some(task_id),
                        session_id: None,
                        require_confirm: false,
                        http_origin: false,
                    },
                )
                .map_err(|e| e.to_string())?;
            chat.restart(Some(task.id));
            app.show_sent(&task);
            app.notice = Some(format!("Follow-up #{} -> parent #{task_id}", task.id));
            Ok(())
        }
        tui::TuiAction::ConfirmTask {
            task_id,
            choice_index,
        } => {
            let updated = exec.confirm_task(task_id, choice_index).map_err(|e| {
                // Its bot was removed, or another window was faster: the card is out of date.
                if let Ok(list) = exec.list_tasks(None, None, 50) {
                    app.replace_tasks(list);
                }
                e.to_string()
            })?;
            app.notice = Some(app.answered_notice(&updated));
            Ok(())
        }
        tui::TuiAction::CancelTask { task_id } => {
            let updated = exec
                .cancel_task(task_id, Some("cancelled from TUI"))
                .map_err(|e| e.to_string())?;
            app.notice = Some(app.cancelled_notice(&updated));
            Ok(())
        }
        tui::TuiAction::Team { arg } => {
            chat.runs.command(orch, app, &arg);
            Ok(())
        }
        tui::TuiAction::SetMode(mode) => {
            match &mode {
                ExecutionMode::Auto => {
                    default_opts.provider = None;
                    default_opts.model = None;
                    default_opts.router_profile = None;
                }
                ExecutionMode::Router { profile } => {
                    default_opts.provider = Some(ProviderKind::Router);
                    default_opts.model = None;
                    default_opts.router_profile = Some(*profile);
                }
                ExecutionMode::Pinned { provider, model } => {
                    let p = ProviderKind::from_str(provider)?;
                    if p == ProviderKind::Router {
                        return Err(
                            "router mode cannot pin a model; use router:<profile>".to_string()
                        );
                    }
                    default_opts.provider = Some(p);
                    default_opts.model = model.clone();
                    default_opts.router_profile = None;
                }
                ExecutionMode::Agent { agent, model } => {
                    default_opts.agent = Some(*agent);
                    default_opts.provider = Some(ProviderKind::from_cli_agent(*agent));
                    default_opts.model = model.clone();
                    default_opts.router_profile = None;
                    default_opts.require_agent_login_even_in_dry_run = true;
                }
            }
            app.mode = mode;
            app.notice = Some(format!("Mode set to {}", app.mode));
            Ok(())
        }
        tui::TuiAction::SetThinking(level) => {
            default_opts.thinking = Some(level);
            app.thinking = level;
            app.thinking_source = "session".to_string();
            Ok(())
        }
        tui::TuiAction::SwitchBot(Some(slug)) => {
            match bot_to_switch_to(orch, app, &slug) {
                Ok(bot) => {
                    app.active_bot = bot.slug;
                    app.dry_run = default_opts.dry_run;
                    chat.restart(None);
                    let (m, th, src) =
                        compute_mode_and_thinking(orch, &app.active_bot, &default_opts);
                    app.mode = m;
                    app.thinking = th;
                    app.thinking_source = src;
                    refresh_tui_memory(orch, app);
                    app.notice = Some(format!("Switched to @{}", app.active_bot));
                }
                Err(why_not) => app.notice = Some(why_not),
            }
            Ok(())
        }
        tui::TuiAction::SwitchBot(None) => {
            app.available_bots = bots_to_talk_to(orch);
            app.notice = Some(format!("Bots: {}", app.available_bots.join(", ")));
            Ok(())
        }
        tui::TuiAction::NewConversation => {
            chat.restart(None);
            app.notice = Some("Started a new conversation thread".to_string());
            Ok(())
        }
        tui::TuiAction::RefreshTasks => {
            if let Ok(db) = orch.home.open_db() {
                if let Ok(latest) = db.latest_task_event_id() {
                    last_seen_event_id = latest;
                }
            }
            if let Ok(list) = exec.list_tasks(None, None, 50) {
                app.replace_tasks(list);
            }
            refresh_tui_memory(orch, app);
            app.notice = Some("Tasks refreshed".to_string());
            Ok(())
        }
        tui::TuiAction::SyncExternal => {
            let _ = tui::sync_external_db_events(&orch.home, app, &mut last_seen_event_id);
            chat.runs.refresh(orch, app);
            let wm = orch.evolve_poll_watermark();
            if wm != last_evolve_wm {
                last_evolve_wm = wm;
                if let Ok(ov) = orch.evolve_overview(Some(&app.active_bot)) {
                    app.evolve_overview = Some(ov);
                }
            }
            Ok(())
        }
        tui::TuiAction::RefreshEvolve => {
            last_evolve_wm = orch.evolve_poll_watermark();
            match orch.evolve_overview(Some(&app.active_bot)) {
                Ok(ov) => {
                    app.evolve_overview = Some(ov);
                    app.notice = Some("Overview refreshed".to_string());
                }
                Err(e) => {
                    app.notice = Some(format!("Overview error: {e}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::ToggleDryRun => {
            default_opts.dry_run = !default_opts.dry_run;
            app.dry_run = default_opts.dry_run;
            app.notice = Some(format!(
                "dry-run {}",
                if app.dry_run { "enabled" } else { "disabled" }
            ));
            Ok(())
        }
        tui::TuiAction::SetWorkspace(raw_ws) => {
            let forbidden = orch.home.forbidden_roots();
            let refs: Vec<&std::path::Path> = forbidden.iter().map(PathBuf::as_path).collect();
            match jeo_bot_policy::validate_coding_workspace_path(
                std::path::Path::new(raw_ws.trim()),
                &refs,
            ) {
                Ok(canon) => {
                    let s = canon.to_string_lossy().to_string();
                    app.coding_workspace = Some(s.clone());
                    app.notice = Some(format!(
                        "Workspace set to {}",
                        jeo_bot_types::redact_workspace_display(&s)
                    ));
                }
                Err(e) => {
                    app.notice = Some(format!("Workspace rejected: {e}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::SelectManagedAccount { agent, account } => {
            apply_tui_account_switch(orch, app, &mut default_opts, agent, &account);
            Ok(())
        }
        tui::TuiAction::SyncRouter => {
            match orch.auth_sync_router(default_opts.claude_config_dir.as_deref()) {
                Ok(res) => {
                    let snap = orch.auth_status(true, default_opts.claude_config_dir.as_deref());
                    let api_p = orch.list_api_providers(false);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    app.notice = Some(format!(
                        "Synced router.json ({} routes, +{} added)",
                        res.total_routes,
                        res.added_routes.len()
                    ));
                }
                Err(e) => {
                    app.notice = Some(format!("Router sync failed: {e}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::SkillDecision {
            skill_name,
            action,
            expected_sha256,
        } => {
            match orch.evolve_skill_hitl_decision(
                &app.active_bot,
                &skill_name,
                action,
                true,
                &expected_sha256,
                None,
            ) {
                Ok(rec) => {
                    app.notice = Some(format!("Skill '{}' -> {}", rec.name, rec.state));
                }
                Err(e) => {
                    app.notice = Some(format!("Skill decision rejected: {e}"));
                }
            }
            if let Ok(ov) = orch.evolve_overview(Some(&app.active_bot)) {
                app.evolve_overview = Some(ov);
            }
            last_evolve_wm = orch.evolve_poll_watermark();
            Ok(())
        }
        tui::TuiAction::SkillRestore {
            batch_id,
            expected_sha256,
        } => {
            match orch.evolve_restore_quarantined_skill(
                &app.active_bot,
                &batch_id,
                true,
                &expected_sha256,
            ) {
                Ok(_) => {
                    app.notice = Some("Restored quarantined skill".to_string());
                }
                Err(e) => {
                    app.notice = Some(format!("Skill restore failed: {e}"));
                }
            }
            if let Ok(ov) = orch.evolve_overview(Some(&app.active_bot)) {
                app.evolve_overview = Some(ov);
            }
            last_evolve_wm = orch.evolve_poll_watermark();
            Ok(())
        }
        tui::TuiAction::RollbackOntology { target_version } => {
            match orch.evolve_rollback_ontology(&app.active_bot, target_version) {
                Ok(sum) => {
                    app.notice = Some(format!("Ontology rolled back to v{}", sum.version));
                }
                Err(e) => {
                    app.notice = Some(format!("Ontology rollback failed: {e}"));
                }
            }
            if let Ok(ov) = orch.evolve_overview(Some(&app.active_bot)) {
                app.evolve_overview = Some(ov);
            }
            last_evolve_wm = orch.evolve_poll_watermark();
            Ok(())
        }
        tui::TuiAction::ShowStatus => {
            let c = exec.counts().unwrap_or_default();
            app.notice = Some(format!(
                "@{} | {} | think:{} ({}) | Q:{} R:{} C:{} D:{} F:{}",
                app.active_bot,
                app.mode,
                app.thinking,
                app.thinking_source,
                c.queued,
                c.running,
                c.needs_confirm,
                c.done,
                c.failed
            ));
            Ok(())
        }
        tui::TuiAction::SubmitCodingPrompt { prompt } => {
            if orch.show_bot(&app.active_bot).is_err() {
                app.notice = Some(format!(
                    "Bot '@{}' does not exist; run `{}` first",
                    app.active_bot,
                    to_create(orch, Some(&app.active_bot))
                ));
                return Ok(());
            }
            let mut ask = default_opts.clone();
            if app.managed_account.is_some() {
                ask.managed_account = app.managed_account.clone();
            }
            ask.role = Some(AgentRole::Coding);
            ask.workspace_override = app.coding_workspace.as_deref().map(PathBuf::from);
            ask.thinking = if app.thinking_source == "session" {
                Some(app.thinking)
            } else {
                None
            };
            let mut opts = SubmitTaskOptions {
                ask,
                mode: Some(app.mode.clone()),
                title: Some(format!("code: {prompt}")),
                parent_task_id: None,
                session_id: None,
                require_confirm: !default_opts.dry_run,
                http_origin: false,
            };
            chat.link(&mut opts);
            let task = exec
                .submit_task(&app.active_bot, &prompt, opts)
                .map_err(|e| e.to_string())?;
            chat.said(task.id);
            app.show_sent(&task);
            app.notice = Some(format!("Coding #{} {}", task.id, task.title));
            Ok(())
        }
        tui::TuiAction::SetRole(role) => {
            default_opts.role = Some(role);
            app.role = role;
            app.notice = Some(format!("Role set to {}", role.as_str()));
            Ok(())
        }
        tui::TuiAction::ShowAgents { refresh } => {
            let snap = orch.auth_status(refresh, default_opts.claude_config_dir.as_deref());
            let api_p = orch.list_api_providers(refresh);
            let rcfg = orch.home.load_router_config().ok().flatten();
            let parts: Vec<String> = snap
                .agents
                .iter()
                .map(|st| {
                    let avail = st.models.iter().filter(|m| m.available).count();
                    let mark = if st.logged_in {
                        format!("on({avail})")
                    } else if st.installed {
                        "off".to_string()
                    } else {
                        "missing".to_string()
                    };
                    format!("{}:{mark}", st.agent.as_str())
                })
                .collect();
            let api_ready = api_p.iter().filter(|p| p.available).count();
            let summary = format!(
                "OAuth [{} models | orca:{}] {} | API ready:{api_ready}",
                snap.total_available_models,
                if snap.orca_available { "on" } else { "off" },
                parts.join(" ")
            );
            app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
            app.notice = Some(summary);
            Ok(())
        }
        tui::TuiAction::ShowProviders { refresh } => {
            let snap = orch.auth_status(refresh, default_opts.claude_config_dir.as_deref());
            let api_p = orch.list_api_providers(refresh);
            let rcfg = orch.home.load_router_config().ok().flatten();
            let oauth_on = snap.logged_in_agents.len();
            let api_on = api_p.iter().filter(|p| p.available).count();
            app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
            app.notice = Some(format!(
                "Providers: {oauth_on} [OAuth] ready, {api_on} [API]/[Local] ready — Ctrl+M or /provider select <p> [m]"
            ));
            Ok(())
        }
        tui::TuiAction::SelectProvider { provider, model } => {
            match orch.provider_select(jeo_bot_bots::ProviderSelectParams {
                provider,
                model,
                bot_slug: Some(app.active_bot.clone()),
                sync_router: false,
                claude_config_dir: default_opts.claude_config_dir.clone(),
            }) {
                Ok(sel) => {
                    let mode = if let Some(agent) =
                        jeo_bot_types::CliAgentKind::from_provider_name(&sel.provider)
                    {
                        default_opts.agent = Some(agent);
                        default_opts.provider = Some(ProviderKind::from_cli_agent(agent));
                        default_opts.model = Some(sel.model.clone());
                        default_opts.router_profile = None;
                        ExecutionMode::agent(agent, Some(sel.model.clone()))
                    } else {
                        let p = ProviderKind::from_str(&sel.provider)?;
                        default_opts.provider = Some(p);
                        default_opts.model = Some(sel.model.clone());
                        default_opts.router_profile = None;
                        ExecutionMode::pinned(sel.provider.clone(), Some(sel.model.clone()))
                    };
                    let snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
                    let api_p = orch.list_api_providers(false);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    app.mode = mode;
                    app.notice = Some(format!(
                        "Selected [{}] {}/{}",
                        sel.kind, sel.provider, sel.model
                    ));
                }
                Err(e) => {
                    app.notice = Some(format!("Provider select failed: {e}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::LoginAgent { agent, device_auth } => {
            let claude_cfg = default_opts.claude_config_dir.clone();
            let login_res =
                term.suspend(|| orch.auth_login_with_stdio(agent, false, device_auth, true, false));
            match login_res {
                Ok(Ok(res)) => {
                    let snap = orch.auth_status(true, claude_cfg.as_deref());
                    let api_p = orch.list_api_providers(false);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    app.notice = Some(if res.exit_code == 0 && res.status.logged_in {
                        format!("Logged in to {} (router synced)", agent.as_str())
                    } else if res.exit_code == 0 {
                        format!("{} login finished (logged_in=false)", agent.as_str())
                    } else {
                        format!(
                            "{} login exited with code {}",
                            agent.as_str(),
                            res.exit_code
                        )
                    });
                }
                Ok(Err(e)) => {
                    app.notice = Some(format!(
                        "Login failed: {}",
                        jeo_bot_policy::redact_secrets(&e.to_string()).text
                    ));
                }
                Err(e) => {
                    return Err(e);
                }
            }
            Ok(())
        }
        tui::TuiAction::LogoutAgent { agent } => {
            let claude_cfg = default_opts.claude_config_dir.clone();
            let logout_res = term.suspend(|| orch.auth_logout_with_stdio(agent, false));
            match logout_res {
                Ok(Ok(res)) => {
                    let snap = orch.auth_status(true, claude_cfg.as_deref());
                    let api_p = orch.list_api_providers(false);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    app.notice = Some(format!(
                        "Logged out {} (logged_in={})",
                        agent.as_str(),
                        res.status.logged_in
                    ));
                }
                Ok(Err(e)) => {
                    app.notice = Some(format!(
                        "Logout failed: {}",
                        jeo_bot_policy::redact_secrets(&e.to_string()).text
                    ));
                }
                Err(e) => {
                    return Err(e);
                }
            }
            Ok(())
        }
        tui::TuiAction::ConfigureProvider {
            provider,
            model,
            auth_source,
            api_key,
            api_key_env,
            base_url,
            sync_router,
        } => {
            let key_copy = api_key.clone();
            match orch.provider_set(jeo_bot_bots::ProviderSetParams {
                provider: provider.clone(),
                model,
                auth_source,
                api_key,
                api_key_env,
                base_url,
                enabled: Some(true),
                sync_router,
            }) {
                Ok(res) => {
                    if matches!(app.modal, tui::state::ActiveModal::ProviderConfig(_)) {
                        app.modal = tui::state::ActiveModal::None;
                    }
                    let probe_local = jeo_bot_types::is_local_api_provider(&res.provider.provider);
                    let snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
                    let api_p = orch.list_api_providers(probe_local);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    app.notice = Some(format!(
                        "Configured '{}' (auth={}, model={}, synced={})",
                        res.provider.provider,
                        res.provider.auth_source,
                        res.provider.default_model,
                        res.synced_router
                    ));
                }
                Err(e) => {
                    let mut safe_msg = jeo_bot_policy::redact_secrets(&e.to_string()).text;
                    if let Some(ref k) = key_copy {
                        if !k.trim().is_empty() {
                            safe_msg = safe_msg.replace(k.trim(), "[REDACTED]");
                        }
                    }
                    if let tui::state::ActiveModal::ProviderConfig(ref mut cfg) = app.modal {
                        cfg.error_msg = Some(safe_msg.clone());
                    }
                    app.notice = Some(format!("Provider config error: {safe_msg}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::UnsetProvider {
            provider,
            sync_router,
        } => {
            match orch.provider_unset(&provider, sync_router) {
                Ok(res) => {
                    let snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
                    let api_p = orch.list_api_providers(false);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    app.notice = Some(format!(
                        "Removed provider '{}' (creds={}, routes={})",
                        res.provider, res.removed_credentials, res.removed_routes
                    ));
                }
                Err(e) => {
                    app.notice = Some(format!(
                        "Provider remove failed: {}",
                        jeo_bot_policy::redact_secrets(&e.to_string()).text
                    ));
                }
            }
            Ok(())
        }
        tui::TuiAction::TestProvider { provider } => {
            match orch.provider_test(&provider, Some(3000)) {
                Ok(res) => {
                    let probe_local = jeo_bot_types::is_local_api_provider(&res.provider);
                    let snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
                    let api_p = orch.list_api_providers(probe_local);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    let msg = format!(
                        "Test {} [{}]: {} ({}ms)",
                        res.provider,
                        if res.ok { "OK" } else { "FAIL" },
                        res.message,
                        res.latency_ms
                    );
                    if let tui::state::ActiveModal::ProviderConfig(ref mut cfg) = app.modal {
                        if cfg.provider == res.provider {
                            cfg.error_msg = if res.ok {
                                None
                            } else {
                                Some(res.message.clone())
                            };
                        }
                    }
                    app.notice = Some(msg);
                }
                Err(e) => {
                    let safe = jeo_bot_policy::redact_secrets(&e.to_string()).text;
                    if let tui::state::ActiveModal::ProviderConfig(ref mut cfg) = app.modal {
                        cfg.error_msg = Some(safe.clone());
                    }
                    app.notice = Some(format!("Test failed: {safe}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::ShowHelp => {
            app.notice = Some(
                "Alt+1..6/F1..F6 Views | /login | /api | /logout | /team | Ctrl+M Mode | Ctrl+T Think | /lang ko | /quit"
                    .to_string(),
            );
            Ok(())
        }
        tui::TuiAction::Quit => {
            app.should_quit = true;
            Ok(())
        }
    });
    let own_running = exec.in_flight_count();
    if own_running > 0 {
        eprintln!("Waiting for {own_running} in-flight task(s) to finish...");
    }
    exec.shutdown_and_join();
    res
}

/// What an answer to a waiting task has brought about. `runs`: when a task runs that may go on.
fn answered_text(task: &TaskRecord, choice: usize, runs: &str) -> String {
    let label = task.confirm_choice_label.as_deref().unwrap_or_default();
    let label = tui::render::written_text(label);
    let next = match task.state {
        TaskState::Queued => runs,
        TaskState::Cancelled => "Nothing runs.",
        _ => "",
    };
    let text = format!("Task #{}: answer {choice} ({label}). {next}", task.id);
    text.trim_end().to_string()
}

fn handle_tasks(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" => {
            validate_flags(rest, &["--json"], &["--bot", "--state", "--limit"])?;
            let bot = bot_flag(rest);
            let state = flag_value(rest, "--state")
                .map(|s| TaskState::from_str(&s))
                .transpose()?;
            let limit = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| "invalid --limit".to_string())
                })
                .transpose()?
                .unwrap_or(50);
            let tasks = orch
                .list_tasks(bot.as_deref(), state, limit)
                .map_err(|e| e.to_string())?;
            let counts = orch.task_counts().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "tasks": tasks,
                        "counts": counts,
                    }))
                    .unwrap()
                );
            } else if tasks.is_empty() {
                println!("No tasks recorded.");
            } else {
                println!(
                    "Tasks (Q:{} R:{} CONFIRM:{} D:{} F:{} C:{})",
                    counts.queued,
                    counts.running,
                    counts.needs_confirm,
                    counts.done,
                    counts.failed,
                    counts.cancelled
                );
                for t in tasks {
                    let think = t
                        .effective_thinking
                        .unwrap_or(t.requested_thinking)
                        .as_str();
                    let label = format!(
                        "#{:<4} {:<7} @{:<12} think:{:<6} fb:{} ",
                        t.id,
                        t.state.short_pill(),
                        tui::render::written_text(&t.bot_slug),
                        think,
                        t.fallback_count
                    );
                    println!("{}", tui::render::question_text(&label, &t.title));
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &["--events-limit"])?;
            let raw_id = first_positional(rest).ok_or_else(|| {
                "usage: jbs tasks show <id> [--events-limit <n>] [--json]".to_string()
            })?;
            let id = raw_id
                .trim_start_matches('#')
                .parse::<u64>()
                .map_err(|_| "invalid task id".to_string())?;
            let events_limit = flag_value(rest, "--events-limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| "invalid --events-limit".to_string())
                })
                .transpose()?
                .unwrap_or(50);
            let (task, events) = orch
                .show_task(id, events_limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "task": task,
                        "events": events,
                    }))
                    .unwrap()
                );
            } else {
                let label = format!(
                    "#{} [{}] @{} ",
                    task.id,
                    task.state.short_pill(),
                    tui::render::written_text(&task.bot_slug)
                );
                println!("{}", tui::render::question_text(&label, &task.title));
                println!("  Mode:     {}", tui::render::written_text(&task.mode));
                println!(
                    "  Thinking: requested={} effective={}",
                    task.requested_thinking,
                    task.effective_thinking.map(|t| t.as_str()).unwrap_or("-")
                );
                if let Some(ref note) = task.thinking_note {
                    println!("  Note:     {}", tui::render::written_text(note));
                }
                if let Some(ref q) = task.confirm_question {
                    println!("{}", tui::render::question_text("  Confirm:  ", q));
                    if task.state == TaskState::NeedsConfirm {
                        println!("  Your answers:");
                        for (idx, opt) in task.confirm_options.iter().enumerate() {
                            println!("    {}. {}", idx + 1, tui::render::written_text(opt));
                        }
                    } else if let (Some(idx), Some(opt)) =
                        (task.confirm_choice_index, &task.confirm_choice_label)
                    {
                        let opt = tui::render::written_text(opt);
                        println!("  Answered: {}. {opt}", idx + 1);
                    }
                }
                if let Some(ref text) = task.result_text {
                    println!("\n{}", tui::render::written_text(text));
                }
                if let Some(ref err) = task.error_text {
                    println!("\n{}", tui::render::question_text("error: ", err));
                }
                if !events.is_empty() {
                    println!("\nEvents:");
                    for ev in events {
                        let kind = tui::render::written_text(&ev.event_kind);
                        let label = format!("  [{}] {kind}: ", ev.id);
                        println!("{}", tui::render::question_text(&label, &ev.message));
                    }
                }
            }
            Ok(())
        }
        "submit" => {
            validate_flags(
                rest,
                &["--dry-run", "--require-confirm", "--json"],
                &[
                    "--provider",
                    "--profile",
                    "--model",
                    "--thinking",
                    "--title",
                    "--followup",
                    "--claude-config-dir",
                    "--timeout-secs",
                    "--skills-dir",
                    "--mock-reply",
                ],
            )?;
            let pos = bot_first(rest);
            if pos.len() < 2 {
                return Err(
                    "usage: jbs tasks submit <bot> <prompt...> [--thinking <lvl>] [--title <t>] [--followup <id>] [--require-confirm] [--dry-run] [--json]"
                        .to_string(),
                );
            }
            let ask = parse_ask_options(rest)?;
            let parent_task_id = flag_value(rest, "--followup")
                .map(|s| {
                    s.trim_start_matches('#')
                        .parse::<u64>()
                        .map_err(|_| "invalid --followup task id".to_string())
                })
                .transpose()?;
            let task = orch
                .submit_task_headless(
                    &pos[0],
                    &pos[1..].join(" "),
                    SubmitTaskOptions {
                        ask,
                        mode: None,
                        title: flag_value(rest, "--title"),
                        parent_task_id,
                        session_id: None,
                        require_confirm: has_flag(rest, "--require-confirm"),
                        http_origin: false,
                    },
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&task).unwrap());
            } else {
                println!("#{} [{}] {}", task.id, task.state.short_pill(), task.title);
            }
            Ok(())
        }
        "cancel" => {
            validate_flags(rest, &["--json"], &["--reason"])?;
            let raw_id = first_positional(rest)
                .ok_or_else(|| "usage: jbs tasks cancel <id> [--json]".to_string())?;
            let id = raw_id
                .trim_start_matches('#')
                .parse::<u64>()
                .map_err(|_| "invalid task id".to_string())?;
            let task = orch
                .cancel_task(id, flag_value(rest, "--reason").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&task).unwrap());
            } else {
                println!("Cancelled task #{} ({})", task.id, task.state.short_pill());
            }
            Ok(())
        }
        "confirm" => {
            validate_flags(rest, &["--json"], &[])?;
            let pos = positionals(rest);
            if pos.len() < 2 {
                return Err("usage: jbs tasks confirm <id> <choice_1_based> [--json]".to_string());
            }
            let id = pos[0]
                .trim_start_matches('#')
                .parse::<u64>()
                .map_err(|_| "invalid task id".to_string())?;
            let choice_1 = pos[1]
                .parse::<usize>()
                .map_err(|_| "invalid choice number (expected 1-based integer)".to_string())?;
            let choice_idx = choice_1
                .checked_sub(1)
                .ok_or_else(|| "choice number must be >= 1".to_string())?;
            let task = orch
                .confirm_task_headless(id, choice_idx)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&task).unwrap());
            } else {
                let runs = "It runs while `jbs` or `jbs ui` is open.";
                println!("{}", answered_text(&task, choice_1, runs));
            }
            Ok(())
        }
        _ => Err("unknown tasks subcommand (expected list|show|submit|cancel|confirm)".to_string()),
    }
}

fn repl_ask(
    orch: &BotOrchestrator,
    history: &mut ReplHistory,
    slug: &str,
    prompt: &str,
    default_opts: &AskOptions,
) {
    let _turn_guard = orch.enter_interactive_turn_guard();
    let mut opts = default_opts.clone();
    history.go_on(slug, &mut opts);
    match orch.ask(slug, prompt, &opts) {
        Ok(resp) => {
            let think = resp.thinking_level.map(|t| t.as_str()).unwrap_or("auto");
            println!(
                "[{}/{} | think:{think}]",
                resp.provider.as_str(),
                resp.model
            );
            if let Some(ref note) = resp.thinking_note {
                println!("  note: {note}");
            }
            println!("{}", resp.text);
            history.record(slug, prompt, &resp.text);
            if opts.after_channel_text {
                history.after_channel_text.insert(slug.to_string());
            }
        }
        Err(e) => println!("error: {e}"),
    }
}

fn run_repl(
    orch: &BotOrchestrator,
    default_bot: Option<&str>,
    default_opts: AskOptions,
) -> Result<(), String> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    run_repl_io(
        orch,
        default_bot,
        default_opts,
        is_tty,
        &mut reader,
        &mut stdout,
    )
}

fn run_repl_io<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    default_bot: Option<&str>,
    mut default_opts: AskOptions,
    stdin_is_tty: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), String> {
    let mut active_bot = default_bot.map(str::to_string);
    writeln!(
        writer,
        "JeoBts v{VERSION} chat (plain mode; type /help for commands, /quit to exit)"
    )
    .map_err(|e| e.to_string())?;
    let mut history = ReplHistory::default();
    let mut team = team_chat::PlainTeam::default();
    let mut last_task_id: Option<u64> = None;
    loop {
        team.catch_up(orch, &mut history, writer);
        if let Some(ref slug) = active_bot {
            let (mode, th, _) = compute_mode_and_thinking(orch, slug, &default_opts);
            let _ = write!(writer, "jbs [@{slug} | {mode} | think:{th}]> ");
        } else {
            let _ = write!(writer, "jbs> ");
        }
        let _ = writer.flush();
        let mut line = String::new();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "/exit" || trimmed == "/quit" {
            break;
        }
        if trimmed.starts_with('/') {
            let (cmd, arg) = match trimmed.split_once(char::is_whitespace) {
                Some((c, rest)) => (c, rest.trim()),
                None => (trimmed, ""),
            };
            match cmd {
                "/help" => {
                    println!(
                        "Slash commands: /login /api /logout /provider /model /thinking /profile /tasks /status /confirm /cancel /team /followup /new /bot /bots /room /schedule /memory /policy /doctor /help /quit"
                    );
                    println!("Route message:  @<bot> <message>");
                }
                "/login" => {
                    let args: Vec<String> = arg.split_whitespace().map(str::to_string).collect();
                    if let Err(e) =
                        provider::handle_login_io(orch, &args, stdin_is_tty, reader, writer)
                    {
                        let _ = writeln!(writer, "  error: {e}");
                    }
                }
                "/logout" => {
                    let args: Vec<String> = arg.split_whitespace().map(str::to_string).collect();
                    if let Err(e) = provider::handle_logout(orch, &args) {
                        let _ = writeln!(writer, "  error: {e}");
                    }
                }
                "/api" => {
                    let mut args = vec!["set".to_string()];
                    args.extend(arg.split_whitespace().map(str::to_string));
                    if args.len() == 1 {
                        let _ = writeln!(
                            writer,
                            "  usage: /api <openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm> [--model <id>] [--base-url <url>] [--api-key-env <VAR> | --local]"
                        );
                    } else if let Err(e) =
                        provider::handle_provider_io(orch, &args, stdin_is_tty, reader, writer)
                    {
                        let _ = writeln!(writer, "  error: {e}");
                    }
                }
                "/provider" | "/providers" => {
                    let parts: Vec<&str> = arg.split_whitespace().collect();
                    if parts.is_empty() || parts[0].eq_ignore_ascii_case("list") {
                        match orch.provider_list(
                            false,
                            false,
                            default_opts.claude_config_dir.as_deref(),
                        ) {
                            Ok(res) => {
                                println!(
                                    "  [OAuth] ready: {}  [API/Local] ready: {}",
                                    res.ready_oauth_count, res.ready_api_count
                                );
                                for st in &res.oauth_providers.agents {
                                    if st.logged_in {
                                        println!(
                                            "    [OAuth] {:<12} {}",
                                            st.agent.provider_name(),
                                            st.default_model.as_deref().unwrap_or("-")
                                        );
                                    }
                                }
                                for p in &res.api_providers {
                                    if p.configured || p.available {
                                        let tag = if p.kind == "local" {
                                            "[Local]"
                                        } else {
                                            "[API]"
                                        };
                                        println!(
                                            "    {:<7} {:<12} auth={} avail={} model={}",
                                            tag,
                                            p.provider,
                                            p.auth_source,
                                            p.available,
                                            p.default_model
                                        );
                                    }
                                }
                            }
                            Err(e) => {
                                println!("  error: {e}");
                            }
                        }
                    } else if parts[0].eq_ignore_ascii_case("set")
                        || parts[0].eq_ignore_ascii_case("config")
                        || parts[0].eq_ignore_ascii_case("unset")
                        || parts[0].eq_ignore_ascii_case("rm")
                        || parts[0].eq_ignore_ascii_case("remove")
                        || parts[0].eq_ignore_ascii_case("test")
                        || parts[0].eq_ignore_ascii_case("probe")
                    {
                        let mapped_sub = if parts[0].eq_ignore_ascii_case("config") {
                            "set"
                        } else {
                            parts[0]
                        };
                        let mut fwd = vec![mapped_sub.to_string()];
                        fwd.extend(parts[1..].iter().map(|s| (*s).to_string()));
                        if let Err(e) =
                            provider::handle_provider_io(orch, &fwd, stdin_is_tty, reader, writer)
                        {
                            let _ = writeln!(writer, "  error: {e}");
                        }
                    } else if parts[0].eq_ignore_ascii_case("select") && parts.len() >= 2 {
                        let prov = parts[1].to_string();
                        let model = parts.get(2).map(|s| (*s).to_string());
                        match orch.provider_select(jeo_bot_bots::ProviderSelectParams {
                            provider: prov,
                            model,
                            bot_slug: active_bot.clone(),
                            sync_router: active_bot.is_none(),
                            claude_config_dir: default_opts.claude_config_dir.clone(),
                        }) {
                            Ok(sel) => {
                                if let Ok(p) = ProviderKind::from_str(&sel.provider) {
                                    default_opts.provider = Some(p);
                                    default_opts.model = Some(sel.model.clone());
                                    default_opts.router_profile = None;
                                }
                                println!(
                                    "  selected [{}] {}/{}",
                                    sel.kind, sel.provider, sel.model
                                );
                            }
                            Err(e) => println!("error: {e}"),
                        }
                    } else {
                        println!(
                            "  usage: /provider [list|set <p> ...|unset <p>|test <p>|select <provider> [model]]"
                        );
                    }
                }
                "/new" => {
                    history.clear();
                    team.new_conversation();
                    last_task_id = None;
                    println!("Started a new conversation.");
                }
                "/model" => {
                    if arg.is_empty() {
                        if let Some(ref slug) = active_bot {
                            let (m, _, _) = compute_mode_and_thinking(orch, slug, &default_opts);
                            println!("  mode: {m} (usage: /model router:<profile> | pinned:<provider>/<model>)");
                        } else {
                            println!(
                                "  usage: /model router:<profile> | pinned:<provider>/<model>"
                            );
                        }
                    } else {
                        match parse_execution_mode(arg) {
                            Ok(ExecutionMode::Auto) => {
                                default_opts.provider = None;
                                default_opts.model = None;
                                default_opts.router_profile = None;
                                println!("  mode set to auto");
                            }
                            Ok(ExecutionMode::Router { profile }) => {
                                default_opts.provider = Some(ProviderKind::Router);
                                default_opts.model = None;
                                default_opts.router_profile = Some(profile);
                                println!("  mode set to router:{profile}");
                            }
                            Ok(ExecutionMode::Pinned { provider, model }) => {
                                match ProviderKind::from_str(&provider) {
                                    Ok(p) => {
                                        let mode_disp =
                                            ExecutionMode::pinned(p.as_str(), model.clone());
                                        default_opts.provider = Some(p);
                                        default_opts.model = model;
                                        default_opts.router_profile = None;
                                        println!("  mode set to {mode_disp}");
                                    }
                                    Err(e) => println!("error: {e}"),
                                }
                            }
                            Ok(ExecutionMode::Agent { agent, model }) => {
                                let mode_disp = ExecutionMode::agent(agent, model.clone());
                                default_opts.agent = Some(agent);
                                default_opts.provider = Some(ProviderKind::from_cli_agent(agent));
                                default_opts.model = model;
                                default_opts.router_profile = None;
                                default_opts.require_agent_login_even_in_dry_run = true;
                                println!("  mode set to {mode_disp}");
                            }
                            Err(e) => {
                                if !arg.contains(char::is_whitespace)
                                    && jeo_bot_policy::validate_router_provider_name(arg).is_ok()
                                {
                                    match orch.provider_select(jeo_bot_bots::ProviderSelectParams {
                                        provider: arg.to_string(),
                                        model: None,
                                        bot_slug: active_bot.clone(),
                                        sync_router: active_bot.is_none(),
                                        claude_config_dir: default_opts.claude_config_dir.clone(),
                                    }) {
                                        Ok(sel) => {
                                            if let Ok(p) = ProviderKind::from_str(&sel.provider) {
                                                default_opts.provider = Some(p);
                                                default_opts.model = Some(sel.model.clone());
                                                default_opts.router_profile = None;
                                            }
                                            println!(
                                                "  mode set to {}/{}",
                                                sel.provider, sel.model
                                            );
                                        }
                                        Err(se) => println!("error: {se}"),
                                    }
                                } else {
                                    println!("error: {e}");
                                }
                            }
                        }
                    }
                }
                "/profile" => {
                    if arg.is_empty() {
                        println!("  usage: /profile default|fast|coding|reasoning|cheap|local");
                    } else {
                        match RouterProfile::from_str(arg) {
                            Ok(p) => {
                                default_opts.provider = Some(ProviderKind::Router);
                                default_opts.model = None;
                                default_opts.router_profile = Some(p);
                                println!("  mode set to router:{p}");
                            }
                            Err(e) => println!("error: {e}"),
                        }
                    }
                }
                "/thinking" => {
                    if arg.is_empty() {
                        if let Some(ref slug) = active_bot {
                            let (_, th, src) = compute_mode_and_thinking(orch, slug, &default_opts);
                            println!("  thinking: {th} ({src})");
                        } else {
                            println!("  usage: /thinking auto|off|low|medium|high|max");
                        }
                    } else {
                        match ThinkingLevel::from_str(arg) {
                            Ok(lvl) => {
                                default_opts.thinking = Some(lvl);
                                println!("  thinking set to {lvl} (session)");
                            }
                            Err(e) => println!("error: {e}"),
                        }
                    }
                }
                "/bot" => {
                    if arg.is_empty() {
                        for b in orch.list_bots().unwrap_or_default() {
                            println!("  {} ({})", b.slug, b.access_mode);
                        }
                    } else {
                        let slug = bot_name(arg);
                        if orch.show_bot(&slug).is_ok() {
                            println!("  switched to @{slug}");
                            active_bot = Some(slug);
                        } else {
                            println!("error: bot '@{slug}' not found");
                        }
                    }
                }
                "/bots" => {
                    for b in orch.list_bots().unwrap_or_default() {
                        println!("  {} ({})", b.slug, b.access_mode);
                    }
                }
                "/tasks" => {
                    for t in orch.list_tasks(None, None, 20).unwrap_or_default() {
                        let label = format!(
                            "  #{} [{}] @{} ",
                            t.id,
                            t.state.short_pill(),
                            tui::render::written_text(&t.bot_slug)
                        );
                        println!("{}", tui::render::question_text(&label, &t.title));
                    }
                }
                "/status" => {
                    let c = orch.task_counts().unwrap_or_default();
                    if let Some(ref slug) = active_bot {
                        let (m, th, src) = compute_mode_and_thinking(orch, slug, &default_opts);
                        println!(
                            "  @{slug} | {m} | think:{th} ({src}) | Q:{} R:{} CONFIRM:{} D:{} F:{}",
                            c.queued, c.running, c.needs_confirm, c.done, c.failed
                        );
                    } else {
                        println!(
                            "  Q:{} R:{} CONFIRM:{} D:{} F:{}",
                            c.queued, c.running, c.needs_confirm, c.done, c.failed
                        );
                    }
                }
                "/confirm" => {
                    let mut parts = arg.split_whitespace();
                    match (parts.next(), parts.next()) {
                        (Some(id_s), Some(ch_s)) => {
                            let id = id_s.trim_start_matches('#').parse::<u64>();
                            let ch = ch_s.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                            match (id, ch) {
                                (Ok(tid), Some(idx)) => {
                                    match orch.confirm_task_headless(tid, idx) {
                                        Ok(t) => {
                                            let run = t.execution_options.delegation.as_ref();
                                            // The chat itself carries on with a team run.
                                            match run {
                                                Some(_) => println!("  confirmed #{tid}"),
                                                None => {
                                                    let said = answered_text(
                                                        &t,
                                                        idx + 1,
                                                        team.runs_tasks(),
                                                    );
                                                    println!("  {said}");
                                                }
                                            }
                                            if let Some(run) = run {
                                                team.follow(
                                                    orch,
                                                    &mut history,
                                                    &run.run_id,
                                                    writer,
                                                );
                                            }
                                        }
                                        Err(e) => println!("error: {e}"),
                                    }
                                }
                                _ => println!("error: usage /confirm <id> <choice_1_based>"),
                            }
                        }
                        _ => println!("error: usage /confirm <id> <choice_1_based>"),
                    }
                }
                "/cancel" => match arg.trim_start_matches('#').parse::<u64>() {
                    Ok(tid) => match orch.cancel_task(tid, Some("cancelled from REPL")) {
                        Ok(t) => {
                            println!("  cancelled #{tid} ({})", t.state.short_pill());
                            if let Some(run) = &t.execution_options.delegation {
                                team.follow(orch, &mut history, &run.run_id, writer);
                            }
                        }
                        Err(e) => println!("error: {e}"),
                    },
                    Err(_) => println!("error: usage /cancel <id>"),
                },
                "/team" => team.command(orch, &mut history, arg, writer),
                "/followup" => {
                    if let Some((id_s, body)) = arg.split_once(char::is_whitespace) {
                        if let Ok(tid) = id_s.trim_start_matches('#').parse::<u64>() {
                            if let Some(ref slug) = active_bot {
                                let mut opts = default_opts.clone();
                                if let Ok((parent, _)) = orch.show_task(tid, 5) {
                                    if parent.bot_slug != *slug {
                                        println!(
                                            "error: task #{tid} belongs to '@{}', not '@{slug}'",
                                            parent.bot_slug
                                        );
                                    } else {
                                        opts.after_channel_text =
                                            parent.execution_options.has_channel_text();
                                        opts.history.extend(turns_of_task(parent));
                                        repl_ask(orch, &mut history, slug, body.trim(), &opts);
                                        last_task_id = Some(tid);
                                    }
                                } else {
                                    println!("error: task #{tid} not found");
                                }
                            } else {
                                println!("error: no active bot (use /bot <slug>)");
                            }
                        } else {
                            println!("error: usage /followup <id> <prompt>");
                        }
                    } else if let Some(tid) = last_task_id {
                        println!("  usage: /followup {tid} <prompt>");
                    } else {
                        println!("  usage: /followup <id> <prompt>");
                    }
                }
                "/room" => {
                    for r in orch.room_list().unwrap_or_default() {
                        println!("  {} ({}) members={}", r.id, r.name, r.members.join(","));
                    }
                }
                "/schedule" => {
                    for s in orch.schedule_list(None).unwrap_or_default() {
                        println!("  {} [{}] enabled={} {}", s.id, s.slug, s.enabled, s.name);
                    }
                }
                "/memory" => {
                    for m in orch.memory_list(None, 10).unwrap_or_default() {
                        println!("  {} [{}] {}", m.id, m.bot_slug, m.content);
                    }
                }
                "/policy" => {
                    let r = run_policy_verification();
                    println!(
                        "  policy mirror: {} (rattle_compiler_executed={})",
                        if r.all_passed { "PASS" } else { "FAIL" },
                        r.rattle_compiler_executed
                    );
                }
                "/doctor" => {
                    let claude_cli = probe_claude_cli(default_opts.claude_config_dir.as_deref());
                    println!(
                        "  home={} tmux={} claude_cli={} logged_in={} supports_effort={}",
                        orch.home.root.display(),
                        probe_tmux(),
                        claude_cli.available,
                        claude_cli.logged_in,
                        claude_cli.supports_effort
                    );
                }
                _ => println!("unknown command (type /help)"),
            }
            continue;
        }
        if active_bot.is_none() {
            active_bot = orch.default_bot();
        }
        if let Some(msg) = trimmed.strip_prefix('@') {
            if let Some((target, body)) = msg.split_once(char::is_whitespace) {
                let body = body.trim();
                let message = (target, body);
                if !team.take(orch, &mut history, message, &default_opts, writer) {
                    repl_ask(orch, &mut history, target, body, &default_opts);
                }
            } else {
                println!("usage: @<bot> <message>");
            }
        } else if let Some(ref target) = active_bot {
            let message = (target.as_str(), trimmed);
            if !team.take(orch, &mut history, message, &default_opts, writer) {
                repl_ask(orch, &mut history, target, trimmed, &default_opts);
            }
        } else {
            println!("{}", no_bot_yet(orch));
        }
    }
    team.close(writer);
    Ok(())
}

fn unknown_option_error(tok: &str) -> String {
    let body = tok.trim_start_matches('-');
    let lower = body.to_ascii_lowercase();
    let looks_secret = jeo_bot_policy::redact_secrets(tok).redacted_lines > 0
        || tok.len() > 40
        || ["sk-", "ghp_", "gho_", "ghu_", "xox"]
            .iter()
            .any(|p| lower.starts_with(p))
        || body.starts_with("AIza")
        || body.starts_with("AKIA");
    if looks_secret {
        "unknown option (redacted). Run `jbs --help` for usage.".to_string()
    } else {
        format!("unknown option '{tok}'. Run `jbs --help` for usage.")
    }
}

/// A dash followed by text with spaces or line breaks, such as a pasted list, is no option.
fn is_option(arg: &str) -> bool {
    let name = match arg.starts_with("--") {
        true => arg.split('=').next().unwrap_or(arg),
        false => arg,
    };
    arg.starts_with('-') && arg != "-" && !name.contains(char::is_whitespace)
}

/// `-h` or `--help` among the options: not behind `--`, and not the value of another option.
fn wants_help(args: &[String]) -> bool {
    has_flag(args, "-h") || has_flag(args, "--help")
}

fn validate_flags(
    args: &[String],
    allowed_bool: &[&str],
    allowed_val: &[&str],
) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            break;
        }
        if is_option(a) {
            if let Some((flag, _val)) = a.split_once('=') {
                if allowed_val.contains(&flag) {
                    i += 1;
                    continue;
                }
                if allowed_bool.contains(&flag) {
                    return Err(format!("flag '{flag}' does not accept a value"));
                }
                return Err(unknown_option_error(flag));
            }
            if allowed_val.contains(&a.as_str()) {
                if args.get(i + 1).is_none() {
                    return Err(format!("missing value for '{a}'"));
                }
                i += 2;
                continue;
            }
            if allowed_bool.contains(&a.as_str()) {
                i += 1;
                continue;
            }
            return Err(unknown_option_error(a));
        }
        i += 1;
    }
    Ok(())
}

fn parse_ask_options(args: &[String]) -> Result<AskOptions, String> {
    let mut mock_replies = BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" {
            break;
        }
        if args[i] == "--mock-reply" {
            let val = args
                .get(i + 1)
                .ok_or_else(|| "missing value for --mock-reply".to_string())?;
            if let Some((k, v)) = val.split_once('=') {
                mock_replies.insert(bot_name(k.trim()), v.to_string());
            }
            i += 2;
            continue;
        }
        if let Some(rest) = args[i].strip_prefix("--mock-reply=") {
            if let Some((k, v)) = rest.split_once('=') {
                mock_replies.insert(bot_name(k.trim()), v.to_string());
            }
            i += 1;
            continue;
        }
        if is_value_flag(&args[i]) {
            if args.get(i + 1).is_none() {
                return Err(format!("missing value for '{}'", args[i]));
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    let provider = flag_value(args, "--provider")
        .map(|s| ProviderKind::from_str(&s))
        .transpose()?;
    let router_profile = flag_value(args, "--profile")
        .map(|s| RouterProfile::from_str(&s))
        .transpose()?;
    let thinking = flag_value(args, "--thinking")
        .map(|s| ThinkingLevel::from_str(&s))
        .transpose()?;
    let model = flag_value(args, "--model");
    if provider == Some(ProviderKind::Router)
        && model.as_deref().is_some_and(|m| !m.trim().is_empty())
    {
        return Err(
            "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local> or pass --model '' to leave the model unset"
                .to_string(),
        );
    }
    let timeout_secs = flag_value(args, "--timeout-secs")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| "invalid --timeout-secs (expected positive integer)".to_string())
        })
        .transpose()?;
    let skills_dirs = flag_values(args, "--skills-dir")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let agent = flag_value(args, "--agent")
        .map(|s| validate_cli_agent_name(&s).map_err(|e| e.to_string()))
        .transpose()?;
    let role = flag_value(args, "--role")
        .map(|s| AgentRole::from_str(&s))
        .transpose()?;
    let workspace_override = flag_value(args, "--workspace").map(PathBuf::from);
    let managed_account = flag_value(args, "--account");
    let confirm_owner = has_flag(args, "--confirm-owner");
    let require_agent_login_even_in_dry_run = agent.is_some();
    Ok(AskOptions {
        dry_run: has_flag(args, "--dry-run"),
        provider,
        model,
        agent,
        role,
        managed_account,
        workspace_override,
        confirm_owner,
        require_agent_login_even_in_dry_run,
        thinking,
        mock_replies,
        claude_config_dir: flag_value(args, "--claude-config-dir"),
        timeout_secs,
        skills_dirs,
        router_profile,
        history: Vec::new(),
        progress_tx: None,
        http_origin: false,
        ..AskOptions::default()
    })
}

/// The slug of a new bot, if that is what the owner typed. Any other name gets the next free one.
fn typed_slug(name: &str) -> Option<String> {
    let is_slug = jeo_bot_policy::validate_bot_slug(name).is_ok();
    is_slug.then(|| name.to_string())
}

/// `@bot-2 '번역 봇'`, or only `@ops` when the name says no more.
fn called(bot: &BotConfig) -> String {
    match bot.name == bot.slug {
        true => format!("@{}", bot.slug),
        false => format!("@{} '{}'", bot.slug, bot.name),
    }
}

fn handle_bot_create(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(
        rest,
        &["--allow-mcp", "--json"],
        &[
            "--slug",
            "--name",
            "--description",
            "--workspace",
            "--coding-workspace",
            "--access",
            "--template",
            "--model",
            "--provider",
            "--agent",
            "--role",
            "--account",
            "--orca-account",
            "--thinking",
            "--tools",
            "--skills",
            "--skills-dir",
            "--avatar",
            "--soul-file",
        ],
    )?;
    let positional = first_positional(rest)
        .ok_or_else(|| "usage: jbs create <slug|name> [--name <display>] [--slug <s>] [--agent <agy|claude|codex|jeo>] [--role chat|coding] [--workspace <dir>] [--coding-workspace <dir>] [--access readonly|worktree-write|full] [--template <id>] [--avatar <id>] [--soul-file <path>] [--json]".to_string())?;
    let positional = positional.trim_start_matches('@').to_string();
    let explicit_name = flag_value(rest, "--name");
    let explicit_slug = flag_value(rest, "--slug");
    let (name, slug) = match (explicit_name, explicit_slug) {
        (Some(n), Some(s)) => (n, Some(s)),
        (Some(n), None) => (n, Some(positional)),
        (None, None) => {
            let slug = typed_slug(&positional);
            (positional, slug)
        }
        (None, s) => (positional, s),
    };
    let description = flag_value(rest, "--description");
    let access_mode = flag_value(rest, "--access")
        .map(|s| AccessMode::from_str(&s))
        .transpose()?
        .unwrap_or(AccessMode::Readonly);
    let workspace = flag_value(rest, "--workspace")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let template_id = flag_value(rest, "--template");
    if let Some(id) = &template_id {
        // Also with --soul-file, which would hide a wrong name.
        jeo_bot_bots::starter_soul(id, &name).map_err(|e| e.to_string())?;
    }
    let model = flag_value(rest, "--model");
    let provider = flag_value(rest, "--provider");
    let agent = flag_value(rest, "--agent")
        .map(|s| validate_cli_agent_name(&s).map_err(|e| e.to_string()))
        .transpose()?;
    let role = flag_value(rest, "--role")
        .map(|s| AgentRole::from_str(&s))
        .transpose()?;
    let orca_account = flag_value(rest, "--orca-account");
    let managed_account = flag_value(rest, "--account");
    let coding_workspace = flag_value(rest, "--coding-workspace");
    let thinking = flag_value(rest, "--thinking")
        .map(|s| ThinkingLevel::from_str(&s))
        .transpose()?;
    let list = |flag: &str| {
        flag_value(rest, flag).map(|s| {
            s.split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect()
        })
    };
    let tools_allow = list("--tools");
    let skills_allow = list("--skills");
    let avatar = bot_profile::avatar(rest)?;
    let soul = bot_profile::soul(rest)?;
    let skills_dirs_vec = flag_values(rest, "--skills-dir");
    let skills_dirs = if skills_dirs_vec.is_empty() {
        None
    } else {
        Some(skills_dirs_vec)
    };
    let allow_mcp_in_readonly = has_flag(rest, "--allow-mcp");
    let mut bot = orch
        .create_bot(CreateBotParams {
            name,
            slug,
            description,
            access_mode,
            workspace,
            model,
            provider,
            agent,
            role,
            orca_account,
            managed_account,
            coding_workspace,
            thinking,
            template_id,
            soul,
            tools_allow,
            skills_allow,
            skills_dirs,
            allow_mcp_in_readonly,
        })
        .map_err(|e| e.to_string())?;
    if avatar.is_some() {
        let picture = EditBotParams {
            avatar: Some(avatar),
            ..EditBotParams::default()
        };
        bot = orch
            .edit_bot(&bot.slug, picture)
            .map_err(|e| e.to_string())?;
    }
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&bot).unwrap());
    } else {
        println!(
            "Created bot {} ({}, workspace={})",
            called(&bot),
            bot.access_mode,
            bot.workspace
        );
    }
    Ok(())
}

fn handle_bot_list(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &[])?;
    let bots = orch.list_bots().map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "bots": bots })).unwrap()
        );
    } else if bots.is_empty() {
        println!("No bots configured. Run `jbs create <name>` to add one.");
    } else {
        for b in bots {
            println!(
                "{:<20} {:<15} {:<8} {}",
                b.slug,
                b.access_mode.as_str(),
                if b.paused { "paused" } else { "active" },
                b.name
            );
        }
    }
    Ok(())
}

fn handle_bot_show(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &[])?;
    let slug = first_bot(rest).ok_or_else(|| "usage: jbs show <slug> [--json]".to_string())?;
    let mut bot = orch.show_bot(&slug).map_err(|e| e.to_string())?;
    if let Some(ref acct) = bot.orca_account {
        if acct.contains('@') {
            bot.orca_account = Some(jeo_bot_types::mask_email_in_text(acct));
        }
    }
    println!("{}", serde_json::to_string_pretty(&bot).unwrap());
    Ok(())
}

fn handle_bot_edit(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(
        rest,
        &["--pause", "--resume", "--allow-mcp", "--json"],
        &[
            "--name",
            "--description",
            "--access",
            "--workspace",
            "--coding-workspace",
            "--model",
            "--provider",
            "--agent",
            "--role",
            "--account",
            "--orca-account",
            "--thinking",
            "--tools",
            "--skills",
            "--skills-dir",
            "--avatar",
            "--soul-file",
            "--clear",
        ],
    )?;
    let slug = first_bot(rest).ok_or_else(|| {
        "usage: jbs edit <slug> [--name <n>] [--access <mode>] [--coding-workspace <dir>] [--pause|--resume] [--model <m>] [--avatar <id>] [--soul-file <path>] [--clear <avatar|tools|skills|skills-dirs|provider|agent|role>]"
            .to_string()
    })?;
    let paused = if has_flag(rest, "--pause") {
        Some(true)
    } else if has_flag(rest, "--resume") {
        Some(false)
    } else {
        None
    };
    let access_mode = flag_value(rest, "--access")
        .map(|s| AccessMode::from_str(&s))
        .transpose()?;
    let agent = flag_value(rest, "--agent")
        .map(|s| validate_cli_agent_name(&s).map_err(|e| e.to_string()))
        .transpose()?;
    let role = flag_value(rest, "--role")
        .map(|s| AgentRole::from_str(&s))
        .transpose()?;
    let thinking = flag_value(rest, "--thinking")
        .map(|s| {
            if s.trim().is_empty() {
                Ok(None)
            } else {
                ThinkingLevel::from_str(&s).map(Some)
            }
        })
        .transpose()?;
    let bot = orch
        .edit_bot(
            &slug,
            EditBotParams {
                name: flag_value(rest, "--name"),
                description: flag_value(rest, "--description"),
                access_mode,
                workspace: flag_value(rest, "--workspace").map(PathBuf::from),
                model: flag_value(rest, "--model"),
                provider: flag_value(rest, "--provider"),
                agent,
                role,
                orca_account: flag_value(rest, "--orca-account"),
                managed_account: flag_value(rest, "--account"),
                coding_workspace: flag_value(rest, "--coding-workspace"),
                thinking,
                paused,
                allow_mcp_in_readonly: if has_flag(rest, "--allow-mcp") {
                    Some(true)
                } else {
                    None
                },
                tools_allow: flag_value(rest, "--tools").map(|s| {
                    s.split(',')
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect()
                }),
                skills_allow: flag_value(rest, "--skills").map(|s| {
                    s.split(',')
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect()
                }),
                skills_dirs: {
                    let dirs = flag_values(rest, "--skills-dir");
                    if dirs.is_empty() {
                        None
                    } else {
                        Some(dirs)
                    }
                },
                ..bot_profile::edits(rest)?
            },
        )
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&bot).unwrap());
    } else {
        println!(
            "Updated bot '{}' (access={}, paused={})",
            bot.slug, bot.access_mode, bot.paused
        );
    }
    warn(orch.channel_warnings_for_bot(&bot.slug));
    Ok(())
}

fn handle_bot_rm(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    handle_bot_rm_io(orch, rest, is_tty, &mut stdin.lock(), &mut io::stdout())
}

fn handle_bot_rm_io<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    rest: &[String],
    stdin_is_tty: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), String> {
    validate_flags(rest, &["--yes", "--json"], &[])?;
    let slug =
        first_bot(rest).ok_or_else(|| "usage: jbs rm <slug> [--yes] [--json]".to_string())?;
    let json_out = has_flag(rest, "--json");
    let say = |writer: &mut W, line: &str| writeln!(writer, "{line}").map_err(|e| e.to_string());

    let loss = team::lost_with(orch, &slug)?;
    if let Some(warning) = loss.warning() {
        let agreed = has_flag(rest, "--yes");
        if !agreed && (json_out || !stdin_is_tty) {
            return Err(format!("{warning} Add --yes to remove it anyway."));
        }
        if !json_out {
            say(writer, &warning)?;
        }
        if !agreed {
            let answer = ask_line(reader, writer, "Remove it anyway? (yes/no)", "no")?;
            let answer = answer.unwrap_or_default().to_lowercase();
            if !matches!(answer.as_str(), "y" | "yes") {
                return say(writer, "Nothing was removed.");
            }
        }
    }
    orch.remove_bot(&slug).map_err(|e| e.to_string())?;
    if json_out {
        let done = json!({ "ok": true, "removed": slug });
        return say(writer, &serde_json::to_string_pretty(&done).unwrap());
    }
    say(writer, &format!("Removed bot '{slug}'"))?;
    if loss.ends_team {
        say(
            writer,
            "The team is off, because this bot was its host. Choose another: jbs team host <bot>",
        )?;
    }
    Ok(())
}

fn is_value_flag(arg: &str) -> bool {
    matches!(
        arg,
        "--slug"
            | "--description"
            | "--workspace"
            | "--access"
            | "--template"
            | "--model"
            | "--provider"
            | "--agent"
            | "--role"
            | "--account"
            | "--orca-account"
            | "--parent-task"
            | "--profile"
            | "--thinking"
            | "--strategy"
            | "--state"
            | "--title"
            | "--followup"
            | "--events-limit"
            | "--reason"
            | "--providers"
            | "--default-bot"
            | "--priority"
            | "--timeout-ms"
            | "--cost"
            | "--api-key-env"
            | "--base-url"
            | "--max-context"
            | "--cooldown-secs"
            | "--claude-config-dir"
            | "--timeout-secs"
            | "--tools"
            | "--skills"
            | "--skills-dir"
            | "--keep"
            | "--name"
            | "--members"
            | "--max-hops"
            | "--max-turns"
            | "--sender"
            | "--limit"
            | "--bot"
            | "--prompt"
            | "--cron"
            | "--every-ms"
            | "--once-at"
            | "--delivery"
            | "--channel"
            | "--webhook-env"
            | "--webhook"
            | "--kind"
            | "--room"
            | "--token-env"
            | "--token-file"
            | "--public-origin"
            | "--lines"
            | "--signing-secret-env"
            | "--public-key-env"
            | "--args-json"
            | "--channel-id"
            | "--allowed-channels"
            | "--allowed-users"
            | "--message"
            | "--thread-ts"
            | "--interval-secs"
            | "--max-polls"
            | "--source"
            | "--tags"
            | "--backend"
            | "--host"
            | "--port"
            | "--token"
            | "--rate-limit"
            | "--mock-reply"
            | "--avatar"
            | "--soul-file"
            | "--clear"
            | "--use-when"
            | "--avoid-when"
            | "--max-parallel"
            | "--session"
            | "--mode"
            | "--file"
    )
}

fn flag_values(args: &[String], flag: &str) -> Vec<String> {
    let prefix = format!("{flag}=");
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" {
            break;
        }
        if args[i] == flag {
            if let Some(next) = args.get(i + 1) {
                if !next.trim().is_empty() {
                    out.push(next.trim().to_string());
                }
                i += 2;
            } else {
                break;
            }
            continue;
        }
        if let Some(v) = args[i].strip_prefix(&prefix) {
            if !v.trim().is_empty() {
                out.push(v.trim().to_string());
            }
            i += 1;
            continue;
        }
        if is_value_flag(&args[i]) {
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

fn has_flag(args: &[String], flag: &str) -> bool {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" {
            break;
        }
        if args[i] == flag {
            return true;
        }
        if is_value_flag(&args[i]) {
            i += 2;
            continue;
        }
        i += 1;
    }
    false
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let prefix = format!("{flag}=");
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" {
            break;
        }
        if args[i] == flag {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = args[i].strip_prefix(&prefix) {
            return Some(v.to_string());
        }
        if is_value_flag(&args[i]) {
            i += 2;
            continue;
        }
        i += 1;
    }
    None
}

fn positionals(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut after_double_dash = false;
    while i < args.len() {
        let a = &args[i];
        if !after_double_dash && a == "--" {
            after_double_dash = true;
            i += 1;
            continue;
        }
        if !after_double_dash && a.starts_with("--") && is_option(a) {
            if !a.contains('=') && is_value_flag(a) {
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        out.push(a.clone());
        i += 1;
    }
    out
}

fn first_positional(args: &[String]) -> Option<String> {
    positionals(args).into_iter().next()
}

/// The short name of a bot as the owner typed it: `jeo`, or `@jeo` as everywhere in the texts.
fn bot_name(typed: &str) -> String {
    typed.strip_prefix('@').unwrap_or(typed).to_string()
}

fn bot_flag(args: &[String]) -> Option<String> {
    flag_value(args, "--bot").map(|name| bot_name(&name))
}

/// `positionals` of a command whose first word is the name of a bot.
fn bot_first(args: &[String]) -> Vec<String> {
    let mut words = positionals(args);
    if let Some(name) = words.first_mut() {
        *name = bot_name(name);
    }
    words
}

fn first_bot(args: &[String]) -> Option<String> {
    bot_first(args).into_iter().next()
}

/// The lines of the main help that belong to one command.
fn command_help(cmd: &str) -> Option<String> {
    let cmd = match cmd {
        "agents" => "auth",
        "providers" => "provider",
        "accounts" => "account",
        "remove" => "rm",
        other => other,
    };
    let help = help_text();
    let mut lines = Vec::new();
    let mut ours = false;
    for line in help.lines().skip_while(|l| *l != "COMMANDS:").skip(1) {
        if let Some(entry) = line.strip_prefix("  ").filter(|l| !l.starts_with(' ')) {
            ours = entry.split(' ').next() == Some(cmd);
            if ours {
                lines.push(format!("  jbs {entry}"));
            }
        } else if ours {
            lines.push(line.to_string());
        }
    }
    (!lines.is_empty()).then(|| format!("USAGE:\n{}\n\nAll commands: jbs --help", lines.join("\n")))
}

fn help_text() -> String {
    format!(
        "JeoBts v{VERSION} — A team of AI bots on your computer

USAGE:
  jbs [COMMAND] [OPTIONS]
  jbs [--plain|--no-tui]                 Launch ratatui TUI (auto-falls back to plain REPL on non-TTY)

COMMANDS:
  tui [--bot <slug>] [--live|--dry-run] [--plain|--no-tui] [options] Full interactive terminal UI
  chat [--bot <slug>] [--dry-run] [options] Chat line by line (plain mode)
  tasks list|show|submit|cancel|confirm      Task queue, and the tasks that wait for your OK
  doctor [--claude-config-dir <dir>] [--json] Check environment, Claude CLI, DB, orch, and policy mirror
  init [--json]                              Initialize ~/.jeo-bot registry and SQLite WAL DB
  setup [--non-interactive|--yes] [--force] [options] Guided setup wizard for smart router, thinking, bot, and proxy
  auth status|login|logout|models|select|sync-router Manage OAuth CLI agents (agy|claude|codex|jeo|gemini|opencode|pi), Orca accounts & models (alias: agents)
  login [provider] [options]                 Unified OAuth login or API/local provider configuration (gemini=API, gemini-cli=OAuth)
  logout <agent|provider> [--json]           Log out OAuth CLI agent or remove API/local provider credentials
  provider list|set|unset|select|models|test Manage unified OAuth + API/local providers (incl. llama-cpp, vllm) & 0600 vault (alias: providers)
  account add|list|select|rm                 Manage isolated multi-provider/multi-account CLI profiles (incl. jeo)
  code \"<prompt>\" [--agent <k>] [--model <m>] [--account <a>] [--workspace <dir>] [--dry-run] [--confirm-owner] Execute coding agent task
  router init|show|add|remove|test|status|reset-health Manage smart router routes & circuit-breaker health
  bot create|list|show|edit|rm [options]     Manage bot personas (alias for top-level create/list/show/edit/rm)
  create <slug|name> [--name <display>] [--agent <k>] [--role chat|coding] [--thinking <lvl>] [options] Create a bot persona (default: readonly). A name gets the next free slug: bot, bot-2
                                             [--access readonly|worktree-write|full] [--workspace <dir>] [--coding-workspace <dir>] [--description <text>]
                                             [--provider <p>] [--model <m>] [--account <a>] [--slug <s>] [--template <id>] [--json]
                                             [--avatar <id>] [--soul-file <path>] [--tools a,b] [--skills a,b] [--skills-dir <dir>]
  list [--json]                              List registered bots
  show <slug>                                Show bot config JSON
  edit <slug> [--thinking <lvl>] [options]   Update bot config: [--pause|--resume] and the options of `create` except --slug and --template
                                             [--clear avatar,tools,skills,skills-dirs,provider,agent,role] goes back to the default
  rm <slug> [--yes] [--json]                 Remove a bot. The runs that it led as the team's host go with it, so jbs asks first (--yes skips the question)
  ask <bot> <prompt> [options]               Ask a bot (--provider mock|anthropic|claude-cli|openai|gemini|openrouter|ollama|llama-cpp|vllm|router)
                                             [--profile default|fast|coding|reasoning|cheap|local] [--model <m>] [--thinking auto|off|low|medium|high|max]
                                             [--skills-dir <dir>] [--claude-config-dir <dir>] [--timeout-secs <n>] [--dry-run] [--json]
  team status|enable|disable|host|add|remove|templates|jev Bot team: one bot leads, the others do what they are good at (see `team help`)
  team route|run|runs|show|why|approve|resolve|cancel|correct|report|eval Try, run and check team work
  room create|list|post|history|stop         Multi-bot rooms with atomic WAL @mention handoffs
  channel add|list|show|remove|test|send|listen Discord & Slack channels (env-var-only secrets)
  schedule add|list|show|tick|remove         Cron / interval / once scheduler; `show <id>` prints the last answer
  memory add|list|search|stats|compact|forget 3-tier memory (Core / FTS5 Recall / Archival + 14d tombstone)
  mcp list|check|call <bot> [...]            Per-bot MCP config check & JEV-gated tool call
  evolve status|cua-status|cua-eval|kg|skill|jev|code Self-evolving status, CUA gate, KG, ontology, skill ledger, JEV, and code index
  orch status|backends [--json]              Standalone native orchestration backend status
  ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>|--token-file <path>] [--public-origin https://<host>] [--dry-run] [--no-executor] Embedded local Web dashboard & SSE live sync
  serve [--host 127.0.0.1] [--port 7878] [--ui] [--public-origin https://<host>] Local loopback HTTP/JSON-RPC daemon + signed channel ingress
  mobile [start|status|off] [--yes] [--no-wait] [--plain] [--korean] [--json] Use JeoBts on your phone: a private address through Tailscale and a QR code to scan (see `mobile --help`)
  service install|uninstall|start|stop|status|logs [--dry-run] [--port 4789] Run `jbs ui` in the background and at login (launchd, systemd, Windows task)
  proxy-key [show|rotate]                    Key for other apps that use the /v1 proxy of `jbs serve` (not the owner token)
  import [--source <dir>] [--dry-run]        Portable secret-redacted bot directory import (SOUL.md/MEMORY.md/bot.json)
  policy verify [--json]                     Run Rust mirror policy self-checks
  --version, --help                          Show version or help"
    )
}

fn format_tui_help() -> String {
    format!(
        "jbs tui v{VERSION} — Interactive 6-View Terminal UI

USAGE:
  jbs tui [OPTIONS]

OPTIONS:
  --bot <slug>               Active bot persona slug (must exist if specified)
  --live                     Use live provider / CLI agent execution
  --dry-run                  Simulate replies without live provider calls
  --plain, --no-tui          Fall back to the plain interactive REPL
  --provider <provider>      Override provider (mock, anthropic, claude-cli, agy-cli, codex-cli, jeo-cli, router, ...)
  --agent <kind>             Override CLI agent (agy, claude, codex, jeo, gemini, opencode, pi)
  --role <chat|coding>       Initial prompt execution role
  --account <label|id>       Managed account selector for CLI agents
  --workspace <dir>          Workspace directory for chat/coding context
  --profile <profile>        Smart router profile (default, fast, coding, reasoning, cheap, local)
  --model <model>            Pinned model ID
  --thinking <level>         Thinking level (auto, off, low, medium, high, max)
  --claude-config-dir <dir>  Override CLAUDE_CONFIG_DIR for claude-cli
  --timeout-secs <n>         Request timeout in seconds
  --skills-dir <dir>         Additional skills directory
  --confirm-owner            Pre-authorize owner confirmation where applicable
  --json                     Accepted for REPL/headless fallback compatibility
  --mock-reply <key=val>     Seed deterministic dry-run mock reply (repeatable)
  -h, --help                 Show this TUI help and exit

VIEWS & KEYBINDINGS:
  Alt+1..6 / F1..F6          Switch dashboard views (Chat, Tasks, Skills, Ontology, Agents/JEV, CUA)
  Ctrl+B                     Cycle through the bots that are not paused
  Ctrl+M                     Open/close Model & Profile picker
  Ctrl+T                     Open/close ThinkingLevel picker
  Tab / Shift+Tab            Autocomplete slash commands or cycle pane focus
  Alt+7..9                   Jump to the 7th to 9th task in the sidebar
  Up / Down                  Navigate tasks, confirmation choices, or scroll output
  PageUp / PageDown          Scroll the main pane, also while you write
  Enter                      Submit prompt/command, pick item, or confirm selected task
  x                          Cancel selected non-terminal task in Sidebar
  Esc                        Close active popup or return focus to Input
  Ctrl+C                     Quit cleanly and restore terminal state

SLASH COMMANDS:
  /login, /api, /logout, /provider, /model, /mode, /view, /lang, /workspace, /dry-run, /account, /skill,
  /ontology, /sync, /cua, /agents, /role, /code, /thinking, /profile, /tasks, /status,
  /confirm, /cancel, /team, /followup, /new, /bot, /help, /quit"
    )
}

fn print_tui_help() {
    println!("{}", format_tui_help());
}

/// Ask one question; an empty answer means `default_val`. `None`: the input has ended.
fn ask_line<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    label: &str,
    default_val: &str,
) -> Result<Option<String>, String> {
    if default_val.is_empty() {
        write!(writer, "{label}: ").map_err(|e| e.to_string())?;
    } else {
        write!(writer, "{label} [{default_val}]: ").map_err(|e| e.to_string())?;
    }
    writer.flush().map_err(|e| e.to_string())?;
    let mut buf = String::new();
    if reader.read_line(&mut buf).map_err(|e| e.to_string())? == 0 {
        return Ok(None);
    }
    let trimmed = buf.trim();
    Ok(Some(if trimmed.is_empty() {
        default_val.to_string()
    } else {
        trimmed.to_string()
    }))
}

fn prompt_line_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    label: &str,
    default_val: &str,
) -> Result<String, String> {
    let answer = ask_line(reader, writer, label, default_val)?;
    Ok(answer.unwrap_or_else(|| default_val.to_string()))
}

const BOT_NAME_HINT: &str = "use 1 to 64 characters, for example Secretary";

/// Ask which bot to talk to until the name can be used. `none` skips the bot.
fn ask_bot_name<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    reader: &mut R,
    writer: &mut W,
    suggested: &str,
) -> Result<Option<String>, String> {
    let label = "Bot to talk to (a new name creates the bot, `none` skips this)";
    loop {
        let answer = ask_line(reader, writer, label, suggested)?;
        let ended = answer.is_none();
        let name = answer.unwrap_or_else(|| suggested.to_string());
        let name = name.trim_start_matches('@').to_string();
        if name.eq_ignore_ascii_case("none") {
            return Ok(None);
        }
        match check_bot_name(orch, &name) {
            Ok(()) => return Ok(Some(name)),
            Err(e) if ended => return Err(format!("{e}. Nothing was saved.")),
            Err(e) => writeln!(writer, "  {e}").map_err(|e| e.to_string())?,
        }
    }
}

fn is_named(bot: &BotConfig, name: &str) -> bool {
    bot.name.trim().to_lowercase() == name.trim().to_lowercase()
}

/// The bot that the owner means, by its slug or, if that cannot be one, by its name.
fn known_bot(orch: &BotOrchestrator, name: &str) -> Option<BotConfig> {
    if let Some(slug) = typed_slug(name) {
        return orch.show_bot(&slug).ok();
    }
    orch.list_bots()
        .ok()?
        .into_iter()
        .find(|b| is_named(b, name))
}

/// A bot of this name exists, or a new bot can have it.
fn check_bot_name(orch: &BotOrchestrator, name: &str) -> Result<(), String> {
    if known_bot(orch, name).is_some() || jeo_bot_policy::validate_bot_name(name).is_ok() {
        return Ok(());
    }
    Err(format!(
        "'{name}' cannot be the name of a bot: {BOT_NAME_HINT}"
    ))
}

/// `path` as the project folder of a new bot, or why it cannot be that.
fn project_folder(orch: &BotOrchestrator, path: &Path) -> Result<PathBuf, String> {
    let roots = orch.home.forbidden_roots();
    let roots: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
    jeo_bot_policy::validate_workspace_path(path, &roots).map_err(|e| {
        let why = why_no_project_folder(path, &roots).unwrap_or_else(|| e.to_string());
        format!(
            "a bot needs a project folder, and {} cannot be one: {why}",
            path.display()
        )
    })
}

/// The common reasons in plain words. The first of the `protected` folders is the data of JeoBts.
fn why_no_project_folder(path: &Path, protected: &[&Path]) -> Option<String> {
    let Ok(folder) = path.canonicalize() else {
        return (!path.exists()).then(|| "this folder does not exist".to_string());
    };
    if !folder.is_dir() {
        return Some("this is a file, not a folder".to_string());
    }
    let (at, root) = protected
        .iter()
        .enumerate()
        .find(|(_, root)| folder.starts_with(root) || root.starts_with(&folder))?;
    let place = if root.starts_with(&folder) {
        "contains"
    } else {
        "is inside"
    };
    Some(if at == 0 {
        format!("this folder {place} the data of JeoBts")
    } else {
        format!(
            "this folder {place} {}, which holds private files",
            root.display()
        )
    })
}

/// Ask for the project folder of a new bot until it can be used.
fn ask_project_folder<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    reader: &mut R,
    writer: &mut W,
    here: &Path,
) -> Result<PathBuf, String> {
    let default = match project_folder(orch, here) {
        Ok(_) => here.display().to_string(),
        Err(_) => String::new(),
    };
    let label = "Project folder of the bot, not your home folder (the bot reads the files there)";
    loop {
        let typed = match ask_line(reader, writer, label, &default)? {
            None if default.is_empty() => {
                return Err(format!("a bot needs a project folder. {FOLDER_HINT}"));
            }
            answer => answer.unwrap_or_else(|| default.clone()),
        };
        if typed.is_empty() {
            writeln!(writer, "  {TYPE_A_FOLDER}").map_err(|e| e.to_string())?;
            continue;
        }
        let path = from_home(&typed);
        match project_folder(orch, &path) {
            Ok(dir) => return Ok(dir),
            Err(e) => writeln!(writer, "  {e}").map_err(|e| e.to_string())?,
        }
    }
}

/// A typed path. `~` is the home folder, as in a shell.
fn from_home(typed: &str) -> PathBuf {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return PathBuf::from(typed);
    };
    match typed.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if typed == "~" => home,
        None => PathBuf::from(typed),
    }
}

const TYPE_A_FOLDER: &str =
    "a bot needs a project folder. Type the path of a folder that exists, for example ~/my-project";
const FOLDER_HINT: &str = "Go to the folder of a project and run `jbs setup` again, or add --workspace <dir>. Nothing was saved.";

fn handle_setup(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    handle_setup_io(orch, args, is_tty, &mut reader, &mut stdout)
}

fn handle_setup_io<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    args: &[String],
    stdin_is_tty: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), String> {
    validate_flags(
        args,
        &[
            "--non-interactive",
            "--yes",
            "-y",
            "--force",
            "--dry-run",
            "--json",
            "--skip-ollama-probe",
        ],
        &[
            "--strategy",
            "--providers",
            "--thinking",
            "--default-bot",
            "--workspace",
            "--claude-config-dir",
        ],
    )?;
    let dry_run = has_flag(args, "--dry-run");
    let force = has_flag(args, "--force");
    let json_out = has_flag(args, "--json");
    let explicit_non_interactive =
        has_flag(args, "--non-interactive") || has_flag(args, "--yes") || has_flag(args, "-y");
    if !dry_run && !stdin_is_tty && !explicit_non_interactive {
        return Err(
            "setup requires an interactive TTY, or pass --yes / --non-interactive (use --dry-run to preview)"
                .to_string(),
        );
    }
    if !dry_run && !force && orch.home.router_config_path().exists() {
        return Err(
            "router.json already exists; pass --force to overwrite. To keep it and only add a bot: jbs create <name> --provider router"
                .to_string(),
        );
    }
    let non_interactive = explicit_non_interactive || !stdin_is_tty;
    let skip_ollama = has_flag(args, "--skip-ollama-probe");
    let claude_cfg = flag_value(args, "--claude-config-dir");

    let detection = orch.detect_local_environment(!skip_ollama, claude_cfg.as_deref());

    let mut strategy = flag_value(args, "--strategy")
        .map(|s| RoutingStrategy::from_str(&s))
        .transpose()?
        .unwrap_or(RoutingStrategy::TaskAuto);
    let mut default_thinking = flag_value(args, "--thinking")
        .map(|s| ThinkingLevel::from_str(&s))
        .transpose()?
        .unwrap_or(ThinkingLevel::Auto);
    let mut providers: Vec<String> = flag_value(args, "--providers")
        .map(|s| {
            s.split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut default_bot =
        flag_value(args, "--default-bot").map(|s| s.trim().trim_start_matches('@').to_string());
    let named_folder = flag_value(args, "--workspace").map(PathBuf::from);
    let mut workspace = named_folder
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let is_new = |name: &Option<String>| {
        let name = name.as_deref();
        name.is_some_and(|name| known_bot(orch, name).is_none())
    };

    if providers.is_empty() && !detection.suggested_providers.is_empty() {
        providers = detection.suggested_providers.clone();
    }

    let mut channel_to_bind: Option<(String, ChannelKind, String, String)> = None;
    if !non_interactive && !dry_run {
        writeln!(
            writer,
            "JeoBts v{VERSION} guided setup (0600 credentials vault / env vars; values never printed)"
        )
        .map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "  Orca bridge: {}",
            if detection.orca_available {
                "connected"
            } else {
                "unavailable"
            }
        )
        .map_err(|e| e.to_string())?;
        for st in &detection.cli_agents {
            if st.installed || st.logged_in {
                writeln!(
                    writer,
                    "  [OAuth] {:<10}: installed={} logged_in={} models={}",
                    st.agent.as_str(),
                    st.installed,
                    st.logged_in,
                    st.models.iter().filter(|m| m.available).count()
                )
                .map_err(|e| e.to_string())?;
            }
        }
        for ap in &detection.api_providers {
            let tag = if ap.kind == "local" {
                "[Local]"
            } else {
                "[API]"
            };
            writeln!(
                writer,
                "  {:<7} {:<10}: available={} auth={} stored_key={} model={}",
                tag, ap.provider, ap.available, ap.auth_source, ap.has_stored_key, ap.default_model
            )
            .map_err(|e| e.to_string())?;
        }
        if providers.is_empty() {
            return Err(CONNECT_AN_AI.to_string());
        }
        let strat_in = prompt_line_io(
            reader,
            writer,
            "Routing strategy (task_auto|priority|cost|local_first)",
            strategy.as_str(),
        )?;
        strategy = RoutingStrategy::from_str(&strat_in)?;

        let think_in = prompt_line_io(
            reader,
            writer,
            "Default thinking level (auto|off|low|medium|high|max)",
            default_thinking.as_str(),
        )?;
        default_thinking = ThinkingLevel::from_str(&think_in)?;

        let prov_default = providers.join(",");
        let prov_in = prompt_line_io(
            reader,
            writer,
            "Primary/fallback providers (comma-separated)",
            &prov_default,
        )?;
        providers = prov_in
            .split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();

        let suggested = default_bot
            .or_else(|| orch.default_bot())
            .unwrap_or_else(|| DEFAULT_BOT.to_string());
        default_bot = ask_bot_name(orch, reader, writer, &suggested)?;
        if is_new(&default_bot) && named_folder.is_none() {
            workspace = ask_project_folder(orch, reader, writer, &workspace)?;
        }

        let ch_kind_in = prompt_line_io(
            reader,
            writer,
            "Optional channel binding (discord|slack, leave blank to skip)",
            "",
        )?;
        if !ch_kind_in.trim().is_empty() {
            let kind = ChannelKind::from_str(&ch_kind_in)?;
            let ch_name = prompt_line_io(
                reader,
                writer,
                "Channel name",
                match kind {
                    ChannelKind::Discord => "ops-discord",
                    ChannelKind::Slack => "ops-slack",
                },
            )?;
            let webhook_env = prompt_line_io(
                reader,
                writer,
                "Webhook env var name (NOT the secret URL)",
                match kind {
                    ChannelKind::Discord => "DISCORD_WEBHOOK_URL",
                    ChannelKind::Slack => "SLACK_WEBHOOK_URL",
                },
            )?;
            let bind_bot = if let Some(ref b) = default_bot {
                b.clone()
            } else {
                let suggested = orch.default_bot().unwrap_or_default();
                prompt_line_io(
                    reader,
                    writer,
                    "Bot that answers in the channel",
                    &suggested,
                )?
            };
            if default_bot.is_none() && orch.show_bot(&bind_bot).is_err() {
                return Err(format!(
                    "there is no bot '{bind_bot}' for the channel. Nothing was saved."
                ));
            }
            channel_to_bind = Some((ch_name, kind, webhook_env, bind_bot));
        }
    }

    if let Some(name) = &default_bot {
        check_bot_name(orch, name).map_err(|e| format!("{e}. Nothing was saved."))?;
    }
    if is_new(&default_bot) {
        workspace = project_folder(orch, &workspace).map_err(|e| format!("{e}. {FOLDER_HINT}"))?;
    }

    if providers.is_empty() {
        if dry_run {
            if json_out {
                writeln!(
                    writer,
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "dry_run": true,
                        "providers_ready": false,
                        "guidance": CONNECT_AN_AI,
                        "detection": detection,
                        "router_config": serde_json::Value::Null,
                        "default_bot": default_bot,
                        "router_path": orch.home.router_config_path().to_string_lossy(),
                    }))
                    .unwrap()
                )
                .map_err(|e| e.to_string())?;
            } else {
                writeln!(writer, "Setup dry-run (no files created):").map_err(|e| e.to_string())?;
                writeln!(writer, "  {CONNECT_AN_AI}").map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        return Err(CONNECT_AN_AI.to_string());
    }

    let planned_cfg = orch
        .build_router_config_from_providers_with_thinking(strategy, &providers, default_thinking)
        .map_err(|e| e.to_string())?;

    if dry_run {
        if json_out {
            writeln!(
                writer,
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "dry_run": true,
                    "detection": detection,
                    "router_config": planned_cfg,
                    "default_bot": default_bot,
                    "router_path": orch.home.router_config_path().to_string_lossy(),
                }))
                .unwrap()
            )
            .map_err(|e| e.to_string())?;
        } else {
            writeln!(writer, "Setup dry-run (no files created):").map_err(|e| e.to_string())?;
            writeln!(writer, "  Home:      {}", orch.home.root.display())
                .map_err(|e| e.to_string())?;
            writeln!(writer, "  Strategy:  {}", planned_cfg.strategy.as_str())
                .map_err(|e| e.to_string())?;
            writeln!(
                writer,
                "  Routes:    {}",
                planned_cfg
                    .routes
                    .iter()
                    .map(|r| format!("{}/{}", r.provider, r.model))
                    .collect::<Vec<_>>()
                    .join(" -> ")
            )
            .map_err(|e| e.to_string())?;
            if let Some(ref b) = default_bot {
                writeln!(writer, "  Bot:       {b} (provider=router)")
                    .map_err(|e| e.to_string())?;
            }
        }
        return Ok(());
    }

    // router.json comes last: if a step before it fails, the next try needs no --force.
    let mut bot_summary: Option<(BotConfig, String, bool)> = None;
    if let Some(ref name) = default_bot {
        match known_bot(orch, name) {
            Some(existing) => {
                let prov = existing
                    .provider
                    .clone()
                    .unwrap_or_else(|| "auto".to_string());
                bot_summary = Some((existing, prov, false));
            }
            None => {
                let bot = orch
                    .create_bot(CreateBotParams {
                        name: name.clone(),
                        slug: typed_slug(name),
                        description: Some("Default smart-router secretary bot".to_string()),
                        access_mode: AccessMode::Readonly,
                        workspace,
                        model: None,
                        provider: Some("router".to_string()),
                        agent: None,
                        role: None,
                        orca_account: None,
                        managed_account: None,
                        coding_workspace: None,
                        thinking: None,
                        template_id: Some("secretary".to_string()),
                        soul: None,
                        tools_allow: None,
                        skills_allow: None,
                        skills_dirs: None,
                        allow_mcp_in_readonly: false,
                    })
                    .map_err(|e| e.to_string())?;
                bot_summary = Some((bot, "router".to_string(), true));
            }
        }
    }

    let mut bound_channel: Option<String> = None;
    if let Some((ch_name, kind, webhook_env, fallback_bot)) = channel_to_bind {
        let target_bot = bot_summary
            .as_ref()
            .map(|(b, _, _)| b.slug.clone())
            .unwrap_or(fallback_bot);
        if orch.show_bot(&target_bot).is_ok() {
            let summary = orch
                .channel_add(AddChannelParams {
                    name: ch_name,
                    kind,
                    bot_slug: target_bot,
                    room_id: None,
                    webhook_env: Some(webhook_env),
                    token_env: None,
                    signing_secret_env: None,
                    public_key_env: None,
                    channel_id: None,
                    allowed_channels: Vec::new(),
                    allowed_users: Vec::new(),
                    require_mention: true,
                })
                .map_err(|e| e.to_string())?;
            warn(orch.channel_warnings(std::slice::from_ref(&summary.channel)));
            bound_channel = Some(summary.channel.name);
        }
    }

    let saved_cfg = orch
        .router_init_with_thinking(strategy, &providers, default_thinking, force)
        .map_err(|e| e.to_string())?;

    let default_bot_slug = bot_summary.as_ref().map(|(b, _, _)| b.slug.as_str());
    let default_bot_provider = bot_summary.as_ref().map(|(_, p, _)| p.as_str());
    let default_bot_created = bot_summary.as_ref().map(|(_, _, c)| *c);

    if json_out {
        writeln!(
            writer,
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "dry_run": false,
                "home": orch.home.root.to_string_lossy(),
                "router_path": orch.home.router_config_path().to_string_lossy(),
                "router_config": saved_cfg,
                "default_bot": default_bot_slug,
                "default_bot_provider": default_bot_provider,
                "default_bot_created": default_bot_created,
                "bound_channel": bound_channel,
                "detection": detection,
            }))
            .unwrap()
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(writer, "Setup complete!").map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "  Saved router config (0600): {}",
            orch.home.router_config_path().display()
        )
        .map_err(|e| e.to_string())?;
        if let Some((ref bot, ref prov, created)) = bot_summary {
            let done = match created {
                true => "Default bot created",
                false => "Existing bot kept",
            };
            writeln!(writer, "  {done}: {} (provider={prov})", called(bot))
                .map_err(|e| e.to_string())?;
        }
        if let Some(ref c) = bound_channel {
            writeln!(writer, "  Channel bound: {c}").map_err(|e| e.to_string())?;
        }
        writeln!(writer, "\nNext steps:").map_err(|e| e.to_string())?;
        match default_bot_slug {
            Some(bot) => writeln!(writer, "  jbs ask {bot} \"What can you do for me?\""),
            None => writeln!(writer, "  jbs create <name> --provider router"),
        }
        .map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "  jbs team templates install --all, then jbs team enable   (the starter team)\n  jbs ui   (the web page)\n  jbs mobile   (the same page on your phone)"
        )
        .map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "\nTo use the router from other programs:\n  jbs serve --host 127.0.0.1 --port 7878"
        )
        .map_err(|e| e.to_string())?;
        writeln!(writer, "  export OPENAI_BASE_URL=http://127.0.0.1:7878/v1")
            .map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "  export OPENAI_API_KEY=\"$(jbs proxy-key show 2>/dev/null)\""
        )
        .map_err(|e| e.to_string())?;
        writeln!(writer, "  export ANTHROPIC_BASE_URL=http://127.0.0.1:7878")
            .map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "  export ANTHROPIC_API_KEY=\"$(jbs proxy-key show 2>/dev/null)\""
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn handle_router(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "init" => {
            validate_flags(
                rest,
                &["--force", "--json", "--skip-ollama-probe"],
                &[
                    "--strategy",
                    "--providers",
                    "--thinking",
                    "--claude-config-dir",
                ],
            )?;
            let strategy = flag_value(rest, "--strategy")
                .map(|s| RoutingStrategy::from_str(&s))
                .transpose()?
                .unwrap_or(RoutingStrategy::TaskAuto);
            let default_thinking = flag_value(rest, "--thinking")
                .map(|s| ThinkingLevel::from_str(&s))
                .transpose()?
                .unwrap_or(ThinkingLevel::Auto);
            let mut providers: Vec<String> = flag_value(rest, "--providers")
                .map(|s| {
                    s.split(',')
                        .map(|p| p.trim().to_string())
                        .filter(|p| !p.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            if providers.is_empty() {
                let skip_ollama = has_flag(rest, "--skip-ollama-probe");
                let claude_cfg = flag_value(rest, "--claude-config-dir");
                let det = orch.detect_local_environment(!skip_ollama, claude_cfg.as_deref());
                if !det.suggested_providers.is_empty() {
                    providers = det.suggested_providers;
                } else {
                    return Err(CONNECT_AN_AI.to_string());
                }
            }
            let cfg = orch
                .router_init_with_thinking(
                    strategy,
                    &providers,
                    default_thinking,
                    has_flag(rest, "--force"),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
            } else {
                println!(
                    "Initialized router config (strategy={}, routes={})",
                    cfg.strategy.as_str(),
                    cfg.routes.len()
                );
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &[])?;
            let cfg = orch.router_show().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
            } else {
                println!(
                    "Router strategy={} default_profile={} default_thinking={} max_fallback_hops={}",
                    cfg.strategy.as_str(),
                    cfg.default_profile.as_str(),
                    cfg.default_thinking.as_str(),
                    cfg.max_fallback_hops
                );
                for r in &cfg.routes {
                    println!(
                        "  [{}] {:<12} {:<28} prio={:<3} cost={:<6} ctx={}",
                        if r.enabled { "on " } else { "off" },
                        r.provider,
                        r.model,
                        r.priority,
                        r.cost_tier.as_str(),
                        r.max_context_tokens
                    );
                }
            }
            Ok(())
        }
        "add" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--provider",
                    "--model",
                    "--profile",
                    "--priority",
                    "--cost",
                    "--api-key-env",
                    "--base-url",
                    "--max-context",
                    "--cooldown-secs",
                ],
            )?;
            let provider = flag_value(rest, "--provider")
                .ok_or_else(|| "router add requires --provider <p>".to_string())?;
            let model = flag_value(rest, "--model")
                .ok_or_else(|| "router add requires --model <m>".to_string())?;
            let profiles: Vec<RouterProfile> = flag_values(rest, "--profile")
                .into_iter()
                .map(|s| RouterProfile::from_str(&s))
                .collect::<Result<Vec<_>, _>>()?;
            let priority = flag_value(rest, "--priority")
                .map(|s| {
                    s.parse::<u32>()
                        .map_err(|_| format!("invalid --priority '{s}'"))
                })
                .transpose()?;
            let cost_tier = flag_value(rest, "--cost")
                .map(|s| CostTier::from_str(&s))
                .transpose()?;
            let max_context_tokens = flag_value(rest, "--max-context")
                .map(|s| {
                    s.parse::<u32>()
                        .map_err(|_| format!("invalid --max-context '{s}'"))
                })
                .transpose()?;
            let cooldown_secs = flag_value(rest, "--cooldown-secs")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --cooldown-secs '{s}'"))
                })
                .transpose()?;
            let cfg = orch
                .router_add(AddRouteParams {
                    provider,
                    model,
                    profiles,
                    priority,
                    cost_tier,
                    api_key_env: flag_value(rest, "--api-key-env"),
                    base_url: flag_value(rest, "--base-url"),
                    max_context_tokens,
                    cooldown_secs,
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
            } else {
                println!(
                    "Saved route to router.json ({} total routes)",
                    cfg.routes.len()
                );
            }
            Ok(())
        }
        "remove" => {
            validate_flags(rest, &["--json"], &["--provider", "--model"])?;
            let provider = flag_value(rest, "--provider")
                .ok_or_else(|| "router remove requires --provider <p>".to_string())?;
            let model = flag_value(rest, "--model")
                .ok_or_else(|| "router remove requires --model <m>".to_string())?;
            let cfg = orch
                .router_remove(&provider, &model)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
            } else {
                println!(
                    "Removed route '{provider}/{model}' ({} remaining)",
                    cfg.routes.len()
                );
            }
            Ok(())
        }
        "test" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &[
                    "--prompt",
                    "--profile",
                    "--timeout-secs",
                    "--claude-config-dir",
                ],
            )?;
            let prompt = flag_value(rest, "--prompt")
                .ok_or_else(|| "router test requires --prompt '...'".to_string())?;
            let profile = flag_value(rest, "--profile")
                .map(|s| RouterProfile::from_str(&s))
                .transpose()?;
            let timeout_secs = flag_value(rest, "--timeout-secs")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --timeout-secs '{s}'"))
                })
                .transpose()?;
            let res = orch
                .router_test(
                    &prompt,
                    profile,
                    has_flag(rest, "--dry-run"),
                    timeout_secs,
                    flag_value(rest, "--claude-config-dir").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Router test (dry_run={}): task={} profile={} selected={}/{}",
                    res.dry_run,
                    res.decision.task_kind.as_str(),
                    res.decision.profile.as_str(),
                    res.decision.selected_provider.as_deref().unwrap_or("none"),
                    res.decision.selected_model.as_deref().unwrap_or("none")
                );
                if let Some(ref resp) = res.response {
                    println!("{}", resp.text);
                }
            }
            Ok(())
        }
        "status" => {
            validate_flags(rest, &["--json"], &["--claude-config-dir"])?;
            let status = orch
                .router_status(true, 20, flag_value(rest, "--claude-config-dir").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&status).unwrap());
            } else if !status.configured {
                println!("Router not configured. Run `jbs setup` or `jbs router init`.");
            } else {
                println!(
                    "Router status: strategy={} routes={}/{} available max_hops={}",
                    status.strategy.map(|s| s.as_str()).unwrap_or("unknown"),
                    status.available_routes,
                    status.total_routes,
                    status.max_fallback_hops
                );
                for r in &status.routes {
                    println!(
                        "  {:<12} {:<26} avail={:<5} cooldown={:<5} fails={} reqs={} fb={} ({})",
                        r.provider,
                        r.model,
                        r.available,
                        r.in_cooldown,
                        r.consecutive_failures,
                        r.total_requests,
                        r.total_fallbacks,
                        r.availability_reason
                    );
                }
            }
            Ok(())
        }
        "reset-health" => {
            validate_flags(rest, &["--json"], &["--provider"])?;
            let provider = flag_value(rest, "--provider");
            let cleared = orch
                .router_reset_health(provider.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "cleared": cleared }))
                        .unwrap()
                );
            } else {
                println!("Cleared {cleared} router health row(s)");
            }
            Ok(())
        }
        other => Err(format!("unknown router subcommand '{other}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `run` with a home of its own instead of the one of the person who runs the tests.
    fn run(args: &[String]) -> Result<(), String> {
        let id = jeo_bot_store::random_hex(6).unwrap();
        let home = std::env::temp_dir().join(format!("jeo-bot-cli-test-{id}"));
        let result = run_in(BotHome::new(home.clone()), args);
        let _ = std::fs::remove_dir_all(home);
        result
    }

    #[test]
    fn repl_history_is_per_bot_bounded_and_clearable() {
        let mut history = ReplHistory::default();
        history.record("other", "hello", "hi");
        for i in 0..30 {
            history.record("secretary", &format!("q{i}"), &format!("a{i}"));
        }
        let turns = history.turns("secretary");
        assert_eq!(turns.len(), REPL_HISTORY_MAX_MESSAGES);
        assert_eq!(
            (turns[0].role.as_str(), turns[0].content.as_str()),
            ("user", "q10")
        );
        assert_eq!(turns.last().unwrap().content, "a29");
        assert_eq!(history.turns("other").len(), 2);

        // `/followup` goes back to its task and leaves out what was said since.
        let mut opts = AskOptions::default();
        history.go_on("other", &mut opts);
        assert_eq!(opts.history.len(), 2);
        history.go_on("secretary", &mut opts);
        assert_eq!(opts.history[0].content, "hello");

        let huge = "x".repeat(REPL_HISTORY_MAX_TOKENS * 4 + 4);
        history.record("secretary", &huge, "ok");
        assert_eq!(history.turns("secretary").len(), 2);

        history.clear();
        assert!(history.turns("secretary").is_empty());
    }

    #[test]
    fn a_host_with_runs_is_removed_only_after_a_yes() {
        let id = jeo_bot_store::random_hex(6).unwrap();
        let root = std::env::temp_dir().join(format!("jeo-bot-rm-host-{id}"));
        let orch = BotOrchestrator::new(BotHome::new(root.join("home")));
        orch.init().unwrap();
        let mut cfg = orch.install_team_templates(&["jeo".to_string()]).unwrap();
        cfg.enabled = true;
        orch.save_team_config(cfg, None).unwrap();
        orch.start_team_run(jeo_bot_bots::StartRunParams {
            request: "sort the photos".into(),
            session_id: None,
            origin: jeo_bot_types::DelegationOrigin::Cli,
            dry_run: true,
            mock_replies: Default::default(),
            gate: None,
        })
        .unwrap();
        let answer = |typed: &str| {
            let mut out = Vec::new();
            let args = ["jeo".to_string()];
            handle_bot_rm_io(&orch, &args, true, &mut io::Cursor::new(typed), &mut out).unwrap();
            String::from_utf8(out).unwrap()
        };
        for typed in ["", "\n", "no\n"] {
            let said = answer(typed);
            assert!(said.contains("1 team run and its answer will be"), "{said}");
            assert!(said.ends_with("Nothing was removed.\n"), "{said}");
            assert!(orch.show_bot("jeo").is_ok());
        }
        let said = answer("Yes\n");
        assert!(said.contains("Removed bot 'jeo'"), "{said}");
        assert!(orch.show_bot("jeo").is_err());
        assert!(orch.list_team_runs(5).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bare_invocation_is_live_only_when_a_bot_exists() {
        let id = jeo_bot_store::random_hex(6).unwrap();
        let root = std::env::temp_dir().join(format!("jeo-bot-default-repl-{id}"));
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(root.join("home")));

        let (bot, opts) = default_repl_target(&orch);
        assert_eq!(bot, None);
        assert!(opts.dry_run);

        orch.create_bot(CreateBotParams {
            name: DEFAULT_BOT.to_string(),
            slug: Some(DEFAULT_BOT.to_string()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace,
            model: None,
            provider: Some("router".to_string()),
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
        let (bot, opts) = default_repl_target(&orch);
        assert_eq!(bot.as_deref(), Some(DEFAULT_BOT));
        assert!(!opts.dry_run);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn channel_subcommands_reject_unknown_flags() {
        let cases: &[&[&str]] = &[
            &[
                "channel", "add", "c1", "--kind", "slack", "--bot", "a", "--bogus",
            ],
            &["channel", "list", "--unknown"],
            &["channel", "show", "c1", "--unknown"],
            &["channel", "remove", "c1", "--unknown"],
            &["channel", "test", "c1", "--dryrun"],
            &["channel", "send", "c1", "--message", "hi", "--unknown"],
            &["channel", "listen", "c1", "--once", "--unknown"],
            &["channel", "unknown-sub"],
        ];
        for case in cases {
            let args: Vec<String> = case.iter().map(|s| (*s).to_string()).collect();
            let err = run(&args).unwrap_err();
            assert!(
                err.contains("unknown option") || err.contains("unknown channel subcommand"),
                "unexpected error for {case:?}: {err}"
            );
        }
    }

    #[test]
    fn setup_and_router_subcommands_reject_unknown_flags() {
        let cases: &[&[&str]] = &[
            &["setup", "--bogus"],
            &["router", "init", "--unknown"],
            &["router", "show", "--unknown"],
            &[
                "router",
                "add",
                "--provider",
                "openai",
                "--model",
                "gpt-4o-mini",
                "--bogus",
            ],
            &[
                "router",
                "remove",
                "--provider",
                "openai",
                "--model",
                "gpt-4o-mini",
                "--bogus",
            ],
            &["router", "test", "--prompt", "hi", "--dryrun"],
            &["router", "status", "--bogus"],
            &["router", "reset-health", "--bogus"],
            &["router", "unknown-sub"],
        ];
        for case in cases {
            let args: Vec<String> = case.iter().map(|s| (*s).to_string()).collect();
            let err = run(&args).unwrap_err();
            assert!(
                err.contains("unknown option") || err.contains("unknown router subcommand"),
                "unexpected error for {case:?}: {err}"
            );
        }
    }

    #[test]
    fn ask_rejects_model_with_router_provider() {
        let args: Vec<String> = ["--provider", "router", "--model", "opus"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let err = parse_ask_options(&args).unwrap_err();
        assert!(err.contains("--profile"), "{err}");
        assert!(err.contains("--model ''"), "{err}");
    }

    #[test]
    fn create_and_edit_validate_router_model_combination() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-n1-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        let ws_s = ws.to_string_lossy().to_string();

        let err_create = orch
            .create_bot(CreateBotParams {
                name: "bad".into(),
                slug: Some("bad".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: Some("opus".into()),
                provider: Some("router".into()),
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
            .unwrap_err();
        assert!(err_create.to_string().contains("--profile"), "{err_create}");

        orch.create_bot(CreateBotParams {
            name: "mig".into(),
            slug: Some("mig".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: Some("opus".into()),
            provider: Some("claude-cli".into()),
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

        let err_edit = orch
            .edit_bot(
                "mig",
                EditBotParams {
                    provider: Some("router".into()),
                    model: Some("opus".into()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err_edit.to_string().contains("--profile"), "{err_edit}");

        let cleared = orch
            .edit_bot(
                "mig",
                EditBotParams {
                    provider: Some("router".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(cleared.provider.as_deref(), Some("router"));
        assert_eq!(cleared.model, None);
        let _ = ws_s;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn setup_requires_yes_on_non_tty_and_force_on_overwrite() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-setup-l5-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        let ws_s = ws.to_string_lossy().to_string();

        // Non-TTY without --yes / --non-interactive fails closed
        let args_no_yes: Vec<String> = ["--skip-ollama-probe", "--providers", "openai"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let mut out = Vec::new();
        let err = handle_setup_io(
            &orch,
            &args_no_yes,
            false,
            &mut io::Cursor::new(""),
            &mut out,
        )
        .unwrap_err();
        assert!(err.contains("--yes"), "{err}");
        assert!(!home.router_config_path().exists());

        // First apply succeeds
        let args_yes: Vec<String> = [
            "--yes",
            "--skip-ollama-probe",
            "--providers",
            "openai",
            "--workspace",
            &ws_s,
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        out.clear();
        handle_setup_io(&orch, &args_yes, false, &mut io::Cursor::new(""), &mut out).unwrap();
        assert!(home.router_config_path().exists());

        // Overwrite without --force fails
        out.clear();
        let err_ow = handle_setup_io(&orch, &args_yes, false, &mut io::Cursor::new(""), &mut out)
            .unwrap_err();
        assert!(err_ow.contains("--force"), "{err_ow}");

        // Overwrite with --force succeeds
        let mut args_force = args_yes;
        args_force.push("--force".to_string());
        out.clear();
        handle_setup_io(
            &orch,
            &args_force,
            false,
            &mut io::Cursor::new(""),
            &mut out,
        )
        .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn setup_suggests_a_bot_and_reports_an_existing_provider() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-setup-l6-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        let ws_s = ws.to_string_lossy().to_string();

        // Interactive answers: strategy, thinking and providers as suggested, no bot, no channel
        let args: Vec<String> = [
            "--skip-ollama-probe",
            "--providers",
            "openai",
            "--workspace",
            &ws_s,
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let mut out = Vec::new();
        handle_setup_io(
            &orch,
            &args,
            true,
            &mut io::Cursor::new("\n\n\nnone\n\n"),
            &mut out,
        )
        .unwrap();
        assert!(orch.list_bots().unwrap().is_empty(), "no bot was wanted");
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("`none` skips this) [secretary]:"), "{text}");
        let mut out = Vec::new();

        // Pre-existing openai bot reported accurately as provider=openai (not provider=router)
        orch.create_bot(CreateBotParams {
            name: "secretary".into(),
            slug: Some("secretary".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("openai".into()),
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
        let args_existing: Vec<String> = [
            "--yes",
            "--force",
            "--skip-ollama-probe",
            "--providers",
            "openai",
            "--default-bot",
            "secretary",
            "--workspace",
            &ws_s,
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        out.clear();
        handle_setup_io(
            &orch,
            &args_existing,
            false,
            &mut io::Cursor::new(""),
            &mut out,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("provider=openai"), "{text}");
        assert!(
            !text.contains("Existing bot kept: secretary (provider=router)"),
            "{text}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn setup_saves_nothing_until_the_bot_has_a_project_folder() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-setup-folder-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let setup = |bot: &str, folder: &Path, answers: Option<&str>| {
            let mut args = [
                "--skip-ollama-probe",
                "--providers",
                "openai",
                "--workspace",
            ]
            .map(String::from)
            .to_vec();
            args.push(folder.display().to_string());
            if answers.is_none() {
                args.extend(["--yes", "--default-bot", bot].map(String::from));
            }
            let mut out = Vec::new();
            let mut typed = io::Cursor::new(answers.unwrap_or_default());
            handle_setup_io(&orch, &args, answers.is_some(), &mut typed, &mut out)
                .map(|()| String::from_utf8(out).unwrap())
        };
        // This folder holds the home of JeoBts, as `$HOME` does.
        let err = setup("secretary", &dir, None).unwrap_err();
        assert!(err.starts_with("a bot needs a project folder"), "{err}");
        assert!(err.ends_with("Nothing was saved."), "{err}");
        assert!(
            err.contains("this folder contains the data of JeoBts"),
            "{err}"
        );
        let too_long = "n".repeat(65);
        let err = setup(&too_long, &ws, None).unwrap_err();
        assert!(err.contains(BOT_NAME_HINT), "{err}");
        assert!(err.ends_with("Nothing was saved."), "{err}");
        assert!(!orch.home.router_config_path().exists());
        let text = setup("secretary", &ws, None).expect("the next try needs no --force");
        assert!(text.contains("  jbs ask secretary "), "{text}");

        // The wizard asks again until the folder can be used.
        let mut out = Vec::new();
        let file = dir.join("notes.txt");
        std::fs::write(&file, "").unwrap();
        let inside = orch.home.root.join("notes");
        std::fs::create_dir_all(&inside).unwrap();
        let answers = format!(
            "\n{}\n{}\n{}\n{}\n{}\n",
            dir.display(),
            inside.display(),
            dir.join("missing").display(),
            file.display(),
            ws.display()
        );
        let mut typed = io::Cursor::new(answers);
        let folder = ask_project_folder(&orch, &mut typed, &mut out, &dir).unwrap();
        assert_eq!(folder, ws.canonicalize().unwrap());
        let text = String::from_utf8(out).unwrap();
        let mut rest = text.as_str();
        for answer in [
            "a bot needs a project folder. Type the path",
            "cannot be one: this folder contains the data of JeoBts",
            "cannot be one: this folder is inside the data of JeoBts",
            "cannot be one: this folder does not exist",
            "cannot be one: this is a file, not a folder",
        ] {
            let at = rest
                .find(answer)
                .unwrap_or_else(|| panic!("{answer}: {text}"));
            rest = &rest[at..];
        }
        let err = ask_project_folder(&orch, &mut io::empty(), &mut Vec::new(), &dir);
        assert!(err.unwrap_err().ends_with("Nothing was saved."));

        // A name that no bot can have is asked again, before the folder.
        let mut out = Vec::new();
        let mut typed = io::Cursor::new(format!("{too_long}\n@my-bot\n"));
        let name = ask_bot_name(&orch, &mut typed, &mut out, "secretary").unwrap();
        assert_eq!(name.as_deref(), Some("my-bot"));
        let text = String::from_utf8(out).unwrap();
        let why = format!("'{too_long}' cannot be the name of a bot: {BOT_NAME_HINT}");
        assert!(text.contains(&why), "{text}");
        assert_eq!(text.matches("Bot to talk to").count(), 2, "{text}");
        let mut typed = io::Cursor::new("None\n");
        let name = ask_bot_name(&orch, &mut typed, &mut Vec::new(), "secretary");
        assert_eq!(name.unwrap(), None);
        let ended = ask_bot_name(&orch, &mut io::empty(), &mut Vec::new(), &too_long);
        assert!(ended.unwrap_err().ends_with("Nothing was saved."));

        // `~` is the home folder, as in a shell.
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            assert_eq!(from_home("~"), home);
            assert_eq!(from_home("~/a"), home.join("a"));
        }
        assert_eq!(from_home("~a"), PathBuf::from("~a"));

        // The host of the team is the bot to talk to.
        orch.install_team_templates(&["jeo".to_string()]).unwrap();
        std::fs::remove_file(orch.home.router_config_path()).unwrap();
        let text = setup("", &ws, Some("\n\n\n\n\n")).unwrap();
        assert!(text.contains("[jeo]:"), "{text}");
        assert!(text.contains("Existing bot kept: @jeo 'Jeo' "), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compute_mode_honors_model_override_without_provider_flag() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-m5-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "AnthropicBot".into(),
            slug: Some("ant".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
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

        let opts = AskOptions {
            provider: None,
            model: Some("claude-opus-4-6".into()),
            ..Default::default()
        };
        let (mode, _, _) = compute_mode_and_thinking(&orch, "ant", &opts);
        assert_eq!(
            mode,
            ExecutionMode::Pinned {
                provider: "anthropic".into(),
                model: Some("claude-opus-4-6".into()),
            }
        );

        let clean = tui::render::sanitize_terminal_text(
            "ok \x1b]52;c;cHduZWQ=\x07\x1b]52;c;cHduZWQ=\x1b\\\x1b[31m한글\x1b[0m",
        );
        assert!(!clean.contains('\x1b'));
        assert!(clean.contains("한글"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tui_session_rejects_unknown_explicit_bot_without_claiming_tasks() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-n1-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Secretary".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: Some("claude-sonnet-4-6".into()),
            provider: Some("anthropic".into()),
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
        let queued = orch
            .submit_task_headless("sec", "LIVEjob", SubmitTaskOptions::default())
            .unwrap();
        let err = run_tui_session(&orch, Some("secc"), AskOptions::default())
            .expect_err("unknown explicit bot must fail");
        assert!(err.contains("secc"));
        assert!(err.contains("not found"));
        let (after, _) = orch.show_task(queued.id, 10).unwrap();
        assert_eq!(after.state, TaskState::Queued);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn n6_args_json_is_recognized_as_value_flag() {
        assert!(is_value_flag("--args-json"));
        let args: Vec<String> = ["bot", "srv", "tool", "--args-json", r#"{"a":1}"#]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(positionals(&args), vec!["bot", "srv", "tool"]);
        assert_eq!(
            flag_value(&args, "--args-json").as_deref(),
            Some(r#"{"a":1}"#)
        );
    }

    #[test]
    fn ctrl_b_passes_by_a_paused_bot() {
        let name = format!("jeo-bot-ctrl-b-{}", jeo_bot_store::random_hex(6).unwrap());
        let dir = std::env::temp_dir().join(name);
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        orch.init().unwrap();
        let bots = ["jeo", "nubi", "tok"].map(String::from);
        orch.install_team_templates(&bots).unwrap();
        let pause = EditBotParams {
            paused: Some(true),
            ..EditBotParams::default()
        };
        orch.edit_bot("nubi", pause).unwrap();

        let level = ThinkingLevel::Auto;
        let mut app = tui::TuiApp::new("jeo", true, ExecutionMode::Auto, level, "default");
        app.available_bots = bots_to_talk_to(&orch);
        let ctrl_b = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('b'),
            crossterm::event::KeyModifiers::CONTROL,
        );
        for (active, next) in [("jeo", "tok"), ("tok", "jeo"), ("nubi", "jeo")] {
            app.active_bot = active.into();
            let next = tui::TuiAction::SwitchBot(Some(next.into()));
            assert_eq!(app.handle_key(ctrl_b), [next], "{active}");
        }

        // Changed in another window: @tok is gone, and @nubi is back.
        orch.remove_bot("tok").unwrap();
        let resume = EditBotParams {
            paused: Some(false),
            ..EditBotParams::default()
        };
        orch.edit_bot("nubi", resume).unwrap();
        app.active_bot = "jeo".into();
        let mut tried = Vec::new();
        for _ in 0..3 {
            let [tui::TuiAction::SwitchBot(Some(next))] = &app.handle_key(ctrl_b)[..] else {
                panic!("Ctrl+B goes to another bot");
            };
            let found = bot_to_switch_to(&orch, &mut app, next);
            tried.push((next.clone(), found.is_ok()));
            if let Ok(bot) = found {
                app.active_bot = bot.slug;
            }
        }
        let expect = [("tok", false), ("nubi", true), ("jeo", true)];
        assert_eq!(tried, expect.map(|(slug, ok)| (slug.to_string(), ok)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn pass5_m3_tui_account_switch_does_not_leak_globally_to_other_agents() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-m3-tui-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        let bin_dir = dir.join("bins");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&bin_dir).unwrap();
        let write_exec = |name: &str, body: &str| -> String {
            use std::os::unix::fs::PermissionsExt;
            let p = bin_dir.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            let mut perms = std::fs::metadata(&p).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&p, perms).unwrap();
            p.to_string_lossy().to_string()
        };
        let mock_claude = write_exec(
            "claude",
            r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then mkdir -p "$CLAUDE_CONFIG_DIR"; echo "${CLAUDE_CONFIG_DIR##*/}" > "$CLAUDE_CONFIG_DIR/acct.txt"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{"loggedIn":true,"authMethod":"oauth"}'; exit 0; fi
echo '{"result":"CLAUDE_OK"}'
exit 0"#,
        );
        let mock_codex = write_exec(
            "codex",
            r#"if [ "$1" = "--version" ]; then echo "0.1.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "status" ]; then echo "Logged in using ChatGPT"; exit 0; fi
if [ "$1" = "login" ]; then mkdir -p "$CODEX_HOME"; echo "${CODEX_HOME##*/}" > "$CODEX_HOME/acct.txt"; exit 0; fi
ID="SYSTEM"
[ -n "$CODEX_HOME" ] && [ -f "$CODEX_HOME/acct.txt" ] && ID=$(cat "$CODEX_HOME/acct.txt")
echo "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"CODEX_ID=${ID}\"}}"
exit 0"#,
        );
        let bins = jeo_bot_bots::AgentBinaryOverrides::default()
            .with_bin(jeo_bot_types::CliAgentKind::Claude, mock_claude)
            .with_bin(jeo_bot_types::CliAgentKind::Codex, mock_codex)
            .with_orca_bin(bin_dir.join("missing-orca").to_string_lossy().to_string());
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home).with_binary_overrides(bins);
        orch.init().unwrap();
        orch.account_add(jeo_bot_bots::AccountAddParams {
            agent: jeo_bot_types::CliAgentKind::Claude,
            label: Some("claude-work".into()),
            jeo_provider: None,
            device_auth: false,
            select: true,
            sync_router: false,
            stdout_to_stderr: false,
        })
        .unwrap();
        orch.account_add(jeo_bot_bots::AccountAddParams {
            agent: jeo_bot_types::CliAgentKind::Codex,
            label: Some("codex-work".into()),
            jeo_provider: None,
            device_auth: false,
            select: true,
            sync_router: false,
            stdout_to_stderr: false,
        })
        .unwrap();
        orch.create_bot(CreateBotParams {
            name: "CodexBot".into(),
            slug: Some("codexbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("codex-cli".into()),
            agent: Some(jeo_bot_types::CliAgentKind::Codex),
            role: Some(jeo_bot_types::AgentRole::Chat),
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

        let mut app = tui::TuiApp::new(
            "codexbot",
            false,
            jeo_bot_types::ExecutionMode::agent(jeo_bot_types::CliAgentKind::Codex, None),
            ThinkingLevel::Auto,
            "global",
        );
        app.managed_account = Some("stale-global".into());
        let mut default_opts = AskOptions {
            managed_account: Some("stale-global".into()),
            ..Default::default()
        };
        apply_tui_account_switch(
            &orch,
            &mut app,
            &mut default_opts,
            jeo_bot_types::CliAgentKind::Claude,
            "claude-work",
        );
        assert!(app.managed_account.is_none());
        assert!(default_opts.managed_account.is_none());
        let resp = orch
            .ask("codexbot", "hi", &default_opts)
            .expect("codex bot must use its own active managed account");
        assert!(
            resp.text.contains("CODEX_ID=codex-work"),
            "unexpected codex output: {}",
            resp.text
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tui_help_flags_succeed_and_describe_usage_and_keybindings() {
        assert!(run(&["tui".into(), "--help".into()]).is_ok());
        assert!(run(&["tui".into(), "-h".into()]).is_ok());
        let err = run(&["tui".into(), "--bogus".into()]).unwrap_err();
        assert!(err.contains("unknown option"), "{err}");

        let text = format_tui_help();
        for needle in [
            "USAGE:", "jbs tui", "--plain", "--no-tui", "--bot", "Alt+1..6", "Ctrl+M", "Ctrl+T",
            "Ctrl+B", "Ctrl+C", "/help", "/quit",
        ] {
            assert!(
                text.contains(needle),
                "missing '{needle}' in tui help:\n{text}"
            );
        }
        assert!(!text.contains('@'), "tui help must not contain '@' emails");
    }

    #[test]
    fn tui_help_documents_every_allowed_tui_flag() {
        let text = format_tui_help();
        for flag in TUI_BOOL_FLAGS.iter().chain(TUI_VALUE_FLAGS.iter()) {
            assert!(
                text.contains(flag),
                "tui help is missing allowed flag '{flag}':\n{text}"
            );
        }
    }

    #[test]
    fn neutral_setup_and_router_init_without_hardcoded_claude_cli() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-neutral-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let mut missing_bins = jeo_bot_bots::AgentBinaryOverrides::default();
        for kind in jeo_bot_types::CliAgentKind::ALL {
            missing_bins.bins.insert(
                kind,
                dir.join(format!("missing-{}", kind.as_str()))
                    .to_string_lossy()
                    .to_string(),
            );
        }
        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(missing_bins);

        // 1. Zero providers configured + dry-run -> neutral guidance (no claude-cli hardcoded route)
        let args_dry: Vec<String> = [
            "--yes",
            "--dry-run",
            "--skip-ollama-probe",
            "--claude-config-dir",
            "/tmp/nonexistent-claude-cfg-jeo-test",
            "--json",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let mut out = Vec::new();
        // Zero-provider check runs unconditionally when no host API env keys are set.
        let env_api_set = [
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "OPENROUTER_API_KEY",
            "OLLAMA_HOST",
        ]
        .iter()
        .any(|k| std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty()));
        if !env_api_set {
            handle_setup_io(&orch, &args_dry, false, &mut io::Cursor::new(""), &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(parsed["providers_ready"], false);
            assert!(parsed["router_config"].is_null());
            let g = parsed["guidance"].as_str().unwrap();
            assert!(g.contains("auth login"), "{g}");
            assert!(g.contains("provider set"), "{g}");

            let err = handle_setup_io(
                &orch,
                &[
                    "--yes".into(),
                    "--skip-ollama-probe".into(),
                    "--claude-config-dir".into(),
                    "/tmp/nonexistent-claude-cfg-jeo-test".into(),
                ],
                false,
                &mut io::Cursor::new(""),
                &mut Vec::new(),
            )
            .unwrap_err();
            assert!(err.contains("auth login"), "{err}");
            assert!(err.contains("provider set"), "{err}");
        }

        // 2. When OpenAI is configured via 0600 credentials.json, setup picks openai (NOT claude-cli!)
        let secret = "sk-proj-NEUTRALSETUPSECRET112233";
        home.upsert_provider_credential(jeo_bot_types::ProviderCredentialEntry {
            provider: "openai".into(),
            auth_source: jeo_bot_types::ApiAuthSource::StoredKey,
            api_key: Some(secret.into()),
            api_key_env: None,
            base_url: None,
            default_model: "gpt-neutral-test".into(),
            enabled: true,
            updated_at: String::new(),
        })
        .unwrap();
        let mut out2 = Vec::new();
        handle_setup_io(
            &orch,
            &[
                "--yes".into(),
                "--skip-ollama-probe".into(),
                "--claude-config-dir".into(),
                "/tmp/nonexistent-claude-cfg-jeo-test".into(),
                "--json".into(),
            ],
            false,
            &mut io::Cursor::new(""),
            &mut out2,
        )
        .unwrap();
        let text2 = String::from_utf8(out2).unwrap();
        assert!(!text2.contains(secret));
        let p2: serde_json::Value = serde_json::from_str(&text2).unwrap();
        let routes = p2["router_config"]["routes"].as_array().unwrap();
        assert!(routes
            .iter()
            .any(|r| r["provider"] == "openai" && r["model"] == "gpt-neutral-test"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_repl_api_command_does_not_deadlock_stdin() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-repl-api-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        let mut input = io::Cursor::new("/api llama-cpp --local --model local-qwen\n/quit\n");
        let mut output = Vec::new();
        run_repl_io(
            &orch,
            None,
            AskOptions::default(),
            false,
            &mut input,
            &mut output,
        )
        .unwrap();
        let creds = home.load_provider_credentials().unwrap();
        let entry = creds
            .providers
            .get("llama-cpp")
            .expect("llama-cpp saved by REPL");
        assert_eq!(entry.auth_source, jeo_bot_types::ApiAuthSource::Local);
        assert_eq!(entry.default_model, "local-qwen");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
