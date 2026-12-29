//! CLI subcommands for Phase B self-evolving features:
//! `jeo-bot evolve kg|skill|jev|code ...`
//!
//! `skill approve` and `skill retire` fail closed without explicit `--confirm-owner`.

use jeo_bot_bots::{BotOrchestrator, CuaActionRequest};
use jeo_bot_jev::{
    HttpJevClient, HttpJevConfig, LocalBgeM3Http, LocalBgeRerankerClient, DEFAULT_BGE_EMBED_MODEL,
};
use jeo_bot_kg::KgDb;
use jeo_bot_policy::{
    sanitize_for_storage_and_display, strip_url_credentials_and_query, BrowserActionContext,
    CuaSecurityContext, DEFAULT_KG_MEMORY_BUDGET_CHARS,
};
use jeo_bot_types::{JevClient, RerankClient};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

fn is_cli_sha256_field(key: Option<&str>, val: &str) -> bool {
    matches!(
        key,
        Some(
            "receipt_sha256"
                | "content_sha256"
                | "jev_receipt_sha256"
                | "schema_hash"
                | "recall_sha256"
                | "charter_sha256"
                | "expected_content_sha256"
                | "on_disk_sha256"
        )
    ) && val.len() == 64
        && val
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn sanitize_cli_json_value(v: &Value, key: Option<&str>) -> Value {
    match v {
        Value::String(s) => {
            if is_cli_sha256_field(key, s) {
                Value::String(s.clone())
            } else if key.is_some_and(|k| k.ends_with("_url") || k == "url" || k == "endpoint") {
                Value::String(strip_url_credentials_and_query(s))
            } else {
                Value::String(sanitize_for_storage_and_display(s))
            }
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| sanitize_cli_json_value(item, key))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map {
                let ck = sanitize_for_storage_and_display(k);
                out.insert(ck, sanitize_cli_json_value(val, Some(k.as_str())));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn format_cli_json_sanitized(raw: &Value) -> Result<String, String> {
    let clean = sanitize_cli_json_value(raw, None);
    serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())
}

fn print_sanitized_json(val: &Value) -> Result<(), String> {
    println!("{}", format_cli_json_sanitized(val)?);
    Ok(())
}

fn print_sanitized_line(line: &str) {
    println!("{}", sanitize_for_storage_and_display(line));
}

fn format_coverage_pct(pct: Option<u8>) -> String {
    match pct {
        Some(v) => format!("{v}%"),
        None => "n/a".to_string(),
    }
}

struct ParsedArgs {
    flags: BTreeSet<String>,
    values: BTreeMap<String, String>,
    positionals: Vec<String>,
}

impl ParsedArgs {
    fn has(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    fn get(&self, flag: &str) -> Option<&str> {
        self.values.get(flag).map(String::as_str)
    }
}

fn parse_args(
    args: &[String],
    allowed_bool: &[&str],
    allowed_val: &[&str],
) -> Result<ParsedArgs, String> {
    let mut flags = BTreeSet::new();
    let mut values = BTreeMap::new();
    let mut positionals = Vec::new();
    let mut i = 0;
    let mut after_dd = false;

    while i < args.len() {
        let a = &args[i];
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') && a != "-" {
            if let Some((flag, val)) = a.split_once('=') {
                if allowed_val.contains(&flag) {
                    values.insert(flag.to_string(), val.to_string());
                    i += 1;
                    continue;
                }
                if allowed_bool.contains(&flag) {
                    return Err(format!("flag '{flag}' does not accept a value"));
                }
                return Err(format!("unknown option '{flag}'"));
            }
            if allowed_val.contains(&a.as_str()) {
                let next = args
                    .get(i + 1)
                    .ok_or_else(|| format!("missing value for '{a}'"))?;
                values.insert(a.clone(), next.clone());
                i += 2;
                continue;
            }
            if allowed_bool.contains(&a.as_str()) {
                flags.insert(a.clone());
                i += 1;
                continue;
            }
            return Err(format!("unknown option '{a}'"));
        }
        positionals.push(a.clone());
        i += 1;
    }

    Ok(ParsedArgs {
        flags,
        values,
        positionals,
    })
}

pub(crate) fn handle_evolve(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let Some(group) = args.first().map(String::as_str) else {
        return Err(
            "usage: jeo-bot evolve <status|cua-status|cua-eval|kg|skill|jev|code> [subcommand] [options]"
                .to_string(),
        );
    };
    let rest = &args[1..];
    match group {
        "status" => handle_status(orch, rest),
        "cua-status" => handle_cua_status(orch, rest),
        "cua-eval" => handle_cua_eval(orch, rest),
        "kg" => handle_kg(orch, rest),
        "skill" => handle_skill(orch, rest),
        "jev" => handle_jev(orch, rest),
        "code" => handle_code(orch, rest),
        other => Err(format!(
            "unknown evolve group '{other}' (expected: status, cua-status, cua-eval, kg, skill, jev, code)"
        )),
    }
}

fn handle_status(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let p = parse_args(args, &["--json"], &["--bot"])?;
    if !p.positionals.is_empty() {
        return Err("usage: jeo-bot evolve status [--bot <slug>] [--json]".to_string());
    }
    let bot = p.get("--bot");
    if let Some(slug) = bot {
        let _ = orch.home.load_bot(slug).map_err(|e| e.to_string())?;
    }
    let overview = orch.evolve_overview(bot).map_err(|e| e.to_string())?;
    if p.has("--json") {
        let val = serde_json::to_value(&overview).map_err(|e| e.to_string())?;
        print_sanitized_json(&val)?;
    } else {
        let drift = &overview.ontology.drift;
        let st = &overview.ontology.kg_storage;
        print_sanitized_line(&format!(
            "Self-Evolving Status (bot={} rattleCompilerExecuted={})",
            overview.bot.as_deref().unwrap_or("none"),
            overview.rattle_compiler_executed
        ));
        print_sanitized_line(&format!(
            "  JEV:      mode={} bulkhead_in_flight={} high_waiters={} breakers={} decisions={} receipts={}",
            overview.jev.mode,
            overview.jev.bulkhead_in_flight,
            overview.jev.bulkhead_high_waiters,
            overview.jev.breakers.len(),
            overview.jev.recent_decisions.len(),
            overview.jev.receipt_entries.len(),
        ));
        print_sanitized_line(&format!(
            "  RTK:      runs={} saved={}B (~{} tok, {}%)",
            overview.jev.rtk.total_runs,
            overview.jev.rtk.total_omitted_bytes,
            overview.jev.rtk.estimated_tokens_saved,
            overview.jev.rtk.savings_percent,
        ));
        print_sanitized_line(&format!(
            "  P2 eval:  active_interactive={} completed={} yielded_busy={} deferred={}",
            overview.jev.p2_eval.active_interactive_turns,
            overview.jev.p2_eval.completed,
            overview.jev.p2_eval.yielded_busy,
            overview.jev.p2_eval.deferred,
        ));
        print_sanitized_line(&format!(
            "  Ontology: types={} preds={} entities={} edges={} drift={:.3} halted={} violations={} snapshots={}",
            drift.active_types,
            drift.active_predicates,
            drift.entities,
            drift.relations,
            drift.drift_score,
            drift.drift_halted,
            drift.violations.len(),
            drift.snapshots.len(),
        ));
        print_sanitized_line(&format!(
            "  kg.db:    v{} exists={} {}B/{}B ({:.1}%) pages={}/{}",
            st.schema_version,
            st.exists,
            st.total_bytes,
            st.max_bytes,
            st.usage_percent,
            st.page_count,
            st.max_page_count,
        ));
        print_sanitized_line(&format!(
            "  Skills:   needs_confirm={} quarantined={} total={}",
            overview.skills.pending_confirm.len(),
            overview.skills.quarantined.len(),
            overview.skills.all_skills.len(),
        ));
        print_sanitized_line(&format!(
            "  CUA:      enabled={} evaluated={} receipts={} ({}) allowed={} denied={} needs_confirm={}",
            overview.cua.enabled,
            overview.cua.evaluated_count,
            overview.cua.receipt_count,
            format_coverage_pct(overview.cua.receipt_coverage_pct),
            overview.cua.allowed_count,
            overview.cua.denied_count,
            overview.cua.needs_confirm_count,
        ));
    }
    Ok(())
}

fn handle_cua_status(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let p = parse_args(args, &["--json"], &["--bot", "--limit"])?;
    if !p.positionals.is_empty() {
        return Err(
            "usage: jeo-bot evolve cua-status [--bot <slug>] [--limit <n>] [--json]".to_string(),
        );
    }
    let bot = p.get("--bot");
    if let Some(slug) = bot {
        let _ = orch.home.load_bot(slug).map_err(|e| e.to_string())?;
    }
    let limit = p
        .get("--limit")
        .map(|s| s.parse::<usize>().map_err(|_| "invalid --limit value"))
        .transpose()?
        .unwrap_or(40)
        .clamp(1, 200);
    let view = orch
        .evolve_cua_status(bot, limit)
        .map_err(|e| e.to_string())?;
    if p.has("--json") {
        let val = serde_json::to_value(&view).map_err(|e| e.to_string())?;
        print_sanitized_json(&val)?;
    } else {
        print_sanitized_line(&format!(
            "CUA Gate: enabled={} require_jev_p0_enforce={} require_hitl={} rate={}/min steps={} repeats={}",
            view.enabled,
            view.require_jev_p0_enforce,
            view.require_hitl_for_sensitive,
            view.max_actions_per_min,
            view.max_steps,
            view.max_repeats,
        ));
        print_sanitized_line(&format!(
            "  Evaluated: {} | Receipts: {} ({}) | Allowed: {} | Denied: {} | NeedsConfirm: {}",
            view.evaluated_count,
            view.receipt_count,
            format_coverage_pct(view.receipt_coverage_pct),
            view.allowed_count,
            view.denied_count,
            view.needs_confirm_count,
        ));
        if let Some(ref err) = view.config_error {
            print_sanitized_line(&format!("  Config error: {err}"));
        }
        if !view.recent_denials.is_empty() {
            print_sanitized_line(&format!("  Recent denials: {}", view.recent_denials.len()));
            for d in view.recent_denials.iter().take(10) {
                print_sanitized_line(&format!(
                    "    - {} stage={} reason={}",
                    d.get("action").and_then(|v| v.as_str()).unwrap_or("?"),
                    d.get("stage").and_then(|v| v.as_str()).unwrap_or("?"),
                    d.get("reason").and_then(|v| v.as_str()).unwrap_or("?"),
                ));
            }
        }
    }
    Ok(())
}

fn handle_cua_eval(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let p = parse_args(
        args,
        &[
            "--json",
            "--password-input",
            "--oauth-flow",
            "--payment-flow",
            "--probe-failed",
            "--secure-input",
            "--confirm-owner",
        ],
        &[
            "--action",
            "--session",
            "--app",
            "--bundle-id",
            "--url",
            "--page-origin",
            "--form-action-origin",
            "--chord",
            "--text",
            "--target-fingerprint",
            "--input-json",
        ],
    )?;
    let bot = p.positionals.first().ok_or_else(|| {
        "usage: jeo-bot evolve cua-eval <bot> [--action <act> ... | --input-json <json>] [--json]"
            .to_string()
    })?;
    let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
    let input_val: Option<Value> = match p.get("--input-json") {
        Some(raw) => {
            let v: Value =
                serde_json::from_str(raw).map_err(|e| format!("invalid --input-json: {e}"))?;
            if !v.is_object() {
                return Err("--input-json must be a JSON object".to_string());
            }
            Some(v)
        }
        None => None,
    };
    let json_opt_str = |json_key: &str| -> Result<Option<String>, String> {
        let Some(ref v) = input_val else {
            return Ok(None);
        };
        match v.get(json_key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("--input-json field '{json_key}' must be a string")),
        }
    };
    let json_opt_bool = |json_key: &str| -> Result<Option<bool>, String> {
        let Some(ref v) = input_val else {
            return Ok(None);
        };
        match v.get(json_key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(format!("--input-json field '{json_key}' must be a boolean")),
        }
    };
    let json_opt_u32 = |json_key: &str| -> Result<Option<u32>, String> {
        let Some(ref v) = input_val else {
            return Ok(None);
        };
        match v.get(json_key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(n)) => n
                .as_u64()
                .and_then(|u| u32::try_from(u).ok())
                .map(Some)
                .ok_or_else(|| format!("--input-json field '{json_key}' must be a u32 integer")),
            Some(_) => Err(format!(
                "--input-json field '{json_key}' must be a u32 integer"
            )),
        }
    };
    let get_str = |flag: &str, json_key: &str| -> Result<Option<String>, String> {
        // Always type-check JSON field even if CLI flag overrides it (N2).
        let jv = json_opt_str(json_key)?;
        Ok(p.get(flag).map(str::to_string).or(jv))
    };
    let get_bool_opt = |flag: &str, json_key: &str| -> Result<Option<bool>, String> {
        let jv = json_opt_bool(json_key)?;
        if p.has(flag) {
            Ok(Some(true))
        } else {
            Ok(jv)
        }
    };
    let action = get_str("--action", "action")?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "missing required --action (or action in --input-json)".to_string())?;
    let url = get_str("--url", "url")?;
    let page_origin = get_str("--page-origin", "page_origin")?;
    let form_action_origin = get_str("--form-action-origin", "form_action_origin")?;
    let target_is_password_input = get_bool_opt("--password-input", "target_is_password_input")?;
    let is_oauth_or_consent_flow = get_bool_opt("--oauth-flow", "is_oauth_or_consent_flow")?;
    let is_payment_flow = get_bool_opt("--payment-flow", "is_payment_flow")?;
    let has_browser = url.is_some()
        || page_origin.is_some()
        || form_action_origin.is_some()
        || target_is_password_input.is_some()
        || is_oauth_or_consent_flow.is_some()
        || is_payment_flow.is_some();
    let browser = has_browser.then_some(BrowserActionContext {
        url,
        page_origin,
        form_action_origin,
        target_is_password_input: target_is_password_input.unwrap_or(false),
        is_oauth_or_consent_flow: is_oauth_or_consent_flow.unwrap_or(false),
        is_payment_flow: is_payment_flow.unwrap_or(false),
    });
    let req = CuaActionRequest {
        action,
        chord: get_str("--chord", "chord")?,
        text: get_str("--text", "text")?,
        target_fingerprint: get_str("--target-fingerprint", "target_fingerprint")?,
        ctx: CuaSecurityContext {
            app: get_str("--app", "app")?,
            bundle_id: get_str("--bundle-id", "bundle_id")?,
            pid: json_opt_u32("pid")?,
            secure_input_enabled: get_bool_opt("--secure-input", "secure_input_enabled")?
                .unwrap_or(false),
            probe_failed: get_bool_opt("--probe-failed", "probe_failed")?.unwrap_or(false),
            is_darwin: cfg!(target_os = "macos"),
            browser,
        },
        owner_confirmed: get_bool_opt("--confirm-owner", "owner_confirmed")?.unwrap_or(false),
        session_id: get_str("--session", "session_id")?.unwrap_or_else(|| "cli".to_string()),
    };
    let verdict = orch
        .authorize_cua_action(bot, &req)
        .map_err(|e| e.to_string())?;
    if p.has("--json") {
        let val = serde_json::to_value(&verdict).map_err(|e| e.to_string())?;
        print_sanitized_json(&val)?;
    } else {
        print_sanitized_line(&format!(
            "CUA eval @{bot}: action={} allowed={} needs_confirm={} stage={} verdict={} receipt={}",
            verdict.action,
            verdict.allowed,
            verdict.needs_confirm,
            verdict.stage.as_str(),
            verdict.jev_verdict.as_str(),
            verdict.receipt_sha256,
        ));
        if let Some(ref reason) = verdict.reason {
            print_sanitized_line(&format!("  reason: {reason}"));
        }
    }
    Ok(())
}

