//! CLI handlers for `jeo-bot auth` (alias `jeo-bot agents`) and `jeo-bot code`.

use jeo_bot_bots::{
    AccountAddParams, AccountSelectParams, AuthSelectParams, AuthSelectRole, BotOrchestrator,
    CodingTaskOptions,
};
use jeo_bot_policy::{
    validate_agent_model_id, validate_cli_agent_name, validate_jeo_upstream_provider,
};
use jeo_bot_types::{redact_workspace_display, RouterProfile, ThinkingLevel};
use serde_json::json;
use std::path::PathBuf;
use std::str::FromStr;

use crate::{first_positional, flag_value, has_flag, positionals, validate_flags};

pub fn handle_auth(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };

    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json", "--refresh"], &["--claude-config-dir"])?;
            let refresh = has_flag(rest, "--refresh");
            let claude_cfg = flag_value(rest, "--claude-config-dir");
            let snap = orch.auth_status(refresh, claude_cfg.as_deref()).sanitized();
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&snap).unwrap());
            } else {
                println!(
                    "{:<12} {:<6} {:<9} {:<9} {:<16} {:<11} CAPABILITIES",
                    "AGENT", "ACP", "INSTALLED", "LOGGED_IN", "PROTOCOL", "AUTO_SWITCH"
                );
                for st in &snap.agents {
                    let c = &st.capabilities;
                    let mut flags = Vec::new();
                    if c.fork != jeo_bot_types::ForkMode::Unsupported {
                        flags.push("fork");
                    }
                    if c.rewind {
                        flags.push("rewind");
                    }
                    if c.compact {
                        flags.push("compact");
                    }
                    if c.resume {
                        flags.push("resume");
                    }
                    if c.steering != jeo_bot_types::SteeringMode::Unsupported {
                        flags.push("steer");
                    }
                    println!(
                        "{:<12} {:<6} {:<9} {:<9} {:<16} {:<11} {}",
                        st.agent.as_str(),
                        if st.is_acp { "yes" } else { "no" },
                        if st.installed { "yes" } else { "no" },
                        if st.logged_in { "yes" } else { "no" },
                        c.protocol,
                        if st.auto_switch_eligible { "yes" } else { "no" },
                        if flags.is_empty() {
                            "-".to_string()
                        } else {
                            flags.join(",")
                        }
                    );
                }
            }
            Ok(())
        }
        "capabilities" | "caps" => {
            validate_flags(rest, &["--json"], &[])?;
            let agent_raw = first_positional(rest).ok_or_else(|| {
                "usage: jeo-bot agents capabilities <agent> [--json]".to_string()
            })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let caps = agent.session_capabilities();
            let payload = json!({
                "agent": agent.as_str(),
                "provider": agent.provider_name(),
                "is_acp": agent.is_acp(),
                "auto_switch_eligible": agent.supports_auto_switch(),
                "capabilities": caps,
            });
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&payload).unwrap());
            } else {
                println!(
                    "Agent={} provider={} acp={} auto_switch={} protocol={} fork={:?} rewind={} compact={} resume={} steering={:?}",
                    agent.as_str(),
                    agent.provider_name(),
                    agent.is_acp(),
                    agent.supports_auto_switch(),
                    caps.protocol,
                    caps.fork,
                    caps.rewind,
                    caps.compact,
                    caps.resume,
                    caps.steering
                );
            }
            Ok(())
        }
        "status" => {
            validate_flags(
                rest,
                &["--json", "--refresh"],
                &["--claude-config-dir"],
            )?;
            let refresh = has_flag(rest, "--refresh");
            let claude_cfg = flag_value(rest, "--claude-config-dir");
            let snap = orch.auth_status(refresh, claude_cfg.as_deref()).sanitized();
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&snap).unwrap());
            } else {
                println!(
                    "Orca account bridge: {}",
                    if snap.orca_available {
                        "connected"
                    } else {
                        "unavailable (direct CLI auth only)"
                    }
                );
                if let Some(ref err) = snap.orca_error {
                    if !snap.orca_available {
                        println!("  note: {err}");
                    }
                }
                println!(
                    "\n{:<10} {:<10} {:<10} {:<13} {:<14} {:<8} DEFAULT / NOTE",
                    "AGENT", "INSTALLED", "LOGGED_IN", "AUTH_SOURCE", "ACCOUNT", "MODELS"
                );
                for st in &snap.agents {
                    let avail_models = st.models.iter().filter(|m| m.available).count();
                    let acct_disp = st.active_managed_account.as_deref().unwrap_or("system");
                    let detail = if st.logged_in {
                        let dm = st.default_model.as_deref().unwrap_or("-");
                        if let Some(ref acct) = st.account_label {
                            format!("{dm} ({acct})")
                        } else {
                            dm.to_string()
                        }
                    } else {
                        st.remediation
                            .as_deref()
                            .or(st.auth_note.as_deref())
                            .unwrap_or("-")
                            .to_string()
                    };
                    println!(
                        "{:<10} {:<10} {:<10} {:<13} {:<14} {:<8} {}",
                        st.agent.as_str(),
                        if st.installed { "yes" } else { "no" },
                        if st.logged_in { "yes" } else { "no" },
                        st.auth_source.as_str(),
                        acct_disp,
                        avail_models,
                        detail
                    );
                    if !st.orca_accounts.is_empty() {
                        let active = st.orca_active_account.as_deref().unwrap_or("none");
                        println!(
                            "           orca accounts: {} (active: {active}; applies to Orca launches)",
                            st.orca_accounts.len()
                        );
                    }
                }
                println!(
                    "\nSummary: {} logged-in agent(s), {} available model(s)",
                    snap.logged_in_agents.len(),
                    snap.total_available_models
                );
            }
            Ok(())
        }
        "login" => {
            validate_flags(
                rest,
                &["--via-orca", "--device-auth", "--no-sync", "--json"],
                &[],
            )?;
            let agent_raw = first_positional(rest).ok_or_else(|| {
                "usage: jeo-bot auth login <agy|claude|codex|jeo|gemini|opencode|pi|grok|cursor|copilot|kimi|kiro|goose|hermes|qwen-code|cline|droid|devin> [--via-orca] [--device-auth] [--no-sync] [--json]"
                    .to_string()
            })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let via_orca = has_flag(rest, "--via-orca");
            let device_auth = has_flag(rest, "--device-auth");
            let sync_router = !has_flag(rest, "--no-sync");
            let json_mode = has_flag(rest, "--json");
            let mut res = orch
                .auth_login_with_stdio(agent, via_orca, device_auth, sync_router, json_mode)
                .map_err(|e| e.to_string())?;
            res.status = res.status.sanitized();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Login {} exit_code={} logged_in={}",
                    res.agent.as_str(),
                    res.exit_code,
                    res.status.logged_in
                );
                if let Some(ref synced) = res.synced_router {
                    println!(
                        "Synced router.json ({} route(s); added {})",
                        synced.total_routes,
                        if synced.added_routes.is_empty() {
                            "none".to_string()
                        } else {
                            synced.added_routes.join(", ")
                        }
                    );
                } else if let Some(ref rem) = res.status.remediation {
                    println!("Next step: {rem}");
                }
            }
            if res.exit_code != 0 {
                return Err(format!(
                    "login command for '{}' exited with code {}",
                    agent.as_str(),
                    res.exit_code
                ));
            }
            Ok(())
        }
        "logout" => {
            validate_flags(rest, &["--json"], &[])?;
            let agent_raw = first_positional(rest).ok_or_else(|| {
                "usage: jeo-bot auth logout <agy|claude|codex|jeo|opencode> [--json]".to_string()
            })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let json_mode = has_flag(rest, "--json");
            let mut res = orch
                .auth_logout_with_stdio(agent, json_mode)
                .map_err(|e| e.to_string())?;
            res.status = res.status.sanitized();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Logout {} exit_code={} logged_in={}",
                    res.agent.as_str(),
                    res.exit_code,
                    res.status.logged_in
                );
            }
            if res.exit_code != 0 {
                return Err(format!(
                    "logout command for '{}' exited with code {}",
                    agent.as_str(),
                    res.exit_code
                ));
            }
            Ok(())
        }
        "models" => {
            validate_flags(
                rest,
                &["--json", "--all", "--refresh"],
                &["--claude-config-dir"],
            )?;
            let agent_filter = first_positional(rest)
                .map(|raw| validate_cli_agent_name(&raw).map_err(|e| e.to_string()))
                .transpose()?;
            let include_all = has_flag(rest, "--all");
            let refresh = has_flag(rest, "--refresh");
            let claude_cfg = flag_value(rest, "--claude-config-dir");
            let models = orch.auth_models(agent_filter, include_all, refresh, claude_cfg.as_deref());
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "include_all": include_all,
                        "count": models.len(),
                        "models": models,
                    }))
                    .unwrap()
                );
            } else if models.is_empty() {
                if include_all {
                    println!("No models registered.");
                } else {
                    println!(
                        "No logged-in models available. Run `jeo-bot auth login <agy|claude|codex|jeo>` or pass `--all` to view locked models."
                    );
                }
            } else {
                println!(
                    "{:<10} {:<40} {:<11} {:<9} NAME / LOCK",
                    "AGENT", "MODEL_ID", "SOURCE", "AVAILABLE"
                );
                for m in &models {
                    let tail = if m.available {
                        m.display_name.clone()
                    } else {
                        m.locked_reason
                            .clone()
                            .unwrap_or_else(|| "locked".to_string())
                    };
                    println!(
                        "{:<10} {:<40} {:<11} {:<9} {}",
                        m.agent.as_str(),
                        m.id,
                        m.source.as_str(),
                        if m.available { "yes" } else { "no" },
                        tail
                    );
                }
            }
            Ok(())
        }
        "select" => {
            validate_flags(
                rest,
                &["--json"],
                &["--agent", "--account", "--model", "--role", "--claude-config-dir"],
            )?;
            let agent_raw = flag_value(rest, "--agent").ok_or_else(|| {
                "usage: jeo-bot auth select --agent <agy|claude|codex|jeo> [--account <id|email|label|system>] [--model <id>] [--role <chat|coding|both>] [--json]"
                    .to_string()
            })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let model = flag_value(rest, "--model")
                .map(|m| validate_agent_model_id(&m).map_err(|e| e.to_string()))
                .transpose()?;
            let role = flag_value(rest, "--role")
                .map(|r| AuthSelectRole::from_str(&r))
                .transpose()?
                .unwrap_or(AuthSelectRole::Both);
            let res = orch
                .auth_select(AuthSelectParams {
                    agent,
                    account: flag_value(rest, "--account"),
                    model,
                    role,
                    claude_config_dir: flag_value(rest, "--claude-config-dir"),
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Selected agent={} role={} model={} (updated {} route(s) in {})",
                    res.agent.as_str(),
                    res.role.as_str(),
                    res.selected_model.as_deref().unwrap_or("-"),
                    res.updated_routes,
                    res.router_path
                );
                if let Some(ref note) = res.orca_note {
                    println!("  note: {note}");
                }
                for w in &res.warnings {
                    println!("  warning: {w}");
                }
            }
            Ok(())
        }
        "sync-router" => {
            validate_flags(rest, &["--json"], &["--claude-config-dir"])?;
            let res = orch
                .auth_sync_router(flag_value(rest, "--claude-config-dir").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Synced {} route(s) to {} (added={}, kept={}, skipped_logged_out={})",
                    res.total_routes,
                    res.router_path,
                    res.added_routes.len(),
                    res.kept_existing_routes,
                    res.skipped_logged_out
                        .iter()
                        .map(|a| a.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                );
                for w in &res.warnings {
                    println!("  warning: {w}");
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown auth subcommand '{other}' (expected: status, login, logout, models, select, sync-router)"
        )),
    }
}

