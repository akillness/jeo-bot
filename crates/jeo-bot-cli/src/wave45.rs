//! Wave 4.5A CLI handlers:
//! - `jeo-bot safety screen|status|gate [--json]`
//! - `jeo-bot approvals list|show|approve|deny [--scope once|session|space|15m] [--json]`
//! - `jeo-bot security posture|sandbox-run [--json]`
//! - `jeo-bot vault status|list|capture|revoke [--json]` (refuses plaintext `--secret` flag!)
//! - `jeo-bot activity list|verify-chain [--json]`
//! - `jeo-bot space create|list|show|update|archive [--json]`
//! - `jeo-bot goal create|list|show|progress|sync|complete [--json]`
//! - `jeo-bot browser profile|status|snapshot|action [--json]`

use crate::{flag_value, flag_values, has_flag, positionals, validate_flags};
use jeo_bot_bots::{
    BotOrchestrator, BrowserActionRequest, BrowserSnapshotRequest, SpaceCreateRequest,
    SpaceUpdateRequest, VaultCaptureRequest,
};
use jeo_bot_types::{
    AccessMode, ApprovalDecisionStatus, ApprovalScope, BrowserActionKind, SafetySource,
    SandboxEgressPolicy, SandboxMode,
};
use serde_json::json;
use std::path::PathBuf;
use std::str::FromStr;

fn read_vault_secret(args: &[String]) -> Result<String, String> {
    if has_flag(args, "--secret") || flag_value(args, "--secret").is_some() {
        return Err(
            "plaintext --secret CLI flag is refused; use --secret-env <VAR> or --secret-stdin"
                .into(),
        );
    }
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
        return Ok(val.trim().to_string());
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
        return Ok(trimmed.to_string());
    }
    Err("missing secret input: pass --secret-env <VAR> or --secret-stdin".into())
}

pub(crate) fn handle_safety(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "screen" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--text",
                    "--source",
                    "--session",
                    "--space",
                    "--bot",
                    "--canary",
                ],
            )?;
            let text = flag_value(rest, "--text").ok_or_else(|| "missing --text".to_string())?;
            let source = match flag_value(rest, "--source") {
                Some(s) => SafetySource::from_str(&s)?,
                None => SafetySource::Unknown,
            };
            let res = orch
                .safety_screen(
                    &text,
                    source,
                    flag_value(rest, "--session").as_deref(),
                    flag_value(rest, "--space").as_deref(),
                    flag_value(rest, "--bot").as_deref(),
                    flag_value(rest, "--canary").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "verdict={} risk_bps={} tainted={} canary_leaked={} rules={} l2={} receipt={}",
                    res.verdict,
                    res.risk_bps,
                    res.tainted,
                    res.canary_leaked,
                    res.matched_rules.len(),
                    res.layer2_used,
                    &res.receipt_sha256[..12]
                );
            }
            Ok(())
        }
        "status" => {
            validate_flags(rest, &["--json"], &[])?;
            let st = orch.safety_status().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "layer1=true layer2_mode={} cal_ok={} pending_approvals={} tainted_sessions={}",
                    st["layer2_jev_mode"].as_str().unwrap_or("off"),
                    st["calibration_gate_passed"],
                    st["pending_sentinel_approvals"],
                    st["tainted_sessions"]
                );
            }
            Ok(())
        }
        "gate" => {
            validate_flags(
                rest,
                &["--json", "--force-tainted"],
                &[
                    "--session",
                    "--op",
                    "--category",
                    "--resource",
                    "--space",
                    "--bot",
                ],
            )?;
            let op = flag_value(rest, "--op").ok_or_else(|| "missing --op".to_string())?;
            let cat = flag_value(rest, "--category").unwrap_or_else(|| "tool".into());
            let res_name = flag_value(rest, "--resource").unwrap_or_default();
            let out = orch
                .gate_tainted_operation(
                    flag_value(rest, "--session").as_deref(),
                    flag_value(rest, "--space").as_deref(),
                    flag_value(rest, "--bot").as_deref(),
                    &cat,
                    &op,
                    &res_name,
                    has_flag(rest, "--force-tainted"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            Ok(())
        }
        "clear-taint" => {
            validate_flags(rest, &["--json"], &["--bot", "--session", "--note"])?;
            let out = orch
                .safety_clear_taint(
                    flag_value(rest, "--bot").as_deref(),
                    flag_value(rest, "--session").as_deref(),
                    "owner_cli",
                    flag_value(rest, "--note").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown safety subcommand '{other}' (expected: screen, status, gate, clear-taint)"
        )),
    }
}