fn handle_kg(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(
            "usage: jeo-bot evolve kg <stats|search|ontology|rollback|export-turtle> [options]"
                .to_string(),
        );
    };
    let rest = &args[1..];
    let kg = orch.open_kg().map_err(|e| e.to_string())?;
    match sub {
        "stats" => {
            let p = parse_args(rest, &["--json"], &["--bot"])?;
            if !p.positionals.is_empty() {
                return Err("usage: jeo-bot evolve kg stats [--bot <slug>] [--json]".to_string());
            }
            if let Some(bot) = p.get("--bot") {
                let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            }
            let stats = kg.stats(p.get("--bot")).map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!(
                    "kg.db v{}: entities={} relations={} vectors={} episodes={} pages={}/{} db={}B wal={}B",
                    stats.schema_version,
                    stats.entities,
                    stats.relations,
                    stats.vectors,
                    stats.episodes,
                    stats.page_count,
                    stats.max_page_count,
                    stats.db_bytes,
                    stats.wal_bytes
                ));
            }
            Ok(())
        }
        "search" => {
            let p = parse_args(rest, &["--json"], &["--budget"])?;
            if p.positionals.len() < 2 {
                return Err(
                    "usage: jeo-bot evolve kg search <bot> <query> [--budget <chars>] [--json]"
                        .to_string(),
                );
            }
            let bot = &p.positionals[0];
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let query = p.positionals[1..].join(" ");
            let budget = p
                .get("--budget")
                .map(|s| s.parse::<usize>().map_err(|_| "invalid --budget value"))
                .transpose()?
                .unwrap_or(DEFAULT_KG_MEMORY_BUDGET_CHARS);
            let packed = kg
                .hybrid_search_and_pack(bot, &query, None, None, None, &[], budget)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&packed).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else if packed.hits.is_empty() {
                print_sanitized_line("No KG hits.");
            } else {
                print_sanitized_line(&packed.prompt_block);
            }
            Ok(())
        }
        "ontology" => {
            let p = parse_args(rest, &["--json"], &[])?;
            let bot = p
                .positionals
                .first()
                .ok_or_else(|| "usage: jeo-bot evolve kg ontology <bot> [--json]".to_string())?;
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let _ = kg
                .ensure_bootstrap_ontology(bot)
                .map_err(|e| e.to_string())?;
            let versions = kg.list_ontology_versions(bot).map_err(|e| e.to_string())?;
            let violations = kg
                .validate_ontology_invariants(bot)
                .map_err(|e| e.to_string())?;
            let snap = kg
                .current_ontology_snapshot(bot)
                .map_err(|e| e.to_string())?;
            let out = json!({
                "bot": bot,
                "types": snap.types.len(),
                "predicates": snap.predicates.len(),
                "versions": versions,
                "violations": violations,
            });
            if p.has("--json") {
                print_sanitized_json(&out)?;
            } else {
                print_sanitized_line(&format!(
                    "Ontology @{bot}: {} types, {} predicates, {} version(s), {} violation(s)",
                    snap.types.len(),
                    snap.predicates.len(),
                    versions.len(),
                    violations.len()
                ));
            }
            Ok(())
        }
        "rollback" => {
            let p = parse_args(rest, &["--json"], &["--version"])?;
            let bot = p.positionals.first().ok_or_else(|| {
                "usage: jeo-bot evolve kg rollback <bot> --version <n> [--json]".to_string()
            })?;
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let target_ver: i64 = p
                .get("--version")
                .ok_or_else(|| "missing required --version <n>".to_string())?
                .parse()
                .map_err(|_| "invalid --version integer".to_string())?;
            let rolled = kg
                .rollback_ontology(bot, target_ver)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&rolled).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!(
                    "Rolled back @{bot} ontology to snapshot v{target_ver} as new version v{} (hash={})",
                    rolled.version, rolled.schema_hash
                ));
            }
            Ok(())
        }
        "export-turtle" => {
            let p = parse_args(rest, &["--json"], &[])?;
            let bot = p.positionals.first().ok_or_else(|| {
                "usage: jeo-bot evolve kg export-turtle <bot> [--json]".to_string()
            })?;
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let turtle = kg.export_turtle(bot).map_err(|e| e.to_string())?;
            if p.has("--json") {
                print_sanitized_json(&json!({ "bot": bot, "turtle": turtle }))?;
            } else {
                print!("{}", sanitize_for_storage_and_display(&turtle));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown kg subcommand '{other}' (expected: stats, search, ontology, rollback, export-turtle)"
        )),
    }
}