pub fn handle_account(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };

    match sub {
        "add" => {
            validate_flags(
                rest,
                &["--device-auth", "--select", "--no-sync", "--json"],
                &["--agent", "--label", "--provider"],
            )?;
            let agent_raw = flag_value(rest, "--agent")
                .or_else(|| first_positional(rest))
                .ok_or_else(|| {
                    "usage: jeo-bot account add --agent <agy|claude|codex|jeo|gemini|opencode|pi|grok|cursor|copilot|kimi|kiro|goose|hermes|qwen-code|cline|droid|devin> [--label <name>] [--provider <anthropic|openai|gemini|antigravity|ollama>] [--device-auth] [--select] [--no-sync] [--json]"
                        .to_string()
                })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let jeo_provider = flag_value(rest, "--provider")
                .map(|p| validate_jeo_upstream_provider(&p).map_err(|e| e.to_string()))
                .transpose()?;
            let json_mode = has_flag(rest, "--json");
            let res = orch
                .account_add(AccountAddParams {
                    agent,
                    label: flag_value(rest, "--label"),
                    jeo_provider,
                    device_auth: has_flag(rest, "--device-auth"),
                    select: has_flag(rest, "--select"),
                    sync_router: !has_flag(rest, "--no-sync"),
                    stdout_to_stderr: json_mode,
                })
                .map_err(|e| e.to_string())?;
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Added managed account agent={} id={} label={} active={} logged_in={} models={} exit_code={}",
                    res.account.agent.as_str(),
                    res.account.id,
                    res.account.label,
                    res.account.active,
                    res.account.logged_in,
                    res.account.model_count,
                    res.exit_code
                );
                if let Some(ref synced) = res.synced_router {
                    println!(
                        "Synced router.json ({} route(s); added {})",
                        synced.total_routes,
                        if synced.added_routes.is_empty() {
                            "none".to_string()
                        } else {
                            synced.added_routes.join(", ")
                        }
                    );
                    for w in &synced.warnings {
                        println!("  warning: {w}");
                    }
                }
                for w in &res.warnings {
                    println!("  warning: {w}");
                }
            }
            if res.exit_code != 0 {
                return Err(format!(
                    "account login command for '{}' exited with code {}",
                    agent.as_str(),
                    res.exit_code
                ));
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--refresh", "--json"], &["--agent"])?;
            let agent_filter = flag_value(rest, "--agent")
                .or_else(|| first_positional(rest))
                .map(|s| validate_cli_agent_name(&s).map_err(|e| e.to_string()))
                .transpose()?;
            let refresh = has_flag(rest, "--refresh");
            let res = orch
                .account_list(agent_filter, refresh)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("MANAGED ACCOUNTS (applies to direct CLI chat & coding runs):");
                println!(
                    "{:<10} {:<20} {:<20} {:<12} {:<7} {:<9} MODELS",
                    "AGENT", "ID", "LABEL", "PROVIDER", "ACTIVE", "LOGGED_IN"
                );
                for acct in &res.managed_accounts {
                    println!(
                        "{:<10} {:<20} {:<20} {:<12} {:<7} {:<9} {}",
                        acct.agent.as_str(),
                        acct.id,
                        acct.label,
                        acct.jeo_provider.as_deref().unwrap_or("-"),
                        if acct.active { "*" } else { "-" },
                        if acct.logged_in { "yes" } else { "no" },
                        acct.model_count
                    );
                }
                if !res.orca_host_accounts.is_empty() {
                    println!("\nORCA HOST ACCOUNTS (applies to Orca launches only):");
                    for oa in &res.orca_host_accounts {
                        println!(
                            "  {:<10} {:<24} active={} selected={}",
                            oa.agent.as_str(),
                            oa.masked_label.as_deref().unwrap_or(&oa.id),
                            oa.active,
                            oa.selected
                        );
                    }
                }
            }
            Ok(())
        }
        "select" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--agent",
                    "--account",
                    "--model",
                    "--role",
                    "--claude-config-dir",
                ],
            )?;
            let agent_raw = flag_value(rest, "--agent").ok_or_else(|| {
                "usage: jeo-bot account select --agent <id> --account <id|label|system> [--model <m>] [--role <chat|coding|both>] [--json]"
                    .to_string()
            })?;
            let account = flag_value(rest, "--account").ok_or_else(|| {
                "usage: jeo-bot account select --agent <id> --account <id|label|system> [--model <m>] [--role <chat|coding|both>] [--json]"
                    .to_string()
            })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let model = flag_value(rest, "--model")
                .map(|m| validate_agent_model_id(&m).map_err(|e| e.to_string()))
                .transpose()?;
            let role = flag_value(rest, "--role")
                .map(|r| AuthSelectRole::from_str(&r))
                .transpose()?;
            let res = orch
                .account_select(AccountSelectParams {
                    agent,
                    account,
                    model,
                    role,
                    claude_config_dir: flag_value(rest, "--claude-config-dir"),
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Active managed account agent={} account={} label={} logged_in={} updated_routes={}",
                    res.agent.as_str(),
                    res.selected_account,
                    res.label,
                    res.status.logged_in,
                    res.updated_routes
                );
                for w in &res.warnings {
                    println!("  warning: {w}");
                }
            }
            Ok(())
        }
        "rm" | "remove" => {
            validate_flags(
                rest,
                &["--confirm-owner", "--json"],
                &["--agent", "--account"],
            )?;
            let agent_raw = flag_value(rest, "--agent").ok_or_else(|| {
                "usage: jeo-bot account rm --agent <id> --account <id|label> --confirm-owner [--json]"
                    .to_string()
            })?;
            let account = flag_value(rest, "--account").ok_or_else(|| {
                "usage: jeo-bot account rm --agent <id> --account <id|label> --confirm-owner [--json]"
                    .to_string()
            })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let res = orch
                .account_remove(agent, &account, has_flag(rest, "--confirm-owner"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Removed managed account agent={} id={} label={} profile_deleted={}",
                    res.agent.as_str(),
                    res.removed_id,
                    res.removed_label,
                    res.profile_dir_deleted
                );
                for w in &res.warnings {
                    println!("  warning: {w}");
                }
            }
            Ok(())
        }
        "clear-cooldown" | "clear" => {
            validate_flags(rest, &["--json"], &["--agent", "--account"])?;
            let agent_raw = flag_value(rest, "--agent").ok_or_else(|| {
                "usage: jeo-bot account clear-cooldown --agent <id> [--account <id>] [--json]"
                    .to_string()
            })?;
            let agent = validate_cli_agent_name(&agent_raw).map_err(|e| e.to_string())?;
            let account = flag_value(rest, "--account");
            let cleared = orch
                .account_clear_cooldown(agent, account.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "agent": agent.as_str(),
                        "account": account.as_deref().unwrap_or("all"),
                        "cleared": cleared,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Cleared cooldown for agent={} target={} count={cleared}",
                    agent.as_str(),
                    account.as_deref().unwrap_or("all")
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown account subcommand '{other}' (expected: add, list, select, clear-cooldown, rm)"
        )),
    }
}

