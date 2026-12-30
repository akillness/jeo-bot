//! Wave 3 CLI handlers:
//! - `jeo-bot plugin list|install|inspect|reverify|enable|disable|revoke|remove|doctor|hook|extensions|killlist [--json]`
//! - `jeo-bot mcp serve (--stdio | --http <addr> (--token <tok> | --token-env <VAR>)) [--allow-writes]`
//! - `jeo-bot bot tools list|add|rm|connect|revoke [--bot <slug>] [--json]`
//! - `jeo-bot bot set-provider <bot> --provider <p> [--model <m>] [--account <a>] [--json]`
//! - `jeo-bot skills|skill list|get|sync|unsync ...`
//! - `jeo-bot session list|start|send|show|resume|fork|compact|stop ...`

use crate::{flag_value, flag_values, has_flag, positionals, validate_flags};
use jeo_bot_bots::{BotOrchestrator, SessionSendRequest, SessionStartRequest};
use jeo_bot_kg::{
    get_standalone_skill, list_standalone_skills, sync_standalone_skills, unsync_standalone_skills,
    FanoutMode, FanoutSyncOptions,
};
use jeo_bot_mcp::{
    bot_tools_add, bot_tools_connect, bot_tools_list, bot_tools_revoke, bot_tools_rm,
    serve_mcp_http, serve_mcp_stdio, BotToolAddRequest, MacOsKeychain, McpServerOptions,
};
use jeo_bot_plugins::{killlist_exists, load_killlist, PluginHost};
use jeo_bot_store::BotHome;
use jeo_bot_types::{PluginHookEvent, ProviderSessionState};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

fn read_prompt_or_file(args: &[String]) -> Result<Option<String>, String> {
    let p = flag_value(args, "--prompt");
    let pf = flag_value(args, "--prompt-file");
    match (p, pf) {
        (Some(_), Some(_)) => Err("pass only one of --prompt or --prompt-file".into()),
        (Some(s), None) => Ok(Some(s)),
        (None, Some(path)) => {
            let content = fs::read_to_string(&path)
                .map_err(|e| format!("failed to read --prompt-file '{path}': {e}"))?;
            Ok(Some(content))
        }
        (None, None) => Ok(None),
    }
}

fn dispatch_skill_route_hook(home: &BotHome, payload: Value) -> Result<(), String> {
    let phost = PluginHost::new(home.clone());
    let hk = phost
        .dispatch_hook(PluginHookEvent::OnSkillRoute, payload)
        .map_err(|e| e.to_string())?;
    if !hk.allowed {
        let reason = hk
            .outcomes
            .iter()
            .find_map(|o| o.reason.clone())
            .unwrap_or_else(|| "denied by plugin on_skill_route hook".to_string());
        return Err(format!("skill route blocked: {reason}"));
    }
    Ok(())
}