fn handle_skill(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(
            "usage: jeo-bot evolve skill <list|quarantine|restore|approve|retire> [options]"
                .to_string(),
        );
    };
    let rest = &args[1..];
    let kg = orch.open_kg().map_err(|e| e.to_string())?;
    match sub {
        "list" => {
            let p = parse_args(rest, &["--json"], &["--bot"])?;
            if p.positionals.len() > 1 {
                return Err(
                    "usage: jeo-bot evolve skill list [<bot> | --bot <slug>] [--json]".to_string(),
                );
            }
            let bot_filter = match (p.get("--bot"), p.positionals.first().map(String::as_str)) {
                (Some(flag_bot), Some(pos_bot)) if flag_bot != pos_bot => {
                    return Err(format!(
                        "conflicting bot selectors: --bot '{flag_bot}' and positional '{pos_bot}'"
                    ));
                }
                (Some(flag_bot), _) => Some(flag_bot),
                (None, Some(pos_bot)) => Some(pos_bot),
                (None, None) => None,
            };
            if let Some(bot) = bot_filter {
                let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            }
            let skills = kg.list_skills(bot_filter).map_err(|e| e.to_string())?;
            if p.has("--json") {
                print_sanitized_json(&json!({ "skills": skills }))?;
            } else if skills.is_empty() {
                print_sanitized_line("No registered skills.");
            } else {
                for s in skills {
                    print_sanitized_line(&format!(
                        "{}/{} state={} origin={} protected={} ok={} qfail={} ifail={}",
                        s.bot_slug,
                        s.name,
                        s.state,
                        s.origin,
                        s.is_protected,
                        s.total_succeeded,
                        s.quality_failed,
                        s.infra_failed
                    ));
                }
            }
            Ok(())
        }
        "quarantine" => {
            let p = parse_args(rest, &["--json"], &["--reason"])?;
            if p.positionals.len() < 2 {
                return Err(
                    "usage: jeo-bot evolve skill quarantine <bot> <skill> [--reason <text>] [--json]"
                        .to_string(),
                );
            }
            let bot = &p.positionals[0];
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let skill = &p.positionals[1];
            let reason = p.get("--reason").unwrap_or("manual_quarantine");
            let skills_root = orch.home.bot_dir(bot).join("skills");
            let manifest = kg
                .quarantine_skill(bot, &skills_root, skill, reason)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&manifest).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!(
                    "Quarantined @{bot}/{skill} into batch '{}' (sha256={})",
                    manifest.batch_id, manifest.content_sha256
                ));
            }
            Ok(())
        }
        "restore" => {
            let p = parse_args(rest, &["--json"], &["--batch"])?;
            let bot = p.positionals.first().ok_or_else(|| {
                "usage: jeo-bot evolve skill restore <bot> --batch <id> [--json]".to_string()
            })?;
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let batch_id = p
                .get("--batch")
                .ok_or_else(|| "missing required --batch <id>".to_string())?;
            let skills_root = orch.home.bot_dir(bot).join("skills");
            let restored = kg
                .restore_quarantined_skill(bot, &skills_root, batch_id)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&restored).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!(
                    "Restored @{bot}/{} from batch '{batch_id}' (hash verified)",
                    restored.skill_name
                ));
            }
            Ok(())
        }
        "approve" => {
            let p = parse_args(rest, &["--json", "--confirm-owner"], &[])?;
            if p.positionals.len() < 2 {
                return Err(
                    "usage: jeo-bot evolve skill approve <bot> <skill> --confirm-owner [--json]"
                        .to_string(),
                );
            }
            if !p.has("--confirm-owner") {
                return Err(
                    "refused: skill promotion requires explicit --confirm-owner HITL confirmation"
                        .to_string(),
                );
            }
            let bot = &p.positionals[0];
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let skill = &p.positionals[1];
            let skills_root = orch.home.bot_dir(bot).join("skills");
            let rec = kg
                .approve_skill_promote_from_dir(bot, &skills_root, skill, true)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&rec).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!("Approved @{bot}/{skill} -> state={}", rec.state));
            }
            Ok(())
        }
        "retire" => {
            let p = parse_args(rest, &["--json", "--confirm-owner"], &["--quarantine-days"])?;
            if p.positionals.len() < 2 {
                return Err(
                    "usage: jeo-bot evolve skill retire <bot> <skill> --confirm-owner [--json]"
                        .to_string(),
                );
            }
            if !p.has("--confirm-owner") {
                return Err(
                    "refused: permanent skill retirement requires explicit --confirm-owner HITL confirmation"
                        .to_string(),
                );
            }
            if p.get("--quarantine-days").is_some() {
                eprintln!(
                    "note: ignoring caller-supplied --quarantine-days; elapsed quarantine time is computed strictly from DB quarantined_at"
                );
            }
            let bot = &p.positionals[0];
            let _ = orch.home.load_bot(bot).map_err(|e| e.to_string())?;
            let skill = &p.positionals[1];
            let rec = kg
                .retire_skill(bot, skill, true)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&rec).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!("Retired @{bot}/{skill} -> state={}", rec.state));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown skill subcommand '{other}' (expected: list, quarantine, restore, approve, retire)"
        )),
    }
}