pub(crate) fn handle_approvals(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--status", "--space"])?;
            let status = flag_value(rest, "--status")
                .map(|s| ApprovalDecisionStatus::from_str(&s))
                .transpose()?;
            let items = orch
                .approvals_list_unified(status, flag_value(rest, "--space").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "approvals": items })).unwrap()
                );
            } else if items.is_empty() {
                println!("No approvals.");
            } else {
                for a in items {
                    println!(
                        "{:<22} {:<16} {:<10} tainted={} risk={} {}",
                        a.id, a.source_kind, a.status, a.tainted, a.risk_bps, a.title
                    );
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &[])?;
            let pos = positionals(rest);
            let id = pos
                .first()
                .ok_or_else(|| "missing approval id".to_string())?;
            let rec = orch
                .sentinel_approval_show(id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("approval '{id}' not found"))?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "approve" | "deny" => {
            validate_flags(rest, &["--json"], &["--scope", "--note"])?;
            let pos = positionals(rest);
            let id = pos
                .first()
                .ok_or_else(|| "missing approval id".to_string())?;
            let scope = match flag_value(rest, "--scope") {
                Some(s) => ApprovalScope::from_str(&s)?,
                None => ApprovalScope::Once,
            };
            let approve = sub == "approve";
            let rec = orch
                .approval_decide_unified(
                    id,
                    approve,
                    scope,
                    "owner_cli",
                    flag_value(rest, "--note").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!(
                    "{} {} (scope={}, expires_at={})",
                    rec.get("status").and_then(|v| v.as_str()).unwrap_or("-"),
                    rec.get("id").and_then(|v| v.as_str()).unwrap_or(id),
                    rec.get("scope")
                        .and_then(|v| v.as_str())
                        .unwrap_or(scope.as_str()),
                    rec.get("expires_at")
                        .and_then(|v| v.as_str())
                        .unwrap_or("-")
                );
            }
            Ok(())
        }
        "revoke" => {
            validate_flags(rest, &["--json"], &["--note"])?;
            let pos = positionals(rest);
            let id = pos
                .first()
                .ok_or_else(|| "missing approval id".to_string())?;
            let rec = orch
                .approval_revoke(id, "owner_cli", flag_value(rest, "--note").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            } else {
                println!("revoked {} ({})", rec.id, rec.status);
            }
            Ok(())
        }
        other => Err(format!(
            "unknown approvals subcommand '{other}' (expected: list, show, approve, deny, revoke)"
        )),
    }
}

pub(crate) fn handle_security(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("posture");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "posture" => {
            validate_flags(rest, &["--json"], &["--mode", "--egress"])?;
            let mode = flag_value(rest, "--mode")
                .map(|s| SandboxMode::from_str(&s))
                .transpose()?;
            let egress = flag_value(rest, "--egress")
                .map(|s| SandboxEgressPolicy::from_str(&s))
                .transpose()?;
            let p = orch.security_posture(mode, egress);
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&p).unwrap());
            } else {
                println!(
                    "os={}/{} runtime_mode={} preview_mode={} driver={} available={} runtime_egress={} env_error={} forbid_unsafe={} rattleCompilerExecuted={}",
                    p.os,
                    p.arch,
                    p.runtime_sandbox_mode,
                    p.preview_mode.map_or("-", |m| m.as_str()),
                    p.active_driver,
                    p.driver_available,
                    p.runtime_egress_mode,
                    p.env_config_error.as_deref().unwrap_or("none"),
                    p.forbid_unsafe_code,
                    p.rattle_compiler_executed
                );
            }
            Ok(())
        }
        "sandbox-run" => {
            let split_idx = rest.iter().position(|a| a == "--");
            let (flag_part, cmd_part) = match split_idx {
                Some(i) => (&rest[..i], &rest[i + 1..]),
                None => (rest, &[][..]),
            };
            validate_flags(
                flag_part,
                &["--json"],
                &["--workspace", "--mode", "--egress"],
            )?;
            if cmd_part.is_empty() {
                return Err("usage: jeo-bot security sandbox-run --workspace <dir> [--mode enforce] [--egress deny] [--json] -- <cmd...>".into());
            }
            let ws = flag_value(flag_part, "--workspace")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let mode = match flag_value(flag_part, "--mode") {
                Some(s) => SandboxMode::from_str(&s)?,
                None => SandboxMode::Auto,
            };
            let egress = match flag_value(flag_part, "--egress") {
                Some(s) => SandboxEgressPolicy::from_str(&s)?,
                None => SandboxEgressPolicy::LoopbackOnly,
            };
            let res = orch
                .sandbox_run(&ws, mode, egress, &cmd_part[0], &cmd_part[1..])
                .map_err(|e| e.to_string())?;
            if has_flag(flag_part, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                if !res.stdout.is_empty() {
                    print!("{}", res.stdout);
                }
                if !res.stderr.is_empty() {
                    eprint!("{}", res.stderr);
                }
            }
            if res.exit_code != Some(0) {
                std::process::exit(res.exit_code.unwrap_or(1));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown security subcommand '{other}' (expected: posture, sandbox-run)"
        )),
    }
}