pub(crate) fn handle_plugin(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    let host = PluginHost::new(home.clone());
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &[])?;
            let plugins = host.list().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "plugins": plugins })).unwrap()
                );
            } else if plugins.is_empty() {
                println!("No plugins installed.");
            } else {
                for p in plugins {
                    println!(
                        "{:<24} v{:<8} tier={:<14} state={}",
                        p.plugin_key, p.version, p.execution_tier, p.state
                    );
                }
            }
            Ok(())
        }
        "install" => {
            let pos = positionals(rest);
            let src = pos
                .first()
                .ok_or_else(|| "usage: jeo-bot plugin install <dir> [--json]".to_string())?;
            validate_flags(rest, &["--json"], &[])?;
            let rec = host
                .install(std::path::Path::new(src))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!(
                    "Installed plugin {} v{} (tier={}, state={}, sha256={})",
                    rec.plugin_key,
                    rec.version,
                    rec.execution_tier,
                    rec.state,
                    &rec.content_sha256[..rec.content_sha256.len().min(12)]
                );
            }
            Ok(())
        }
        "inspect" => {
            let pos = positionals(rest);
            let key = pos
                .first()
                .ok_or_else(|| "usage: jeo-bot plugin inspect <publisher.id> [--json]".to_string())?;
            validate_flags(rest, &["--json"], &[])?;
            let view = host.inspect(key).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&view).unwrap());
            } else {
                println!(
                    "{} v{} state={} lock_verified={} on_killlist={}",
                    view.record.plugin_key,
                    view.record.version,
                    view.record.state,
                    view.lock_verified,
                    view.on_killlist
                );
                if let Some(d) = view.detail {
                    println!("Detail: {d}");
                }
            }
            Ok(())
        }
        "reverify" => {
            let pos = positionals(rest);
            let key = pos.first().ok_or_else(|| {
                "usage: jeo-bot plugin reverify <publisher.id> [--json]".to_string()
            })?;
            validate_flags(rest, &["--json"], &[])?;
            let rec = host.reverify(key).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!("Re-verified plugin {} (state={})", rec.plugin_key, rec.state);
            }
            Ok(())
        }
        "enable" => {
            let pos = positionals(rest);
            let key = pos
                .first()
                .ok_or_else(|| "usage: jeo-bot plugin enable <publisher.id> [--json]".to_string())?;
            validate_flags(rest, &["--json"], &[])?;
            let rec = host.enable(key).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!("Enabled plugin {} (state={})", rec.plugin_key, rec.state);
            }
            Ok(())
        }
        "disable" => {
            let pos = positionals(rest);
            let key = pos
                .first()
                .ok_or_else(|| "usage: jeo-bot plugin disable <publisher.id> [--json]".to_string())?;
            validate_flags(rest, &["--json"], &[])?;
            let rec = host.disable(key).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!("Disabled plugin {} (state={})", rec.plugin_key, rec.state);
            }
            Ok(())
        }
        "revoke" => {
            let pos = positionals(rest);
            let key = pos.first().ok_or_else(|| {
                "usage: jeo-bot plugin revoke <publisher.id> [--reason <r>] [--json]".to_string()
            })?;
            validate_flags(rest, &["--json"], &["--reason"])?;
            let reason = flag_value(rest, "--reason").unwrap_or_else(|| "revoked via CLI".into());
            let rec = host.revoke(key, &reason).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!("Revoked plugin {} (reason={})", rec.plugin_key, reason);
            }
            Ok(())
        }
        "remove" | "rm" => {
            let pos = positionals(rest);
            let key = pos
                .first()
                .ok_or_else(|| "usage: jeo-bot plugin remove <publisher.id> [--json]".to_string())?;
            validate_flags(rest, &["--json"], &[])?;
            let removed = host.remove(key).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "removed": removed, "plugin_key": key }))
                        .unwrap()
                );
            } else {
                println!("Removed plugin '{key}' (deleted={removed}).");
            }
            Ok(())
        }
        "doctor" => {
            validate_flags(rest, &["--json"], &[])?;
            let rep = host.doctor().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Plugins doctor: total={} healthy={} quarantined={} revoked={} killlist_fresh={} killlist_count={}",
                    rep.total,
                    rep.healthy,
                    rep.quarantined,
                    rep.revoked,
                    rep.killlist_fresh,
                    rep.killlist_count
                );
                for issue in rep.issues {
                    println!("  - {issue}");
                }
            }
            Ok(())
        }
        "extensions" => {
            validate_flags(rest, &["--json"], &[])?;
            let catalog = host.collect_active_extensions().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&catalog).unwrap());
            } else {
                println!(
                    "Active extensions: harnesses={} skills={} task_sources={} connections={} sidebar_cards={} jev_policies={}",
                    catalog.agent_harnesses.len(),
                    catalog.skills.len(),
                    catalog.task_sources.len(),
                    catalog.connections.len(),
                    catalog.sidebar_cards.len(),
                    catalog.jev_policies.len(),
                );
            }
            Ok(())
        }
        "killlist" => handle_plugin_killlist(home, &host, rest),
        "hook" => {
            validate_flags(rest, &["--json"], &["--event", "--payload-json"])?;
            let ev_s = flag_value(rest, "--event")
                .ok_or_else(|| "usage: jeo-bot plugin hook --event <event> [--payload-json <json>] [--json]".to_string())?;
            let event = PluginHookEvent::from_str(&ev_s)?;
            let payload: Value = match flag_value(rest, "--payload-json") {
                Some(raw) => serde_json::from_str(&raw).map_err(|e| format!("invalid --payload-json: {e}"))?,
                None => json!({}),
            };
            let rep = host.dispatch_hook(event, payload).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!("Hook {} allowed={} outcomes={}", event, rep.allowed, rep.outcomes.len());
            }
            if !rep.allowed {
                return Err(format!("plugin hook '{event}' denied"));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown plugin subcommand '{other}' (expected: list, install, inspect, reverify, enable, disable, revoke, remove, doctor, extensions, killlist, hook)"
        )),
    }
}

