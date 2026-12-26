#![forbid(unsafe_code)]

use jeo_bot_bots::{
    probe_claude_cli, AskOptions, BotOrchestrator, CreateBotParams, EditBotParams, ProviderKind,
};
use jeo_bot_orch::{
    list_backends, orch_status, probe_tmux, serve_forever, ServeConfig, DEFAULT_HOST, DEFAULT_PORT,
};
use jeo_bot_policy::{
    run_policy_verification, DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS, RATTLE_UPSTREAM_COMMIT,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{AccessMode, DeliveryMode, OrchBackendKind, ScheduleKind};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::str::FromStr;

const VERSION: &str = env!("CARGO_PKG_VERSION");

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
        return run_repl(
            &orch,
            None,
            AskOptions {
                dry_run: true,
                ..Default::default()
            },
        );
    };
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
        "chat" => {
            validate_flags(
                rest,
                &["--live", "--dry-run", "--json"],
                &[
                    "--bot",
                    "--provider",
                    "--model",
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
            let claude_cli = probe_claude_cli(flag_value(rest, "--claude-config-dir").as_deref());
            let bots = orch.list_bots().unwrap_or_default();
            let status = orch_status(&home, None);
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
                    "  tmux:           {}",
                    if tmux {
                        "available"
                    } else {
                        "not found (headless fallback)"
                    }
                );
                println!(
                    "  Claude CLI:     {}",
                    if claude_cli.available {
                        let ver = claude_cli.version.as_deref().unwrap_or("unknown");
                        if claude_cli.logged_in {
                            let method =
                                claude_cli.auth_method.as_deref().unwrap_or("authenticated");
                            format!("{ver} (logged in via {method})")
                        } else {
                            format!("{ver} (not logged in; run `claude auth login`)")
                        }
                    } else {
                        "not found".to_string()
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
        "create" => {
            validate_flags(
                rest,
                &["--allow-mcp", "--json"],
                &[
                    "--slug",
                    "--name",
                    "--description",
                    "--workspace",
                    "--access",
                    "--template",
                    "--model",
                    "--provider",
                    "--tools",
                    "--skills-dir",
                ],
            )?;
            let positional = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot create <slug|name> [--name <display>] [--slug <s>] [--workspace <dir>] [--access readonly|worktree-write|full] [--template <id>] [--json]".to_string())?;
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
                    thinking: None,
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
        "list" => {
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
        "show" => {
            validate_flags(rest, &["--json"], &[])?;
            let slug = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot show <slug> [--json]".to_string())?;
            let bot = orch.show_bot(&slug).map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&bot).unwrap());
            Ok(())
        }
        "edit" => {
            validate_flags(
                rest,
                &["--pause", "--resume", "--allow-mcp", "--json"],
                &[
                    "--name",
                    "--description",
                    "--access",
                    "--workspace",
                    "--model",
                    "--provider",
                    "--tools",
                    "--skills",
                    "--skills-dir",
                ],
            )?;
            let slug = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot edit <slug> [--name <n>] [--access <mode>] [--pause|--resume] [--model <m>]".to_string())?;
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
        "rm" | "remove" => {
            validate_flags(rest, &["--json"], &[])?;
            let slug =
                first_positional(rest).ok_or_else(|| "usage: jeo-bot rm <slug>".to_string())?;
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
        "ask" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &[
                    "--provider",
                    "--model",
                    "--claude-config-dir",
                    "--timeout-secs",
                    "--skills-dir",
                    "--mock-reply",
                ],
            )?;
            let pos = positionals(rest);
            if pos.len() < 2 {
                return Err("usage: jeo-bot ask <bot> <prompt> [--dry-run] [--json]".to_string());
            }
            let opts = parse_ask_options(rest)?;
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
        "room" => handle_room(&orch, rest),
        "schedule" => handle_schedule(&orch, rest),
        "memory" => handle_memory(&orch, rest),
        "mcp" => handle_mcp(&orch, rest),
        "orch" => handle_orch(&home, rest),
        "serve" => {
            validate_flags(
                rest,
                &["--allow-non-loopback"],
                &["--host", "--port", "--token", "--rate-limit"],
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
            let delivery_target = flag_value(rest, "--webhook");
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
            validate_flags(rest, &["--json"], &[])?;
            let id = first_positional(rest)
                .ok_or_else(|| "usage: jeo-bot memory forget <id>".to_string())?;
            let removed = orch.memory_forget(&id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": removed, "id": id })).unwrap()
                );
            } else {
                println!(
                    "{}",
                    if removed {
                        format!("Forgot memory '{id}'")
                    } else {
                        format!("Memory '{id}' not found")
                    }
                );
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
        other => Err(format!("unknown orch subcommand '{other}'")),
    }
}

fn run_repl(
    orch: &BotOrchestrator,
    default_bot: Option<&str>,
    default_opts: AskOptions,
) -> Result<(), String> {
    println!("jeo-bot v{VERSION} Secretary REPL (type /help for commands, /exit to quit)");
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut reader = stdin.lock();
    loop {
        print!("jeo-bot> ");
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
        match trimmed {
            "/exit" | "/quit" => break,
            "/help" => {
                println!(
                    "Slash commands: /bots /room /schedule /memory /policy /doctor /help /exit"
                );
                println!("Route message:  @<bot> <message>");
            }
            "/bots" => {
                for b in orch.list_bots().unwrap_or_default() {
                    println!("  {} ({})", b.slug, b.access_mode);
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
                    "  home={} tmux={} claude_cli={} logged_in={}",
                    orch.home.root.display(),
                    probe_tmux(),
                    claude_cli.available,
                    claude_cli.logged_in
                );
            }
            msg if msg.starts_with('@') => {
                if let Some((target, body)) = msg[1..].split_once(char::is_whitespace) {
                    match orch.ask(target, body.trim(), &default_opts) {
                        Ok(resp) => println!("{}", resp.text),
                        Err(e) => println!("error: {e}"),
                    }
                } else {
                    println!("usage: @<bot> <message>");
                }
            }
            msg => {
                if let Some(target) = default_bot {
                    match orch.ask(target, msg, &default_opts) {
                        Ok(resp) => println!("{}", resp.text),
                        Err(e) => println!("error: {e}"),
                    }
                } else {
                    println!("prefix with @<bot> <message> or type /help");
                }
            }
        }
    }
    Ok(())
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
                return Err(format!(
                    "unknown option '{flag}'. Run `jeo-bot --help` for usage."
                ));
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
            return Err(format!(
                "unknown option '{a}'. Run `jeo-bot --help` for usage."
            ));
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
    let timeout_secs = flag_value(args, "--timeout-secs")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| format!("invalid --timeout-secs '{s}'"))
        })
        .transpose()?;
    let skills_dirs = flag_values(args, "--skills-dir")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    Ok(AskOptions {
        dry_run: has_flag(args, "--dry-run"),
        provider,
        model: flag_value(args, "--model"),
        mock_replies,
        claude_config_dir: flag_value(args, "--claude-config-dir"),
        timeout_secs,
        skills_dirs,
    })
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
            | "--webhook"
            | "--source"
            | "--tags"
            | "--backend"
            | "--host"
            | "--port"
            | "--token"
            | "--rate-limit"
            | "--mock-reply"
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
            if !a.contains('=')
                && matches!(
                    a.as_str(),
                    "--slug"
                        | "--description"
                        | "--workspace"
                        | "--access"
                        | "--template"
                        | "--model"
                        | "--provider"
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
                        | "--webhook"
                        | "--source"
                        | "--tags"
                        | "--backend"
                        | "--host"
                        | "--port"
                        | "--token"
                        | "--rate-limit"
                        | "--mock-reply"
                )
            {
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

COMMANDS:
  chat [--bot <slug>] [--live] [options]     Interactive Secretary REPL
  doctor [--claude-config-dir <dir>] [--json] Check environment, Claude CLI, DB, orch, and policy mirror
  init [--json]                              Initialize ~/.jeo-bot registry and SQLite WAL DB
  create <slug|name> [--name <display>] [options] Create a bot persona (default: readonly)
  list [--json]                              List registered bots
  show <slug>                                Show bot config JSON
  edit <slug> [options]                      Update bot config or pause/resume
  rm <slug>                                  Remove a bot
  ask <bot> <prompt> [options]               Ask a bot (--provider mock|anthropic|claude-cli|openai|gemini|ollama)
                                             [--model <m>] [--skills-dir <dir>] [--claude-config-dir <dir>] [--timeout-secs <n>] [--dry-run] [--json]
  room create|list|post|history|stop         Multi-bot rooms with atomic WAL @mention handoffs
  schedule add|list|tick|remove              Cron / interval / once scheduler
  memory add|list|search|stats|compact|forget 3-tier memory (Core / FTS5 Recall / Archival + 14d tombstone)
  mcp list|check <bot>                       Per-bot MCP config & tool allowlist check
  orch status|backends [--json]              Standalone native orchestration backend status
  serve [--host 127.0.0.1] [--port 7878]     Local loopback HTTP/JSON-RPC daemon
  import [--source <dir>] [--dry-run]        Portable secret-redacted bot directory import (SOUL.md/MEMORY.md/bot.json)
  policy verify [--json]                     Run Rust mirror policy self-checks
  --version, --help                          Show version or help"
    );
}
