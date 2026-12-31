//! Wave 4 CLI handlers:
//! - `jeo-bot connector list|add|remove|status|test|sync-skills [--json]`
//! - `jeo-bot webhooks list|create|update|rotate|pause|resume|delete|calls|check [--json]` (never prints URL or secret)
//! - `jeo-bot bot reply ...` / `jeo-bot bot leave-thread ...`
//! - `jeo-bot bot look-around show|set|run ...` / `jeo-bot bot suggestions list|accept|dismiss ...`
//! - `jeo-bot bot memory tidy-up|history|undo|forget|journal ...` (also aliased under `jeo-bot memory`)
//! - `jeo-bot bot new-chat ...` / `jeo-bot bot chats ...`
//! - `jeo-bot bot visual save|list|render ...`
//! - `jeo-bot slack post ...` / `jeo-bot linear ...` / `jeo-bot google ...` / `jeo-bot telegram ...`

use crate::{flag_value, flag_values, has_flag, positionals, validate_flags};
use jeo_bot_bots::{BotOrchestrator, BotReplyRequest, ConnectorAddRequest, WebhookCreateRequest};
use jeo_bot_policy::GoogleTriggerFilter;
use jeo_bot_types::{
    BotSuggestionStatus, ConnectorKind, LookAroundCadence, WebhookAdapter, WebhookHookState,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::str::FromStr;

fn split_csv(s: Option<String>) -> Vec<String> {
    s.map(|raw| {
        raw.split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

fn read_card_json(args: &[String]) -> Result<Option<Value>, String> {
    let Some(path) = flag_value(args, "--card-file") else {
        return Ok(None);
    };
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("failed to read --card-file '{path}': {e}"))?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("invalid JSON in --card-file '{path}': {e}"))?;
    Ok(Some(val))
}

fn read_secret_input(args: &[String]) -> Result<Option<String>, String> {
    let env_name = flag_value(args, "--secret-env");
    let use_stdin = has_flag(args, "--secret-stdin");
    if env_name.is_some() && use_stdin {
        return Err("pass only one of --secret-env or --secret-stdin".into());
    }
    if let Some(var) = env_name {
        let val = std::env::var(&var).map_err(|_| format!("env var '{var}' is not set"))?;
        if val.trim().is_empty() {
            return Err(format!("env var '{var}' is empty"));
        }
        return Ok(Some(val.trim().to_string()));
    }
    if use_stdin {
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed to read --secret-stdin: {e}"))?;
        let trimmed = buf.trim();
        if trimmed.is_empty() {
            return Err("stdin secret must not be empty".into());
        }
        return Ok(Some(trimmed.to_string()));
    }
    Ok(None)
}

fn parse_headers_json(raw: Option<String>) -> Result<BTreeMap<String, String>, String> {
    let Some(s) = raw else {
        return Ok(BTreeMap::new());
    };
    let val: Value =
        serde_json::from_str(&s).map_err(|e| format!("invalid --headers-json: {e}"))?;
    let obj = val
        .as_object()
        .ok_or_else(|| "--headers-json must be a JSON object".to_string())?;
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        if let Some(sv) = v.as_str() {
            out.insert(k.clone(), sv.to_string());
        } else {
            out.insert(k.clone(), v.to_string());
        }
    }
    Ok(out)
}

pub(crate) fn handle_connector(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--bot", "--kind"])?;
            let bot = flag_value(rest, "--bot");
            let kind = flag_value(rest, "--kind")
                .map(|s| ConnectorKind::from_str(&s))
                .transpose()?;
            let bindings = orch
                .connector_list(bot.as_deref(), kind)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "bindings": bindings })).unwrap()
                );
            } else if bindings.is_empty() {
                println!("No connectors configured.");
            } else {
                for b in bindings {
                    println!(
                        "{:<14} {:<10} ws={:<20} enabled={} members={} google={}",
                        b.bot_slug,
                        b.kind,
                        b.workspace_id,
                        b.enabled,
                        b.members.len(),
                        b.google_enabled
                    );
                }
            }
            Ok(())
        }
        "add" => {
            validate_flags(
                rest,
                &["--google-enabled", "--no-mentions-known", "--json"],
                &[
                    "--bot",
                    "--kind",
                    "--workspace",
                    "--workspace-id",
                    "--display-name",
                    "--token-env",
                    "--auth-mode",
                    "--members",
                    "--roles",
                    "--config-json",
                ],
            )?;
            let pos = positionals(rest);
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "usage: jeo-bot connector add --bot <slug> --kind <kind> --workspace <id> [--json]".to_string())?;
            let kind_s = flag_value(rest, "--kind")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| "missing --kind <github|slack|discord|telegram|linear|google|webhook>".to_string())?;
            let kind = ConnectorKind::from_str(&kind_s)?;
            let ws_id = flag_value(rest, "--workspace")
                .or_else(|| flag_value(rest, "--workspace-id"))
                .or_else(|| pos.get(1).cloned())
                .ok_or_else(|| "missing --workspace <id>".to_string())?;
            let (binding, skill) = orch
                .connector_add(&ConnectorAddRequest {
                    bot_slug: bot,
                    kind,
                    workspace_id: ws_id,
                    display_name: flag_value(rest, "--display-name"),
                    token_env: flag_value(rest, "--token-env"),
                    auth_mode: flag_value(rest, "--auth-mode"),
                    members: split_csv(flag_value(rest, "--members")),
                    allowed_role_ids: split_csv(flag_value(rest, "--roles")),
                    google_enabled: has_flag(rest, "--google-enabled"),
                    mentions_known: !has_flag(rest, "--no-mentions-known"),
                    config_json: flag_value(rest, "--config-json"),
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "binding": binding,
                        "bound_skill": skill,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Bound connector {} ({}) to @{}; skill={}",
                    binding.kind,
                    binding.workspace_id,
                    binding.bot_slug,
                    skill
                );
            }
            Ok(())
        }
        "remove" | "rm" => {
            validate_flags(
                rest,
                &["--json"],
                &["--bot", "--kind", "--workspace", "--workspace-id"],
            )?;
            let bot = flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            let kind_s =
                flag_value(rest, "--kind").ok_or_else(|| "missing --kind <kind>".to_string())?;
            let kind = ConnectorKind::from_str(&kind_s)?;
            let ws_id = flag_value(rest, "--workspace")
                .or_else(|| flag_value(rest, "--workspace-id"))
                .ok_or_else(|| "missing --workspace <id>".to_string())?;
            let (removed, skill_unbound) = orch
                .connector_remove(&bot, kind, &ws_id)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "removed": removed,
                        "skill_unbound": skill_unbound,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Removed connector {} ({}) from @{} (removed={}, skill_unbound={})",
                    kind, ws_id, bot, removed, skill_unbound
                );
            }
            Ok(())
        }
        "status" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let report = orch
                .connector_status(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!(
                    "Connectors: total={} enabled={} active=[{}] outbox_pending={} outbox_quarantined={}",
                    report.total_bindings,
                    report.enabled_bindings,
                    report.active_kinds.join(","),
                    report.outbox_pending,
                    report.outbox_quarantined
                );
                println!("Blast radius: {}", report.security_model.blast_radius_note);
            }
            Ok(())
        }
        "test" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &["--bot", "--kind", "--workspace", "--workspace-id"],
            )?;
            let bot = flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            let kind_s =
                flag_value(rest, "--kind").ok_or_else(|| "missing --kind <kind>".to_string())?;
            let kind = ConnectorKind::from_str(&kind_s)?;
            let ws_id = flag_value(rest, "--workspace")
                .or_else(|| flag_value(rest, "--workspace-id"))
                .ok_or_else(|| "missing --workspace <id>".to_string())?;
            let res = orch
                .connector_test(&bot, kind, &ws_id, has_flag(rest, "--dry-run"))
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        "sync-skills" => {
            validate_flags(rest, &["--json"], &[])?;
            let rep = orch.connector_sync_skills().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Synced connector skills: bound={:?} unbound={:?}",
                    rep.bound, rep.unbound
                );
            }
            Ok(())
        }
        "drain-outbox" => {
            validate_flags(rest, &["--dry-run", "--json"], &["--limit"])?;
            let limit = flag_value(rest, "--limit")
                .map(|s| s.parse::<usize>().map_err(|_| format!("invalid --limit '{s}'")))
                .transpose()?
                .unwrap_or(50);
            let rep = orch
                .drain_connector_outbox(limit, has_flag(rest, "--dry-run"))
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            Ok(())
        }
        "check-access" => {
            validate_flags(
                rest,
                &["--json"],
                &["--bot", "--kind", "--workspace", "--requester", "--roles", "--text"],
            )?;
            let bot = flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            let kind_s = flag_value(rest, "--kind").ok_or_else(|| "missing --kind <kind>".to_string())?;
            let kind = ConnectorKind::from_str(&kind_s)?;
            let req_id = flag_value(rest, "--requester").unwrap_or_default();
            let roles = split_csv(flag_value(rest, "--roles"));
            let ws = flag_value(rest, "--workspace");
            let txt = flag_value(rest, "--text").unwrap_or_default();
            let decision = orch
                .enforce_who_can_ask(&bot, kind, ws.as_deref(), &req_id, &roles, &txt)
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "allowed": decision.is_allowed(),
                    "decision": decision,
                }))
                .unwrap()
            );
            Ok(())
        }
        "offer" => crate::wave5b::handle_connector_offer(orch, rest),
        "canva" => crate::wave5b::handle_canva_setup(orch, rest),
        other => Err(format!(
            "unknown connector subcommand '{other}' (expected: list, add, remove, status, test, sync-skills, drain-outbox, check-access, offer, canva)"
        )),
    }
}

