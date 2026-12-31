//! Wave 5B CLI handlers (`B1`–`B5`):
//! - `jeo-bot host delegate|topology`
//! - `jeo-bot memory bind-file|stale` (also under `jeo-bot bot memory`)
//! - `jeo-bot connectors offer|canva`
//! - `jeo-bot google status|setup`
//! - `jeo-bot composio status|setup|connect|tools|events`
//! - `jeo-bot bot connectors list|grant|revoke`
//! - `jeo-bot bot skills list|preview|install|enable|disable|pin|unpin|rm`
//! - `jeo-bot milestone list|create|show|update|link|unlink|close`
//! - `jeo-bot bot chats list|new-home|create|open|close`
//! - `jeo-bot repo list|add|rm`

use crate::{flag_value, has_flag, positionals, validate_flags};
use jeo_bot_bots::{BotOrchestrator, BotSkillSource, HostDelegateRequest};
use jeo_bot_orch::uds_host::default_host_uds_path;
use jeo_bot_policy::validate_connector_key_env;
use jeo_bot_store::BotHome;
use jeo_bot_types::{BotChatKind, ComposioConnectionState, MilestoneLinkType, MilestoneStatus};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::str::FromStr;

fn split_csv(raw: Option<String>) -> Vec<String> {
    raw.map(|s| {
        s.split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

fn read_secret_env_required(var: &str) -> Result<String, String> {
    validate_connector_key_env(var)?;
    let val = std::env::var(var)
        .map_err(|_| format!("environment variable '{var}' is not set or not valid UTF-8"))?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(format!("environment variable '{var}' is empty"));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn handle_host_delegate(home: &BotHome, args: &[String]) -> Result<(), String> {
    validate_flags(
        args,
        &["--dry-run", "--json"],
        &[
            "--to-bot",
            "--title",
            "--description",
            "--milestone",
            "--worktree",
        ],
    )?;
    let to_bot = flag_value(args, "--to-bot")
        .ok_or_else(|| "usage: jeo-bot host delegate --to-bot <slug> --title <...> [--description <...>] [--milestone <id>] [--worktree <sel>] [--dry-run] [--json]".to_string())?;
    let title = flag_value(args, "--title")
        .ok_or_else(|| "host delegate requires --title <text>".to_string())?;
    let orch = BotOrchestrator::new(home.clone());
    let res = orch
        .host_delegate(&HostDelegateRequest {
            to_bot,
            title,
            description: flag_value(args, "--description"),
            milestone_id: flag_value(args, "--milestone"),
            worktree_selector: flag_value(args, "--worktree"),
            dry_run: has_flag(args, "--dry-run"),
        })
        .map_err(|e| e.to_string())?;
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
    } else {
        println!("{}", res.summary);
        if let Some(id) = res.item_id {
            println!("  item=#{id} run={}", res.run_id.as_deref().unwrap_or("-"));
        }
    }
    Ok(())
}

pub(crate) fn handle_host_topology(home: &BotHome, args: &[String]) -> Result<(), String> {
    validate_flags(args, &["--json"], &["--uds"])?;
    let uds_path = flag_value(args, "--uds")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_host_uds_path(home));
    let orch = BotOrchestrator::new(home.clone());
    let snap = orch.host_topology(&uds_path).map_err(|e| e.to_string())?;
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&snap).unwrap());
    } else {
        println!(
            "Host {} (schema v{}, uds={}, socket={}, peers={}, rattle={} crates, compiler_executed={})",
            snap.host.name,
            snap.host.schema_version,
            snap.host.uds_path,
            snap.host.socket_exists,
            snap.host.active_peer_tokens,
            snap.host.rattle_crates,
            snap.host.rattle_compiler_executed
        );
        for b in snap.bots {
            println!(
                "  @{} [{}] needs_you={} connectors={} skills={} stale_mem={} chats={} sub_agents={}",
                b.slug,
                b.status,
                b.unread_needs_you_count,
                b.assigned_connectors_count,
                b.installed_skills_count,
                b.stale_memory_count,
                b.active_chats_count,
                b.sub_agents.len()
            );
        }
    }
    Ok(())
}