pub fn handle_code(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    validate_flags(
        args,
        &["--dry-run", "--confirm-owner", "--json"],
        &[
            "--agent",
            "--model",
            "--account",
            "--workspace",
            "--bot",
            "--thinking",
            "--profile",
            "--timeout-secs",
            "--parent-task",
            "--claude-config-dir",
        ],
    )?;
    let pos = positionals(args);
    if pos.is_empty() {
        return Err(
            "usage: jeo-bot code \"<prompt>\" [--agent <agy|claude|codex|jeo>] [--model <id>] [--account <id|label|system>] [--workspace <dir>] [--bot <slug>] [--thinking <lvl>] [--dry-run] [--confirm-owner] [--json]"
                .to_string(),
        );
    }
    let prompt = pos.join(" ");
    let agent = flag_value(args, "--agent")
        .map(|s| validate_cli_agent_name(&s).map_err(|e| e.to_string()))
        .transpose()?;
    let model = flag_value(args, "--model")
        .map(|s| validate_agent_model_id(&s).map_err(|e| e.to_string()))
        .transpose()?;
    let workspace = flag_value(args, "--workspace")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let thinking = flag_value(args, "--thinking")
        .map(|s| ThinkingLevel::from_str(&s))
        .transpose()?;
    let profile = flag_value(args, "--profile")
        .map(|s| RouterProfile::from_str(&s))
        .transpose()?;
    let timeout_secs = flag_value(args, "--timeout-secs")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| "invalid --timeout-secs (expected positive integer)".to_string())
        })
        .transpose()?;
    let parent_task_id = flag_value(args, "--parent-task")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| "invalid --parent-task (expected integer task id)".to_string())
        })
        .transpose()?;

    let res = orch
        .run_coding_agent_task(
            &prompt,
            &CodingTaskOptions {
                agent,
                model,
                managed_account: flag_value(args, "--account"),
                workspace,
                bot_slug: flag_value(args, "--bot"),
                thinking,
                profile,
                timeout_secs,
                parent_task_id,
                dry_run: has_flag(args, "--dry-run"),
                confirm_owner: has_flag(args, "--confirm-owner"),
                http_origin: false,
                claude_config_dir: flag_value(args, "--claude-config-dir"),
                history: Vec::new(),
                persistent_session: false,
                resume_session_id: None,
                resume_rules_preamble: None,
                resume_recalled_context: None,
                skip_plugin_turn_hooks: false,
            },
        )
        .map_err(|e| e.to_string())?;

    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    } else if res.needs_confirm {
        for w in &res.warnings {
            eprintln!("warning: {w}");
        }
        println!(
            "Confirmation required for {} ({}) in {}",
            res.plan.provider,
            res.plan.model,
            redact_workspace_display(&res.plan.workspace)
        );
        if let Some(tid) = res.task_id {
            println!("Created NeedsConfirm task #{tid} (confirm via `jeo-bot tasks confirm {tid} 1` or re-run with --confirm-owner)");
        } else {
            println!("Re-run with --confirm-owner to execute, or --dry-run to preview.");
        }
    } else {
        for w in &res.warnings {
            eprintln!("warning: {w}");
        }
        println!("{}", res.output);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_and_code_reject_unknown_flags() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-cli-auth-test-{}", std::process::id()));
        let home = jeo_bot_store::BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        let s = |xs: &[&str]| xs.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert!(handle_auth(&orch, &s(&["status", "--bogus"])).is_err());
        assert!(handle_auth(&orch, &s(&["models", "--bogus"])).is_err());
        assert!(handle_auth(&orch, &s(&["select", "--agent", "--evil"])).is_err());
        assert!(handle_auth(&orch, &s(&["unknown-sub"])).is_err());
        assert!(handle_code(&orch, &s(&["fix bug", "--bogus"])).is_err());
        assert!(handle_code(&orch, &s(&[])).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