pub(crate) fn handle_webhooks(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let hooks = orch
                .webhook_list(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                // WebhookHookRecord omits secret keys and webhook URLs by design.
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "hooks": hooks })).unwrap()
                );
            } else if hooks.is_empty() {
                println!("No webhooks registered.");
            } else {
                for h in hooks {
                    println!(
                        "{:<18} @{:<12} {:<10} state={:<7} rev={} epoch={} gen={} cap={}/h",
                        h.hook_id,
                        h.bot_slug,
                        h.adapter,
                        h.state.as_str(),
                        h.rev,
                        h.epoch,
                        h.key_generation,
                        h.hourly_cap
                    );
                }
            }
            Ok(())
        }
        "create" => {
            validate_flags(
                rest,
                &["--secret-stdin", "--reveal-once", "--json"],
                &["--bot", "--name", "--adapter", "--rule", "--hourly-cap", "--secret-env"],
            )?;
            let bot = flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            let name =
                flag_value(rest, "--name").ok_or_else(|| "missing --name <label>".to_string())?;
            let adapter =
                WebhookAdapter::from_str(&flag_value(rest, "--adapter").unwrap_or_else(|| "standard".into()))?;
            let hourly_cap = flag_value(rest, "--hourly-cap")
                .map(|s| {
                    s.parse::<u32>()
                        .map_err(|_| format!("invalid --hourly-cap '{s}'"))
                })
                .transpose()?;
            let secret_override = read_secret_input(rest)?;
            let hook = orch
                .webhook_create(&WebhookCreateRequest {
                    bot_slug: bot,
                    name,
                    adapter,
                    rule_spec: flag_value(rest, "--rule"),
                    hourly_cap,
                    secret_override,
                })
                .map_err(|e| e.to_string())?;
            let revealed = if has_flag(rest, "--reveal-once") {
                Some(orch.webhook_reveal_once(&hook.hook_id).map_err(|e| e.to_string())?)
            } else {
                None
            };
            // NEVER print webhook URL or secret key unless explicit `--reveal-once` was passed.
            if has_flag(rest, "--json") {
                let mut obj = json!({ "ok": true, "hook": hook });
                if let Some(r) = revealed {
                    obj["reveal_once"] = serde_json::to_value(r).unwrap();
                }
                println!("{}", serde_json::to_string_pretty(&obj).unwrap());
            } else if let Some(r) = revealed {
                println!(
                    "Created webhook '{}' (adapter={}, state={}, rev={}, epoch={}, key_generation={}).\nOne-time ingress_path={} secret={} (stored at {})",
                    hook.hook_id, hook.adapter, hook.state.as_str(), hook.rev, hook.epoch, hook.key_generation,
                    r.ingress_path, r.secret, r.secret_store
                );
            } else {
                println!(
                    "Created webhook '{}' (adapter={}, state={}, rev={}, epoch={}, key_generation={}). Secret and URL withheld (use `jeo-bot webhooks reveal {}` once or inspect $JEO_BOT_HOME/webhook-secrets.json).",
                    hook.hook_id, hook.adapter, hook.state.as_str(), hook.rev, hook.epoch, hook.key_generation, hook.hook_id
                );
            }
            Ok(())
        }
        "update" => {
            validate_flags(rest, &["--json"], &["--hook", "--rule"])?;
            let pos = positionals(rest);
            let hook_id = flag_value(rest, "--hook")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| "usage: jeo-bot webhooks update <hook_id> --rule <rule> [--json]".to_string())?;
            let rule =
                flag_value(rest, "--rule").ok_or_else(|| "missing --rule <rule_spec>".to_string())?;
            let hook = orch
                .webhook_update_rule(&hook_id, &rule)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "hook": hook })).unwrap()
                );
            } else {
                println!(
                    "Updated webhook '{}' rule (rev={}, epoch={}).",
                    hook.hook_id, hook.rev, hook.epoch
                );
            }
            Ok(())
        }
        "rotate" => {
            validate_flags(
                rest,
                &["--stop-now", "--secret-stdin", "--reveal-once", "--json"],
                &["--hook", "--grace-secs", "--secret-env"],
            )?;
            let pos = positionals(rest);
            let hook_id = flag_value(rest, "--hook")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| "usage: jeo-bot webhooks rotate <hook_id> [--grace-secs <n>] [--stop-now] [--secret-env <VAR> | --secret-stdin] [--reveal-once] [--json]".to_string())?;
            let grace_secs = flag_value(rest, "--grace-secs")
                .map(|s| {
                    s.parse::<i64>()
                        .map_err(|_| format!("invalid --grace-secs '{s}'"))
                })
                .transpose()?
                .unwrap_or(3600);
            let stop_now = has_flag(rest, "--stop-now");
            let new_secret = read_secret_input(rest)?;
            let hook = orch
                .webhook_rotate(&hook_id, grace_secs, stop_now, new_secret.as_deref())
                .map_err(|e| e.to_string())?;
            let revealed = if has_flag(rest, "--reveal-once") {
                Some(orch.webhook_reveal_once(&hook.hook_id).map_err(|e| e.to_string())?)
            } else {
                None
            };
            // NEVER print rotated secret or URL unless explicit `--reveal-once` was passed.
            if has_flag(rest, "--json") {
                let mut obj = json!({ "ok": true, "hook": hook });
                if let Some(r) = revealed {
                    obj["reveal_once"] = serde_json::to_value(r).unwrap();
                }
                println!("{}", serde_json::to_string_pretty(&obj).unwrap());
            } else if let Some(r) = revealed {
                println!(
                    "Rotated webhook '{}' key (key_generation={}, epoch={}, stop_now={}).\nOne-time ingress_path={} secret={} (stored at {})",
                    hook.hook_id, hook.key_generation, hook.epoch, stop_now,
                    r.ingress_path, r.secret, r.secret_store
                );
            } else {
                println!(
                    "Rotated webhook '{}' key (key_generation={}, epoch={}, stop_now={}). Secret withheld (stored at $JEO_BOT_HOME/webhook-secrets.json).",
                    hook.hook_id, hook.key_generation, hook.epoch, stop_now
                );
            }
            Ok(())
        }
        "reveal" => {
            validate_flags(rest, &["--json"], &["--hook"])?;
            let pos = positionals(rest);
            let hook_id = flag_value(rest, "--hook")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| "usage: jeo-bot webhooks reveal <hook_id> [--json]".to_string())?;
            let rev = orch.webhook_reveal_once(&hook_id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rev).unwrap());
            } else {
                println!(
                    "Webhook '{}' one-time reveal (key_generation={}):\ningress_path={}\nsecret={}\nsecret_store={}",
                    rev.hook_id, rev.key_generation, rev.ingress_path, rev.secret, rev.secret_store
                );
            }
            Ok(())
        }
        "drain" => {
            validate_flags(rest, &["--dry-run", "--json"], &[])?;
            let rep = orch
                .webhook_sync_and_drain_calls(None, has_flag(rest, "--dry-run"))
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            Ok(())
        }
        "pause" | "resume" | "delete" => {
            validate_flags(rest, &["--json"], &["--hook"])?;
            let pos = positionals(rest);
            let hook_id = flag_value(rest, "--hook")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| format!("usage: jeo-bot webhooks {sub} <hook_id> [--json]"))?;
            let next = match sub {
                "pause" => WebhookHookState::Paused,
                "resume" => WebhookHookState::Live,
                _ => WebhookHookState::Deleted,
            };
            let hook = orch
                .webhook_set_state(&hook_id, next)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "hook": hook })).unwrap()
                );
            } else {
                println!(
                    "Webhook '{}' -> state={} epoch={}",
                    hook.hook_id, hook.state.as_str(), hook.epoch
                );
            }
            Ok(())
        }
        "calls" => {
            validate_flags(rest, &["--json"], &["--hook", "--limit"])?;
            let hook = flag_value(rest, "--hook");
            let limit = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(50);
            let calls = orch
                .webhook_calls(hook.as_deref(), limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "calls": calls })).unwrap()
                );
            } else if calls.is_empty() {
                println!("No webhook calls recorded.");
            } else {
                for c in calls {
                    println!(
                        "{:<18} hook={:<16} state={:<16} epoch={} {}",
                        c.call_id,
                        c.hook_id,
                        c.state,
                        c.epoch,
                        c.subject.as_deref().unwrap_or("")
                    );
                }
            }
            Ok(())
        }
        "check" => {
            validate_flags(
                rest,
                &["--json"],
                &["--rule", "--payload-json", "--payload-file", "--headers-json"],
            )?;
            let rule =
                flag_value(rest, "--rule").ok_or_else(|| "missing --rule <rule_spec>".to_string())?;
            let payload_raw = match (
                flag_value(rest, "--payload-json"),
                flag_value(rest, "--payload-file"),
            ) {
                (Some(_), Some(_)) => {
                    return Err("pass only one of --payload-json or --payload-file".into());
                }
                (Some(s), None) => s,
                (None, Some(path)) => fs::read_to_string(&path)
                    .map_err(|e| format!("failed to read --payload-file '{path}': {e}"))?,
                (None, None) => "{}".to_string(),
            };
            let payload: Value = serde_json::from_str(&payload_raw)
                .map_err(|e| format!("invalid payload JSON: {e}"))?;
            let headers = parse_headers_json(flag_value(rest, "--headers-json"))?;
            let res = orch
                .webhook_check(&rule, &headers, &payload)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown webhooks subcommand '{other}' (expected: list, create, update, rotate, reveal, drain, pause, resume, delete, calls, check)"
        )),
    }
}