pub(crate) fn handle_memory_file_hash(
    orch: &BotOrchestrator,
    sub: &str,
    rest: &[String],
) -> Result<(), String> {
    match sub {
        "bind-file" => {
            validate_flags(rest, &["--json"], &["--bot", "--memory-key", "--file"])?;
            let bot = flag_value(rest, "--bot").ok_or_else(|| {
                "usage: jeo-bot memory bind-file --bot <slug> --memory-key <k> --file <path> [--json]"
                    .to_string()
            })?;
            let memory_key = flag_value(rest, "--memory-key")
                .ok_or_else(|| "memory bind-file requires --memory-key <k>".to_string())?;
            let file = flag_value(rest, "--file")
                .ok_or_else(|| "memory bind-file requires --file <path>".to_string())?;
            let rec = orch
                .memory_bind_file(&bot, &memory_key, PathBuf::from(&file).as_path())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!(
                    "Bound memory key '{}' for @{} -> {} (sha256={})",
                    rec.memory_key, rec.bot_slug, rec.file_path, rec.sha256
                );
            }
            Ok(())
        }
        "stale" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let report = orch
                .memory_stale(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!(
                    "Memory file hashes: total={} stale={}",
                    report.total_bound, report.stale_count
                );
                for e in report.entries {
                    println!(
                        "  @{} {} stale={} reason={} {}",
                        e.bot_slug,
                        e.memory_key,
                        e.stale,
                        e.reason.as_deref().unwrap_or("-"),
                        e.file_path
                    );
                }
            }
            Ok(())
        }
        other => Err(format!("unknown memory file-hash subcommand '{other}'")),
    }
}

pub(crate) fn handle_connector_offer(
    orch: &BotOrchestrator,
    args: &[String],
) -> Result<(), String> {
    validate_flags(args, &["--json"], &["--workspace", "--app", "--bot"])?;
    let service = positionals(args)
        .into_iter()
        .next()
        .ok_or_else(|| {
            "usage: jeo-bot connectors offer <slack|google|discord|canva|github|linear|telegram|composio> [--workspace <name>] [--app <slug>] [--bot <slug>] [--json]"
                .to_string()
        })?;
    let ws = flag_value(args, "--workspace");
    let app = flag_value(args, "--app");
    let bot = flag_value(args, "--bot");
    let card = orch
        .connector_offer(&service, ws.as_deref(), app.as_deref(), bot.as_deref())
        .map_err(|e| e.to_string())?;
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&card).unwrap());
    } else {
        println!(
            "Offer {} status={} identity={} account={}",
            card.service,
            card.status.as_str(),
            card.acting_identity,
            card.account_label.as_deref().unwrap_or("-")
        );
        if let Some(note) = card.attribution_note {
            println!("  note: {note}");
        }
    }
    Ok(())
}

pub(crate) fn handle_canva_setup(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if sub == "status" || sub == "setup" {
        if args.is_empty() {
            args
        } else {
            &args[1..]
        }
    } else {
        args
    };
    if sub == "status" && !has_flag(rest, "--key-env") && flag_value(rest, "--key-env").is_none() {
        validate_flags(rest, &["--json"], &[])?;
        let cfg = orch.canva_status().map_err(|e| e.to_string())?;
        if has_flag(rest, "--json") {
            println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
        } else {
            println!(
                "Canva: configured={} mode={} remote_mcp={} scopes=[{}]",
                cfg.configured,
                cfg.mode,
                cfg.remote_mcp_url,
                cfg.scopes.join(",")
            );
        }
        return Ok(());
    }
    validate_flags(rest, &["--json"], &["--key-env", "--mode", "--scopes"])?;
    if has_flag(rest, "--key") || flag_value(rest, "--key").is_some() {
        return Err("plaintext --key is refused; pass --key-env <VAR>".into());
    }
    let key_env = flag_value(rest, "--key-env")
        .ok_or_else(|| "usage: jeo-bot connectors canva --key-env <VAR> [--mode api|mcp] [--scopes <csv>] [--json]".to_string())?;
    let raw_key = read_secret_env_required(&key_env)?;
    let mode = flag_value(rest, "--mode");
    let scopes = split_csv(flag_value(rest, "--scopes"));
    let cfg = orch
        .canva_setup(&raw_key, mode.as_deref(), &scopes)
        .map_err(|e| e.to_string())?;
    if has_flag(rest, "--json") {
        println!("{}", serde_json::to_string_pretty(&cfg).unwrap());
    } else {
        println!(
            "Configured Canva (mode={}, vault_handle={}, secret_exposed={})",
            cfg.mode,
            cfg.vault_handle.as_deref().unwrap_or("-"),
            cfg.secret_exposed
        );
    }
    Ok(())
}