fn handle_plugin_killlist(
    home: &BotHome,
    host: &PluginHost,
    args: &[String],
) -> Result<(), String> {
    let action = args.first().map(String::as_str).unwrap_or("show");
    let rest = if args.is_empty() { args } else { &args[1..] };
    validate_flags(rest, &["--json"], &[])?;
    match action {
        "show" | "status" => {
            let exists = killlist_exists(home);
            let cache = load_killlist(home).map_err(|e| e.to_string())?;
            let fresh = !exists || cache.local_only || cache.is_fresh();
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "exists": exists,
                        "fresh": fresh,
                        "local_only": cache.local_only,
                        "fetched_at": cache.fetched_at,
                        "revoked": cache.revoked,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Kill-list: exists={} fresh={} local_only={} fetched_at={} revoked={}",
                    exists,
                    fresh,
                    cache.local_only,
                    if cache.fetched_at.is_empty() {
                        "-"
                    } else {
                        &cache.fetched_at
                    },
                    cache.revoked.len()
                );
            }
            Ok(())
        }
        "refresh" => {
            let cache = host.refresh_killlist().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "fresh": cache.is_fresh(),
                        "fetched_at": cache.fetched_at,
                        "revoked_count": cache.revoked.len(),
                        "revoked": cache.revoked,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Refreshed kill-list cache (fetched_at={}, revoked={}).",
                    cache.fetched_at,
                    cache.revoked.len()
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown plugin killlist subcommand '{other}' (expected: show, refresh)"
        )),
    }
}

pub(crate) fn handle_mcp_serve(home: &BotHome, rest: &[String]) -> Result<(), String> {
    validate_flags(
        rest,
        &["--stdio", "--allow-writes", "--read-only"],
        &["--http", "--token", "--token-env"],
    )?;
    let flag_allow = has_flag(rest, "--allow-writes");
    let flag_ro = has_flag(rest, "--read-only");
    if flag_allow && flag_ro {
        return Err("--allow-writes and --read-only are mutually exclusive".to_string());
    }
    let use_stdio = has_flag(rest, "--stdio");
    let http_addr = flag_value(rest, "--http");
    let allow_writes = if flag_allow {
        true
    } else if flag_ro {
        false
    } else {
        jeo_bot_mcp::server::load_mcp_server_allow_writes(home)
    };
    let opts = McpServerOptions { allow_writes };
    match (use_stdio, http_addr) {
        (true, None) => serve_mcp_stdio(home, &opts).map_err(|e| e.to_string()),
        (false, Some(addr)) => {
            let tok = if let Some(t) = flag_value(rest, "--token") {
                t
            } else if let Some(var) = flag_value(rest, "--token-env") {
                std::env::var(&var)
                    .map_err(|_| format!("MCP bearer token env var '{var}' is not set"))?
            } else {
                return Err(
                    "mcp serve --http requires --token <tok> or --token-env <VAR>".to_string(),
                );
            };
            serve_mcp_http(home.clone(), &addr, tok, opts).map_err(|e| e.to_string())
        }
        _ => Err(
            "usage: jeo-bot mcp serve (--stdio | --http 127.0.0.1:<port> --token <tok>|--token-env <VAR>) [--allow-writes | --read-only]"
                .to_string(),
        ),
    }
}