pub(crate) fn handle_bot_reply(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    validate_flags(
        args,
        &[
            "--non-owner",
            "--via-external-owner-tool",
            "--dry-run",
            "--json",
        ],
        &[
            "--bot",
            "--source",
            "--external-id",
            "--message",
            "--card-file",
            "--waking-source",
            "--waking-thread",
            "--workspace",
            "--requester",
        ],
    )?;
    let bot = flag_value(args, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
    let source =
        flag_value(args, "--source").ok_or_else(|| "missing --source <kind>".to_string())?;
    let external_id = flag_value(args, "--external-id")
        .ok_or_else(|| "missing --external-id <thread_or_channel_id>".to_string())?;
    let card = read_card_json(args)?;
    let res = orch
        .bot_reply(&BotReplyRequest {
            bot_slug: bot,
            source,
            external_id,
            waking_source: flag_value(args, "--waking-source"),
            waking_thread_id: flag_value(args, "--waking-thread"),
            workspace_id: flag_value(args, "--workspace"),
            message: flag_value(args, "--message"),
            card,
            requester_is_owner: !has_flag(args, "--non-owner"),
            requester_name: flag_value(args, "--requester"),
            via_external_owner_tool: has_flag(args, "--via-external-owner-tool"),
            dry_run: has_flag(args, "--dry-run"),
        })
        .map_err(|e| e.to_string())?;
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    } else {
        let verb = match res.status.as_str() {
            "delivered" => "Replied",
            "dry_run" => "Dry-run reply",
            "queued" => "Queued reply",
            other => other,
        };
        println!(
            "{verb} as {} (status={}, outbox={}, dry_run={}): {}",
            res.identity, res.status, res.outbox_id, res.dry_run, res.text
        );
    }
    Ok(())
}

