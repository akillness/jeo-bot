//! Phase S4-A compact CLI subcommands (`--json`-capable):
//! - `jbs subagents list --bot <slug> [--limit N] [--json]`
//! - `jbs subagents show <id> [--json]`
//! - `jbs memory-blocks list --bot <slug> [--json]`
//! - `jbs memory-blocks set --bot <slug> --key <block_key> --content <text> [--append] [--sensitivity <level>] [--json]`
//! - `jbs central list [--q <text>] [--as-of <iso>] [--limit N] [--json]`
//! - `jbs central promotions [--limit N] [--json]`

use crate::{flag_value, has_flag};
use jeo_bot_bots::BotOrchestrator;
use jeo_bot_policy::MemorySensitivity;
use jeo_bot_store::BotHome;
use serde_json::json;
use std::str::FromStr;

fn emit_json(val: &serde_json::Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(val).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub(crate) fn run_subagents(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let orch = BotOrchestrator::new(home.clone());

    match sub {
        "list" => {
            let bot = flag_value(rest, "--bot")
                .ok_or("usage: jbs subagents list --bot <slug> [--limit N] [--json]")?;
            let limit = flag_value(rest, "--limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(20);
            let runs = orch
                .list_bot_subagents(&bot, limit)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "bot": bot, "subagents": runs }));
            }
            if runs.is_empty() {
                println!("no sub-agent runs for '{bot}'");
                return Ok(());
            }
            for r in runs {
                println!(
                    "{:<22} role={:<11} state={:<15} steps={}/{} target={}",
                    r.id, r.role, r.state, r.steps_used, r.step_budget, r.execution_target
                );
            }
            Ok(())
        }
        "show" => {
            let id = flag_value(rest, "--id")
                .or_else(|| rest.first().filter(|a| !a.starts_with("--")).cloned())
                .ok_or("usage: jbs subagents show <id> [--json]")?;
            let Some((run, traces)) = orch.get_subagent_detail(&id).map_err(|e| e.to_string())?
            else {
                return Err(format!("sub-agent run '{id}' not found"));
            };
            if as_json {
                return emit_json(&json!({ "subagent": run, "traces": traces }));
            }
            println!(
                "{} bot={} role={} state={} steps={}/{} epoch={}",
                run.id,
                run.owner_bot_slug,
                run.role,
                run.state,
                run.steps_used,
                run.step_budget,
                run.lease_epoch
            );
            if let Some(s) = run.summary_text {
                println!("summary: {s}");
            }
            for t in traces {
                println!(
                    "  [step {} {}] {}",
                    t.step_index, t.event_kind, t.payload_redacted
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown subagents subcommand '{other}' (expected: list|show)"
        )),
    }
}

pub(crate) fn run_memory_blocks(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let orch = BotOrchestrator::new(home.clone());

    match sub {
        "list" => {
            let bot = flag_value(rest, "--bot")
                .ok_or("usage: jbs memory-blocks list --bot <slug> [--json]")?;
            let blocks = orch
                .list_bot_memory_blocks(&bot)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "bot": bot, "blocks": blocks }));
            }
            if blocks.is_empty() {
                println!("no memory blocks for '{bot}'");
                return Ok(());
            }
            for b in blocks {
                println!(
                    "{:<18} sens={:<16} v{} ({}/{})",
                    b.block_key,
                    b.sensitivity,
                    b.version,
                    b.content.chars().count(),
                    b.char_cap
                );
            }
            Ok(())
        }
        "set" => {
            let bot = flag_value(rest, "--bot").ok_or("missing --bot <slug>")?;
            let key = flag_value(rest, "--key").ok_or("missing --key <block_key>")?;
            let content = flag_value(rest, "--content").ok_or("missing --content <text>")?;
            let append = has_flag(rest, "--append");
            let sens = match flag_value(rest, "--sensitivity") {
                Some(raw) => Some(MemorySensitivity::from_str(&raw)?),
                None => None,
            };
            let block = orch
                .update_bot_memory_block(&bot, &key, &content, append, sens, None)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "block": block }));
            }
            println!(
                "saved {} for '{}' (sensitivity={}, v{})",
                block.block_key, block.bot_slug, block.sensitivity, block.version
            );
            Ok(())
        }
        other => Err(format!(
            "unknown memory-blocks subcommand '{other}' (expected: list|set)"
        )),
    }
}

pub(crate) fn run_central(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let orch = BotOrchestrator::new(home.clone());

    match sub {
        "list" => {
            let q = flag_value(rest, "--q");
            let as_of = flag_value(rest, "--as-of");
            let limit = flag_value(rest, "--limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            let entries = orch
                .query_central_ontology(q.as_deref(), as_of.as_deref(), limit)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({
                    "namespace": jeo_bot_policy::RESERVED_CENTRAL_BOT_SLUG,
                    "as_of": as_of,
                    "entries": entries
                }));
            }
            if entries.is_empty() {
                println!("no central ontology entries");
                return Ok(());
            }
            for e in entries {
                println!(
                    "{:<18} {} ({}) — {}",
                    e.id, e.canonical_name, e.provenance_tier, e.summary
                );
            }
            Ok(())
        }
        "promotions" => {
            let limit = flag_value(rest, "--limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            let promotions = orch
                .list_central_promotions(limit)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "promotions": promotions }));
            }
            for p in promotions {
                println!(
                    "{:<20} verdict={:<18} bots={} conf={}",
                    p.id,
                    p.schema_check_verdict,
                    p.source_bot_slugs.join(","),
                    p.confidence_bps
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown central subcommand '{other}' (expected: list|promotions)"
        )),
    }
}
