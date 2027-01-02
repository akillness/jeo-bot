//! Phase S4-B compact CLI subcommands (`--json`-capable):
//! - `jbs verified-skills list --bot <slug> [--json]`
//! - `jbs verified-skills distill --bot <slug> [--intent <text>] [--slug <skill>] [--json]`
//! - `jbs verified-skills replay --bot <slug> --id <contract_id> [--json]`
//! - `jbs verified-skills confirm --bot <slug> --id <contract_id> --yes [--json]`
//! - `jbs verified-skills promote --bot <slug> --id <contract_id> --secondary-bot <slug2> --yes [--json]`
//! - `jbs verified-skills prune --bot <slug> --id <contract_id> [--idle-days N] [--json]`
//! - `jbs verified-skills central [--json]`

use crate::{flag_value, has_flag};
use jeo_bot_bots::{BotOrchestrator, DistillRequest, SkillSandboxRunner};
use jeo_bot_orch::sandbox::OrchSandboxRunner;
use jeo_bot_plugins::{project_unified_skill_registry, KgSkillSnapshot};
use jeo_bot_store::BotHome;
use serde_json::json;

fn emit_json(val: &serde_json::Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(val).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub(crate) fn run_verified_skills(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let orch = BotOrchestrator::new(home.clone());
    let runner = OrchSandboxRunner;

    match sub {
        "list" => {
            let bot = flag_value(rest, "--bot")
                .ok_or("usage: jbs verified-skills list --bot <slug> [--json]")?;
            let contracts = orch
                .list_verified_skills(&bot)
                .map_err(|e| e.to_string())?;
            let kg_snaps: Vec<KgSkillSnapshot> = orch
                .open_kg()
                .ok()
                .and_then(|kg| kg.list_skills(Some(&bot)).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|s| KgSkillSnapshot {
                    bot_slug: s.bot_slug,
                    name: s.name,
                    state: s.state,
                    content_sha256: s.content_sha256,
                })
                .collect();
            let bridge = home
                .open_db()
                .map_err(|e| e.to_string())
                .and_then(|db| {
                    project_unified_skill_registry(&db, Some(&bot), &kg_snaps)
                        .map_err(|e| e.to_string())
                })?;
            if as_json {
                return emit_json(&json!({
                    "bot": bot,
                    "contracts": contracts,
                    "bridge": bridge
                }));
            }
            if contracts.is_empty() {
                println!("no verified skill contracts for '{bot}'");
                return Ok(());
            }
            for c in contracts {
                println!(
                    "{:<20} slug={:<22} state={:<16} backend={:<12} q={} i={}",
                    c.contract_id,
                    c.skill_slug,
                    c.state,
                    c.sandbox_backend,
                    c.quality_failures,
                    c.infra_failures
                );
            }
            Ok(())
        }
        "distill" => {
            let bot = flag_value(rest, "--bot")
                .ok_or("usage: jbs verified-skills distill --bot <slug> [--intent <text>] [--slug <skill>] [--json]")?;
            let out = orch
                .distill_verified_skill(&DistillRequest {
                    bot_slug: bot,
                    intent_cluster: flag_value(rest, "--intent"),
                    skill_slug_override: flag_value(rest, "--slug"),
                    min_evidence: None,
                    sandbox_backend: Some(runner.backend_name().to_string()),
                })
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(out));
            }
            println!(
                "distilled {} ({}) state={}",
                out.contract.contract_id, out.contract.skill_slug, out.contract.state
            );
            Ok(())
        }
        "replay" => {
            let _bot = flag_value(rest, "--bot");
            let id = flag_value(rest, "--id")
                .ok_or("usage: jbs verified-skills replay --bot <slug> --id <contract_id> [--json]")?;
            let rep = orch
                .replay_verified_skill(&runner, &id)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(rep));
            }
            println!(
                "replay {} decision={} passed={} rubric_bps={} delta_bps={} backend={}",
                rep.contract.contract_id,
                rep.decision,
                rep.passed,
                rep.replay.rubric_bps,
                rep.replay.comparative_delta_bps,
                rep.replay.sandbox_backend
            );
            Ok(())
        }
        "confirm" => {
            let _bot = flag_value(rest, "--bot");
            let id = flag_value(rest, "--id")
                .ok_or("usage: jbs verified-skills confirm --bot <slug> --id <contract_id> --yes [--json]")?;
            let yes = has_flag(rest, "--yes");
            let rec = orch
                .confirm_verified_skill(&id, yes)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "contract": rec }));
            }
            println!("confirmed {} state={}", rec.contract_id, rec.state);
            Ok(())
        }
        "promote" => {
            let _bot = flag_value(rest, "--bot");
            let id = flag_value(rest, "--id")
                .ok_or("usage: jbs verified-skills promote --bot <slug> --id <contract_id> --secondary-bot <slug2> --yes [--json]")?;
            let secondary = flag_value(rest, "--secondary-bot")
                .ok_or("missing --secondary-bot <slug2>")?;
            let yes = has_flag(rest, "--yes");
            let rep = orch
                .promote_verified_skill_to_central(&runner, &id, &secondary, yes)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(rep));
            }
            println!("promote {} approved={} reason={}", id, rep.approved, rep.reason);
            Ok(())
        }
        "prune" => {
            let _bot = flag_value(rest, "--bot");
            let id = flag_value(rest, "--id")
                .ok_or("usage: jbs verified-skills prune --bot <slug> --id <contract_id> [--idle-days N] [--json]")?;
            let idle = flag_value(rest, "--idle-days").and_then(|s| s.parse::<u32>().ok());
            let rep = orch
                .prune_verified_skill(&id, idle)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(rep));
            }
            println!(
                "prune {} action={} reason={} q_rate_bps={} infra={}",
                id, rep.action, rep.reason, rep.quality_failure_rate_bps, rep.infra_failures
            );
            Ok(())
        }
        "central" => {
            let skills = orch
                .list_central_verified_skills()
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "scope": "central", "skills": skills }));
            }
            if skills.is_empty() {
                println!("no central verified skills");
                return Ok(());
            }
            for s in skills {
                println!(
                    "{:<20} slug={:<22} backend={:<12} sha={}..",
                    s.contract_id,
                    s.skill_slug,
                    s.sandbox_backend,
                    &s.content_sha256[..s.content_sha256.len().min(12)]
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown verified-skills subcommand '{other}' (expected: list|distill|replay|confirm|promote|prune|central)"
        )),
    }
}