pub(crate) fn handle_google_wave5b(
    orch: &BotOrchestrator,
    sub: &str,
    rest: &[String],
) -> Result<(), String> {
    match sub {
        "status" => {
            validate_flags(rest, &["--json"], &[])?;
            let st = orch.google_setup_status().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "Google Suite: status={} completed={} services=[{}] api_ids=[{}] key_imported={} terms_accepted={} secret_exposed={}",
                    st.status,
                    st.completed,
                    st.services.join(","),
                    st.api_ids.join(","),
                    st.key_imported,
                    st.terms_accepted,
                    st.secret_exposed
                );
            }
            Ok(())
        }
        "setup" => {
            let ssub = rest.first().map(String::as_str).unwrap_or("status");
            let srest = if rest.is_empty() { rest } else { &rest[1..] };
            match ssub {
                "status" => handle_google_wave5b(orch, "status", srest),
                "set-services" => {
                    validate_flags(srest, &["--json"], &["--services"])?;
                    let services = split_csv(flag_value(srest, "--services"));
                    let st = orch
                        .google_setup_set_services(&services)
                        .map_err(|e| e.to_string())?;
                    if has_flag(srest, "--json") {
                        println!("{}", serde_json::to_string_pretty(&st).unwrap());
                    } else {
                        println!(
                            "Google services updated: [{}] -> api_ids=[{}]",
                            st.services.join(","),
                            st.api_ids.join(",")
                        );
                    }
                    Ok(())
                }
                "import-key-env" => {
                    validate_flags(srest, &["--json"], &["--key-env", "--account-label"])?;
                    let key_env = flag_value(srest, "--key-env").ok_or_else(|| {
                        "usage: jeo-bot google setup import-key-env --key-env <VAR> [--account-label <l>] [--json]"
                            .to_string()
                    })?;
                    let raw_key = read_secret_env_required(&key_env)?;
                    let lbl = flag_value(srest, "--account-label");
                    let st = orch
                        .google_setup_import_key(&raw_key, lbl.as_deref())
                        .map_err(|e| e.to_string())?;
                    if has_flag(srest, "--json") {
                        println!("{}", serde_json::to_string_pretty(&st).unwrap());
                    } else {
                        println!(
                            "Google key imported into vault (vault_handle={}, secret_exposed={})",
                            st.vault_handle.as_deref().unwrap_or("-"),
                            st.secret_exposed
                        );
                    }
                    Ok(())
                }
                "complete" => {
                    validate_flags(
                        srest,
                        &["--accept-terms", "--json"],
                        &["--key-env", "--account-label"],
                    )?;
                    let accept_terms = has_flag(srest, "--accept-terms");
                    let opt_key = match flag_value(srest, "--key-env") {
                        Some(var) => Some(read_secret_env_required(&var)?),
                        None => None,
                    };
                    let lbl = flag_value(srest, "--account-label");
                    let st = orch
                        .google_setup_complete(
                            accept_terms,
                            opt_key.as_deref(),
                            lbl.as_deref(),
                        )
                        .map_err(|e| e.to_string())?;
                    if has_flag(srest, "--json") {
                        println!("{}", serde_json::to_string_pretty(&st).unwrap());
                    } else {
                        println!(
                            "Google Suite setup completed: status={} services=[{}]",
                            st.status,
                            st.services.join(",")
                        );
                    }
                    Ok(())
                }
                "reset" => {
                    validate_flags(srest, &["--json"], &[])?;
                    let st = orch.google_setup_reset().map_err(|e| e.to_string())?;
                    if has_flag(srest, "--json") {
                        println!("{}", serde_json::to_string_pretty(&st).unwrap());
                    } else {
                        println!("Google Suite setup reset (status={})", st.status);
                    }
                    Ok(())
                }
                other => Err(format!(
                    "unknown google setup subcommand '{other}' (expected: status, set-services, import-key-env, complete, reset)"
                )),
            }
        }
        other => Err(format!("unknown google Wave 5B subcommand '{other}'")),
    }
}