pub(crate) fn handle_bot_leave_thread(
    orch: &BotOrchestrator,
    args: &[String],
) -> Result<(), String> {
    // H6: Removed caller-forged `--turn-journal-json` and `--mentions-known` overrides.
    // Authority is resolved strictly from the server-side SQLite active turn journal & connector metadata.
    validate_flags(
        args,
        &["--json"],
        &[
            "--bot",
            "--source",
            "--external-id",
            "--workspace",
            "--leave-line",
        ],
    )?;
    let bot = flag_value(args, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
    let source =
        flag_value(args, "--source").ok_or_else(|| "missing --source <kind>".to_string())?;
    let external_id = flag_value(args, "--external-id")
        .ok_or_else(|| "missing --external-id <thread_id>".to_string())?;
    let res = orch
        .leave_thread_with_workspace(
            &bot,
            &source,
            &external_id,
            flag_value(args, "--leave-line").as_deref(),
            flag_value(args, "--workspace").as_deref(),
        )
        .map_err(|e| e.to_string())?;
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    } else {
        println!(
            "leave-thread verdict={:?} code={} muted={}",
            res.verdict, res.code, res.muted
        );
    }
    Ok(())
}

pub(crate) fn handle_bot_look_around(
    orch: &BotOrchestrator,
    args: &[String],
) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("show");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "show" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let pos = positionals(rest);
            let bot = flag_value(rest, "--bot")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| {
                    "usage: jeo-bot bot look-around show --bot <slug> [--json]".to_string()
                })?;
            let cfg = orch.look_around_show(&bot).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
            } else {
                println!(
                    "Look-around @{bot}: on={} every={} weekdays_only={} focus='{}' cmds={}",
                    cfg.on,
                    cfg.every.as_str(),
                    cfg.weekdays_only,
                    cfg.focus,
                    cfg.commands.len()
                );
            }
            Ok(())
        }
        "set" => {
            validate_flags(
                rest,
                &["--on", "--off", "--weekdays-only", "--all-days", "--json"],
                &["--bot", "--every", "--focus", "--cmd"],
            )?;
            let bot =
                flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            let mut cfg = orch.look_around_show(&bot).map_err(|e| e.to_string())?;
            if has_flag(rest, "--on") {
                cfg.on = true;
            }
            if has_flag(rest, "--off") {
                cfg.on = false;
            }
            if has_flag(rest, "--weekdays-only") {
                cfg.weekdays_only = true;
            }
            if has_flag(rest, "--all-days") {
                cfg.weekdays_only = false;
            }
            if let Some(ev) = flag_value(rest, "--every") {
                cfg.every = LookAroundCadence::from_str(&ev)?;
            }
            if let Some(f) = flag_value(rest, "--focus") {
                cfg.focus = f;
            }
            let cmds = flag_values(rest, "--cmd");
            if !cmds.is_empty() {
                cfg.commands = cmds;
            }
            let saved = orch
                .look_around_set(&bot, &cfg)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&saved).unwrap());
            } else {
                println!(
                    "Saved look-around @{bot}: on={} every={} weekdays_only={} cmds={}",
                    saved.on,
                    saved.every.as_str(),
                    saved.weekdays_only,
                    saved.commands.len()
                );
            }
            Ok(())
        }
        "run" => {
            validate_flags(rest, &["--dry-run", "--json"], &["--bot", "--cmd"])?;
            let pos = positionals(rest);
            let bot = flag_value(rest, "--bot")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| "usage: jeo-bot bot look-around run --bot <slug> [--cmd <c>] [--dry-run] [--json]".to_string())?;
            let cmds = flag_values(rest, "--cmd");
            let rep = orch
                .look_around_run(&bot, &cmds, has_flag(rest, "--dry-run"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Look-around @{bot}: run={} refused={} suggestions={}",
                    rep.commands_run,
                    rep.commands_refused.len(),
                    rep.suggestions_created.len()
                );
                for r in rep.commands_refused {
                    println!("  refused: {r}");
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown look-around subcommand '{other}' (expected: show, set, run)"
        )),
    }
}

