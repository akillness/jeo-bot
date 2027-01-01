//! Phase S4-D compact CLI subcommands (`--json`-capable):
//! - `jbs trust list [--bot <slug>] [--json]`
//! - `jbs trust eval --bot <slug> --action <class> --scope <scope> [--reversible] [--json]`
//! - `jbs trust undo --id <receipt_id> [--json]`
//! - `jbs companion show [--json]`
//! - `jbs companion set [--callsign <name>] [--tone warm_ko_haeyo|concise_ko|en_plain] [--tips on|off] [--json]`
//! - `jbs companion reset [--json]`

use crate::{flag_value, has_flag};
use jeo_bot_policy::{CompanionPreferencesInput, ToneStyle};
use jeo_bot_store::BotHome;
use serde_json::{json, Value};
use std::str::FromStr;

fn emit_json(val: &Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(val).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub(crate) fn run_trust(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let db = home.open_db().map_err(|e| e.to_string())?;

    match sub {
        "list" => {
            let bot = flag_value(rest, "--bot");
            let profiles = db
                .list_trust_profiles(bot.as_deref())
                .map_err(|e| e.to_string())?;
            let receipts = db
                .list_trust_receipts(bot.as_deref(), 20)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "profiles": profiles, "receipts": receipts }));
            }
            if profiles.is_empty() {
                println!("no trust profiles recorded yet");
                return Ok(());
            }
            for p in profiles {
                println!(
                    "{:<14} action={:<24} scope={:<18} level=L{} clean={} undos={} locked={}",
                    p.bot_slug,
                    p.action_class,
                    p.target_scope,
                    p.trust_level,
                    p.consecutive_clean_approvals,
                    p.undo_or_reject_count,
                    p.hard_gate_locked
                );
            }
            Ok(())
        }
        "eval" => {
            let bot = flag_value(rest, "--bot")
                .ok_or("usage: jbs trust eval --bot <slug> --action <class> --scope <scope> [--reversible] [--json]")?;
            let action = flag_value(rest, "--action").ok_or("missing --action <class>")?;
            let scope = flag_value(rest, "--scope").unwrap_or_else(|| "global".to_string());
            let reversible = has_flag(rest, "--reversible");
            let (eval, profile) = db
                .evaluate_trust_action(&bot, &action, &scope, reversible, None)
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "evaluation": eval, "profile": profile }));
            }
            println!(
                "level={} mode={} blast={} guard_ms={} hard_gate_locked={}",
                eval.effective_level.as_str(),
                eval.execution_mode.as_str(),
                eval.blast_radius.as_str(),
                eval.guard_ms,
                eval.hard_gate_locked
            );
            Ok(())
        }
        "undo" => {
            let id = flag_value(rest, "--id")
                .ok_or("usage: jbs trust undo --id <receipt_id> [--json]")?;
            let out = db.undo_trust_receipt(&id).map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(
                    &json!({ "ok": true, "receipt": out.receipt, "profile": out.profile }),
                );
            }
            println!(
                "undid {} -> demoted {}:{} to L{}",
                out.receipt.receipt_id,
                out.profile.bot_slug,
                out.profile.action_class,
                out.profile.trust_level
            );
            Ok(())
        }
        other => Err(format!(
            "unknown `jbs trust` subcommand '{other}' (expected list|eval|undo)"
        )),
    }
}

pub(crate) fn run_companion(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("show");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let db = home.open_db().map_err(|e| e.to_string())?;

    match sub {
        "show" => {
            let prefs = db.get_companion_preferences().map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "preferences": prefs }));
            }
            println!(
                "callsign={} tone={} tips={} sensitivity={}",
                prefs.display_callsign.as_deref().unwrap_or("(none)"),
                prefs.tone_style,
                prefs.mascot_proactive_tips,
                prefs.sensitivity
            );
            Ok(())
        }
        "set" => {
            let current = db.get_companion_preferences().map_err(|e| e.to_string())?;
            let tone = match flag_value(rest, "--tone") {
                Some(raw) => ToneStyle::from_str(&raw)?,
                None => ToneStyle::from_str(&current.tone_style).unwrap_or(ToneStyle::WarmKoHaeyo),
            };
            let callsign = flag_value(rest, "--callsign").or(current.display_callsign);
            let tips = match flag_value(rest, "--tips") {
                Some(v) => match v.trim().to_ascii_lowercase().as_str() {
                    "on" | "true" | "1" => true,
                    "off" | "false" | "0" => false,
                    other => {
                        return Err(format!("invalid --tips value '{other}' (expected on|off)"))
                    }
                },
                None => current.mascot_proactive_tips,
            };
            let saved = db
                .upsert_companion_preferences(&CompanionPreferencesInput {
                    display_callsign: callsign,
                    tone_style: tone,
                    quiet_hours_json: Some(current.quiet_hours_json),
                    briefing_cadence_json: Some(current.briefing_cadence_json),
                    mascot_proactive_tips: tips,
                })
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "ok": true, "preferences": saved }));
            }
            println!(
                "updated companion preferences (sensitivity={})",
                saved.sensitivity
            );
            Ok(())
        }
        "reset" => {
            let prefs = db
                .reset_companion_preferences()
                .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "ok": true, "preferences": prefs }));
            }
            println!("reset companion preferences to private_only defaults");
            Ok(())
        }
        other => Err(format!(
            "unknown `jbs companion` subcommand '{other}' (expected show|set|reset)"
        )),
    }
}