fn handle_jev(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(
            "usage: jeo-bot evolve jev <status|set-backend|trace|shadow-report> [options]"
                .to_string(),
        );
    };
    let rest = &args[1..];
    match sub {
        "status" => {
            let p = parse_args(rest, &["--json", "--probe"], &[])?;
            let cfg = orch.load_jev_config().map_err(|e| e.to_string())?;
            let probe_result = if p.has("--probe") {
                let timeout = Duration::from_millis(800);
                let mut qev_cfg = HttpJevConfig::local_qev_gateway();
                qev_cfg.endpoint = cfg.qev_gateway_url.clone();
                let qev_ok = HttpJevClient::new(qev_cfg)
                    .map(|c| c.probe_health(timeout).ok)
                    .unwrap_or(false);
                let embed_ok =
                    LocalBgeM3Http::new(cfg.bge_embed_url.clone(), DEFAULT_BGE_EMBED_MODEL)
                        .map(|c| c.probe_health(timeout).ok)
                        .unwrap_or(false);
                let rerank_ok = LocalBgeRerankerClient::new(
                    cfg.bge_reranker_url.clone(),
                    jeo_bot_jev::DEFAULT_BGE_RERANKER_MODEL,
                )
                .map(|c| {
                    c.rerank("ping", &["ping".to_string()], Instant::now() + timeout)
                        .is_ok()
                })
                .unwrap_or(false);
                Some(json!({
                    "qev_gateway": qev_ok,
                    "bge_m3_embed": embed_ok,
                    "bge_reranker": rerank_ok,
                }))
            } else {
                None
            };
            let clean_qev = strip_url_credentials_and_query(&cfg.qev_gateway_url);
            let clean_embed = strip_url_credentials_and_query(&cfg.bge_embed_url);
            let clean_rerank = strip_url_credentials_and_query(&cfg.bge_reranker_url);
            let clean_backend_url = cfg
                .backend_url
                .as_deref()
                .map(strip_url_credentials_and_query);
            let backend_str = cfg
                .backend
                .unwrap_or(jeo_bot_types::JevBackendKind::LocalQevGateway)
                .as_str();
            let fallbacks: Vec<&str> = cfg.fallback_backends.iter().map(|b| b.as_str()).collect();
            let out = json!({
                "mode": cfg.mode.as_str(),
                "backend": backend_str,
                "backend_url": clean_backend_url,
                "backend_model": cfg.backend_model,
                "api_key_env": cfg.api_key_env,
                "review_on_error": cfg.review_on_error.as_str(),
                "fallback_backends": fallbacks,
                "config_path": orch.home.jev_config_path().to_string_lossy(),
                "qev_gateway_url": clean_qev,
                "bge_embed_url": clean_embed,
                "bge_reranker_url": clean_rerank,
                "op_modes": cfg.op_modes,
                "probe": probe_result,
                "rattle_compiler_executed": false,
            });
            if p.has("--json") {
                print_sanitized_json(&out)?;
            } else {
                print_sanitized_line(&format!(
                    "JEV mode={} backend={} review_on_error={} qev={} embed={} reranker={} (rattleCompilerExecuted=false)",
                    cfg.mode.as_str(),
                    backend_str,
                    cfg.review_on_error.as_str(),
                    clean_qev,
                    clean_embed,
                    clean_rerank
                ));
                if let Some(pr) = probe_result {
                    print_sanitized_line(&format!("Probe: {pr}"));
                }
            }
            Ok(())
        }
        "set-backend" => {
            let p = parse_args(
                rest,
                &["--json"],
                &[
                    "--backend",
                    "--url",
                    "--model",
                    "--api-key-env",
                    "--embed-url",
                    "--reranker-url",
                    "--review-on-error",
                    "--fallback",
                    "--mode",
                ],
            )?;
            let raw_backend = p
                .get("--backend")
                .or_else(|| p.positionals.first().map(String::as_str))
                .ok_or_else(|| {
                    "usage: jeo-bot evolve jev set-backend --backend <kind> [--url <url>] [--model <m>] [--api-key-env <ENV>] [--embed-url <url>] [--reranker-url <url>] [--review-on-error pass|deny] [--fallback <k1,k2>] [--mode off|shadow|advisory|enforce] [--json]"
                        .to_string()
                })?;
            let backend = raw_backend.parse::<jeo_bot_types::JevBackendKind>()?;
            let review_on_error = p
                .get("--review-on-error")
                .map(|raw| match raw.trim().to_ascii_lowercase().as_str() {
                    "pass" => Ok(jeo_bot_types::JevReviewOnError::Pass),
                    "deny" => Ok(jeo_bot_types::JevReviewOnError::Deny),
                    _ => Err("invalid --review-on-error (expected: pass, deny)".to_string()),
                })
                .transpose()?;
            let fallback_backends = p
                .get("--fallback")
                .map(|raw| {
                    raw.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| s.parse::<jeo_bot_types::JevBackendKind>())
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()?;
            let mode = p
                .get("--mode")
                .map(|raw| raw.parse::<jeo_bot_types::JevRuntimeMode>())
                .transpose()?;
            let cfg = orch
                .set_jev_backend(jeo_bot_bots::SetJevBackendOptions {
                    backend,
                    backend_url: p.get("--url"),
                    backend_model: p.get("--model"),
                    api_key_env: p.get("--api-key-env"),
                    embed_url: p.get("--embed-url"),
                    reranker_url: p.get("--reranker-url"),
                    review_on_error,
                    fallback_backends,
                    mode,
                })
                .map_err(|e| e.to_string())?;
            let out = json!({
                "ok": true,
                "mode": cfg.mode.as_str(),
                "backend": cfg.backend.map(|b| b.as_str()),
                "backend_url": cfg.backend_url.as_deref().map(strip_url_credentials_and_query),
                "backend_model": cfg.backend_model,
                "api_key_env": cfg.api_key_env,
                "review_on_error": cfg.review_on_error.as_str(),
                "fallback_backends": cfg.fallback_backends.iter().map(|b| b.as_str()).collect::<Vec<_>>(),
            });
            if p.has("--json") {
                print_sanitized_json(&out)?;
            } else {
                print_sanitized_line(&format!(
                    "Updated JEV backend={} mode={} review_on_error={}",
                    cfg.backend
                        .unwrap_or(jeo_bot_types::JevBackendKind::LocalQevGateway)
                        .as_str(),
                    cfg.mode.as_str(),
                    cfg.review_on_error.as_str()
                ));
            }
            Ok(())
        }
        "trace" => {
            let p = parse_args(rest, &["--json"], &["--limit"])?;
            let limit = p
                .get("--limit")
                .map(|s| s.parse::<usize>().map_err(|_| "invalid --limit value"))
                .transpose()?
                .unwrap_or(20)
                .clamp(1, 200);
            let db = orch.home.open_db().map_err(|e| e.to_string())?;
            let events = db
                .list_audit_events_by_category("jev_receipt", None, limit)
                .map_err(|e| e.to_string())?;
            let rows: Vec<Value> = events
                .into_iter()
                .map(|ev| {
                    json!({
                        "id": ev.id,
                        "action": ev.action,
                        "bot_slug": ev.bot_slug,
                        "created_at": ev.created_at,
                        "detail": ev.detail,
                    })
                })
                .collect();
            if p.has("--json") {
                print_sanitized_json(&json!({ "count": rows.len(), "traces": rows }))?;
            } else if rows.is_empty() {
                print_sanitized_line("No JEV Receipt v2 traces recorded.");
            } else {
                for r in rows {
                    let op = r["detail"]["op"].as_str().unwrap_or("-");
                    let verdict = r["detail"]["verdict"].as_str().unwrap_or("-");
                    let sha = r["detail"]["receipt_sha256"].as_str().unwrap_or("-");
                    let backend = r["detail"]["backend"].as_str().unwrap_or("-");
                    print_sanitized_line(&format!(
                        "{} op={} verdict={} backend={} sha256={}",
                        r["created_at"].as_str().unwrap_or("-"),
                        op,
                        verdict,
                        backend,
                        &sha[..sha.len().min(12)]
                    ));
                }
            }
            Ok(())
        }
        "shadow-report" => {
            let p = parse_args(rest, &["--json"], &[])?;
            let kg: KgDb = orch.open_kg().map_err(|e| e.to_string())?;
            let report = kg.jev_shadow_report().map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&report).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!(
                    "JEV shadow report: total={} agree={} ({:.1}%) avg_base={:.1}ms avg_jev={:.1}ms avg_conf={:.2}",
                    report.total_rows,
                    report.agreements,
                    report.agreement_rate * 100.0,
                    report.avg_baseline_latency_ms,
                    report.avg_jev_latency_ms,
                    report.avg_confidence
                ));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown jev subcommand '{other}' (expected: status, set-backend, trace, shadow-report)"
        )),
    }
}

