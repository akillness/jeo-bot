//! Stage 2 CLI subcommands (`--json`-capable):
//! - `jbs connector list|offer|configure|assign|ingest`
//! - `jbs skill list|install|toggle|rm`
//! - `jbs milestone list|create|update|link|rm`
//! - `jbs workspace add|list|ps|assign-bot|rm`
//! - `jbs safety screen`

use crate::{flag_value, has_flag};
use jeo_bot_bots::{BotOrchestrator, SkillInstallRequest};
use jeo_bot_policy::screen_layer1;
use jeo_bot_types::SafetySource;
use serde_json::json;
use std::fs;
use std::time::Instant;

fn emit_json(val: &serde_json::Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(val).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub(crate) fn run_connector(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    match sub {
        "list" => {
            let bot = flag_value(rest, "--bot");
            let view = orch
                .connector_catalog(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(view));
            }
            for c in &view.connectors {
                println!(
                    "{:<14} {:<12} {:<10} offer={} enabled={}",
                    c.slug, c.category, c.state, c.offer_status, c.enabled
                );
            }
            Ok(())
        }
        "offer" => {
            let slug = flag_value(rest, "--slug")
                .or_else(|| rest.first().cloned())
                .ok_or("usage: jbs connector offer <slug> [--status offered|accepted|dismissed]")?;
            let status = flag_value(rest, "--status").unwrap_or_else(|| "offered".into());
            let rec = orch
                .connector_offer(&slug, &status)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(rec));
            }
            println!("connector '{}' offer_status={}", rec.slug, rec.offer_status);
            Ok(())
        }
        "configure" => {
            let slug = flag_value(rest, "--slug")
                .or_else(|| rest.first().cloned())
                .ok_or(
                    "usage: jbs connector configure <slug> [--config '{...}'] [--secret-ref ENV]",
                )?;
            let cfg = flag_value(rest, "--config").unwrap_or_else(|| "{}".into());
            let sref = flag_value(rest, "--secret-ref");
            let enabled = !has_flag(rest, "--disable");
            let rec = orch
                .connector_configure(&slug, &cfg, sref.as_deref(), enabled)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(rec));
            }
            println!("configured connector '{}' state={}", rec.slug, rec.state);
            Ok(())
        }
        "assign" => {
            let bot = flag_value(rest, "--bot").ok_or("missing --bot <slug>")?;
            let conn = flag_value(rest, "--connector").ok_or("missing --connector <slug>")?;
            let scopes = flag_value(rest, "--scopes").unwrap_or_else(|| "[]".into());
            let enabled = !has_flag(rest, "--disable");
            let rec = orch
                .connector_assign_bot(&bot, &conn, enabled, &scopes)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(rec));
            }
            println!(
                "assigned '{}' -> '{}' enabled={}",
                rec.connector_slug, rec.bot_slug, rec.enabled
            );
            Ok(())
        }
        "ingest" => {
            let conn = flag_value(rest, "--connector").unwrap_or_else(|| "generic".into());
            let payload = flag_value(rest, "--payload").ok_or("missing --payload <text>")?;
            let out = orch
                .connector_ingest_event(&conn, &payload)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(out));
            }
            println!(
                "connector '{}' accepted={} verdict={}",
                out.connector_slug,
                out.accepted,
                out.screen.verdict.as_str()
            );
            Ok(())
        }
        other => Err(format!(
            "unknown connector subcommand '{other}' (expected: list|offer|configure|assign|ingest)"
        )),
    }
}