pub(crate) fn handle_composio(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "status" => {
            validate_flags(rest, &["--json"], &[])?;
            let st = orch.composio_status().map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&st).unwrap());
            Ok(())
        }
        "setup" => {
            validate_flags(rest, &["--json"], &["--key-env", "--bot"])?;
            let opt_key = match flag_value(rest, "--key-env") {
                Some(var) => Some(read_secret_env_required(&var)?),
                None => None,
            };
            let bot = flag_value(rest, "--bot");
            let st = orch
                .composio_setup(opt_key.as_deref(), bot.as_deref())
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&st).unwrap());
            Ok(())
        }
        "connect" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--app",
                    "--bot",
                    "--user-id",
                    "--trigger",
                    "--auth-config",
                    "--connected-account",
                    "--state",
                    "--hook",
                ],
            )?;
            let app = flag_value(rest, "--app").ok_or_else(|| {
                "usage: jeo-bot composio connect --app <slug> --bot <slug> --user-id <id> [--trigger <CSV>] [--auth-config <id>] [--connected-account <id>] [--state <s>] [--json]"
                    .to_string()
            })?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "composio connect requires --bot <slug>".to_string())?;
            let user_id = flag_value(rest, "--user-id")
                .ok_or_else(|| "composio connect requires --user-id <id>".to_string())?;
            let triggers = split_csv(flag_value(rest, "--trigger"));
            let auth_cfg = flag_value(rest, "--auth-config");
            let conn_acct = flag_value(rest, "--connected-account");
            let state_ov = match flag_value(rest, "--state") {
                Some(s) => Some(ComposioConnectionState::from_str(&s)?),
                None => None,
            };
            let _hook_unused = flag_value(rest, "--hook");
            let rec = orch
                .composio_connect(
                    &app,
                    &bot,
                    &user_id,
                    &triggers,
                    auth_cfg.as_deref(),
                    conn_acct.as_deref(),
                    state_ov,
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "tools" => {
            validate_flags(rest, &["--json"], &["--app", "--bot"])?;
            let app = flag_value(rest, "--app");
            let bot = flag_value(rest, "--bot");
            let tools = orch
                .composio_tools(app.as_deref(), bot.as_deref())
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&tools).unwrap());
            Ok(())
        }
        "events" => {
            validate_flags(rest, &["--json"], &["--trigger", "--user-id", "--body-json", "--hook"])?;
            let body: Value = if let Some(raw) = flag_value(rest, "--body-json") {
                serde_json::from_str(&raw)
                    .map_err(|e| format!("invalid --body-json: {e}"))?
            } else {
                let trigger = flag_value(rest, "--trigger").ok_or_else(|| {
                    "usage: jeo-bot composio events --trigger <SLUG> --user-id <id> [--json] (or --body-json <json>)"
                        .to_string()
                })?;
                let user_id = flag_value(rest, "--user-id")
                    .ok_or_else(|| "composio events requires --user-id <id>".to_string())?;
                json!({
                    "metadata": {
                        "trigger_slug": trigger,
                        "user_id": user_id,
                    }
                })
            };
            let res = orch
                .composio_route_event(&body)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown composio subcommand '{other}' (expected: status, setup, connect, tools, events)"
        )),
    }
}