pub(crate) fn handle_vault(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "status" => {
            validate_flags(rest, &["--json"], &["--space"])?;
            let st = orch
                .vault_status(flag_value(rest, "--space").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                if let Some(warn) = st.key_warning.as_deref() {
                    eprintln!("Warning: {warn}");
                }
                println!(
                    "backend={} exists={} mode_0600={} key_source={} key_mode={} key_mode_ok={} keychain_touched={} active={} revoked={}",
                    st.storage_backend,
                    st.vault_file_exists,
                    st.vault_file_mode_ok,
                    st.key_source,
                    st.vault_key_mode_octal.as_deref().unwrap_or("-"),
                    st.vault_key_mode_ok,
                    st.keychain_touched,
                    st.active_entries,
                    st.revoked_entries
                );
            }
            Ok(())
        }
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--space"])?;
            let entries = orch
                .vault_list(flag_value(rest, "--space").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "entries": entries })).unwrap()
                );
            } else if entries.is_empty() {
                println!("No vault entries.");
            } else {
                for e in entries {
                    println!(
                        "{:<34} space={} kind={} scope={} gen={} revoked={}",
                        e.id,
                        e.space_slug,
                        e.kind,
                        e.scope,
                        e.revocation_generation,
                        e.revoked_at.is_some()
                    );
                }
            }
            Ok(())
        }
        "capture" => {
            // Explicitly reject `--secret` before strict flag check for clearest error message.
            if rest
                .iter()
                .any(|a| a == "--secret" || a.starts_with("--secret="))
            {
                return Err(
                    "plaintext --secret CLI flag is refused; use --secret-env <VAR> or --secret-stdin"
                        .into(),
                );
            }
            validate_flags(
                rest,
                &["--json", "--secret-stdin", "--relay"],
                &[
                    "--kind",
                    "--scope",
                    "--space",
                    "--label",
                    "--origin",
                    "--secret-env",
                ],
            )?;
            let kind = flag_value(rest, "--kind").ok_or_else(|| "missing --kind".to_string())?;
            let scope = flag_value(rest, "--scope").ok_or_else(|| "missing --scope".to_string())?;
            let secret = read_vault_secret(rest)?;
            let receipt = orch
                .vault_capture(VaultCaptureRequest {
                    space_slug: flag_value(rest, "--space").unwrap_or_else(|| "default".into()),
                    kind,
                    scope,
                    label: flag_value(rest, "--label").unwrap_or_default(),
                    origin_pin: flag_value(rest, "--origin"),
                    secret,
                    relay_handle: has_flag(rest, "--relay"),
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
            } else {
                if let Some(warn) = receipt.key_warning.as_deref() {
                    eprintln!("Warning: {warn}");
                }
                println!("captured handle={}", receipt.handle);
            }
            Ok(())
        }
        "revoke" => {
            validate_flags(rest, &["--json"], &[])?;
            let pos = positionals(rest);
            let id = pos
                .first()
                .ok_or_else(|| "missing vault handle id".to_string())?;
            let (rev, key_warning) = orch
                .vault_revoke_with_warning(id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("vault handle '{id}' not found"))?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rev).unwrap());
            } else {
                if let Some(warn) = key_warning.as_deref() {
                    eprintln!("Warning: {warn}");
                }
                println!("revoked {} (gen={})", rev.id, rev.revocation_generation);
            }
            Ok(())
        }
        other => Err(format!(
            "unknown vault subcommand '{other}' (expected: status, list, capture, revoke)"
        )),
    }
}