pub(crate) fn handle_bot_suggestions(
    orch: &BotOrchestrator,
    args: &[String],
) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--all", "--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let (shown, total) = orch
                .suggestions_list(bot.as_deref(), None, has_flag(rest, "--all"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "suggestions": shown, "total": total }))
                        .unwrap()
                );
            } else if shown.is_empty() {
                println!("No suggestions.");
            } else {
                for s in &shown {
                    println!(
                        "{:<14} @{:<10} [{:?}] {}",
                        s.id, s.bot_slug, s.status, s.title
                    );
                }
                if total > shown.len() {
                    println!(
                        "Showing {} of {total} suggestions (pass --all for more).",
                        shown.len()
                    );
                }
            }
            Ok(())
        }
        "accept" | "dismiss" => {
            validate_flags(rest, &["--json"], &["--id"])?;
            let pos = positionals(rest);
            let id = flag_value(rest, "--id")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| format!("usage: jeo-bot bot suggestions {sub} <id> [--json]"))?;
            let status = if sub == "accept" {
                BotSuggestionStatus::Accepted
            } else {
                BotSuggestionStatus::Dismissed
            };
            let updated = orch
                .suggestion_set_status(&id, status)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({ "ok": true, "id": id, "updated": updated })
                    )
                    .unwrap()
                );
            } else {
                println!("Suggestion '{id}' -> {sub} (updated={updated})");
            }
            Ok(())
        }
        other => Err(format!(
            "unknown suggestions subcommand '{other}' (expected: list, accept, dismiss)"
        )),
    }
}