pub(crate) fn handle_bot_connectors(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let grants = orch
                .bot_connectors_list(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "grants": grants })).unwrap()
                );
            } else if grants.is_empty() {
                println!("No bot connector grants.");
            } else {
                for g in grants {
                    println!(
                        "@{:<12} {:<16} identity={:<6} enabled={} scope={}",
                        g.bot_slug, g.connector_id, g.acting_identity, g.enabled, g.scope_json
                    );
                }
            }
            Ok(())
        }
        "grant" => {
            validate_flags(
                rest,
                &["--json"],
                &["--bot", "--connector", "--scope", "--identity"],
            )?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "usage: jeo-bot bot connectors grant --bot <slug> --connector <id> [--scope <json>] [--identity bot|owner] [--json]".to_string())?;
            let connector = flag_value(rest, "--connector")
                .ok_or_else(|| "bot connectors grant requires --connector <id>".to_string())?;
            let scope = flag_value(rest, "--scope");
            let identity = flag_value(rest, "--identity");
            let grant = orch
                .bot_connectors_grant(&bot, &connector, scope.as_deref(), identity.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&grant).unwrap());
            } else {
                println!(
                    "Granted connector '{}' to @{} (identity={})",
                    grant.connector_id, grant.bot_slug, grant.acting_identity
                );
            }
            Ok(())
        }
        "revoke" => {
            validate_flags(rest, &["--json"], &["--bot", "--connector"])?;
            let bot = flag_value(rest, "--bot").ok_or_else(|| {
                "usage: jeo-bot bot connectors revoke --bot <slug> --connector <id> [--json]"
                    .to_string()
            })?;
            let connector = flag_value(rest, "--connector")
                .ok_or_else(|| "bot connectors revoke requires --connector <id>".to_string())?;
            let revoked = orch
                .bot_connectors_revoke(&bot, &connector)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bot_slug": bot,
                        "connector_id": connector,
                        "revoked": revoked,
                    }))
                    .unwrap()
                );
            } else {
                println!("Revoked connector '{connector}' from @{bot}: {revoked}");
            }
            Ok(())
        }
        other => Err(format!(
            "unknown bot connectors subcommand '{other}' (expected: list, grant, revoke)"
        )),
    }
}

fn parse_skill_source(args: &[String]) -> Result<BotSkillSource, String> {
    let folder = flag_value(args, "--folder");
    let url = flag_value(args, "--url");
    let doc = flag_value(args, "--doc");
    let doc_text = flag_value(args, "--doc-text");
    let count = usize::from(folder.is_some())
        + usize::from(url.is_some())
        + usize::from(doc.is_some())
        + usize::from(doc_text.is_some());
    if count != 1 {
        return Err(
            "pass exactly one source flag: --folder <path>, --url <link>, --doc <path>, or --doc-text <str>"
                .to_string(),
        );
    }
    if let Some(f) = folder {
        Ok(BotSkillSource::Folder(PathBuf::from(f)))
    } else if let Some(u) = url {
        Ok(BotSkillSource::Url(u))
    } else if let Some(d) = doc {
        Ok(BotSkillSource::DocFile(PathBuf::from(d)))
    } else {
        Ok(BotSkillSource::DocText(doc_text.unwrap()))
    }
}