pub(crate) fn handle_activity(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(
                rest,
                &["--json"],
                &["--category", "--space", "--bot", "--limit"],
            )?;
            let limit = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| "invalid --limit".to_string())
                })
                .transpose()?
                .unwrap_or(50);
            let entries = orch
                .activity_list(
                    flag_value(rest, "--category").as_deref(),
                    flag_value(rest, "--space").as_deref(),
                    flag_value(rest, "--bot").as_deref(),
                    limit,
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "entries": entries })).unwrap()
                );
            } else if entries.is_empty() {
                println!("No activity entries.");
            } else {
                for e in entries {
                    println!(
                        "#{} [{}] {}:{} ({}) {}",
                        e.seq, e.safety_verdict, e.category, e.action, e.provenance_tier, e.summary
                    );
                }
            }
            Ok(())
        }
        "verify-chain" => {
            validate_flags(rest, &["--json"], &[])?;
            let res = orch.activity_verify_chain().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else if res.ok {
                println!("chain ok ({} entries)", res.entries_checked);
            } else {
                eprintln!(
                    "chain TAMPERED at seq {:?}: {}",
                    res.first_bad_seq,
                    res.reason.as_deref().unwrap_or("invalid hash")
                );
            }
            if !res.ok {
                return Err("activity_log hash chain verification failed".into());
            }
            Ok(())
        }
        "reset-latch" => {
            validate_flags(rest, &["--json"], &["--ack", "--reason"])?;
            let reason = flag_value(rest, "--ack")
                .or_else(|| flag_value(rest, "--reason"))
                .ok_or_else(|| "missing --ack '<reason>'".to_string())?;
            let entry = orch
                .activity_reset_latch("owner_cli", &reason)
                .map_err(|e| e.to_string())?;
            let chain = orch.activity_verify_chain().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "entry": entry,
                        "chain": chain,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "tamper latch reset at seq #{} (chain ok={}, entries={})",
                    entry.seq, chain.ok, chain.entries_checked
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown activity subcommand '{other}' (expected: list, verify-chain, reset-latch)"
        )),
    }
}

pub(crate) fn handle_space(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "create" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--name",
                    "--workspace",
                    "--bot",
                    "--access",
                    "--kg-namespace",
                    "--sandbox",
                ],
            )?;
            let pos = positionals(rest);
            let slug = pos
                .first()
                .ok_or_else(|| "missing space slug".to_string())?;
            let access_mode = match flag_value(rest, "--access") {
                Some(s) => AccessMode::from_str(&s)?,
                None => AccessMode::Readonly,
            };
            let sandbox_mode = match flag_value(rest, "--sandbox") {
                Some(s) => SandboxMode::from_str(&s)?,
                None => SandboxMode::Auto,
            };
            let rec = orch
                .space_create(SpaceCreateRequest {
                    slug: slug.clone(),
                    display_name: flag_value(rest, "--name"),
                    workspace_path: flag_value(rest, "--workspace")
                        .map(PathBuf::from)
                        .unwrap_or_default(),
                    default_bot: flag_value(rest, "--bot"),
                    access_mode,
                    kg_namespace: flag_value(rest, "--kg-namespace"),
                    sandbox_mode,
                })
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "list" | "ls" => {
            validate_flags(rest, &["--json", "--all"], &[])?;
            let list = orch
                .space_list(has_flag(rest, "--all"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "spaces": list })).unwrap()
                );
            } else if list.is_empty() {
                println!("No spaces configured.");
            } else {
                for s in list {
                    println!(
                        "{:<16} access={} sandbox={} archived={} ws={}",
                        s.slug, s.access_mode, s.sandbox_mode, s.archived, s.workspace_path
                    );
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &[])?;
            let pos = positionals(rest);
            let slug = pos
                .first()
                .ok_or_else(|| "missing space slug".to_string())?;
            let rec = orch
                .space_show(slug)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("space '{slug}' not found"))?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "update" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--name",
                    "--workspace",
                    "--bot",
                    "--access",
                    "--kg-namespace",
                    "--sandbox",
                ],
            )?;
            let pos = positionals(rest);
            let slug = pos
                .first()
                .ok_or_else(|| "missing space slug".to_string())?;
            let access_mode = flag_value(rest, "--access")
                .map(|s| AccessMode::from_str(&s))
                .transpose()?;
            let sandbox_mode = flag_value(rest, "--sandbox")
                .map(|s| SandboxMode::from_str(&s))
                .transpose()?;
            let rec = orch
                .space_update(
                    slug,
                    SpaceUpdateRequest {
                        display_name: flag_value(rest, "--name"),
                        workspace_path: flag_value(rest, "--workspace").map(PathBuf::from),
                        default_bot: flag_value(rest, "--bot"),
                        access_mode,
                        kg_namespace: flag_value(rest, "--kg-namespace"),
                        browser_profile_id: None,
                        sandbox_mode,
                        archived: None,
                    },
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "archive" => {
            validate_flags(rest, &["--json"], &[])?;
            let pos = positionals(rest);
            let slug = pos
                .first()
                .ok_or_else(|| "missing space slug".to_string())?;
            let ok = orch.space_archive(slug).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "ok": ok, "slug": slug })).unwrap()
                );
            } else {
                println!("archived={ok} {slug}");
            }
            Ok(())
        }
        other => Err(format!(
            "unknown space subcommand '{other}' (expected: create, list, show, update, archive)"
        )),
    }
}