pub(crate) fn handle_bot_memory(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("history");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "tidy-up-config" | "tidy-config" => {
            validate_flags(rest, &["--json"], &["--bot", "--cadence"])?;
            let bot = flag_value(rest, "--bot")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| {
                    "usage: jeo-bot bot memory tidy-up-config --bot <slug> [--cadence daily|weekly|off] [--json]".to_string()
                })?;
            let cadence = match flag_value(rest, "--cadence") {
                Some(c) => orch
                    .memory_tidy_up_config_set(&bot, &c)
                    .map_err(|e| e.to_string())?,
                None => orch
                    .memory_tidy_up_config_show(&bot)
                    .map_err(|e| e.to_string())?,
            };
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({ "ok": true, "bot_slug": bot, "cadence": cadence })
                    )
                    .unwrap()
                );
            } else {
                println!("Memory tidy-up cadence @{bot}: {cadence}");
            }
            Ok(())
        }
        "tidy-up" | "tidy" => {
            validate_flags(rest, &["--dry-run", "--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot bot memory tidy-up --bot <slug> [--dry-run] [--json]".to_string())?;
            let rep = orch
                .memory_tidy_up(&bot, has_flag(rest, "--dry-run"), None)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Memory tidy-up @{bot} (tool_access={}, dry_run={}, in_window={}): {} -> {} lines (retired={}, archived={}, ops={})",
                    rep.tool_access,
                    rep.dry_run,
                    rep.in_schedule_window,
                    rep.initial_lines,
                    rep.final_lines,
                    rep.retired,
                    rep.archived,
                    rep.ops_applied
                );
            }
            Ok(())
        }
        "history" => {
            validate_flags(rest, &["--json"], &["--bot", "--limit"])?;
            let bot = flag_value(rest, "--bot")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot bot memory history --bot <slug> [--limit <n>] [--json]".to_string())?;
            let limit = flag_value(rest, "--limit")
                .map(|s| s.parse::<usize>().map_err(|_| format!("invalid --limit '{s}'")))
                .transpose()?
                .unwrap_or(50);
            let hist = orch
                .memory_history(&bot, limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "history": hist })).unwrap()
                );
            } else if hist.is_empty() {
                println!("No memory history entries for @{bot}.");
            } else {
                for h in hist {
                    println!(
                        "{:<14} {:<8} undoable={} redacted={} {}",
                        h.id, h.op, h.undoable, h.secret_redacted, h.fact_text
                    );
                }
            }
            Ok(())
        }
        "undo" => {
            validate_flags(rest, &["--json"], &["--bot", "--id"])?;
            let pos = positionals(rest);
            let id = flag_value(rest, "--id")
                .or_else(|| pos.first().cloned())
                .ok_or_else(|| "usage: jeo-bot bot memory undo <id> --bot <slug> [--json]".to_string())?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "missing --bot <slug>".to_string())?;
            let restored = orch.memory_undo(&bot, &id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "restored": restored }))
                        .unwrap()
                );
            } else {
                println!("Restored memory line for @{bot}: {restored}");
            }
            Ok(())
        }
        "forget" => {
            validate_flags(rest, &["--all", "--json"], &["--bot", "--fact"])?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "missing --bot <slug>".to_string())?;
            let fact = flag_value(rest, "--fact")
                .ok_or_else(|| "usage: jeo-bot bot memory forget --bot <slug> --fact '<text>' [--all] [--json]".to_string())?;
            let removed = orch
                .memory_forget_by_fact(&bot, &fact, has_flag(rest, "--all"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": true, "removed": removed }))
                        .unwrap()
                );
            } else {
                println!("Forgot {removed} line(s) matching fact from @{bot}.");
            }
            Ok(())
        }
        "journal" => {
            validate_flags(rest, &["--json"], &["--bot", "--month"])?;
            let bot = flag_value(rest, "--bot")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot bot memory journal --bot <slug> [--month YYYY-MM] [--json]".to_string())?;
            let month = flag_value(rest, "--month");
            let text = orch
                .read_monthly_journal(&bot, month.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "bot_slug": bot, "journal": text }))
                        .unwrap()
                );
            } else {
                print!("{text}");
            }
            Ok(())
        }
        "bind-file" | "stale" => crate::wave5b::handle_memory_file_hash(orch, sub, rest),
        other => Err(format!(
            "unknown bot memory subcommand '{other}' (expected: tidy-up, history, undo, forget, journal, bind-file, stale)"
        )),
    }
}

pub(crate) fn handle_bot_new_chat(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    validate_flags(
        args,
        &["--json"],
        &["--bot", "--person", "--actor", "--title"],
    )?;
    let bot = flag_value(args, "--bot")
        .or_else(|| positionals(args).into_iter().next())
        .ok_or_else(|| {
            "usage: jeo-bot bot new-chat --bot <slug> [--person <id>] [--title <t>] [--json]"
                .to_string()
        })?;
    let person = flag_value(args, "--person").unwrap_or_else(|| "owner".into());
    // M22: Refuse self-declared `--actor` impersonation on local CLI (authenticated caller is `owner`).
    if let Some(claimed_actor) = flag_value(args, "--actor") {
        if !claimed_actor.trim().eq_ignore_ascii_case("owner") {
            return Err("actor_impersonation_refused: authenticated CLI caller is 'owner'".into());
        }
    }
    let title = flag_value(args, "--title");
    let chat = orch
        .home_chat_new(&bot, &person, "owner", title.as_deref())
        .map_err(|e| e.to_string())?;
    if has_flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "ok": true, "chat": chat })).unwrap()
        );
    } else {
        println!(
            "Created home chat '{}' for @{bot} (person={}, title={})",
            chat.id, chat.person_id, chat.title
        );
    }
    Ok(())
}