pub(crate) fn handle_bot_skills(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let skills = orch
                .bot_skills_list(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "skills": skills })).unwrap()
                );
            } else if skills.is_empty() {
                println!("No per-bot skills installed.");
            } else {
                for s in skills {
                    println!(
                        "@{:<12} {:<24} src={:<6} enabled={} pinned={} status={}",
                        s.bot_slug,
                        s.skill_name,
                        s.source_type.as_str(),
                        s.enabled,
                        s.pinned,
                        s.vetted_status.as_str()
                    );
                }
            }
            Ok(())
        }
        "preview" => {
            validate_flags(
                rest,
                &["--allow-loopback-http", "--json"],
                &["--bot", "--folder", "--url", "--doc", "--doc-text"],
            )?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "bot skills preview requires --bot <slug>".to_string())?;
            let src = parse_skill_source(rest)?;
            let preview = orch
                .bot_skills_preview(&bot, &src, has_flag(rest, "--allow-loopback-http"))
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&preview).unwrap());
            Ok(())
        }
        "install" => {
            validate_flags(
                rest,
                &["--allow-loopback-http", "--approve-steps", "--json"],
                &["--bot", "--folder", "--url", "--doc", "--doc-text"],
            )?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "bot skills install requires --bot <slug>".to_string())?;
            let src = parse_skill_source(rest)?;
            let res = orch
                .bot_skills_install(
                    &bot,
                    &src,
                    has_flag(rest, "--allow-loopback-http"),
                    has_flag(rest, "--approve-steps"),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Installed skill '{}' for @{} (source={}, sha256={}, shell_steps_executed={}, pending_approvals={}, capture_requests={})",
                    res.record.skill_name,
                    res.record.bot_slug,
                    res.record.source_type.as_str(),
                    res.record.sha256,
                    res.shell_steps_executed,
                    res.approval_ids.len(),
                    res.capture_request_ids.len()
                );
            }
            Ok(())
        }
        "enable" | "disable" | "pin" | "unpin" => {
            validate_flags(rest, &["--json"], &["--bot", "--skill"])?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| format!("bot skills {sub} requires --bot <slug>"))?;
            let skill = flag_value(rest, "--skill")
                .ok_or_else(|| format!("bot skills {sub} requires --skill <name>"))?;
            let (enabled, pinned) = match sub {
                "enable" => (Some(true), None),
                "disable" => (Some(false), None),
                "pin" => (None, Some(true)),
                "unpin" => (None, Some(false)),
                _ => unreachable!(),
            };
            let rec = orch
                .bot_skills_toggle(&bot, &skill, enabled, pinned)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("skill '{skill}' not found for @{bot}"))?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!(
                    "Updated skill '{}' for @{}: enabled={} pinned={}",
                    rec.skill_name, rec.bot_slug, rec.enabled, rec.pinned
                );
            }
            Ok(())
        }
        "rm" | "remove" => {
            validate_flags(rest, &["--json"], &["--bot", "--skill"])?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "bot skills rm requires --bot <slug>".to_string())?;
            let skill = flag_value(rest, "--skill")
                .ok_or_else(|| "bot skills rm requires --skill <name>".to_string())?;
            let removed = orch
                .bot_skills_rm(&bot, &skill)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bot_slug": bot,
                        "skill_name": skill,
                        "removed": removed,
                    }))
                    .unwrap()
                );
            } else {
                println!("Removed skill '{skill}' from @{bot}: {removed}");
            }
            Ok(())
        }
        other => Err(format!(
            "unknown bot skills subcommand '{other}' (expected: list, preview, install, enable, disable, pin, unpin, rm)"
        )),
    }
}