pub(crate) fn handle_goal(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "create" => {
            validate_flags(
                rest,
                &["--json", "--overwrite"],
                &["--space", "--title", "--objective", "--criterion", "--workspace"],
            )?;
            let pos = positionals(rest);
            let slug = pos.first().ok_or_else(|| "missing goal slug".to_string())?;
            let title = flag_value(rest, "--title").unwrap_or_else(|| slug.clone());
            let ws_ov = flag_value(rest, "--workspace").map(PathBuf::from);
            let rec = orch
                .goal_create_opts(
                    slug,
                    &flag_value(rest, "--space").unwrap_or_else(|| "default".into()),
                    &title,
                    &flag_value(rest, "--objective").unwrap_or_default(),
                    flag_values(rest, "--criterion"),
                    ws_ov.as_deref(),
                    has_flag(rest, "--overwrite"),
                )
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--space"])?;
            let goals = orch
                .goal_list(flag_value(rest, "--space").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "goals": goals })).unwrap()
                );
            } else if goals.is_empty() {
                println!("No goals.");
            } else {
                for g in goals {
                    println!(
                        "{:<20} space={} status={} progress={}% {}",
                        g.slug, g.space_slug, g.status, g.progress_pct, g.title
                    );
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &["--space"])?;
            let pos = positionals(rest);
            let slug = pos.first().ok_or_else(|| "missing goal slug".to_string())?;
            let rec = orch
                .goal_show_in_space(slug, flag_value(rest, "--space").as_deref())
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("goal '{slug}' not found"))?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "progress" => {
            validate_flags(rest, &["--json"], &["--pct", "--space"])?;
            let pos = positionals(rest);
            let slug = pos.first().ok_or_else(|| "missing goal slug".to_string())?;
            let pct_s = flag_value(rest, "--pct")
                .or_else(|| pos.get(1).cloned())
                .ok_or_else(|| "missing --pct".to_string())?;
            let pct = pct_s
                .parse::<u8>()
                .map_err(|_| "invalid progress percentage (0..=100)".to_string())?;
            let rec = orch
                .goal_progress_in_space(slug, flag_value(rest, "--space").as_deref(), pct)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        "sync" => {
            validate_flags(rest, &["--json"], &["--space", "--workspace"])?;
            let pos = positionals(rest);
            let slug = pos.first().ok_or_else(|| "missing goal slug".to_string())?;
            let ws_ov = flag_value(rest, "--workspace").map(PathBuf::from);
            let (rec, dir) = orch
                .goal_sync_in_space(
                    slug,
                    flag_value(rest, "--space").as_deref(),
                    ws_ov.as_deref(),
                )
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "direction": dir, "goal": rec })).unwrap()
            );
            Ok(())
        }
        "complete" => {
            validate_flags(rest, &["--json"], &["--space"])?;
            let pos = positionals(rest);
            let slug = pos.first().ok_or_else(|| "missing goal slug".to_string())?;
            let rec = orch
                .goal_complete_in_space(slug, flag_value(rest, "--space").as_deref())
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&rec).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown goal subcommand '{other}' (expected: create, list, show, progress, sync, complete)"
        )),
    }
}

