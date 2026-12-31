#![forbid(unsafe_code)]

mod auth;
mod evolve;
mod provider;
mod tui;
mod wave1;
mod wave3;
mod wave4;
mod wave45;
mod wave5a;
mod wave5b;

use jeo_bot_bots::{
    estimate_tokens, probe_claude_cli, AddChannelParams, AddRouteParams, AskOptions,
    BotOrchestrator, ChannelListenOptions, ChatMessage, CreateBotParams, EditBotParams,
    ProviderKind, SubmitTaskOptions, TaskExecutor,
};
use jeo_bot_orch::{
    list_backends, orch_status, probe_tmux, serve_forever, serve_ui_forever, ServeConfig,
    UiServeConfig, DEFAULT_HOST, DEFAULT_PORT, DEFAULT_UI_PORT,
};
use jeo_bot_policy::{
    run_policy_verification, validate_cli_agent_name, validate_env_var_name,
    CHANNEL_POLL_MIN_INTERVAL_SECS, DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS,
    RATTLE_UPSTREAM_COMMIT,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    parse_execution_mode, AccessMode, AgentRole, ChannelEnvStatus, ChannelKind, CostTier,
    DeliveryMode, ExecutionMode, OrchBackendKind, RouterProfile, RoutingStrategy, ScheduleKind,
    TaskActivityEvent, TaskState, ThinkingLevel,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::str::FromStr;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn parse_public_origins_cli(args: &[String]) -> Vec<String> {
    let mut raw_parts = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--public-origin" {
            if let Some(v) = args.get(i + 1) {
                raw_parts.push(v.as_str());
                i += 2;
                continue;
            }
        } else if let Some(v) = args[i].strip_prefix("--public-origin=") {
            raw_parts.push(v);
        }
        i += 1;
    }
    let env_val = std::env::var("JEO_BOT_PUBLIC_ORIGIN").unwrap_or_default();
    if !env_val.trim().is_empty() {
        raw_parts.push(env_val.as_str());
    }
    let mut out = Vec::new();
    for chunk in raw_parts {
        for part in chunk.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let s = part.to_string();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

fn handle_healthcheck(args: &[String]) -> Result<(), String> {
    use std::io::Read;
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::Duration;
    validate_flags(args, &["--json"], &["--url"])?;
    let url = flag_value(args, "--url")
        .unwrap_or_else(|| format!("http://127.0.0.1:{DEFAULT_UI_PORT}/healthz"));
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "healthcheck --url must start with http://".to_string())?;
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, format!("/{p}")),
        None => (rest, "/healthz".to_string()),
    };
    if authority.is_empty() || authority.contains('@') || path.chars().any(char::is_control) {
        return Err(format!("invalid healthcheck URL '{url}'"));
    }
    let addr = authority
        .to_socket_addrs()
        .map_err(|e| format!("failed to resolve '{authority}': {e}"))?
        .next()
        .ok_or_else(|| format!("no socket address for '{authority}'"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("healthcheck connect failed ({url}): {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let req = format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("healthcheck write failed: {e}"))?;
    let mut buf = Vec::new();
    stream
        .take(64 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| format!("healthcheck read failed: {e}"))?;
    let raw = String::from_utf8_lossy(&buf);
    let (hdr, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| "healthcheck received malformed HTTP response".to_string())?;
    let status_line = hdr.lines().next().unwrap_or("");
    let status_ok = status_line.contains(" 200 ");
    let json_ok = serde_json::from_str::<serde_json::Value>(body.trim())
        .ok()
        .is_some_and(|v| {
            v.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
                || v.get("status").and_then(serde_json::Value::as_str) == Some("ok")
        });
    if has_flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": status_ok && json_ok,
                "url": url,
                "status_line": status_line,
            }))
            .unwrap()
        );
    } else if status_ok && json_ok {
        println!("ok ({url})");
    }
    if !(status_ok && json_ok) {
        return Err(format!("healthcheck failed ({url}): {status_line}"));
    }
    Ok(())
}
const DEFAULT_REPL_BOT: &str = "secretary";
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
    if let Err(err) = run(&args) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let home = BotHome::new(BotHome::resolve_default());
    let orch = BotOrchestrator::new(home.clone());

    let Some(cmd) = args.first().map(String::as_str) else {
        let (bot, opts) = default_repl_target(&orch);
        return launch_interactive(&orch, bot, opts, false, false);
    };
    if cmd == "--plain" || cmd == "--no-tui" {
        validate_flags(args, &["--plain", "--no-tui"], &[])?;
        let (bot, opts) = default_repl_target(&orch);
        return launch_interactive(
            &orch,
            bot,
            opts,
            has_flag(args, "--plain"),
            has_flag(args, "--no-tui"),
        );
    }
    let rest = &args[1..];

    match cmd {
        "-v" | "--version" | "version" => {
            println!("jeo-bot v{VERSION}");
            Ok(())
        }
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        "tui" => {
            validate_flags(rest, TUI_BOOL_FLAGS, TUI_VALUE_FLAGS)?;
            if has_flag(rest, "-h") || has_flag(rest, "--help") {
                print_tui_help();
                return Ok(());
            }
            let (default_bot, default_opts) = default_repl_target(&orch);
            let explicit_bot = flag_value(rest, "--bot");
            if let Some(ref slug) = explicit_bot {
                if orch.show_bot(slug).is_err() {
                    return Err(format!(
                        "bot '@{slug}' not found; run `jeo-bot list` to see available bots or `jeo-bot setup --default-bot {slug}` to create it"
                    ));
                }
            }
            let bot = explicit_bot.as_deref().or(default_bot);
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
            let bot = flag_value(rest, "--bot");
            let live = has_flag(rest, "--live");
            let mut opts = parse_ask_options(rest)?;
            opts.dry_run = !live;
            run_repl(&orch, bot.as_deref(), opts)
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
                println!("jeo-bot v{VERSION} doctor");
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
                println!("Initialized jeo-bot home at {}", home.root.display());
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
                "tools" => wave3::handle_bot_tools(&home, sub_rest),
                "set-provider" => wave3::handle_bot_set_provider(&orch, sub_rest),
                "reply" => wave4::handle_bot_reply(&orch, sub_rest),
                "leave-thread" => wave4::handle_bot_leave_thread(&orch, sub_rest),
                "look-around" => wave4::handle_bot_look_around(&orch, sub_rest),
                "suggestions" => wave4::handle_bot_suggestions(&orch, sub_rest),
                "memory" => wave4::handle_bot_memory(&orch, sub_rest),
                "new-chat" => wave4::handle_bot_new_chat(&orch, sub_rest),
                "chats" => wave4::handle_bot_chats(&orch, sub_rest),
                "connectors" => wave5b::handle_bot_connectors(&orch, sub_rest),
                "skills" | "skill" => wave5b::handle_bot_skills(&orch, sub_rest),
                "visual" => wave4::handle_bot_visual(&orch, sub_rest),
                other => Err(format!(
                    "unknown bot subcommand '{other}' (expected: create, list, show, edit, rm, tools, set-provider, reply, leave-thread, look-around, suggestions, memory, new-chat, chats, connectors, skills, visual)"
                )),
            }
        }
        "auth" | "agents" => auth::handle_auth(&orch, rest),
        "provider" | "providers" => provider::handle_provider(&orch, rest),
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
            let pos = positionals(rest);
            if pos.len() < 2 {
                return Err("usage: jeo-bot ask <bot> <prompt> [--thinking auto|off|low|medium|high|max] [--dry-run] [--json]".to_string());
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
        "automation" | "automations" => wave1::handle_automation(&orch, rest),
        "item" => wave1::handle_item(&orch, rest),
        "worktree" => wave1::handle_worktree(&home, rest),
        "memory" => handle_memory(&orch, rest),
        "mcp" => handle_mcp(&orch, rest),
        "plugin" | "plugins" => wave3::handle_plugin(&home, rest),
        "skills" | "skill" => wave3::handle_skills(&home, rest),
        "session" | "sessions" => wave3::handle_session(&orch, rest),
        "connector" | "connectors" => wave4::handle_connector(&orch, rest),
        "webhooks" | "webhook" => wave4::handle_webhooks(&orch, rest),
        "slack" => wave4::handle_slack(&orch, rest),
        "linear" => wave4::handle_linear(&orch, rest),
        "google" => wave4::handle_google(&orch, rest),
        "composio" => wave5b::handle_composio(&orch, rest),
        "milestone" | "milestones" => wave5b::handle_milestone(&orch, rest),
        "repo" | "repos" => wave5b::handle_repo(&orch, rest),
        "telegram" => wave4::handle_telegram(&orch, rest),
        "safety" => wave45::handle_safety(&orch, rest),
        "approvals" | "approval" => wave45::handle_approvals(&orch, rest),
        "security" => wave45::handle_security(&orch, rest),
        "vault" => wave45::handle_vault(&orch, rest),
        "activity" => wave45::handle_activity(&orch, rest),
        "space" | "spaces" => wave45::handle_space(&orch, rest),
        "goal" | "goals" => wave45::handle_goal(&orch, rest),
        "browser" => wave45::handle_browser(&orch, rest),
        "host" => wave5a::handle_host(&home, rest),
        "cell" => wave5a::handle_cell(&home, rest),
        "db" => wave5a::handle_db(&home, rest),
        "backup" => wave5a::handle_backup(&orch, rest),
        "telemetry" => wave5a::handle_telemetry(&orch, rest),
        "self-update" => wave5a::handle_self_update(&orch, rest),
        "artifacts" | "artifact" => wave5a::handle_artifacts(&orch, rest),
        "files" | "file" => wave5a::handle_files(&orch, rest),
        "healthcheck" => handle_healthcheck(rest),
        "evolve" => evolve::handle_evolve(&orch, rest),
        "orch" => handle_orch(&home, rest),
        "ui" => {
            validate_flags(
                rest,
                &[
                    "--dry-run",
                    "--no-executor",
                    "--allow-non-loopback",
                    "--trust-proxy-loopback",
                ],
                &[
                    "--bot",
                    "--host",
                    "--port",
                    "--token-env",
                    "--rate-limit",
                    "--public-origin",
                ],
            )?;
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
            let bot = flag_value(rest, "--bot");
            if let Some(ref slug) = bot {
                if orch.show_bot(slug).is_err() {
                    return Err(format!(
                        "bot '@{slug}' not found; run `jeo-bot list` to see available bots or `jeo-bot setup --default-bot {slug}` to create it"
                    ));
                }
            }
            let (token_env_name, token) = match flag_value(rest, "--token-env") {
                Some(var_name) => {
                    validate_env_var_name("--token-env", &var_name).map_err(|e| e.to_string())?;
                    let val = std::env::var(&var_name).map_err(|_| {
                        format!("environment variable '{var_name}' is not set or not valid UTF-8")
                    })?;
                    let trimmed = val.trim();
                    if trimmed.is_empty() {
                        return Err(format!("environment variable '{var_name}' is empty"));
                    }
                    (Some(var_name), Some(trimmed.to_string()))
                }
                None => match std::env::var("JEO_BOT_UI_TOKEN") {
                    Ok(val) => {
                        let trimmed = val.trim();
                        if trimmed.is_empty() {
                            return Err("JEO_BOT_UI_TOKEN is set but empty".into());
                        }
                        if trimmed.len() < 16 {
                            return Err(
                                "JEO_BOT_UI_TOKEN must be at least 16 chars (32+ for non-loopback)"
                                    .into(),
                            );
                        }
                        (
                            Some("JEO_BOT_UI_TOKEN".to_string()),
                            Some(trimmed.to_string()),
                        )
                    }
                    Err(std::env::VarError::NotPresent) => (None, None),
                    Err(std::env::VarError::NotUnicode(_)) => {
                        return Err("JEO_BOT_UI_TOKEN is not valid UTF-8".into());
                    }
                },
            };
            let public_origins = parse_public_origins_cli(rest);
            let cfg = UiServeConfig {
                host,
                port,
                bot,
                token,
                token_env_name,
                dry_run: has_flag(rest, "--dry-run"),
                no_executor: has_flag(rest, "--no-executor"),
                allow_non_loopback: has_flag(rest, "--allow-non-loopback"),
                trust_proxy_loopback: has_flag(rest, "--trust-proxy-loopback"),
                public_origins,
                rate_limit_per_min,
                scheduler_tick_secs: jeo_bot_orch::DEFAULT_SCHEDULER_TICK_SECS,
            };
            serve_ui_forever(home, cfg).map_err(|e| e.to_string())
        }
        "serve" => {
            validate_flags(
                rest,
                &[
                    "--allow-non-loopback",
                    "--trust-proxy-loopback",
                    "--ui",
                    "--dry-run",
                ],
                &[
                    "--host",
                    "--port",
                    "--token",
                    "--rate-limit",
                    "--tick-secs",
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
            let scheduler_tick_secs = flag_value(rest, "--tick-secs")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --tick-secs '{s}'"))
                })
                .transpose()?
                .unwrap_or(jeo_bot_orch::DEFAULT_SCHEDULER_TICK_SECS);
            let token = match flag_value(rest, "--token") {
                Some(t) => Some(t),
                None => match std::env::var("JEO_BOT_UI_TOKEN") {
                    Ok(val) => {
                        let trimmed = val.trim();
                        if trimmed.is_empty() {
                            return Err("JEO_BOT_UI_TOKEN is set but empty".into());
                        }
                        if trimmed.len() < 16 {
                            return Err(
                                "JEO_BOT_UI_TOKEN must be at least 16 chars (32+ for non-loopback)"
                                    .into(),
                            );
                        }
                        Some(trimmed.to_string())
                    }
                    Err(std::env::VarError::NotPresent) => None,
                    Err(std::env::VarError::NotUnicode(_)) => {
                        return Err("JEO_BOT_UI_TOKEN is not valid UTF-8".into());
                    }
                },
            };
            let public_origins = parse_public_origins_cli(rest);
            let cfg = ServeConfig {
                host,
                port,
                token,
                rate_limit_per_min,
                allow_non_loopback: has_flag(rest, "--allow-non-loopback"),
                trust_proxy_loopback: has_flag(rest, "--trust-proxy-loopback"),
                public_origins,
                enable_ui: has_flag(rest, "--ui"),
                dry_run: has_flag(rest, "--dry-run"),
                scheduler_tick_secs,
            };
            serve_forever(home, cfg).map_err(|e| e.to_string())
        }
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
            "unknown command '{other}'. Run `jeo-bot --help` for usage."
        )),
    }
}