pub(crate) fn handle_milestone(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--status", "--owner-bot", "--bot"])?;
            let status = flag_value(rest, "--status")
                .map(|s| MilestoneStatus::from_str(&s))
                .transpose()?;
            let owner = flag_value(rest, "--owner-bot").or_else(|| flag_value(rest, "--bot"));
            let list = orch
                .milestone_list(status, owner.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "milestones": list })).unwrap()
                );
            } else if list.is_empty() {
                println!("No milestones.");
            } else {
                for m in list {
                    println!(
                        "{} [{}] {}% {} (links={})",
                        m.milestone.id,
                        m.milestone.status.as_str(),
                        m.progress_pct,
                        m.milestone.title,
                        m.total_links
                    );
                }
            }
            Ok(())
        }
        "create" => {
            validate_flags(
                rest,
                &["--json"],
                &["--title", "--slug", "--description", "--status", "--due-at", "--owner-bot", "--bot"],
            )?;
            let title = flag_value(rest, "--title")
                .ok_or_else(|| "milestone create requires --title <text>".to_string())?;
            let status = flag_value(rest, "--status")
                .map(|s| MilestoneStatus::from_str(&s))
                .transpose()?
                .unwrap_or(MilestoneStatus::Planned);
            let owner = flag_value(rest, "--owner-bot").or_else(|| flag_value(rest, "--bot"));
            let detail = orch
                .milestone_create(
                    &title,
                    flag_value(rest, "--slug").as_deref(),
                    flag_value(rest, "--description").as_deref(),
                    status,
                    flag_value(rest, "--due-at").as_deref(),
                    owner.as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!(
                    "Created milestone {} ({}) [{}] {}%",
                    detail.milestone.id,
                    detail.milestone.slug,
                    detail.milestone.status.as_str(),
                    detail.progress_pct
                );
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &["--id"])?;
            let id = flag_value(rest, "--id")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot milestone show <id|slug> [--json]".to_string())?;
            let detail = orch
                .milestone_show(&id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("milestone '{id}' not found"))?;
            println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            Ok(())
        }
        "update" => {
            validate_flags(
                rest,
                &["--json"],
                &["--id", "--title", "--description", "--status", "--due-at", "--owner-bot", "--bot"],
            )?;
            let id = flag_value(rest, "--id")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot milestone update <id|slug> [--status <s>] [--title <t>] [--due-at <iso>] [--owner-bot <b>] [--json]".to_string())?;
            let status = flag_value(rest, "--status")
                .map(|s| MilestoneStatus::from_str(&s))
                .transpose()?;
            let title = flag_value(rest, "--title");
            let desc = flag_value(rest, "--description");
            let due_at = flag_value(rest, "--due-at");
            let owner = flag_value(rest, "--owner-bot").or_else(|| flag_value(rest, "--bot"));
            let detail = orch
                .milestone_update(
                    &id,
                    title.as_deref(),
                    desc.as_deref(),
                    status,
                    due_at.as_deref().map(Some),
                    owner.as_deref().map(Some),
                )
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("milestone '{id}' not found"))?;
            println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            Ok(())
        }
        "link" => {
            validate_flags(
                rest,
                &["--json"],
                &["--id", "--type", "--ref", "--weight"],
            )?;
            let id = flag_value(rest, "--id")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot milestone link <id|slug> --type <item|task|goal|workspace|pr|bot|automation> --ref <ref> [--weight <n>] [--json]".to_string())?;
            let ltype_s = flag_value(rest, "--type")
                .ok_or_else(|| "milestone link requires --type".to_string())?;
            let ltype = MilestoneLinkType::from_str(&ltype_s)?;
            let lref = flag_value(rest, "--ref")
                .ok_or_else(|| "milestone link requires --ref".to_string())?;
            let weight = flag_value(rest, "--weight")
                .map(|s| s.parse::<u32>().map_err(|_| format!("invalid --weight '{s}'")))
                .transpose()?
                .unwrap_or(1);
            let detail = orch
                .milestone_link(&id, ltype, &lref, weight)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            Ok(())
        }
        "unlink" => {
            validate_flags(rest, &["--json"], &["--id", "--type", "--ref"])?;
            let id = flag_value(rest, "--id")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot milestone unlink <id|slug> --type <t> --ref <r> [--json]".to_string())?;
            let ltype_s = flag_value(rest, "--type")
                .ok_or_else(|| "milestone unlink requires --type".to_string())?;
            let ltype = MilestoneLinkType::from_str(&ltype_s)?;
            let lref = flag_value(rest, "--ref")
                .ok_or_else(|| "milestone unlink requires --ref".to_string())?;
            let detail = orch
                .milestone_unlink(&id, ltype, &lref)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            Ok(())
        }
        "close" => {
            validate_flags(rest, &["--json"], &["--id"])?;
            let id = flag_value(rest, "--id")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot milestone close <id|slug> [--json]".to_string())?;
            let detail = orch
                .milestone_close(&id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("milestone '{id}' not found"))?;
            println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown milestone subcommand '{other}' (expected: list, create, show, update, link, unlink, close)"
        )),
    }
}