pub(crate) fn handle_bot_tools(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let tools = bot_tools_list(home, bot.as_deref()).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "tools": tools })).unwrap()
                );
            } else if tools.is_empty() {
                println!("No dynamic bot MCP tools configured.");
            } else {
                for t in tools {
                    println!(
                        "{:<14} {:<16} {:<6} gen={} {}",
                        t.bot_slug, t.server_name, t.transport, t.revocation_generation, t.target
                    );
                }
            }
            Ok(())
        }
        "add" => {
            validate_flags(
                rest,
                &["--json"],
                &["--bot", "--url", "--cmd", "--arg", "--allow-tools"],
            )?;
            let pos = positionals(rest);
            let name = pos.first().ok_or_else(|| {
                "usage: jeo-bot bot tools add <name> --bot <slug> (--url <url> | --cmd <cmd>) [--json]"
                    .to_string()
            })?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "bot tools add requires --bot <slug>".to_string())?;
            let tools_allow = flag_value(rest, "--allow-tools").map(|s| {
                s.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            });
            let rec = bot_tools_add(
                home,
                &BotToolAddRequest {
                    bot_slug: bot,
                    server_name: name.clone(),
                    url: flag_value(rest, "--url"),
                    command: flag_value(rest, "--cmd"),
                    args: flag_values(rest, "--arg"),
                    tools_allow,
                    header_secret_refs: BTreeMap::new(),
                    env_refs: BTreeMap::new(),
                },
            )
            .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!(
                    "Added bot tool '{}' for bot '{}' ({})",
                    rec.server_name, rec.bot_slug, rec.transport
                );
            }
            Ok(())
        }
        "rm" | "remove" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let pos = positionals(rest);
            let name = pos.first().ok_or_else(|| {
                "usage: jeo-bot bot tools rm <name> --bot <slug> [--json]".to_string()
            })?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "bot tools rm requires --bot <slug>".to_string())?;
            let removed =
                bot_tools_rm(home, MacOsKeychain, &bot, name).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "removed": removed }))
                        .unwrap()
                );
            } else {
                println!("Removed bot tool '{name}' from bot '{bot}' (removed={removed}).");
            }
            Ok(())
        }
        "connect" => {
            validate_flags(rest, &["--repin", "--json"], &["--bot", "--secret-env"])?;
            let pos = positionals(rest);
            let name = pos.first().ok_or_else(|| {
                "usage: jeo-bot bot tools connect <name> --bot <slug> [--secret-env <VAR>] [--repin] [--json]"
                    .to_string()
            })?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "bot tools connect requires --bot <slug>".to_string())?;
            let secret = match flag_value(rest, "--secret-env") {
                Some(var) => Some(
                    std::env::var(&var)
                        .map_err(|_| format!("secret env var '{var}' is not set"))?,
                ),
                None => None,
            };
            let res = bot_tools_connect(
                home,
                MacOsKeychain,
                &bot,
                name,
                secret.as_deref(),
                has_flag(rest, "--repin"),
            )
            .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Connected '{}' for '{}' (pinned_tools={}, relay_grant={:?})",
                    name, bot, res.pinned_count, res.relay_grant_id
                );
            }
            Ok(())
        }
        "revoke" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let pos = positionals(rest);
            let name = pos.first().ok_or_else(|| {
                "usage: jeo-bot bot tools revoke <name> --bot <slug> [--json]".to_string()
            })?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "bot tools revoke requires --bot <slug>".to_string())?;
            let next_gen =
                bot_tools_revoke(home, MacOsKeychain, &bot, name).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bot": bot,
                        "server": name,
                        "revocation_generation": next_gen
                    }))
                    .unwrap()
                );
            } else {
                println!("Revoked relay grants for '{bot}/{name}' (generation={next_gen}).");
            }
            Ok(())
        }
        other => Err(format!(
            "unknown bot tools subcommand '{other}' (expected: list, add, rm, connect, revoke)"
        )),
    }
}