fn handle_code(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err("usage: jeo-bot evolve code <index|search> [options]".to_string());
    };
    let rest = &args[1..];
    let kg = orch.open_kg().map_err(|e| e.to_string())?;
    match sub {
        "index" => {
            let p = parse_args(rest, &["--json"], &[])?;
            let bot_slug = p
                .positionals
                .first()
                .ok_or_else(|| "usage: jeo-bot evolve code index <bot> [--json]".to_string())?;
            let bot = orch.home.load_bot(bot_slug).map_err(|e| e.to_string())?;
            let report = kg
                .index_workspace_code(Path::new(&bot.workspace), &bot.slug, None)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                let val = serde_json::to_value(&report).map_err(|e| e.to_string())?;
                print_sanitized_json(&val)?;
            } else {
                print_sanitized_line(&format!(
                    "Indexed @{}: {} file(s), {} chunk(s), {} skipped",
                    bot.slug, report.files_indexed, report.chunks_indexed, report.files_skipped
                ));
            }
            Ok(())
        }
        "search" => {
            let p = parse_args(rest, &["--json"], &["--limit"])?;
            if p.positionals.len() < 2 {
                return Err(
                    "usage: jeo-bot evolve code search <bot> <query> [--limit <n>] [--json]"
                        .to_string(),
                );
            }
            let bot_slug = &p.positionals[0];
            let _ = orch.home.load_bot(bot_slug).map_err(|e| e.to_string())?;
            let query = p.positionals[1..].join(" ");
            let limit = p
                .get("--limit")
                .map(|s| s.parse::<usize>().map_err(|_| "invalid --limit value"))
                .transpose()?
                .unwrap_or(8);
            let hits = kg
                .search_code_chunks(bot_slug, &query, None, limit)
                .map_err(|e| e.to_string())?;
            if p.has("--json") {
                print_sanitized_json(&json!({ "hits": hits }))?;
            } else if hits.is_empty() {
                print_sanitized_line("No code hits.");
            } else {
                for h in hits {
                    print_sanitized_line(&format!(
                        "{}:{}-{} [{}] score={:.4}\n{}",
                        h.file_path, h.start_line, h.end_line, h.symbol_name, h.score, h.snippet
                    ));
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown code subcommand '{other}' (expected: index, search)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_bots::CreateBotParams;
    use jeo_bot_store::{random_hex, BotHome};
    use jeo_bot_types::AccessMode;
    use std::fs;

    #[test]
    fn r2_l7_evolve_rejects_ghost_bot_on_skill_list_and_kg_stats() {
        let base =
            std::env::temp_dir().join(format!("jeo-bot-evolve-l7-{}", random_hex(6).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let s = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(handle_evolve(&orch, &s(&["skill", "list", "ghostbot"])).is_err());
        assert!(handle_evolve(&orch, &s(&["skill", "list", "--bot", "ghostbot"])).is_err());
        assert!(handle_evolve(&orch, &s(&["kg", "stats", "--bot", "ghostbot"])).is_err());
        assert!(handle_evolve(&orch, &s(&["kg", "stats", "ghostbot"])).is_err());
        assert!(handle_evolve(&orch, &s(&["skill", "list", "sec"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["skill", "list", "--bot", "sec"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["skill", "list"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["kg", "stats", "--bot", "sec"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["kg", "stats"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["status", "--bot", "ghostbot"])).is_err());
        assert!(handle_evolve(&orch, &s(&["cua-status", "--bot", "ghostbot"])).is_err());
        assert!(handle_evolve(&orch, &s(&["status", "--bot", "sec", "--json"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["cua-status", "--bot", "sec", "--json"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["status"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["cua-status"])).is_ok());
        assert!(handle_evolve(&orch, &s(&["cua-eval", "ghostbot", "--action", "click"])).is_err());
        assert!(handle_evolve(
            &orch,
            &s(&["cua-eval", "sec", "--action", "click", "--json"])
        )
        .is_ok());
        let st_after = orch.evolve_cua_status(Some("sec"), 10).unwrap();
        assert_eq!(st_after.evaluated_count, 1);
        assert_eq!(st_after.receipt_coverage_pct, Some(100));
        assert_eq!(st_after.denied_count, 1);

        // N2: Mistyped --input-json fields rejected cleanly.
        for bad_json in [
            r#"{"action":"click","probe_failed":"true"}"#,
            r#"{"action":"click","probe_failed":1}"#,
            r#"{"action":"type","text":["rm -rf ~"]}"#,
            r#"{"action":"click","owner_confirmed":"true"}"#,
            r#"{"action":"click","pid":"12"}"#,
        ] {
            assert!(
                handle_evolve(&orch, &s(&["cua-eval", "sec", "--input-json", bad_json])).is_err(),
                "expected error for mistyped input-json {bad_json}"
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m8_evolve_cli_sanitizes_urls_ansi_bidi_and_split_secrets() {
        let valid_sha = "b".repeat(64);
        let dirty = json!({
            "qev_gateway_url": "http://alice:supersecret@127.0.0.1:8017/v1?api_key=sk-proj-1234567890abcdef",
            "note": "ok \x1b[31msk-\u{200B}proj-\u{202E}1234567890abcdef123456\x1b[0m",
            "receipt_sha256": valid_sha,
        });
        let clean = sanitize_cli_json_value(&dirty, None);
        assert_eq!(clean["qev_gateway_url"], "http://127.0.0.1:8017/v1");
        let note = clean["note"].as_str().unwrap();
        assert!(!note.contains("1234567890"));
        assert!(!note.contains('\x1b'));
        assert!(!note.contains('\u{200B}'));
        assert!(!note.contains('\u{202E}'));
        assert_eq!(clean["receipt_sha256"], valid_sha);
        assert_eq!(format_coverage_pct(None), "n/a");
        assert_eq!(format_coverage_pct(Some(100)), "100%");
    }
}