pub(crate) fn handle_bot_chats(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    if let Some(sub) = args.first().map(String::as_str) {
        if matches!(
            sub,
            "list" | "ls" | "new-home" | "create" | "open" | "close"
        ) {
            return crate::wave5b::handle_bot_chats_v2(orch, sub, &args[1..]);
        }
    }
    validate_flags(args, &["--all", "--json"], &["--bot", "--person"])?;
    let bot = flag_value(args, "--bot");
    let person = flag_value(args, "--person");
    let chats = orch
        .home_chat_list_for_caller(
            bot.as_deref(),
            "owner",
            person.as_deref(),
            has_flag(args, "--all"),
        )
        .map_err(|e| e.to_string())?;
    if has_flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "chats": chats })).unwrap()
        );
    } else if chats.is_empty() {
        println!("No home chats.");
    } else {
        for c in chats {
            println!(
                "{:<16} @{:<12} person={:<10} {}",
                c.id, c.bot_slug, c.person_id, c.title
            );
        }
    }
    Ok(())
}

pub(crate) fn handle_bot_visual(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot =
                flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            let files = orch.list_inline_visuals(&bot).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "files": files })).unwrap()
                );
            } else if files.is_empty() {
                println!("No inline visuals for @{bot}.");
            } else {
                for f in files {
                    println!("{f}");
                }
            }
            Ok(())
        }
        "save" => {
            validate_flags(rest, &["--json"], &["--bot", "--file", "--html-file"])?;
            let bot =
                flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            let file = flag_value(rest, "--file")
                .ok_or_else(|| "missing --file <name.html>".to_string())?;
            let html_path = flag_value(rest, "--html-file")
                .ok_or_else(|| "missing --html-file <path>".to_string())?;
            let html = fs::read_to_string(&html_path)
                .map_err(|e| format!("failed to read --html-file '{html_path}': {e}"))?;
            let rendered = orch
                .save_inline_visual(&bot, &file, &html)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rendered).unwrap());
            Ok(())
        }
        "render" => {
            validate_flags(rest, &["--json"], &["--bot", "--file", "--title", "--text"])?;
            let bot =
                flag_value(rest, "--bot").ok_or_else(|| "missing --bot <slug>".to_string())?;
            if let Some(text) = flag_value(rest, "--text") {
                let visuals = orch
                    .render_inline_visuals_for_reply(&bot, &text)
                    .map_err(|e| e.to_string())?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "visuals": visuals })).unwrap()
                );
            } else if let Some(file) = flag_value(rest, "--file") {
                let title = flag_value(rest, "--title");
                let vis = orch
                    .render_inline_visual_file(&bot, &file, title.as_deref())
                    .map_err(|e| e.to_string())?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "visuals": [vis] })).unwrap()
                );
            } else {
                return Err("usage: jeo-bot bot visual render --bot <slug> (--file <name.html> [--title <t>] | --text <reply>)".into());
            }
            Ok(())
        }
        other => Err(format!(
            "unknown visual subcommand '{other}' (expected: list, save, render)"
        )),
    }
}

pub(crate) fn handle_slack(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("post");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "post" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &[
                    "--channel",
                    "--bot",
                    "--workspace",
                    "--message",
                    "--card-file",
                    "--at",
                ],
            )?;
            let channel = flag_value(rest, "--channel")
                .ok_or_else(|| "usage: jeo-bot slack post --channel <name> [--bot <slug>] [--workspace <id>] [--message <m>] [--card-file <p>] [--at <ts>] [--dry-run] [--json]".to_string())?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".into());
            let card = read_card_json(rest)?;
            let res = orch
                .slack_post_card_or_text(
                    &bot,
                    &channel,
                    flag_value(rest, "--message").as_deref(),
                    card.as_ref(),
                    flag_value(rest, "--at").as_deref(),
                    flag_value(rest, "--workspace").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown slack subcommand '{other}' (expected: post)"
        )),
    }
}

pub(crate) fn handle_linear(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list-issues");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "comment" => {
            validate_flags(
                rest,
                &["--non-owner", "--dry-run", "--json"],
                &["--bot", "--id", "--body", "--requester", "--write-id"],
            )?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".into());
            let issue_id = flag_value(rest, "--id")
                .ok_or_else(|| "missing --id <issue_id>".to_string())?;
            let body = flag_value(rest, "--body").ok_or_else(|| "missing --body <text>".to_string())?;
            let res = orch
                .linear_comment_add(
                    &bot,
                    &issue_id,
                    &body,
                    !has_flag(rest, "--non-owner"),
                    flag_value(rest, "--requester").as_deref(),
                    flag_value(rest, "--write-id").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        "issue" | "search" | "list-issues" | "status" | "create" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &["--id", "--query", "--status", "--title", "--team"],
            )?;
            let mut m = BTreeMap::new();
            for (flag, key) in [
                ("--id", "id"),
                ("--query", "query"),
                ("--status", "status"),
                ("--title", "title"),
                ("--team", "team"),
            ] {
                if let Some(v) = flag_value(rest, flag) {
                    m.insert(key.to_string(), v);
                }
            }
            let res = orch
                .linear_graphql_op(sub, &m, has_flag(rest, "--dry-run"))
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown linear subcommand '{other}' (expected: issue, search, list-issues, comment, status, create)"
        )),
    }
}