pub(crate) fn handle_bot_set_provider(
    orch: &BotOrchestrator,
    rest: &[String],
) -> Result<(), String> {
    validate_flags(rest, &["--json"], &["--provider", "--model", "--account"])?;
    let pos = positionals(rest);
    let slug = pos.first().ok_or_else(|| {
        "usage: jeo-bot bot set-provider <bot> --provider <p> [--model <m>] [--account <a>] [--json]"
            .to_string()
    })?;
    let provider = flag_value(rest, "--provider")
        .ok_or_else(|| "bot set-provider requires --provider <p>".to_string())?;
    let updated = orch
        .bot_set_provider(
            slug,
            &provider,
            flag_value(rest, "--model").as_deref(),
            flag_value(rest, "--account").as_deref(),
        )
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&updated).unwrap());
    } else {
        println!(
            "Updated bot '{}' target provider={:?} agent={:?} model={:?} account={:?}",
            updated.slug,
            updated.provider,
            updated.agent.map(|a| a.as_str()),
            updated.model,
            updated.managed_account
        );
    }
    Ok(())
}

pub(crate) fn handle_skills(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--bot", "--project"])?;
            let bot = flag_value(rest, "--bot");
            dispatch_skill_route_hook(home, json!({ "action": "list", "bot": bot }))?;
            let proj = flag_value(rest, "--project").map(PathBuf::from);
            let skills = list_standalone_skills(home, proj.as_deref(), bot.as_deref())
                .map_err(|e| e.to_string())?;
            let plugin_skills = PluginHost::new(home.clone())
                .collect_active_extensions()
                .map(|c| c.skills)
                .unwrap_or_default();
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "skills": skills,
                        "plugin_skills": plugin_skills
                    }))
                    .unwrap()
                );
            } else {
                for s in skills {
                    println!(
                        "{:<18} [{:<9}] toon={}B {}",
                        s.name, s.source, s.toon_bytes, s.description
                    );
                }
                for ps in plugin_skills {
                    let pname = ps
                        .spec
                        .get("name")
                        .or_else(|| ps.spec.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("plugin-skill");
                    println!("{:<18} [plugin:{}] contributed", pname, ps.plugin_key);
                }
            }
            Ok(())
        }
        "get" => {
            validate_flags(rest, &["--json"], &["--reference", "--project"])?;
            let pos = positionals(rest);
            let name = pos.first().ok_or_else(|| {
                "usage: jeo-bot skills get <name> [--reference <relpath>] [--json]".to_string()
            })?;
            let reference = flag_value(rest, "--reference");
            dispatch_skill_route_hook(
                home,
                json!({ "action": "get", "name": name, "reference": reference }),
            )?;
            let proj = flag_value(rest, "--project").map(PathBuf::from);
            let detail = get_standalone_skill(home, proj.as_deref(), name, reference.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!("{}", detail.content);
            }
            Ok(())
        }
        "sync" => {
            validate_flags(
                rest,
                &["--dry-run", "--force", "--json"],
                &["--targets", "--mode", "--target-root", "--project"],
            )?;
            let targets_raw = flag_value(rest, "--targets").ok_or_else(|| {
                "skills sync requires --targets <agents,claude,codex,...>".to_string()
            })?;
            let targets: Vec<String> = targets_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let mode = flag_value(rest, "--mode")
                .map(|s| FanoutMode::from_str(&s))
                .transpose()?
                .unwrap_or(FanoutMode::Symlink);
            let rep = sync_standalone_skills(
                home,
                &FanoutSyncOptions {
                    targets,
                    mode,
                    dry_run: has_flag(rest, "--dry-run"),
                    force: has_flag(rest, "--force"),
                    target_root: flag_value(rest, "--target-root").map(PathBuf::from),
                    project_dir: flag_value(rest, "--project").map(PathBuf::from),
                },
            )
            .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Skills sync (mode={}, dry_run={}): synced={} skipped_unmanaged={} backed_up={}",
                    rep.mode,
                    rep.dry_run,
                    rep.synced.len(),
                    rep.skipped_unmanaged.len(),
                    rep.backed_up.len()
                );
            }
            Ok(())
        }
        "unsync" => {
            validate_flags(rest, &["--json"], &["--targets"])?;
            let filter: Option<Vec<String>> = flag_value(rest, "--targets").map(|s| {
                s.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            });
            let rep =
                unsync_standalone_skills(home, filter.as_deref()).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Skills unsync: removed={} restored={} skipped_missing={} skipped_modified={}",
                    rep.removed.len(),
                    rep.restored.len(),
                    rep.skipped_missing.len(),
                    rep.skipped_modified.len()
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown skills subcommand '{other}' (expected: list, get, sync, unsync)"
        )),
    }
}