pub(crate) fn handle_bot_chats_v2(
    orch: &BotOrchestrator,
    sub: &str,
    rest: &[String],
) -> Result<(), String> {
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--include-closed", "--all", "--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let inc = has_flag(rest, "--include-closed") || has_flag(rest, "--all");
            let chats = orch
                .bot_chats_list(bot.as_deref(), inc)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "chats": chats })).unwrap()
                );
            } else if chats.is_empty() {
                println!("No bot chats.");
            } else {
                for c in chats {
                    println!(
                        "{:<16} @{:<12} kind={:<10} active={} reload_soul={} {}",
                        c.id,
                        c.bot_slug,
                        c.kind.as_str(),
                        c.is_active,
                        c.reload_soul_memory,
                        c.title
                    );
                }
            }
            Ok(())
        }
        "new-home" => {
            validate_flags(rest, &["--json"], &["--bot", "--title"])?;
            let bot = flag_value(rest, "--bot")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| {
                    "usage: jeo-bot bot chats new-home --bot <slug> [--title <t>] [--json]"
                        .to_string()
                })?;
            let title = flag_value(rest, "--title");
            let res = orch
                .bot_chats_new_home(&bot, title.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Started fresh Home Chat '{}' for @{} (archived={}, reload_soul_memory={})",
                    res.chat.id,
                    res.chat.bot_slug,
                    res.archived_chat_ids.len(),
                    res.reload_soul_memory
                );
            }
            Ok(())
        }
        "create" => {
            validate_flags(
                rest,
                &["--json"],
                &["--bot", "--kind", "--title", "--session"],
            )?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "usage: jeo-bot bot chats create --bot <slug> [--kind home|thread|job] [--title <t>] [--json]".to_string())?;
            let kind = flag_value(rest, "--kind")
                .map(|s| BotChatKind::from_str(&s))
                .transpose()?
                .unwrap_or(BotChatKind::Thread);
            let title = flag_value(rest, "--title");
            let session = flag_value(rest, "--session");
            let chat = orch
                .bot_chats_create(&bot, kind, title.as_deref(), session.as_deref())
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&chat).unwrap());
            Ok(())
        }
        "open" | "close" => {
            validate_flags(rest, &["--json"], &["--id", "--bot"])?;
            let id = flag_value(rest, "--id")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| {
                    format!("usage: jeo-bot bot chats {sub} --id <chat_id> [--bot <slug>] [--json]")
                })?;
            let bot = flag_value(rest, "--bot");
            let active = sub == "open";
            let chat = orch
                .bot_chats_set_state(bot.as_deref(), &id, active)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("bot chat '{id}' not found"))?;
            println!("{}", serde_json::to_string_pretty(&chat).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown bot chats subcommand '{other}' (expected: list, new-home, create, open, close)"
        )),
    }
}

pub(crate) fn handle_repo(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &[])?;
            let repos = orch.repo_list().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "repos": repos })).unwrap()
                );
            } else if repos.is_empty() {
                println!("No registered repositories.");
            } else {
                for r in repos {
                    println!(
                        "{} {:<20} branch={:<16} {}",
                        r.id, r.name, r.default_branch, r.path
                    );
                }
            }
            Ok(())
        }
        "add" => {
            validate_flags(rest, &["--json"], &["--path", "--name"])?;
            let path = flag_value(rest, "--path")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| {
                    "usage: jeo-bot repo add <path> [--name <name>] [--json]".to_string()
                })?;
            let name = flag_value(rest, "--name");
            let rec = orch
                .repo_add(PathBuf::from(&path).as_path(), name.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!(
                    "Registered repo {} ({}) branch={} {}",
                    rec.id, rec.name, rec.default_branch, rec.path
                );
            }
            Ok(())
        }
        "rm" | "remove" => {
            validate_flags(rest, &["--json"], &["--id", "--path", "--name"])?;
            let sel = flag_value(rest, "--id")
                .or_else(|| flag_value(rest, "--path"))
                .or_else(|| flag_value(rest, "--name"))
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "usage: jeo-bot repo rm <id|path|name> [--json]".to_string())?;
            let removed = orch.repo_rm(&sel).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "selector": sel,
                        "removed": removed,
                    }))
                    .unwrap()
                );
            } else {
                println!("Removed repo '{sel}': {removed}");
            }
            Ok(())
        }
        other => Err(format!(
            "unknown repo subcommand '{other}' (expected: list, add, rm)"
        )),
    }
}