fn handle_channel(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "bind-file" | "stale" => wave5b::handle_memory_file_hash(orch, sub, rest),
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
                "usage: jeo-bot channel add <name> --kind discord|slack --bot <slug> [options]"
                    .to_string()
            })?;
            let kind_s = flag_value(rest, "--kind")
                .ok_or_else(|| "channel add requires --kind discord|slack".to_string())?;
            let kind = ChannelKind::from_str(&kind_s)?;
            let bot_slug = flag_value(rest, "--bot")
                .ok_or_else(|| "channel add requires --bot <slug>".to_string())?;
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
                .ok_or_else(|| "usage: jeo-bot channel show <name> [--json]".to_string())?;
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
                .ok_or_else(|| "usage: jeo-bot channel remove <name> [--json]".to_string())?;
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
                "usage: jeo-bot channel test <name> [--message '...'] [--dry-run] [--json]"
                    .to_string()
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
                "usage: jeo-bot channel send <name> --message '...' [--thread-ts TS] [--dry-run] [--json]"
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
                "usage: jeo-bot channel listen <name> [--once] [--interval-secs N] [--max-polls N] [--dry-run] [--provider ...] [--model ...] [--json]"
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
            }
            Ok(())
        }
        other => Err(format!("unknown channel subcommand '{other}'")),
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
                .ok_or_else(|| "usage: jeo-bot room create <name> --members a,b [--max-hops 4] [--max-turns 12] [--json]".to_string())?;
            let members: Vec<String> = flag_value(rest, "--members")
                .map(|s| {
                    s.split(',')
                        .map(|m| m.trim().to_string())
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
                return Err("usage: jeo-bot room post <room_id> <message> [--sender human] [--dry-run] [--mock-reply bot=text] [--json]".to_string());
            }
            let sender = flag_value(rest, "--sender").unwrap_or_else(|| "human".to_string());
            let opts = parse_ask_options(rest)?;
            let out = orch
                .room_post(&pos[0], &sender, &pos[1..].join(" "), &opts)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            } else {
                println!(
                    "[#{} {}]: {}",
                    out.human_message.sequence, out.human_message.sender, out.human_message.text
                );
                for m in out.bot_messages {
                    println!("[#{} {} hop={}]: {}", m.sequence, m.sender, m.hop, m.text);
                }
                for h in out.handoffs {
                    if h.status != jeo_bot_types::HandoffStatus::Done {
                        println!(
                            "  handoff -> {} status={} {}",
                            h.to_bot,
                            h.status,
                            h.error.unwrap_or_default()
                        );
                    }
                }
            }
            Ok(())
        }
        "history" => {
            validate_flags(rest, &["--json"], &["--limit"])?;
            let room_id = first_positional(rest).ok_or_else(|| {
                "usage: jeo-bot room history <room_id> [--limit 50] [--json]".to_string()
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
                    println!("  [#{} {} hop={}]: {}", m.sequence, m.sender, m.hop, m.text);
                }
            }
            Ok(())
        }
        "stop" => {
            validate_flags(rest, &["--json"], &[])?;
            let room_id = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot room stop <room_id> [--json]".to_string())?;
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

fn handle_schedule(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "bind-file" | "stale" => wave5b::handle_memory_file_hash(orch, sub, rest),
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
            let slug = flag_value(rest, "--bot")
                .ok_or_else(|| "usage: jeo-bot schedule add --bot <slug> --name <n> --prompt <p> [--cron <expr> | --every-ms <ms> | --once-at <iso>]".to_string())?;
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
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let rules = orch
                .schedule_list(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "rules": rules })).unwrap()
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
            }
            Ok(())
        }
        "remove" | "rm" => {
            validate_flags(rest, &["--json"], &[])?;
            let id = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot schedule remove <id>".to_string())?;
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
        "bind-file" | "stale" => wave5b::handle_memory_file_hash(orch, sub, rest),
        "add" => {
            validate_flags(rest, &["--force", "--json"], &["--source", "--tags"])?;
            let pos = positionals(rest);
            if pos.len() < 2 {
                return Err("usage: jeo-bot memory add <bot> <fact...> [--source user] [--tags a,b] [--force] [--json]".to_string());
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
            let bot = flag_value(rest, "--bot");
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
                "usage: jeo-bot memory search <query> [--bot <slug>] [--json]".to_string()
            })?;
            let bot = flag_value(rest, "--bot");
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
            if flag_value(rest, "--fact").is_some() {
                let mut forwarded = vec!["forget".to_string()];
                forwarded.extend(rest.iter().cloned());
                return wave4::handle_bot_memory(orch, &forwarded);
            }
            validate_flags(rest, &["--json"], &[])?;
            let id = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot memory forget <id>".to_string())?;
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
            let slug = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot memory stats <bot> [--json]".to_string())?;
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
            let slug = first_positional(rest).ok_or_else(|| {
                "usage: jeo-bot memory compact <bot> [--keep <n>] [--json]".to_string()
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
        "tidy-up" | "tidy" | "history" | "undo" | "journal" => {
            let mut forwarded = vec![sub.to_string()];
            forwarded.extend(rest.iter().cloned());
            wave4::handle_bot_memory(orch, &forwarded)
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
            let slug = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot mcp list <bot> [--json]".to_string())?;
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
            let slug = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot mcp check <bot> [--json]".to_string())?;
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
            let pos = positionals(rest);
            if pos.len() != 3 {
                return Err(
                    "usage: jeo-bot mcp call <bot> <server> <tool> [--args-json <json>] [--confirm-owner] [--json]"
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
        "serve" => wave3::handle_mcp_serve(&orch.home, rest),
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
                println!("=== jeo-bot Orchestrator ===");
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
        "run" | "worker-start" | "worker-list" | "worker-status" | "worker-stop" | "send"
        | "reply" | "mail" => wave1::handle_orch_wave1(home, sub, rest),
        other => Err(format!("unknown orch subcommand '{other}'")),
    }
}

/// Bot and options for a bare `jeo-bot`: live chat with the default secretary when it is
/// registered, otherwise a dry-run REPL with no bot selected.
fn default_repl_target(orch: &BotOrchestrator) -> (Option<&'static str>, AskOptions) {
    let bot = orch
        .show_bot(DEFAULT_REPL_BOT)
        .is_ok()
        .then_some(DEFAULT_REPL_BOT);
    let opts = AskOptions {
        dry_run: bot.is_none(),
        ..Default::default()
    };
    (bot, opts)
}

/// In-memory REPL conversation, kept separately for each bot and dropped on exit.
#[derive(Default)]
struct ReplHistory(BTreeMap<String, Vec<ChatMessage>>);

impl ReplHistory {
    fn turns(&self, slug: &str) -> Vec<ChatMessage> {
        self.0.get(slug).cloned().unwrap_or_default()
    }

    /// Adds one exchange, then drops the oldest exchanges beyond the limits. The newest
    /// exchange is always kept.
    fn record(&mut self, slug: &str, prompt: &str, reply: &str) {
        let turns = self.0.entry(slug.to_string()).or_default();
        for (role, content) in [("user", prompt), ("assistant", reply)] {
            turns.push(ChatMessage {
                role: role.to_string(),
                content: content.to_string(),
                parts: Vec::new(),
                tool_calls: Vec::new(),
                tool_call_id: None,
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
        self.0.clear();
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
            Some(slug) => println!("Chatting live with @{slug}"),
            None => println!(
                "No '{DEFAULT_REPL_BOT}' bot yet (dry-run). Run `jeo-bot setup --default-bot {DEFAULT_REPL_BOT}` to create one."
            ),
        }
        run_repl(orch, bot, opts)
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
                "bot '@{slug}' not found; run `jeo-bot list` to see available bots or `jeo-bot setup --default-bot {slug}` to create it"
            ));
        }
    }
    let active_bot = default_bot
        .map(str::to_string)
        .or_else(|| {
            orch.list_bots()
                .ok()
                .and_then(|list| list.into_iter().next().map(|b| b.slug))
        })
        .unwrap_or_else(|| DEFAULT_REPL_BOT.to_string());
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
    app.available_bots = orch
        .list_bots()
        .unwrap_or_default()
        .into_iter()
        .map(|b| b.slug)
        .collect();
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
        app.notice = Some(format!(
            "No '@{active_bot}' bot yet (dry-run). Run `jeo-bot setup --default-bot {DEFAULT_REPL_BOT}`."
        ));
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

    let mut history_parent: Option<u64> = None;
    let res = tui::run_tui_loop(&mut app, ev_rx, |action, app| match action {
        tui::TuiAction::SubmitPrompt { prompt } => {
            if orch.show_bot(&app.active_bot).is_err() {
                app.notice = Some(format!(
                    "Bot '@{}' does not exist; run `jeo-bot setup --default-bot {}` first",
                    app.active_bot, app.active_bot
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
            let task = exec
                .submit_task(
                    &app.active_bot,
                    &prompt,
                    SubmitTaskOptions {
                        ask,
                        mode: Some(app.mode.clone()),
                        title: None,
                        parent_task_id: history_parent,
                        require_confirm: false,
                        http_origin: false,
                    },
                )
                .map_err(|e| e.to_string())?;
            history_parent = Some(task.id);
            app.notice = Some(format!("Queued #{} {}", task.id, task.title));
            Ok(())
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
                        require_confirm: false,
                        http_origin: false,
                    },
                )
                .map_err(|e| e.to_string())?;
            history_parent = Some(task.id);
            app.notice = Some(format!("Follow-up #{} -> parent #{task_id}", task.id));
            Ok(())
        }
        tui::TuiAction::ConfirmTask {
            task_id,
            choice_index,
        } => {
            let updated = exec
                .confirm_task(task_id, choice_index)
                .map_err(|e| e.to_string())?;
            app.notice = Some(format!("Task #{task_id} -> {}", updated.state.short_pill()));
            Ok(())
        }
        tui::TuiAction::CancelTask { task_id } => {
            let updated = exec
                .cancel_task(task_id, Some("cancelled from TUI"))
                .map_err(|e| e.to_string())?;
            app.notice = Some(format!(
                "Cancelled #{task_id} ({})",
                updated.state.short_pill()
            ));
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
        tui::TuiAction::SwitchBot(Some(slug)) => match orch.show_bot(&slug) {
            Ok(bot) if bot.paused => {
                app.notice = Some(format!("Bot '@{}' is paused; resume it first", bot.slug));
                Ok(())
            }
            Ok(bot) => {
                app.active_bot = bot.slug;
                app.dry_run = default_opts.dry_run;
                history_parent = None;
                let (m, th, src) = compute_mode_and_thinking(orch, &app.active_bot, &default_opts);
                app.mode = m;
                app.thinking = th;
                app.thinking_source = src;
                refresh_tui_memory(orch, app);
                app.notice = Some(format!("Switched to @{}", app.active_bot));
                Ok(())
            }
            Err(_) => {
                app.notice = Some(format!("Unknown bot '@{slug}'"));
                Ok(())
            }
        },
        tui::TuiAction::SwitchBot(None) => {
            app.available_bots = orch
                .list_bots()
                .unwrap_or_default()
                .into_iter()
                .map(|b| b.slug)
                .collect();
            app.notice = Some(format!("Bots: {}", app.available_bots.join(", ")));
            Ok(())
        }
        tui::TuiAction::NewConversation => {
            history_parent = None;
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
            let wm = orch.evolve_poll_watermark();
            if wm != last_evolve_wm {
                last_evolve_wm = wm;
                if let Ok(ov) = orch.evolve_overview(Some(&app.active_bot)) {
                    app.evolve_overview = Some(ov);
                }
            }
            Ok(())
        }
        tui::TuiAction::RefreshWave1 => {
            if let Ok((items, _)) = orch.item_list(None, None, 100) {
                let mut details = std::collections::BTreeMap::new();
                for it in &items {
                    if it.status == jeo_bot_types::ItemState::NeedsYou {
                        if let Ok(d) = orch.item_show(it.id) {
                            details.insert(it.id, d);
                        }
                    }
                }
                let first_detail = items
                    .iter()
                    .find(|it| it.status == jeo_bot_types::ItemState::NeedsYou)
                    .and_then(|it| details.get(&it.id).cloned());
                app.items = items;
                app.item_details_by_id = details;
                app.selected_item_detail = first_detail;
                app.clamp_item_cursors();
            }
            app.worktrees = jeo_bot_orch::worktree_list(&orch.home, None).unwrap_or_default();
            app.workers = orch.orch_worker_list(None).unwrap_or_default();
            app.agent_mail = orch
                .orch_mail_list(None, None, false, 50)
                .unwrap_or_default();
            app.automations = orch.automation_list(None, None).unwrap_or_default();
            Ok(())
        }
        tui::TuiAction::RefreshWave3 => {
            app.sessions = orch.session_list(None, None, 100).unwrap_or_default();
            app.plugins = jeo_bot_plugins::PluginHost::new(orch.home.clone())
                .list()
                .unwrap_or_default();
            app.bot_tools = jeo_bot_mcp::bot_tools_list(&orch.home, None).unwrap_or_default();
            app.standalone_skills =
                jeo_bot_kg::list_standalone_skills(&orch.home, None, None).unwrap_or_default();
            Ok(())
        }
        tui::TuiAction::RefreshWave4 => {
            let bot = app.active_bot.clone();
            app.connectors = orch.connector_list(None, None).unwrap_or_default();
            app.webhooks = orch.webhook_list(None).unwrap_or_default();
            app.suggestions = orch
                .suggestions_list(None, None, true)
                .map(|(s, _)| s)
                .unwrap_or_default();
            app.memory_history = orch.memory_history(&bot, 50).unwrap_or_default();
            app.home_chats = orch.home_chat_list(None, None, true).unwrap_or_default();
            app.inline_visuals = orch.list_inline_visuals(&bot).unwrap_or_default();
            Ok(())
        }
        tui::TuiAction::SetBotProviderQuick { provider, model } => {
            let slug = app.active_bot.clone();
            match orch.bot_set_provider(&slug, &provider, model.as_deref(), None) {
                Ok(updated) => app.set_notice(format!(
                    "Bot @{slug} provider -> {}",
                    updated
                        .agent
                        .map(|a| a.as_str())
                        .or(updated.provider.as_deref())
                        .unwrap_or("(none)")
                )),
                Err(e) => app.set_notice(format!("set-provider failed: {e}")),
            }
            Ok(())
        }
        tui::TuiAction::AnswerItemQuestion {
            item_id,
            question_id,
            selected_options,
            custom_text,
        } => {
            match orch.item_answer(
                item_id,
                &[jeo_bot_bots::ItemAnswerInput {
                    question_id,
                    selected_options,
                    custom_text,
                }],
                "owner",
            ) {
                Ok(res) => {
                    app.notice = Some(format!(
                        "Answered item #{item_id} -> {} (mail_emitted={})",
                        res.item.status, res.mail_emitted
                    ));
                    app.item_multi_selected.clear();
                    if let Ok((items, _)) = orch.item_list(None, None, 100) {
                        let mut details = std::collections::BTreeMap::new();
                        for it in &items {
                            if it.status == jeo_bot_types::ItemState::NeedsYou {
                                if let Ok(d) = orch.item_show(it.id) {
                                    details.insert(it.id, d);
                                }
                            }
                        }
                        app.selected_item_detail = orch.item_show(item_id).ok();
                        app.item_details_by_id = details;
                        app.items = items;
                        app.clamp_item_cursors();
                    }
                    app.agent_mail = orch
                        .orch_mail_list(None, None, false, 50)
                        .unwrap_or_default();
                }
                Err(e) => {
                    app.notice = Some(format!("Answer error: {e}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::WatchPrQuick { pr_ref } => {
            match orch.automation_watch_pr(&app.active_bot, &pr_ref, None, None, None, None) {
                Ok(rule) => {
                    app.automations = orch.automation_list(None, None).unwrap_or_default();
                    app.notice = Some(format!("Watching PR {pr_ref} ({})", rule.id));
                }
                Err(e) => {
                    app.notice = Some(format!("watch-pr error: {e}"));
                }
            }
            Ok(())
        }
        tui::TuiAction::MailSendQuick { to, subject, body } => {
            match orch.orch_mail_send(&jeo_bot_bots::MailSendRequest {
                run_id: None,
                task_id: None,
                dispatch_id: None,
                item_id: None,
                thread_id: None,
                reply_to_id: None,
                from_addr: "owner".to_string(),
                to_addr: to,
                kind: jeo_bot_types::AgentMailKind::Status,
                priority: jeo_bot_types::MailPriority::Normal,
                subject,
                body,
                payload_json: None,
                chat: None,
            }) {
                Ok(m) => {
                    app.agent_mail = orch
                        .orch_mail_list(None, None, false, 50)
                        .unwrap_or_default();
                    app.notice = Some(format!("Sent mail #{}", m.id));
                }
                Err(e) => {
                    app.notice = Some(format!("mail error: {e}"));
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
                    "Bot '@{}' does not exist; run `jeo-bot setup --default-bot {}` first",
                    app.active_bot, app.active_bot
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
            let task = exec
                .submit_task(
                    &app.active_bot,
                    &prompt,
                    SubmitTaskOptions {
                        ask,
                        mode: Some(app.mode.clone()),
                        title: Some(format!("code: {prompt}")),
                        parent_task_id: history_parent,
                        require_confirm: !default_opts.dry_run,
                        http_origin: false,
                    },
                )
                .map_err(|e| e.to_string())?;
            history_parent = Some(task.id);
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
                "OAuth/ACP [{} models | orca:{}] {} | API ready:{api_ready}",
                snap.total_available_models,
                if snap.orca_available { "on" } else { "off" },
                parts.join(" ")
            );
            app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
            app.notice = Some(summary);
            Ok(())
        }
        tui::TuiAction::ShowAgentCapabilities { agent } => {
            let snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
            if let Some(st) = snap.agents.iter().find(|s| s.agent == agent) {
                let c = &st.capabilities;
                app.notice = Some(format!(
                    "{} [{}]: protocol={} fork={} rewind={} compact={} resume={} steering={} auto_switch={}",
                    agent.as_str(),
                    if st.is_acp { "ACP" } else { "OAuth" },
                    c.protocol,
                    c.fork.as_str(),
                    c.rewind,
                    c.compact,
                    c.resume,
                    c.steering.as_str(),
                    st.auto_switch_eligible
                ));
            } else {
                app.notice = Some(format!("Unknown agent: {}", agent.as_str()));
            }
            Ok(())
        }
        tui::TuiAction::ClearAccountCooldown { agent, account } => {
            match orch.account_clear_cooldown(agent, account.as_deref()) {
                Ok(cleared) => {
                    let snap = orch.auth_status(false, default_opts.claude_config_dir.as_deref());
                    let api_p = orch.list_api_providers(false);
                    let rcfg = orch.home.load_router_config().ok().flatten();
                    app.apply_providers_snapshot(snap, api_p, rcfg.as_ref());
                    app.notice = Some(format!(
                        "Cleared cooldown for {} ({cleared} account(s))",
                        agent.as_str()
                    ));
                }
                Err(e) => app.notice = Some(format!("Clear cooldown failed: {e}")),
            }
            Ok(())
        }
        tui::TuiAction::ShowJevTrace => {
            match orch.evolve_overview(Some(&app.active_bot)) {
                Ok(ov) => {
                    let summary = format!(
                        "JEV backend={} mode={} review_on_error={} decisions={} receipts={}",
                        ov.jev.backend,
                        ov.jev.mode,
                        ov.jev.review_on_error,
                        ov.jev.recent_decisions.len(),
                        ov.jev.receipt_entries.len()
                    );
                    app.evolve_overview = Some(ov);
                    app.notice = Some(summary);
                }
                Err(e) => app.notice = Some(format!("JEV trace failed: {e}")),
            }
            Ok(())
        }
        tui::TuiAction::SetJevBackend { backend } => {
            match orch.set_jev_backend(jeo_bot_bots::SetJevBackendOptions {
                backend,
                ..Default::default()
            }) {
                Ok(cfg) => {
                    if let Ok(ov) = orch.evolve_overview(Some(&app.active_bot)) {
                        app.evolve_overview = Some(ov);
                    }
                    app.notice = Some(format!(
                        "JEV backend set to {} (mode={}, review_on_error={})",
                        cfg.backend
                            .map(|b| b.as_str())
                            .unwrap_or("offline_fallback"),
                        cfg.mode.as_str(),
                        cfg.review_on_error.as_str()
                    ));
                }
                Err(e) => app.notice = Some(format!("Set JEV backend failed: {e}")),
            }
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
        tui::TuiAction::ShowHelp => {
            app.notice = Some(
                "Alt+1..6/F1..F6 Views | Ctrl+B Bot | Ctrl+M Mode | Ctrl+T Think | /lang ko | /account | /quit"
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

fn handle_tasks(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" => {
            validate_flags(rest, &["--json"], &["--bot", "--state", "--limit"])?;
            let bot = flag_value(rest, "--bot");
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
                    println!(
                        "#{:<4} {:<7} @{:<12} think:{:<6} fb:{} {}",
                        t.id,
                        t.state.short_pill(),
                        tui::render::sanitize_terminal_text(&t.bot_slug),
                        think,
                        t.fallback_count,
                        tui::render::sanitize_terminal_text(&t.title)
                    );
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &["--events-limit"])?;
            let raw_id = first_positional(rest).ok_or_else(|| {
                "usage: jeo-bot tasks show <id> [--events-limit <n>] [--json]".to_string()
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
                println!(
                    "#{} [{}] @{} {}",
                    task.id,
                    task.state.short_pill(),
                    tui::render::sanitize_terminal_text(&task.bot_slug),
                    tui::render::sanitize_terminal_text(&task.title)
                );
                println!(
                    "  Mode:     {}",
                    tui::render::sanitize_terminal_text(&task.mode)
                );
                println!(
                    "  Thinking: requested={} effective={}",
                    task.requested_thinking,
                    task.effective_thinking.map(|t| t.as_str()).unwrap_or("-")
                );
                if let Some(ref note) = task.thinking_note {
                    println!("  Note:     {}", tui::render::sanitize_terminal_text(note));
                }
                if let Some(ref q) = task.confirm_question {
                    println!("  Confirm:  {}", tui::render::sanitize_terminal_text(q));
                    for (idx, opt) in task.confirm_options.iter().enumerate() {
                        println!(
                            "    {}. {}",
                            idx + 1,
                            tui::render::sanitize_terminal_text(opt)
                        );
                    }
                }
                if let Some(ref text) = task.result_text {
                    println!("\n{}", tui::render::sanitize_terminal_text(text));
                }
                if let Some(ref err) = task.error_text {
                    println!("\nerror: {}", tui::render::sanitize_terminal_text(err));
                }
                if !events.is_empty() {
                    println!("\nEvents:");
                    for ev in events {
                        println!(
                            "  [{}] {}: {}",
                            ev.id,
                            tui::render::sanitize_terminal_text(&ev.event_kind),
                            tui::render::sanitize_terminal_text(&ev.message)
                        );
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
            let pos = positionals(rest);
            if pos.len() < 2 {
                return Err(
                    "usage: jeo-bot tasks submit <bot> <prompt...> [--thinking <lvl>] [--title <t>] [--followup <id>] [--require-confirm] [--dry-run] [--json]"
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
                .ok_or_else(|| "usage: jeo-bot tasks cancel <id> [--json]".to_string())?;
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
                return Err(
                    "usage: jeo-bot tasks confirm <id> <choice_1_based> [--json]".to_string(),
                );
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
                println!(
                    "Confirmed task #{} choice {choice_1} -> {}",
                    task.id,
                    task.state.short_pill()
                );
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
    let opts = AskOptions {
        history: history.turns(slug),
        ..default_opts.clone()
    };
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
        }
        Err(e) => println!("error: {e}"),
    }
}

const PLAIN_REPL_COMMANDS: &[&str] = &[
    "/model",
    "/mode",
    "/agents",
    "/jev",
    "/provider",
    "/role",
    "/code",
    "/thinking",
    "/profile",
    "/tasks",
    "/status",
    "/confirm",
    "/cancel",
    "/followup",
    "/new",
    "/bot",
    "/bots",
    "/view",
    "/lang",
    "/workspace",
    "/dry-run",
    "/account",
    "/skill",
    "/ontology",
    "/sync",
    "/cua",
    "/items",
    "/item",
    "/worktree",
    "/workers",
    "/mail",
    "/auto",
    "/watch-pr",
    "/session",
    "/plugin",
    "/tools",
    "/skills",
    "/set-provider",
    "/connectors",
    "/webhooks",
    "/suggestions",
    "/look-around",
    "/tidy-up",
    "/chats",
    "/new-chat",
    "/visual",
    "/room",
    "/schedule",
    "/memory",
    "/policy",
    "/doctor",
    "/help",
    "/quit",
];

fn run_repl(
    orch: &BotOrchestrator,
    default_bot: Option<&str>,
    mut default_opts: AskOptions,
) -> Result<(), String> {
    let mut active_bot = default_bot.map(str::to_string);
    println!(
        "jeo-bot v{VERSION} Secretary REPL (plain mode; type /help for commands, /quit to exit)"
    );
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut history = ReplHistory::default();
    let mut repl_lang = "en".to_string();
    let mut last_task_id: Option<u64> = None;
    loop {
        if let Some(ref slug) = active_bot {
            let (mode, th, _) = compute_mode_and_thinking(orch, slug, &default_opts);
            print!("jeo-bot [@{slug} | {mode} | think:{th}]> ");
        } else {
            print!("jeo-bot> ");
        }
        let _ = stdout.flush();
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
                    println!("Slash commands: {}", PLAIN_REPL_COMMANDS.join(" "));
                    println!("Route message:  @<bot> <message>");
                }
                "/mode" => {
                    if arg.is_empty() {
                        if let Some(ref slug) = active_bot {
                            let (m, _, _) = compute_mode_and_thinking(orch, slug, &default_opts);
                            println!("  mode: {m}");
                        } else {
                            println!("  usage: /mode router:<profile>|agent:<kind>[/<model>]|<provider>/<model>");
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
                                        default_opts.provider = Some(p);
                                        default_opts.model = model.clone();
                                        default_opts.router_profile = None;
                                        println!(
                                            "  mode set to {}",
                                            ExecutionMode::pinned(p.as_str(), model)
                                        );
                                    }
                                    Err(e) => println!("error: {e}"),
                                }
                            }
                            Ok(ExecutionMode::Agent { agent, model }) => {
                                default_opts.agent = Some(agent);
                                default_opts.provider = Some(ProviderKind::from_cli_agent(agent));
                                default_opts.model = model.clone();
                                default_opts.router_profile = None;
                                println!("  mode set to {}", ExecutionMode::agent(agent, model));
                            }
                            Err(e) => println!("error: {e}"),
                        }
                    }
                }
                "/agents" => {
                    let parts: Vec<&str> = arg.split_whitespace().collect();
                    let refresh = parts
                        .first()
                        .is_some_and(|p| p.eq_ignore_ascii_case("refresh"));
                    let snap = orch.auth_status(refresh, default_opts.claude_config_dir.as_deref());
                    for st in snap.agents {
                        println!(
                            "  {:<12} logged_in={} model={}",
                            st.agent.as_str(),
                            st.logged_in,
                            st.default_model.as_deref().unwrap_or("-")
                        );
                    }
                }
                "/jev" => {
                    let ov = orch.evolve_overview(active_bot.as_deref());
                    match ov {
                        Ok(o) => println!(
                            "  jev_backend={} receipts={}",
                            o.jev.backend, o.cua.receipt_count
                        ),
                        Err(e) => println!("error: {e}"),
                    }
                }
                "/role" => match arg.to_ascii_lowercase().as_str() {
                    "coding" | "code" => {
                        default_opts.role = Some(AgentRole::Coding);
                        println!("  role set to coding");
                    }
                    "chat" => {
                        default_opts.role = Some(AgentRole::Chat);
                        println!("  role set to chat");
                    }
                    "" => println!("  role: {:?}", default_opts.role.unwrap_or(AgentRole::Chat)),
                    _ => println!("  usage: /role [chat|coding]"),
                },
                "/code" => {
                    if arg.is_empty() {
                        println!("  usage: /code <prompt>");
                    } else if let Some(ref slug) = active_bot {
                        let mut opts = default_opts.clone();
                        opts.role = Some(AgentRole::Coding);
                        repl_ask(orch, &mut history, slug, arg, &opts);
                    } else {
                        println!("error: no active bot (use /bot <slug>)");
                    }
                }
                "/view" => {
                    let target = arg.to_ascii_lowercase();
                    match target.as_str() {
                        "" | "help" => {
                            println!("  views: tasks items worktree workers mail auto session plugin tools skills connectors webhooks suggestions look-around tidy-up chats visual agents cua");
                        }
                        "items" | "item" => {
                            let (items, _) = orch.item_list(None, None, 20).unwrap_or_default();
                            if items.is_empty() {
                                println!("  No items.");
                            } else {
                                for it in items {
                                    println!("  #{} [{:?}] {}", it.id, it.status, it.title);
                                }
                            }
                        }
                        "connectors" => {
                            let list = orch
                                .connector_list(active_bot.as_deref(), None)
                                .unwrap_or_default();
                            if list.is_empty() {
                                println!("  No connectors.");
                            } else {
                                for b in list {
                                    println!(
                                        "  @{} {} [{}] on={}",
                                        b.bot_slug, b.kind, b.workspace_id, b.enabled
                                    );
                                }
                            }
                        }
                        "webhooks" => {
                            let list = orch.webhook_list(active_bot.as_deref()).unwrap_or_default();
                            if list.is_empty() {
                                println!("  No webhooks.");
                            } else {
                                for h in list {
                                    println!(
                                        "  {} @{} {} [{}] rev={} ep={}",
                                        h.hook_id,
                                        h.bot_slug,
                                        h.adapter,
                                        h.state.as_str(),
                                        h.rev,
                                        h.epoch
                                    );
                                }
                            }
                        }
                        "suggestions" | "look-around" => {
                            let (shown, total) = orch
                                .suggestions_list(active_bot.as_deref(), None, false)
                                .unwrap_or_default();
                            if shown.is_empty() {
                                println!("  No suggestions.");
                            } else {
                                for s in shown {
                                    println!(
                                        "  {} @{} [{:?}] {}",
                                        s.id, s.bot_slug, s.status, s.title
                                    );
                                }
                                if total > 3 {
                                    println!("  ({total} total suggestions)");
                                }
                            }
                        }
                        "chats" => {
                            let list = orch
                                .home_chat_list_for_caller(
                                    active_bot.as_deref(),
                                    "owner",
                                    None,
                                    false,
                                )
                                .unwrap_or_default();
                            if list.is_empty() {
                                println!("  No home chats.");
                            } else {
                                for c in list {
                                    println!(
                                        "  {} @{} person={} {}",
                                        c.id, c.bot_slug, c.person_id, c.title
                                    );
                                }
                            }
                        }
                        "skills" | "skill" => {
                            let list = jeo_bot_kg::list_standalone_skills(
                                &orch.home,
                                None,
                                active_bot.as_deref(),
                            )
                            .unwrap_or_default();
                            if list.is_empty() {
                                println!("  No skills.");
                            } else {
                                for s in list {
                                    println!("  {} [{}] toon={}B", s.name, s.source, s.toon_bytes);
                                }
                            }
                        }
                        "memory" | "tidy-up" => {
                            if let Some(ref slug) = active_bot {
                                match orch.memory_tidy_up(slug, true, None) {
                                    Ok(rep) => println!(
                                        "  tidy-up dry-run @{slug}: {} -> {} lines",
                                        rep.initial_lines, rep.final_lines
                                    ),
                                    Err(e) => println!("error: {e}"),
                                }
                            } else {
                                println!("  No active bot (use /bot <slug>).");
                            }
                        }
                        other => println!("  unknown view '{other}' (try /view help)"),
                    }
                }
                "/lang" => {
                    let norm = arg.trim().to_ascii_lowercase();
                    match norm.as_str() {
                        "" => println!("  language: {repl_lang}"),
                        "en" | "ko" => {
                            repl_lang = norm;
                            println!("  language set to {repl_lang}");
                        }
                        other => println!("  unsupported language '{other}' (expected: en, ko)"),
                    }
                }
                "/workspace" => {
                    if arg.is_empty() {
                        println!(
                            "  workspace: {}",
                            default_opts
                                .workspace_override
                                .as_deref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "-".into())
                        );
                    } else {
                        default_opts.workspace_override = Some(PathBuf::from(arg));
                        println!("  workspace updated");
                    }
                }
                "/dry-run" => {
                    match arg.to_ascii_lowercase().as_str() {
                        "on" | "true" | "1" => default_opts.dry_run = true,
                        "off" | "false" | "0" => default_opts.dry_run = false,
                        "" => default_opts.dry_run = !default_opts.dry_run,
                        _ => {
                            println!("  usage: /dry-run [on|off]");
                            continue;
                        }
                    }
                    println!("  dry_run: {}", default_opts.dry_run);
                }
                "/account" => {
                    let parts: Vec<&str> = arg.split_whitespace().collect();
                    if parts.len() >= 3 && parts[0].eq_ignore_ascii_case("select") {
                        default_opts.managed_account = Some(parts[2].to_string());
                        println!("  managed account selected: {}", parts[2]);
                    } else if let Ok(res) = orch.account_list(None, false) {
                        if res.managed_accounts.is_empty() {
                            println!("  No accounts.");
                        } else {
                            for a in res.managed_accounts {
                                println!("  {} ({}) {}", a.id, a.agent.as_str(), a.label);
                            }
                        }
                    }
                }
                "/skill" => {
                    if arg.is_empty() {
                        let list = jeo_bot_kg::list_standalone_skills(
                            &orch.home,
                            None,
                            active_bot.as_deref(),
                        )
                        .unwrap_or_default();
                        if list.is_empty() {
                            println!("  No skills.");
                        } else {
                            for s in list {
                                println!("  {} [{}] toon={}B", s.name, s.source, s.toon_bytes);
                            }
                        }
                    } else {
                        match jeo_bot_kg::get_standalone_skill(&orch.home, None, arg, None) {
                            Ok(sk) => {
                                println!(
                                    "  {} [{}] sha256={}",
                                    sk.name,
                                    sk.source,
                                    &sk.sha256[..sk.sha256.len().min(12)]
                                );
                                for line in sk.content.lines().take(8) {
                                    println!("    {line}");
                                }
                            }
                            Err(e) => println!("error: {e}"),
                        }
                    }
                }
                "/ontology" => {
                    let bot_slug = active_bot.as_deref().unwrap_or("secretary");
                    match orch.open_kg() {
                        Ok(kg) => match kg.list_ontology_versions(bot_slug) {
                            Ok(vers) if vers.is_empty() => {
                                println!("  No ontology snapshots for @{bot_slug}.");
                            }
                            Ok(vers) => {
                                for v in vers.into_iter().take(10) {
                                    println!(
                                        "  v{} {} [{}] ({})",
                                        v.version, v.label, v.conservative_verdict, v.created_at
                                    );
                                }
                            }
                            Err(e) => println!("error: {e}"),
                        },
                        Err(e) => println!("error: {e}"),
                    }
                }
                "/sync" => match orch.auth_sync_router(default_opts.claude_config_dir.as_deref()) {
                    Ok(r) => println!("  synced router routes: {}", r.added_routes.len()),
                    Err(e) => println!("error: {e}"),
                },
                "/cua" => match orch.evolve_overview(active_bot.as_deref()) {
                    Ok(o) => println!(
                        "  cua_enabled={} receipts={}",
                        o.cua.enabled, o.cua.receipt_count
                    ),
                    Err(e) => println!("error: {e}"),
                },
                "/items" | "/item" => {
                    if let Ok((items, _)) = orch.item_list(None, None, 20) {
                        if items.is_empty() {
                            println!("  No items.");
                        } else {
                            for it in items {
                                println!("  #{} [{:?}] {}", it.id, it.status, it.title);
                            }
                        }
                    }
                }
                "/worktree" | "/workers" => {
                    let workers = orch.orch_worker_list(None).unwrap_or_default();
                    if workers.is_empty() {
                        println!("  No workers.");
                    } else {
                        for w in workers.into_iter().take(20) {
                            println!("  {} [{:?}] {}", w.id, w.state, w.task_id);
                        }
                    }
                }
                "/mail" => {
                    let mail = orch
                        .orch_mail_list(None, None, false, 20)
                        .unwrap_or_default();
                    if mail.is_empty() {
                        println!("  No mail.");
                    } else {
                        for m in mail {
                            println!("  {} {} -> {}: {}", m.id, m.from_addr, m.to_addr, m.subject);
                        }
                    }
                }
                "/auto" => {
                    let autos = orch.automation_list(None, None).unwrap_or_default();
                    if autos.is_empty() {
                        println!("  No automations.");
                    } else {
                        for a in autos {
                            println!("  {} [{:?}] {}", a.id, a.status, a.name);
                        }
                    }
                }
                "/watch-pr" => {
                    if arg.is_empty() {
                        println!("  usage: /watch-pr <owner/repo#n>");
                    } else if let Some(ref slug) = active_bot {
                        match orch.automation_watch_pr(slug, arg, None, None, None, None) {
                            Ok(rule) => {
                                println!("  watching PR via automation {} ({})", rule.id, rule.name)
                            }
                            Err(e) => println!("error: {e}"),
                        }
                    } else {
                        println!("  No active bot (use /bot <slug>).");
                    }
                }
                "/session" => {
                    let sessions = orch.session_list(None, None, 20).unwrap_or_default();
                    if sessions.is_empty() {
                        println!("  No sessions.");
                    } else {
                        for s in sessions {
                            println!("  {} @{} [{}] {}", s.id, s.bot_slug, s.state, s.provider);
                        }
                    }
                }
                "/plugin" => {
                    let host = jeo_bot_plugins::PluginHost::new(orch.home.clone());
                    let plugins = host.list().unwrap_or_default();
                    if plugins.is_empty() {
                        println!("  No plugins.");
                    } else {
                        for p in plugins {
                            println!("  {} v{} [{}]", p.plugin_key, p.version, p.state);
                        }
                    }
                }
                "/tools" => {
                    let tools = jeo_bot_mcp::bot_tools_list(&orch.home, active_bot.as_deref())
                        .unwrap_or_default();
                    if tools.is_empty() {
                        println!("  No MCP tools.");
                    } else {
                        for t in tools {
                            println!("  {} / {} [{}]", t.bot_slug, t.server_name, t.transport);
                        }
                    }
                }
                "/skills" => {
                    let skills = jeo_bot_kg::list_standalone_skills(&orch.home, None, None)
                        .unwrap_or_default();
                    if skills.is_empty() {
                        println!("  No skills.");
                    } else {
                        for s in skills {
                            println!("  {} [{}] toon={}B", s.name, s.source, s.toon_bytes);
                        }
                    }
                }
                "/set-provider" => {
                    let mut parts = arg.split_whitespace();
                    match (active_bot.as_deref(), parts.next()) {
                        (Some(slug), Some(prov)) => {
                            let model = parts.next();
                            match orch.bot_set_provider(slug, prov, model, None) {
                                Ok(_) => println!("  updated @{slug} provider -> {prov}"),
                                Err(e) => println!("error: {e}"),
                            }
                        }
                        _ => println!("  usage: /set-provider <provider> [model]"),
                    }
                }
                "/connectors" => {
                    let list = orch
                        .connector_list(active_bot.as_deref(), None)
                        .unwrap_or_default();
                    if list.is_empty() {
                        println!("  No connectors.");
                    } else {
                        for b in list {
                            println!(
                                "  @{} {} [{}] on={} members={}",
                                b.bot_slug,
                                b.kind,
                                b.workspace_id,
                                b.enabled,
                                b.members.len()
                            );
                        }
                    }
                }
                "/webhooks" => {
                    let hooks = orch.webhook_list(active_bot.as_deref()).unwrap_or_default();
                    if hooks.is_empty() {
                        println!("  No webhooks.");
                    } else {
                        for h in hooks {
                            println!(
                                "  {} @{} {} [{}] rev={} ep={}",
                                h.hook_id,
                                h.bot_slug,
                                h.adapter,
                                h.state.as_str(),
                                h.rev,
                                h.epoch
                            );
                        }
                    }
                }
                "/suggestions" | "/look-around" => {
                    if let Ok((shown, total)) =
                        orch.suggestions_list(active_bot.as_deref(), None, false)
                    {
                        if shown.is_empty() {
                            println!("  No suggestions.");
                        } else {
                            for s in shown {
                                println!("  {} @{} [{:?}] {}", s.id, s.bot_slug, s.status, s.title);
                            }
                            if total > 3 {
                                println!("  ({total} total suggestions)");
                            }
                        }
                    }
                }
                "/tidy-up" => {
                    if let Some(ref slug) = active_bot {
                        match orch.memory_tidy_up(slug, true, None) {
                            Ok(rep) => println!(
                                "  tidy-up dry-run @{slug}: {} -> {} lines (tool_access={})",
                                rep.initial_lines, rep.final_lines, rep.tool_access
                            ),
                            Err(e) => println!("error: {e}"),
                        }
                    } else {
                        println!("  usage: select a bot first with /bot <slug>");
                    }
                }
                "/chats" => {
                    let chats = orch
                        .home_chat_list_for_caller(active_bot.as_deref(), "owner", None, false)
                        .unwrap_or_default();
                    if chats.is_empty() {
                        println!("  No home chats.");
                    } else {
                        for c in chats {
                            println!(
                                "  {} @{} person={} {}",
                                c.id, c.bot_slug, c.person_id, c.title
                            );
                        }
                    }
                }
                "/new-chat" => {
                    if let Some(ref slug) = active_bot {
                        match orch.home_chat_new(
                            slug,
                            "owner",
                            "owner",
                            if arg.is_empty() { None } else { Some(arg) },
                        ) {
                            Ok(c) => println!("  created home chat {} ({})", c.id, c.title),
                            Err(e) => println!("error: {e}"),
                        }
                    } else {
                        println!("  usage: select a bot first with /bot <slug>");
                    }
                }
                "/visual" => {
                    if let Some(ref slug) = active_bot {
                        let visuals = orch.list_inline_visuals(slug).unwrap_or_default();
                        if visuals.is_empty() {
                            println!("  No inline visuals.");
                        } else {
                            for f in visuals {
                                println!("  {f}");
                            }
                        }
                    } else {
                        println!("  usage: select a bot first with /bot <slug>");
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
                        println!("  usage: /provider [list|select <provider> [model]]");
                    }
                }
                "/new" => {
                    history.clear();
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
                    } else if orch.show_bot(arg).is_ok() {
                        active_bot = Some(arg.to_string());
                        println!("  switched to @{arg}");
                    } else {
                        println!("error: bot '@{arg}' not found");
                    }
                }
                "/bots" => {
                    for b in orch.list_bots().unwrap_or_default() {
                        println!("  {} ({})", b.slug, b.access_mode);
                    }
                }
                "/tasks" => {
                    let tasks = orch.list_tasks(None, None, 20).unwrap_or_default();
                    if tasks.is_empty() {
                        println!("  No tasks.");
                    } else {
                        for t in tasks {
                            println!(
                                "  #{} [{}] @{} {}",
                                t.id,
                                t.state.short_pill(),
                                tui::render::sanitize_terminal_text(&t.bot_slug),
                                tui::render::sanitize_terminal_text(&t.title)
                            );
                        }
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
                                        Ok(t) => println!(
                                            "  confirmed #{tid} -> {}",
                                            t.state.short_pill()
                                        ),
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
                        Ok(t) => println!("  cancelled #{tid} ({})", t.state.short_pill()),
                        Err(e) => println!("error: {e}"),
                    },
                    Err(_) => println!("error: usage /cancel <id>"),
                },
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
                                        opts.history.push(ChatMessage {
                                            role: "user".to_string(),
                                            content: parent.prompt,
                                            parts: Vec::new(),
                                            tool_calls: Vec::new(),
                                            tool_call_id: None,
                                        });
                                        if let Some(ans) = parent.result_text {
                                            opts.history.push(ChatMessage {
                                                role: "assistant".to_string(),
                                                content: ans,
                                                parts: Vec::new(),
                                                tool_calls: Vec::new(),
                                                tool_call_id: None,
                                            });
                                        }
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
                    let mems = orch.memory_list(None, 10).unwrap_or_default();
                    if mems.is_empty() {
                        println!("  No memories.");
                    } else {
                        for m in mems {
                            println!("  {} [{}] {}", m.id, m.bot_slug, m.content);
                        }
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
        if let Some(msg) = trimmed.strip_prefix('@') {
            if let Some((target, body)) = msg.split_once(char::is_whitespace) {
                repl_ask(orch, &mut history, target, body.trim(), &default_opts);
            } else {
                println!("usage: @<bot> <message>");
            }
        } else if let Some(ref target) = active_bot {
            repl_ask(orch, &mut history, target, trimmed, &default_opts);
        } else {
            println!("prefix with @<bot> <message> or type /help");
        }
    }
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
        "unknown option (redacted). Run `jeo-bot --help` for usage.".to_string()
    } else {
        format!("unknown option '{tok}'. Run `jeo-bot --help` for usage.")
    }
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
        if a.starts_with('-') && a != "-" {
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
                mock_replies.insert(k.trim().to_string(), v.to_string());
            }
            i += 2;
            continue;
        }
        if let Some(rest) = args[i].strip_prefix("--mock-reply=") {
            if let Some((k, v)) = rest.split_once('=') {
                mock_replies.insert(k.trim().to_string(), v.to_string());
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
        fail_on_unconfigured_provider: false,
        router_profile,
        history: Vec::new(),
        progress_tx: None,
        http_origin: false,
        persistent_session: false,
        resume_session_id: None,
        resume_rules_preamble: None,
        skip_plugin_turn_hooks: false,
        session_id: None,
    })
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
            "--skills-dir",
        ],
    )?;
    let positional = first_positional(rest)
        .ok_or_else(|| "usage: jeo-bot create <slug|name> [--name <display>] [--slug <s>] [--agent <agy|claude|codex|jeo>] [--role chat|coding] [--workspace <dir>] [--coding-workspace <dir>] [--access readonly|worktree-write|full] [--template <id>] [--json]".to_string())?;
    let explicit_name = flag_value(rest, "--name");
    let explicit_slug = flag_value(rest, "--slug");
    let (name, slug) = match (explicit_name, explicit_slug) {
        (Some(n), Some(s)) => (n, Some(s)),
        (Some(n), None) => (n, Some(positional)),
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
    let tools_allow = flag_value(rest, "--tools").map(|s| {
        s.split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    });
    let skills_dirs_vec = flag_values(rest, "--skills-dir");
    let skills_dirs = if skills_dirs_vec.is_empty() {
        None
    } else {
        Some(skills_dirs_vec)
    };
    let allow_mcp_in_readonly = has_flag(rest, "--allow-mcp");
    let bot = orch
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
            soul: None,
            tools_allow,
            skills_allow: None,
            skills_dirs,
            allow_mcp_in_readonly,
        })
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&bot).unwrap());
    } else {
        println!(
            "Created bot '{}' ({}, workspace={})",
            bot.slug, bot.access_mode, bot.workspace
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
        println!("No bots configured. Run `jeo-bot create <name>` to add one.");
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
    let slug =
        first_positional(rest).ok_or_else(|| "usage: jeo-bot show <slug> [--json]".to_string())?;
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
        ],
    )?;
    let slug = first_positional(rest).ok_or_else(|| {
        "usage: jeo-bot edit <slug> [--name <n>] [--access <mode>] [--coding-workspace <dir>] [--pause|--resume] [--model <m>]"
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
                clear_provider: false,
                clear_agent: false,
                clear_role: false,
                clear_model: false,
                clear_managed_account: false,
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
    Ok(())
}

fn handle_bot_rm(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &[])?;
    let slug = first_positional(rest).ok_or_else(|| "usage: jeo-bot rm <slug>".to_string())?;
    orch.remove_bot(&slug).map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "ok": true, "removed": slug })).unwrap()
        );
    } else {
        println!("Removed bot '{slug}'");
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
            | "--scope"
            | "--note"
            | "--kg-namespace"
            | "--sandbox"
            | "--space"
            | "--objective"
            | "--criterion"
            | "--pct"
            | "--session"
            | "--canary"
            | "--egress"
            | "--mode"
            | "--label"
            | "--origin"
            | "--category"
            | "--url"
            | "--engine"
            | "--selector"
            | "--field-type"
            | "--op"
            | "--resource"
            | "--text"
            | "--status"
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
        if !after_double_dash && a.starts_with("--") {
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

fn print_help() {
    println!(
        "jeo-bot v{VERSION} — Rust SuperAgent Secretary Bot Framework + Rattle Verified Core

USAGE:
  jeo-bot [COMMAND] [OPTIONS]
  jeo-bot [--plain|--no-tui]                 Launch ratatui TUI (auto-falls back to plain REPL on non-TTY)

COMMANDS:
  tui [--bot <slug>] [--live|--dry-run] [--plain|--no-tui] [options] Full interactive terminal UI
  chat [--bot <slug>] [--live] [--plain|--no-tui] [options] Interactive Secretary REPL (plain mode)
  tasks list|show|submit|cancel|confirm      Multi-task queue & NeedsConfirm inbox (SQLite v5)
  doctor [--claude-config-dir <dir>] [--json] Check environment, Claude CLI, DB, orch, and policy mirror
  init [--json]                              Initialize ~/.jeo-bot registry and SQLite WAL DB
  setup [--non-interactive|--yes] [--force] [options] Guided setup wizard for smart router, thinking, bot, and proxy
  auth status|login|logout|models|select|sync-router|capabilities Manage 18 CLI/ACP agents (7 core + 11 ACP), Orca accounts & capabilities (alias: agents)
  provider list|set|unset|select|models      Manage OAuth + API/local providers (incl. lmstudio|deepseek|llama-cpp|vllm|openai-compat) & 0600 vault
  account add|list|select|rm|clear-cooldown  Manage isolated multi-provider/multi-account CLI profiles (incl. jeo) & cooldowns
  code \"<prompt>\" [--agent <k>] [--model <m>] [--account <a>] [--workspace <dir>] [--dry-run] [--confirm-owner] Execute coding agent task
  router init|show|add|remove|test|status|reset-health Manage smart router routes & circuit-breaker health
  bot create|list|show|edit|rm [options]     Manage bot personas (alias for top-level create/list/show/edit/rm)
  create <slug|name> [--name <display>] [--agent <k>] [--role chat|coding] [--thinking <lvl>] [options] Create a bot persona (default: readonly)
  list [--json]                              List registered bots
  show <slug>                                Show bot config JSON
  edit <slug> [--thinking <lvl>] [options]   Update bot config or pause/resume
  rm <slug>                                  Remove a bot
  ask <bot> <prompt> [options]               Ask a bot (--provider mock|anthropic|claude-cli|openai|gemini|openrouter|deepseek|ollama|lmstudio|llama-cpp|vllm|openai-compat|router)
                                             [--profile default|fast|coding|reasoning|cheap|local] [--model <m>] [--thinking auto|off|low|medium|high|max]
                                             [--skills-dir <dir>] [--claude-config-dir <dir>] [--timeout-secs <n>] [--dry-run] [--json]
  room create|list|post|history|stop         Multi-bot rooms with atomic WAL @mention handoffs
  channel add|list|show|remove|test|send|listen Discord & Slack channels (env-var-only secrets)
  schedule add|list|tick|remove              Cron / interval / once scheduler
  memory add|list|search|stats|compact|forget 3-tier memory (Core / FTS5 Recall / Archival + 14d tombstone)
  mcp list|check|call <bot> [...]            Per-bot MCP config check & JEV-gated tool call
  evolve status|cua-status|cua-eval|kg|skill|jev [status|set-backend|trace]|code Self-evolving status, CUA gate, KG, ontology, skill ledger, JEV, and code index
  orch status|backends [--json]              Standalone native orchestration backend status
  orch run|worker-start|worker-list|worker-status|worker-stop|send|reply|mail [--json] Structured orchestrator & Agent Mail
  worktree create|list|ps|rm|prune [--json]  Managed git worktrees & fail-closed jeo.yaml/orca.yaml hooks
  item add|list|show|set|comment|link|answer|done|cancel [--json] 6-state Items FSM & Needs-you decision cards
  automation create|list|show|pause|resume|remove|trigger-options|watch-pr|watch-workflow|tick [--json] Daemon automations & waits
  plugin list|install|inspect|enable|disable|revoke|remove|doctor|hook [--json] Plugins v2 engine & SHA-256 lockfile
  mcp serve (--stdio | --http 127.0.0.1:<port> --token|--token-env) [--allow-writes | --read-only] MCP JSON-RPC 2.0 server mode
  bot tools list|add|rm|connect|revoke [--bot <slug>] [--json] Dynamic per-bot MCP tools & keychain secret relay
  bot set-provider <bot> --provider <p> [--model <m>] [--account <a>] [--json] Independent per-bot provider targeting
  skills list|get|sync|unsync [--targets ...] [--mode symlink|copy] Standalone skills registry & managed fan-out
  session list|start|send|show|resume|fork|compact|stop [--json] Persistent multi-turn provider sessions
  connector list|add|remove|status|test|sync-skills [--json] Standalone multi-plane connectors & auto skill binding
  webhooks list|create|update|rotate|pause|resume|delete|calls|check [--json] Signed webhooks (URL/secret never printed)
  bot reply|leave-thread|look-around|suggestions|memory|new-chat|chats|visual Bot Wave 4 UX & guardrails
  slack post | linear <op> | google <op> | telegram <op> Standalone connector CLIs (zero Orca runtime dependency)
  ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>] [--trust-proxy-loopback] [--dry-run] [--no-executor] Embedded local Web dashboard & SSE live sync
  serve [--host 127.0.0.1] [--port 7878] [--ui] [--trust-proxy-loopback] [--dry-run] [--tick-secs <n>] Local loopback HTTP/JSON-RPC daemon + signed channel ingress
  host serve|status|acl [show|issue|revoke]|capture-resolve <id> [--dismiss] Split-privilege jeo-host UDS server, PeerACL (10th Rattle FSM) & capture queue
  host delegate|topology [--to-bot <b> --title <t>] 3-tier JeoBts host delegation & topology snapshot
  composio status|setup|connect|tools|events Shared Composio app broker & isolated trigger routing
  milestone list|create|show|update|link|unlink|close Cross-entity milestones with weighted progress rollup
  repo list|add|rm [--path <p>]              Multi-repo registry for workspace takeover
  cell run --uds <path> --role <r> -- <cmd>  Launch sandboxed zero-secret cell process (or `cell rpc`)
  db status|encrypt|verify [--passphrase-env <VAR>] Database status, optional SQLCipher encrypt & integrity verify
  backup create|verify|restore [--encrypt]   Atomic SQLite backup archive (plain or AEAD encrypted)
  telemetry status|export|tail [--format otel-json|jsonl] Redacted OTel JSONL telemetry-proxy sink
  self-update --check|--apply|--rollback     Ed25519-signed release update with atomic .prev rollback
  artifacts list|create|update|versions|show|rollback|export|rm Multi-format Artifact Builder (<=512 KiB)
  files list|put|get|rm [--space <s>]        Managed per-Space Your files vault (<=10 MiB, SHA-256)
  import [--source <dir>] [--dry-run]        Portable secret-redacted bot directory import (SOUL.md/MEMORY.md/bot.json)
  policy verify [--json]                     Run Rust mirror policy self-checks
  --version, --help                          Show version or help"
    );
}

fn format_tui_help() -> String {
    format!(
        "jeo-bot tui v{VERSION} — Interactive 6-View Terminal UI

USAGE:
  jeo-bot tui [OPTIONS]

OPTIONS:
  --bot <slug>               Active bot persona slug (must exist if specified)
  --live                     Use live provider / CLI agent execution
  --dry-run                  Simulate replies without live provider calls
  --plain, --no-tui          Fall back to the plain interactive REPL
  --provider <provider>      Override provider (mock, anthropic, claude-cli, agy-cli, codex-cli, jeo-cli, router, ...)
  --agent <kind>             Override CLI/ACP agent (18 agents: agy, claude, codex, jeo, gemini, opencode, pi, grok, cursor, copilot, kimi, kiro, goose, hermes, qwen-code, cline, droid, devin)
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
  Ctrl+B                     Cycle registered bots
  Ctrl+M                     Open/close Model & Profile picker
  Ctrl+T                     Open/close ThinkingLevel picker
  Tab / Shift+Tab            Autocomplete slash commands or cycle pane focus
  Alt+7..9                   Jump to task #7..9 in the sidebar
  Up / Down                  Navigate tasks, confirmation choices, or scroll output
  Enter                      Submit prompt/command, pick item, or confirm selected task
  x                          Cancel selected non-terminal task in Sidebar
  Esc                        Close active popup or return focus to Input
  Ctrl+C                     Quit cleanly and restore terminal state

SLASH COMMANDS:
  /provider, /model, /mode, /view, /lang, /workspace, /dry-run, /account, /skill,
  /ontology, /sync, /cua, /agents, /role, /code, /thinking, /profile, /tasks, /status,
  /confirm, /cancel, /followup, /new, /bot, /help, /quit"
    )
}

fn print_tui_help() {
    println!("{}", format_tui_help());
}

fn prompt_line_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    label: &str,
    default_val: &str,
) -> Result<String, String> {
    if default_val.is_empty() {
        write!(writer, "{label}: ").map_err(|e| e.to_string())?;
    } else {
        write!(writer, "{label} [{default_val}]: ").map_err(|e| e.to_string())?;
    }
    writer.flush().map_err(|e| e.to_string())?;
    let mut buf = String::new();
    reader.read_line(&mut buf).map_err(|e| e.to_string())?;
    let trimmed = buf.trim();
    if trimmed.is_empty() {
        Ok(default_val.to_string())
    } else {
        Ok(trimmed.to_string())
    }
}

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
        return Err("router.json already exists; pass --force to overwrite".to_string());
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
    let mut default_bot = flag_value(args, "--default-bot");
    let workspace = flag_value(args, "--workspace")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if providers.is_empty() && !detection.suggested_providers.is_empty() {
        providers = detection.suggested_providers.clone();
    }

    let neutral_guidance = "No OAuth or API providers configured yet. Configure either an OAuth/ACP CLI agent (`jeo-bot auth login <agy|claude|codex|jeo|gemini|opencode|pi|grok|cursor|copilot|kimi|kiro|goose|hermes|qwen-code|cline|droid|devin>`) or an API/local provider (`jeo-bot provider set <openai|anthropic|gemini|openrouter|deepseek|ollama|lmstudio|llama-cpp|vllm|openai-compat> --model <id> [--api-key-stdin | --api-key-env <VAR>]`), or pass `--providers <list>`.";

    let mut channel_to_bind: Option<(String, ChannelKind, String, String)> = None;
    if !non_interactive && !dry_run {
        writeln!(
            writer,
            "jeo-bot v{VERSION} guided setup (0600 credentials vault / env vars; values never printed)"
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

        let bot_default = default_bot.clone().unwrap_or_default();
        let bot_in = prompt_line_io(
            reader,
            writer,
            "Create default router-backed bot slug (e.g. secretary, leave blank to skip)",
            &bot_default,
        )?;
        default_bot = if bot_in.trim().is_empty() {
            None
        } else {
            Some(bot_in.trim().to_string())
        };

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
                prompt_line_io(reader, writer, "Bot slug for channel binding", "secretary")?
            };
            channel_to_bind = Some((ch_name, kind, webhook_env, bind_bot));
        }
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
                        "guidance": neutral_guidance,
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
                writeln!(writer, "  {neutral_guidance}").map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        return Err(neutral_guidance.to_string());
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

    let saved_cfg = orch
        .router_init_with_thinking(strategy, &providers, default_thinking, force)
        .map_err(|e| e.to_string())?;

    let mut bot_summary: Option<(String, String, bool)> = None;
    if let Some(ref slug) = default_bot {
        match orch.show_bot(slug) {
            Ok(existing) => {
                let prov = existing
                    .provider
                    .clone()
                    .unwrap_or_else(|| "auto".to_string());
                bot_summary = Some((existing.slug, prov, false));
            }
            Err(_) => {
                let bot = orch
                    .create_bot(CreateBotParams {
                        name: slug.clone(),
                        slug: Some(slug.clone()),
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
                bot_summary = Some((bot.slug, "router".to_string(), true));
            }
        }
    }

    let mut bound_channel: Option<String> = None;
    if let Some((ch_name, kind, webhook_env, fallback_bot)) = channel_to_bind {
        let target_bot = bot_summary
            .as_ref()
            .map(|(s, _, _)| s.clone())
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
            bound_channel = Some(summary.channel.name);
        }
    }

    let default_bot_slug = bot_summary.as_ref().map(|(s, _, _)| s.as_str());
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
        if let Some((ref slug, ref prov, created)) = bot_summary {
            if created {
                writeln!(writer, "  Default bot created: {slug} (provider={prov})")
                    .map_err(|e| e.to_string())?;
            } else {
                writeln!(writer, "  Existing bot kept: {slug} (provider={prov})")
                    .map_err(|e| e.to_string())?;
            }
        }
        if let Some(ref c) = bound_channel {
            writeln!(writer, "  Channel bound: {c}").map_err(|e| e.to_string())?;
        }
        writeln!(writer, "\nNext steps:").map_err(|e| e.to_string())?;
        let ask_target = default_bot_slug.unwrap_or("secretary");
        writeln!(
            writer,
            "  jeo-bot ask {ask_target} \"Summarize today's tasks\" --provider router --profile coding --dry-run"
        )
        .map_err(|e| e.to_string())?;
        writeln!(writer, "  jeo-bot serve --host 127.0.0.1 --port 7878")
            .map_err(|e| e.to_string())?;
        writeln!(writer, "  export OPENAI_BASE_URL=http://127.0.0.1:7878/v1")
            .map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "  export OPENAI_API_KEY=\"$(cat ~/.jeo-bot/daemon.token)\""
        )
        .map_err(|e| e.to_string())?;
        writeln!(writer, "  export ANTHROPIC_BASE_URL=http://127.0.0.1:7878")
            .map_err(|e| e.to_string())?;
        writeln!(
            writer,
            "  export ANTHROPIC_API_KEY=\"$(cat ~/.jeo-bot/daemon.token)\""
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
                    return Err(
                        "No OAuth or API providers configured yet. Configure either an OAuth/ACP CLI agent (`jeo-bot auth login <agy|claude|codex|jeo|gemini|opencode|pi|grok|cursor|copilot|kimi|kiro|goose|hermes|qwen-code|cline|droid|devin>`) or an API/local provider (`jeo-bot provider set <openai|anthropic|gemini|openrouter|deepseek|ollama|lmstudio|llama-cpp|vllm|openai-compat> --model <id> [--api-key-stdin | --api-key-env <VAR>]`), or pass `--providers <list>`."
                            .to_string(),
                    );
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
                println!("Router not configured. Run `jeo-bot setup` or `jeo-bot router init`.");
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

        let huge = "x".repeat(REPL_HISTORY_MAX_TOKENS * 4 + 4);
        history.record("secretary", &huge, "ok");
        assert_eq!(history.turns("secretary").len(), 2);

        history.clear();
        assert!(history.turns("secretary").is_empty());
    }

    #[test]
    fn bare_invocation_is_live_only_when_secretary_exists() {
        let root =
            std::env::temp_dir().join(format!("jeo-bot-default-repl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(root.join("home")));

        let (bot, opts) = default_repl_target(&orch);
        assert_eq!(bot, None);
        assert!(opts.dry_run);

        orch.create_bot(CreateBotParams {
            name: DEFAULT_REPL_BOT.to_string(),
            slug: Some(DEFAULT_REPL_BOT.to_string()),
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
        assert_eq!(bot, Some(DEFAULT_REPL_BOT));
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
    fn setup_interactive_blank_skips_bot_and_reports_existing_provider() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-cli-setup-l6-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        let ws_s = ws.to_string_lossy().to_string();

        // Interactive answers: default strategy, default thinking, default providers, blank bot (skip!), blank channel (skip!)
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
            &mut io::Cursor::new("\n\n\n\n\n"),
            &mut out,
        )
        .unwrap();
        assert!(
            orch.list_bots().unwrap().is_empty(),
            "blank bot slug must skip default bot creation"
        );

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

    #[cfg(unix)]
    #[test]
    fn pass5_m3_tui_account_switch_does_not_leak_globally_to_other_agents() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-m3-tui-{}-{}",
            std::process::id(),
            jeo_bot_store::now_ms()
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
        let bins = jeo_bot_bots::AgentBinaryOverrides::all_missing(
            bin_dir.join("missing").to_string_lossy(),
        )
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
            "USAGE:",
            "jeo-bot tui",
            "--plain",
            "--no-tui",
            "--bot",
            "Alt+1..6",
            "Ctrl+M",
            "Ctrl+T",
            "Ctrl+B",
            "Ctrl+C",
            "/help",
            "/quit",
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
            key_origin: Some("https://api.openai.com".into()),
            allow_local: false,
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
    fn plain_repl_covers_all_tui_slash_commands() {
        for spec in tui::state::SLASH_COMMANDS {
            assert!(
                PLAIN_REPL_COMMANDS.contains(&spec.name),
                "Plain REPL missing TUI slash command '{}'",
                spec.name
            );
        }
        assert!(PLAIN_REPL_COMMANDS.len() >= 14);
    }

    #[test]
    fn bundled_connector_skill_cli_examples_use_valid_flags_and_subcommands() {
        use jeo_bot_kg::BUNDLED_CONNECTOR_SKILLS;
        for sk in &BUNDLED_CONNECTOR_SKILLS {
            assert!(sk.toon.len() <= 1536, "{} SKILL.toon too large", sk.name);
            assert!(
                !sk.skill_md.to_ascii_lowercase().contains("orca"),
                "{} SKILL.md contains forbidden orca ref",
                sk.name
            );
            assert!(
                !sk.reference_cli_md.to_ascii_lowercase().contains("orca"),
                "{} cli.md contains forbidden orca ref",
                sk.name
            );
            for src in [sk.skill_md, sk.reference_cli_md] {
                for line in src.lines() {
                    let mut rest = line;
                    while let Some(s) = rest.find("`jeo-bot ") {
                        let after = &rest[s + 1..];
                        let Some(e) = after.find('`') else { break };
                        let cmd = &after[..e];
                        rest = &after[e + 1..];
                        // Ensure invalid legacy flags from R1 M13 never reappear.
                        for banned in [
                            "--role ",
                            "slack post --channel <name> --message",
                            "--turn-journal-json",
                            "--mentions-known",
                            "--read-all true",
                            "--payload ",
                            "--header ",
                            "--label ",
                            "linear issue ENG-1",
                            "linear search \"bug\"",
                            "linear comment ENG-1",
                            "connector add github",
                            "connector add slack",
                            "connector add discord",
                            "connector add telegram",
                            "connector add google",
                            "connector test github",
                            "webhooks pause|resume|delete",
                        ] {
                            assert!(
                                !cmd.contains(banned),
                                "{} contains invalid CLI example '{}': {cmd}",
                                sk.name,
                                banned
                            );
                        }
                        // Verify known top-level flags in examples exist.
                        let tokens: Vec<&str> = cmd.split_whitespace().collect();
                        assert!(tokens.len() >= 3, "short example in {}: {cmd}", sk.name);
                        match (tokens[1], tokens[2]) {
                            (
                                "connector" | "connectors",
                                "add" | "list" | "test" | "remove" | "status" | "sync-skills"
                                | "drain-outbox" | "check-access" | "offer" | "canva",
                            )
                            | ("bot", "reply" | "leave-thread")
                            | ("slack", "post")
                            | ("telegram", "updates" | "send" | "privacy")
                            | (
                                "linear",
                                "issue" | "search" | "list-issues" | "comment" | "status"
                                | "create",
                            )
                            | (
                                "google",
                                "draft" | "event" | "drive-desc" | "trigger-check" | "status"
                                | "setup",
                            )
                            | ("composio", "status" | "setup" | "connect" | "tools" | "events")
                            | (
                                "webhooks",
                                "list" | "create" | "update" | "rotate" | "reveal" | "drain"
                                | "pause" | "resume" | "delete" | "calls" | "check",
                            ) => {}
                            (a, b) => {
                                panic!("unexpected CLI command `{a} {b}` in {}: {cmd}", sk.name)
                            }
                        }
                    }
                }
            }
        }
    }
}