pub(crate) fn handle_session(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => handle_session_list(orch, rest),
        "start" => handle_session_start(orch, rest),
        "send" => handle_session_send(orch, rest),
        "show" => handle_session_show(orch, rest),
        "resume" => handle_session_resume(orch, rest),
        "fork" => handle_session_fork(orch, rest),
        "compact" => handle_session_compact(orch, rest),
        "stop" => handle_session_stop(orch, rest),
        other => Err(format!(
            "unknown session subcommand '{other}' (expected: list, start, send, show, resume, fork, compact, stop)"
        )),
    }
}

fn handle_session_list(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &["--bot", "--state"])?;
    let state = flag_value(rest, "--state")
        .map(|s| ProviderSessionState::from_str(&s))
        .transpose()?;
    let sessions = orch
        .session_list(flag_value(rest, "--bot").as_deref(), state, 100)
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "sessions": sessions })).unwrap()
        );
    } else if sessions.is_empty() {
        println!("No persistent sessions found.");
    } else {
        for s in sessions {
            println!(
                "{} bot=@{:<12} provider={:<10} state={:<9} turns={}",
                s.id, s.bot_slug, s.provider, s.state, s.turn_count
            );
        }
    }
    Ok(())
}

fn handle_session_start(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(
        rest,
        &["--confirm-owner", "--dry-run", "--json"],
        &[
            "--bot",
            "--provider",
            "--model",
            "--account",
            "--worktree",
            "--native-session-id",
            "--pinned-rule",
            "--prompt",
            "--prompt-file",
        ],
    )?;
    let bot_slug = flag_value(rest, "--bot")
        .ok_or_else(|| "session start requires --bot <slug>".to_string())?;
    let initial_prompt = read_prompt_or_file(rest)?;
    let detail = orch
        .session_start(&SessionStartRequest {
            bot_slug,
            provider: flag_value(rest, "--provider"),
            model: flag_value(rest, "--model"),
            account_id: flag_value(rest, "--account"),
            worktree_path: flag_value(rest, "--worktree"),
            native_session_id: flag_value(rest, "--native-session-id"),
            initial_prompt,
            pinned_rule: flag_value(rest, "--pinned-rule"),
            confirm_owner: has_flag(rest, "--confirm-owner"),
            dry_run: has_flag(rest, "--dry-run"),
        })
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&detail).unwrap());
    } else {
        println!(
            "Started session {} (bot=@{}, provider={}, native={}, turns={})",
            detail.session.id,
            detail.session.bot_slug,
            detail.session.provider,
            detail.session.native_session_id.as_deref().unwrap_or("-"),
            detail.session.turn_count
        );
    }
    Ok(())
}