pub(crate) fn handle_browser(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "profile" => {
            let psub = rest.first().map(String::as_str).unwrap_or("list");
            let prest = if rest.is_empty() { rest } else { &rest[1..] };
            match psub {
                "create" => {
                    validate_flags(prest, &["--json"], &["--space"])?;
                    let pos = positionals(prest);
                    let space = flag_value(prest, "--space")
                        .or_else(|| pos.first().cloned())
                        .unwrap_or_else(|| "default".into());
                    let p = orch
                        .browser_profile_create(&space)
                        .map_err(|e| e.to_string())?;
                    println!("{}", serde_json::to_string_pretty(&p).unwrap());
                    Ok(())
                }
                "list" | "ls" => {
                    validate_flags(prest, &["--json"], &[])?;
                    let list = orch.browser_profile_list().map_err(|e| e.to_string())?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({ "profiles": list })).unwrap()
                    );
                    Ok(())
                }
                "reset" => {
                    validate_flags(prest, &["--json"], &["--space"])?;
                    let pos = positionals(prest);
                    let space = flag_value(prest, "--space")
                        .or_else(|| pos.first().cloned())
                        .unwrap_or_else(|| "default".into());
                    let p = orch
                        .browser_profile_reset(&space)
                        .map_err(|e| e.to_string())?;
                    println!("{}", serde_json::to_string_pretty(&p).unwrap());
                    Ok(())
                }
                other => Err(format!(
                    "unknown browser profile subcommand '{other}' (expected: create, list, reset)"
                )),
            }
        }
        "status" => {
            validate_flags(rest, &["--json"], &["--space"])?;
            let st = orch
                .browser_status(flag_value(rest, "--space").as_deref())
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&st).unwrap());
            Ok(())
        }
        "snapshot" => {
            validate_flags(
                rest,
                &["--json", "--allow-loopback-for-test"],
                &["--space", "--url", "--engine", "--session", "--bot"],
            )?;
            let url = flag_value(rest, "--url").ok_or_else(|| "missing --url".to_string())?;
            let snap = orch
                .browser_snapshot(BrowserSnapshotRequest {
                    space_slug: flag_value(rest, "--space").unwrap_or_else(|| "default".into()),
                    url,
                    engine: flag_value(rest, "--engine").unwrap_or_else(|| "auto".into()),
                    allow_loopback_for_test: has_flag(rest, "--allow-loopback-for-test"),
                    session_id: flag_value(rest, "--session"),
                    bot_slug: flag_value(rest, "--bot"),
                })
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&snap).unwrap());
            Ok(())
        }
        "action" => {
            validate_flags(
                rest,
                &["--json", "--allow-loopback-for-test"],
                &[
                    "--space",
                    "--url",
                    "--kind",
                    "--selector",
                    "--field-type",
                    "--session",
                    "--bot",
                ],
            )?;
            let url = flag_value(rest, "--url").ok_or_else(|| "missing --url".to_string())?;
            let kind_s = flag_value(rest, "--kind").ok_or_else(|| "missing --kind".to_string())?;
            let action = BrowserActionKind::from_str(&kind_s)?;
            let out = orch
                .browser_action(BrowserActionRequest {
                    space_slug: flag_value(rest, "--space").unwrap_or_else(|| "default".into()),
                    url,
                    action,
                    selector: flag_value(rest, "--selector").unwrap_or_default(),
                    field_type: flag_value(rest, "--field-type"),
                    session_id: flag_value(rest, "--session"),
                    bot_slug: flag_value(rest, "--bot"),
                    allow_loopback_for_test: has_flag(rest, "--allow-loopback-for-test"),
                })
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&out).unwrap());
            Ok(())
        }
        other => Err(format!(
            "unknown browser subcommand '{other}' (expected: profile, status, snapshot, action)"
        )),
    }
}