pub(crate) fn run_skill(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    match sub {
        "list" => {
            let bot = flag_value(rest, "--bot");
            let skills = orch
                .bot_skill_list(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "skills": skills }));
            }
            for s in &skills {
                println!(
                    "{:<12} {:<20} {:<8} lint={} enabled={}",
                    s.bot_slug, s.slug, s.source_kind, s.lint_status, s.enabled
                );
            }
            Ok(())
        }
        "install" => {
            let bot = flag_value(rest, "--bot").ok_or("missing --bot <slug>")?;
            let (kind, source) = if let Some(p) = flag_value(rest, "--folder") {
                ("folder", p)
            } else if let Some(u) = flag_value(rest, "--url") {
                ("url", u)
            } else if let Some(d) = flag_value(rest, "--doc") {
                ("doc", d)
            } else if let Some(df) = flag_value(rest, "--doc-file") {
                let txt = fs::read_to_string(&df).map_err(|e| format!("read --doc-file: {e}"))?;
                ("doc", txt)
            } else {
                return Err(
                    "usage: jbs skill install --bot <slug> (--folder <path> | --url <url> | --doc <md> | --doc-file <path>)"
                        .into(),
                );
            };
            let res = orch
                .bot_skill_install(SkillInstallRequest {
                    bot_slug: bot,
                    source_kind: kind.to_string(),
                    source,
                    title: flag_value(rest, "--title"),
                    slug: flag_value(rest, "--slug"),
                    allow_loopback: has_flag(rest, "--allow-loopback"),
                })
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(res));
            }
            println!(
                "installed skill '{}' for '{}' sha256={} lint={}",
                res.skill.slug, res.skill.bot_slug, res.skill.content_sha256, res.skill.lint_status
            );
            Ok(())
        }
        "toggle" => {
            let bot = flag_value(rest, "--bot").ok_or("missing --bot <slug>")?;
            let slug = flag_value(rest, "--slug").ok_or("missing --slug <slug>")?;
            let enabled = !has_flag(rest, "--disable");
            let s = orch
                .bot_skill_toggle(&bot, &slug, enabled)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(s));
            }
            println!("skill '{}' enabled={}", s.slug, s.enabled);
            Ok(())
        }
        "rm" => {
            let bot = flag_value(rest, "--bot").ok_or("missing --bot <slug>")?;
            let slug = flag_value(rest, "--slug").ok_or("missing --slug <slug>")?;
            let ok = orch.bot_skill_rm(&bot, &slug).map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "removed": ok }));
            }
            println!("removed={ok}");
            Ok(())
        }
        other => Err(format!(
            "unknown skill subcommand '{other}' (expected: list|install|toggle|rm)"
        )),
    }
}

pub(crate) fn run_milestone(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    match sub {
        "list" => {
            let list = orch.milestone_list().map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "milestones": list }));
            }
            for m in &list {
                println!(
                    "{:<16} {:<10} {:>3}%  {} ({}/{})",
                    m.milestone.id,
                    m.milestone.status,
                    m.progress_pct,
                    m.milestone.title,
                    m.done_links,
                    m.total_links
                );
            }
            Ok(())
        }
        "create" => {
            let title = flag_value(rest, "--title")
                .or_else(|| rest.first().cloned())
                .ok_or(
                    "usage: jbs milestone create --title <title> [--status active] [--owner <bot>]",
                )?;
            let desc = flag_value(rest, "--desc").unwrap_or_default();
            let status = flag_value(rest, "--status").unwrap_or_else(|| "planned".into());
            let due = flag_value(rest, "--due");
            let owner = flag_value(rest, "--owner");
            let ms = orch
                .milestone_create(&title, &desc, &status, due.as_deref(), owner.as_deref())
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(ms));
            }
            println!(
                "created milestone '{}' ({})",
                ms.milestone.id, ms.milestone.status
            );
            Ok(())
        }
        "update" => {
            let id = flag_value(rest, "--id")
                .or_else(|| rest.first().cloned())
                .ok_or("missing --id <milestone>")?;
            let ms = orch
                .milestone_update(
                    &id,
                    flag_value(rest, "--title").as_deref(),
                    flag_value(rest, "--desc").as_deref(),
                    flag_value(rest, "--status").as_deref(),
                    flag_value(rest, "--due").as_deref().map(Some),
                    flag_value(rest, "--owner").as_deref().map(Some),
                )
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(ms));
            }
            println!(
                "updated milestone '{}' ({})",
                ms.milestone.id, ms.milestone.status
            );
            Ok(())
        }
        "link" => {
            let id = flag_value(rest, "--id").ok_or("missing --id <milestone>")?;
            let kind = flag_value(rest, "--kind").unwrap_or_else(|| "todo".into());
            let target = flag_value(rest, "--target").ok_or("missing --target <id>")?;
            let label = flag_value(rest, "--label").unwrap_or_default();
            let done = has_flag(rest, "--done");
            let ms = orch
                .milestone_link(&id, &kind, &target, &label, done)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(ms));
            }
            println!(
                "linked {}:{} -> '{}' ({}%)",
                kind, target, ms.milestone.id, ms.progress_pct
            );
            Ok(())
        }
        "rm" => {
            let id = flag_value(rest, "--id")
                .or_else(|| rest.first().cloned())
                .ok_or("missing --id <milestone>")?;
            let ok = orch.milestone_delete(&id).map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "removed": ok }));
            }
            println!("removed={ok}");
            Ok(())
        }
        other => Err(format!(
            "unknown milestone subcommand '{other}' (expected: list|create|update|link|rm)"
        )),
    }
}