pub(crate) fn handle_google(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("trigger-check");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "draft" => {
            validate_flags(
                rest,
                &["--non-owner", "--dry-run", "--json"],
                &["--bot", "--to", "--subject", "--body", "--requester"],
            )?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".into());
            let res = orch
                .google_gmail_draft(
                    &bot,
                    &flag_value(rest, "--to").unwrap_or_default(),
                    &flag_value(rest, "--subject").unwrap_or_default(),
                    &flag_value(rest, "--body").unwrap_or_default(),
                    !has_flag(rest, "--non-owner"),
                    flag_value(rest, "--requester").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        "event" => {
            validate_flags(
                rest,
                &["--non-owner", "--dry-run", "--json"],
                &["--bot", "--title", "--description", "--requester"],
            )?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".into());
            let res = orch
                .google_calendar_event_create(
                    &bot,
                    &flag_value(rest, "--title").unwrap_or_default(),
                    &flag_value(rest, "--description").unwrap_or_default(),
                    !has_flag(rest, "--non-owner"),
                    flag_value(rest, "--requester").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        "drive-desc" => {
            validate_flags(
                rest,
                &["--non-owner", "--dry-run", "--json"],
                &["--bot", "--name", "--description", "--requester"],
            )?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".into());
            let res = orch
                .google_drive_description(
                    &bot,
                    &flag_value(rest, "--name").unwrap_or_default(),
                    &flag_value(rest, "--description").unwrap_or_default(),
                    !has_flag(rest, "--non-owner"),
                    flag_value(rest, "--requester").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        "trigger-check" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &[
                    "--filter-json",
                    "--kind",
                    "--account",
                    "--subject",
                    "--labels",
                    "--from",
                    "--to",
                    "--calendar",
                    "--minutes-until",
                ],
            )?;
            let filter_raw = flag_value(rest, "--filter-json").unwrap_or_else(|| "{}".into());
            let filter: GoogleTriggerFilter = serde_json::from_str(&filter_raw)
                .map_err(|e| format!("invalid --filter-json: {e}"))?;
            let kind = flag_value(rest, "--kind").unwrap_or_else(|| "gmail.new_email".into());
            let mins = flag_value(rest, "--minutes-until")
                .map(|s| s.parse::<u32>().map_err(|_| format!("invalid --minutes-until '{s}'")))
                .transpose()?
                .unwrap_or(10);
            let labels = split_csv(flag_value(rest, "--labels"));
            let to = split_csv(flag_value(rest, "--to"));
            let matched = orch
                .google_trigger_check(
                    &filter,
                    &kind,
                    &flag_value(rest, "--account").unwrap_or_default(),
                    &flag_value(rest, "--subject").unwrap_or_default(),
                    &labels,
                    &flag_value(rest, "--from").unwrap_or_default(),
                    &to,
                    &flag_value(rest, "--calendar").unwrap_or_default(),
                    mins,
                )
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "ok": true, "matched": matched })).unwrap()
            );
            Ok(())
        }
        "status" | "setup" => crate::wave5b::handle_google_wave5b(orch, sub, rest),
        other => Err(format!(
            "unknown google subcommand '{other}' (expected: draft, event, drive-desc, trigger-check, status, setup)"
        )),
    }
}

pub(crate) fn handle_telegram(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("updates");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "updates" => {
            validate_flags(rest, &["--dry-run", "--json"], &["--bot", "--token-env"])?;
            let res = orch
                .telegram_process_updates_for_bot(
                    flag_value(rest, "--bot").as_deref(),
                    flag_value(rest, "--token-env").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        "send" => {
            validate_flags(
                rest,
                &["--from-bot", "--dry-run", "--json"],
                &["--bot", "--chat-id", "--text", "--token-env"],
            )?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".into());
            let chat_id = flag_value(rest, "--chat-id")
                .ok_or_else(|| "missing --chat-id <id>".to_string())?;
            let text =
                flag_value(rest, "--text").ok_or_else(|| "missing --text <msg>".to_string())?;
            let res = orch
                .telegram_send_message(
                    &bot,
                    &chat_id,
                    &text,
                    has_flag(rest, "--from-bot"),
                    flag_value(rest, "--token-env").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        "privacy" => {
            validate_flags(
                rest,
                &["--read-all", "--no-read-all", "--dry-run", "--json"],
                &["--token-env"],
            )?;
            let read_all = has_flag(rest, "--read-all") && !has_flag(rest, "--no-read-all");
            let res = orch
                .telegram_set_group_privacy(
                    read_all,
                    flag_value(rest, "--token-env").as_deref(),
                    has_flag(rest, "--dry-run"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown telegram subcommand '{other}' (expected: updates, send, privacy)"
        )),
    }
}