fn handle_session_send(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(
        rest,
        &["--pinned", "--confirm-owner", "--dry-run", "--json"],
        &["--prompt", "--prompt-file"],
    )?;
    let pos = positionals(rest);
    let sid = pos.first().ok_or_else(|| {
        "usage: jeo-bot session send <session_id> (--prompt <text> | --prompt-file <path>) [--pinned] [--dry-run] [--json]"
            .to_string()
    })?;
    let prompt = read_prompt_or_file(rest)?
        .ok_or_else(|| "session send requires --prompt or --prompt-file".to_string())?;
    let res = orch
        .session_send(&SessionSendRequest {
            session_id: sid.clone(),
            prompt,
            pinned: has_flag(rest, "--pinned"),
            dispatch_id: None,
            confirm_owner: has_flag(rest, "--confirm-owner"),
            dry_run: has_flag(rest, "--dry-run"),
        })
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    } else {
        println!("{}", res.reply_text);
    }
    Ok(())
}

fn handle_session_show(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &[])?;
    let pos = positionals(rest);
    let sid = pos
        .first()
        .ok_or_else(|| "usage: jeo-bot session show <session_id> [--json]".to_string())?;
    let detail = orch.session_show(sid).map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&detail).unwrap());
    } else {
        println!(
            "{} bot=@{} provider={} state={} turns={} parent={:?}",
            detail.session.id,
            detail.session.bot_slug,
            detail.session.provider,
            detail.session.state,
            detail.session.turn_count,
            detail.session.parent_session_id
        );
        for t in detail.turns {
            let tag = if t.pinned {
                " [PINNED]"
            } else if t.compacted {
                " [COMPACTED]"
            } else {
                ""
            };
            println!("  #{}{tag} {}: {}", t.turn_index, t.role, t.content);
        }
    }
    Ok(())
}

fn handle_session_resume(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &[])?;
    let pos = positionals(rest);
    let sid = pos
        .first()
        .ok_or_else(|| "usage: jeo-bot session resume <session_id> [--json]".to_string())?;
    let rec = orch.session_resume(sid).map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&rec).unwrap());
    } else {
        println!("Resumed session {} (state={})", rec.id, rec.state);
    }
    Ok(())
}

fn handle_session_fork(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(
        rest,
        &["--dry-run", "--json"],
        &["--prompt", "--prompt-file"],
    )?;
    let pos = positionals(rest);
    let sid = pos.first().ok_or_else(|| {
        "usage: jeo-bot session fork <session_id> [--prompt <text>] [--dry-run] [--json]"
            .to_string()
    })?;
    let prompt = read_prompt_or_file(rest)?;
    let detail = orch
        .session_fork(sid, prompt.as_deref(), has_flag(rest, "--dry-run"))
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&detail).unwrap());
    } else {
        println!(
            "Forked session {} -> {} (turns={})",
            sid, detail.session.id, detail.session.turn_count
        );
    }
    Ok(())
}

fn handle_session_compact(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &["--keep"])?;
    let pos = positionals(rest);
    let sid = pos.first().ok_or_else(|| {
        "usage: jeo-bot session compact <session_id> [--keep <n>] [--json]".to_string()
    })?;
    let keep = flag_value(rest, "--keep")
        .map(|s| {
            s.parse::<usize>()
                .map_err(|_| format!("invalid --keep '{s}'"))
        })
        .transpose()?
        .unwrap_or(4);
    let rep = orch.session_compact(sid, keep).map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&rep).unwrap());
    } else {
        println!(
            "Compacted session {}: compacted={} pinned_preserved={} kept={} used_jev={}",
            rep.session.id,
            rep.compacted_turns,
            rep.pinned_preserved,
            rep.kept_turns,
            rep.used_jev_prune
        );
    }
    Ok(())
}

fn handle_session_stop(orch: &BotOrchestrator, rest: &[String]) -> Result<(), String> {
    validate_flags(rest, &["--json"], &[])?;
    let pos = positionals(rest);
    let sid = pos
        .first()
        .ok_or_else(|| "usage: jeo-bot session stop <session_id> [--json]".to_string())?;
    let rec = orch.session_stop(sid).map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&rec).unwrap());
    } else {
        println!("Stopped session {} (state={})", rec.id, rec.state);
    }
    Ok(())
}