pub(crate) fn run_workspace(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("ps");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    match sub {
        "add" => {
            let path = flag_value(rest, "--path")
                .or_else(|| rest.first().cloned())
                .ok_or("usage: jbs workspace add --path <repo-dir> [--name <name>]")?;
            let name = flag_value(rest, "--name");
            let branch = flag_value(rest, "--branch");
            let repo = orch
                .workspace_repo_add(name.as_deref(), &path, branch.as_deref())
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(repo));
            }
            println!("registered repo '{}' ({})", repo.name, repo.repo_path);
            Ok(())
        }
        "list" | "ps" => {
            let ov = orch.workspace_overview().map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(ov));
            }
            for wt in &ov.worktrees {
                println!(
                    "{:<16} {:<24} dirty={} bot={} path={}",
                    wt.repo_name,
                    wt.branch,
                    wt.dirty,
                    wt.assigned_bot.as_deref().unwrap_or("-"),
                    wt.worktree_path
                );
            }
            Ok(())
        }
        "assign-bot" => {
            let repo = flag_value(rest, "--repo").ok_or("missing --repo <id-or-name>")?;
            let wt = flag_value(rest, "--worktree").ok_or("missing --worktree <path>")?;
            let bot = flag_value(rest, "--bot").ok_or("missing --bot <slug>")?;
            let mode = flag_value(rest, "--mode").unwrap_or_else(|| "readonly".into());
            let a = orch
                .workspace_assign_bot(&repo, &wt, &bot, &mode)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(a));
            }
            println!("assigned bot '{}' to '{}'", a.bot_slug, a.worktree_path);
            Ok(())
        }
        "rm" => {
            let id = flag_value(rest, "--id")
                .or_else(|| rest.first().cloned())
                .ok_or("missing --id <repo>")?;
            let ok = orch.workspace_repo_rm(&id).map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "removed": ok }));
            }
            println!("removed={ok}");
            Ok(())
        }
        other => Err(format!(
            "unknown workspace subcommand '{other}' (expected: add|list|ps|assign-bot|rm)"
        )),
    }
}

pub(crate) fn run_safety(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("screen");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    if sub != "screen" {
        return Err(format!(
            "unknown safety subcommand '{sub}' (expected: screen)"
        ));
    }
    let text = if let Some(t) = flag_value(rest, "--text") {
        t
    } else if let Some(f) = flag_value(rest, "--file") {
        fs::read_to_string(&f).map_err(|e| format!("read --file: {e}"))?
    } else {
        return Err(
            "usage: jbs safety screen (--text <s> | --file <path>) [--source webhook] [--json]"
                .into(),
        );
    };
    let source = flag_value(rest, "--source")
        .map(|s| SafetySource::parse_loose(&s))
        .unwrap_or(SafetySource::Webhook);
    let canary = flag_value(rest, "--canary");
    let t0 = Instant::now();
    let res = screen_layer1(&text, source, canary.as_deref());
    let latency_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if has_flag(rest, "--json") {
        return emit_json(&json!({
            "result": res,
            "latency_ms": latency_ms,
        }));
    }
    println!(
        "verdict={} risk_bps={} latency_ms={:.3} rules={}",
        res.verdict.as_str(),
        res.risk_bps,
        latency_ms,
        res.matched_rules.len()
    );
    Ok(())
}
