//! Wave 5A CLI handlers:
//! - `jeo-bot host serve|status|acl|capture-resolve`
//! - `jeo-bot cell run|rpc`
//! - `jeo-bot db status|encrypt|verify`
//! - `jeo-bot backup create|verify|restore`
//! - `jeo-bot telemetry status|export|tail`
//! - `jeo-bot self-update --check|--apply|--rollback`
//! - `jeo-bot artifacts list|create|update|versions|show|rollback|export|rm`
//! - `jeo-bot files list|put|get|rm`

use crate::{flag_value, has_flag, positionals, validate_flags};
use jeo_bot_bots::{ArtifactCreateRequest, BotOrchestrator, SelfUpdateRequest};
use jeo_bot_orch::uds_host::{
    default_host_uds_path, issue_peer_token_for_bot, list_peer_tokens,
    resolve_peer_capture_request, revoke_peer_token, run_cell_command, serve_host_uds_forever,
    uds_rpc_call, CellRunConfig, HostServeConfig,
};
use jeo_bot_policy::{
    validate_env_var_name, CONNECTOR_PEER_METHODS, READONLY_PEER_METHODS, UDS_DEFAULT_TTL_SECS,
    UDS_MAX_CONCURRENT_PEERS, UDS_MAX_FRAME_BYTES, WORKER_PEER_METHODS,
};
use jeo_bot_store::{
    db_encryption_status, encrypt_database_file, verify_database_integrity, BotHome,
};
use jeo_bot_types::{ArtifactFormat, PeerRole, SandboxMode};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

fn read_passphrase_env_opt(args: &[String]) -> Result<Option<String>, String> {
    if has_flag(args, "--passphrase") || flag_value(args, "--passphrase").is_some() {
        return Err(
            "plaintext --passphrase CLI flag is refused; pass --passphrase-env <VAR>".into(),
        );
    }
    let Some(var) = flag_value(args, "--passphrase-env") else {
        return Ok(None);
    };
    validate_env_var_name("--passphrase-env", &var).map_err(|e| e.to_string())?;
    let val = std::env::var(&var)
        .map_err(|_| format!("environment variable '{var}' is not set or not valid UTF-8"))?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(format!("environment variable '{var}' is empty"));
    }
    Ok(Some(trimmed.to_string()))
}

fn parse_peer_uids(args: &[String]) -> Result<Vec<u32>, String> {
    let mut raw_parts = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--allow-peer-uid" {
            if let Some(v) = args.get(i + 1) {
                raw_parts.push(v.as_str());
                i += 2;
                continue;
            }
            return Err("--allow-peer-uid requires a numeric UID".into());
        } else if let Some(v) = args[i].strip_prefix("--allow-peer-uid=") {
            raw_parts.push(v);
        }
        i += 1;
    }
    let env_val = std::env::var("JEO_HOST_ALLOW_PEER_UIDS").unwrap_or_default();
    if !env_val.trim().is_empty() {
        raw_parts.push(env_val.as_str());
    }
    let mut out = Vec::new();
    for chunk in raw_parts {
        for part in chunk.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let uid = part
                .parse::<u32>()
                .map_err(|_| format!("invalid --allow-peer-uid '{part}'"))?;
            if !out.contains(&uid) {
                out.push(uid);
            }
        }
    }
    Ok(out)
}

pub(crate) fn handle_host(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "--help" | "-h" | "help" => {
            println!("Usage: jeo-bot host <subcommand> [options]");
            println!("  serve [--uds <path>] [--allow-peer-uid <uid>] [--dry-run]");
            println!("  status [--uds <path>] [--token-env <VAR>] [--json]");
            println!("  acl show [--include-revoked] [--json]");
            println!("  acl issue [--role <readonly|worker|connector>] [--scope <s>] [--space <sp>] [--bot <slug>] [--ttl-secs <n>] [--json]");
            println!("  acl revoke --id <peer_id> [--json]");
            println!("  capture-resolve <id> [--dismiss] [--json]");
            println!("  delegate --to-bot <slug> --title <...> [--description <...>] [--milestone <id>] [--worktree <sel>] [--dry-run] [--json]");
            println!("  topology [--uds <path>] [--json]");
            Ok(())
        }
        "serve" => {
            validate_flags(rest, &["--dry-run"], &["--uds", "--allow-peer-uid"])?;
            let uds_path = flag_value(rest, "--uds")
                .map(PathBuf::from)
                .unwrap_or_else(|| default_host_uds_path(home));
            let allowed_peer_uids = parse_peer_uids(rest)?;
            let shutdown = Arc::new(AtomicBool::new(false));
            // L-10: Wire SIGTERM/SIGINT so host serve drains and unlinks its UDS socket cleanly.
            #[cfg(unix)]
            {
                let _ = signal_hook::flag::register(
                    signal_hook::consts::SIGTERM,
                    Arc::clone(&shutdown),
                );
                let _ =
                    signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&shutdown));
            }
            let cfg = HostServeConfig {
                uds_path,
                dry_run: has_flag(rest, "--dry-run"),
                allowed_peer_uids,
            };
            serve_host_uds_forever(home.clone(), cfg, shutdown).map_err(|e| e.to_string())
        }
        "status" => {
            validate_flags(rest, &["--json"], &["--uds", "--token-env"])?;
            let uds_path = flag_value(rest, "--uds")
                .map(PathBuf::from)
                .unwrap_or_else(|| default_host_uds_path(home));
            let sock_exists = fs::symlink_metadata(&uds_path).is_ok();
            let tokens = list_peer_tokens(home, true).map_err(|e| e.to_string())?;
            let capture_requests = home
                .open_db()
                .and_then(|db| db.list_pending_peer_capture_requests())
                .unwrap_or_default();
            let ping = if let Some(var) = flag_value(rest, "--token-env") {
                validate_env_var_name("--token-env", &var).map_err(|e| e.to_string())?;
                let tok = std::env::var(&var)
                    .map_err(|_| format!("environment variable '{var}' is not set"))?;
                Some(
                    uds_rpc_call(&uds_path, tok.trim(), "host.ping", json!({}))
                        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })),
                )
            } else {
                None
            };
            let out = json!({
                "uds_path": uds_path.to_string_lossy(),
                "socket_exists": sock_exists,
                "max_frame_bytes": UDS_MAX_FRAME_BYTES,
                "max_concurrent_peers": UDS_MAX_CONCURRENT_PEERS,
                "default_ttl_secs": UDS_DEFAULT_TTL_SECS,
                "active_token_count": tokens.iter().filter(|t| !t.revoked).count(),
                "total_token_count": tokens.len(),
                "pending_capture_requests": capture_requests,
                "ping": ping,
            });
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            } else {
                println!("jeo-host UDS: {}", uds_path.display());
                println!("  Socket exists:  {sock_exists}");
                println!(
                    "  Tokens:         {} active / {} total",
                    out["active_token_count"], out["total_token_count"]
                );
                if let Some(p) = out.get("ping").filter(|v| !v.is_null()) {
                    println!("  Ping:           {p}");
                }
            }
            Ok(())
        }
        "acl" => {
            let acl_sub = rest.first().map(String::as_str).unwrap_or("show");
            let acl_rest = if rest.is_empty() { rest } else { &rest[1..] };
            match acl_sub {
                "show" => {
                    validate_flags(acl_rest, &["--json", "--include-revoked"], &[])?;
                    let include_revoked = has_flag(acl_rest, "--include-revoked");
                    let tokens =
                        list_peer_tokens(home, include_revoked).map_err(|e| e.to_string())?;
                    let capture_requests = home
                        .open_db()
                        .and_then(|db| db.list_pending_peer_capture_requests())
                        .unwrap_or_default();
                    let out = json!({
                        "roles": {
                            "readonly": READONLY_PEER_METHODS,
                            "worker": WORKER_PEER_METHODS,
                            "connector": CONNECTOR_PEER_METHODS,
                        },
                        "tokens": tokens,
                        "pending_capture_requests": capture_requests,
                    });
                    if has_flag(acl_rest, "--json") {
                        println!("{}", serde_json::to_string_pretty(&out).unwrap());
                    } else {
                        println!("PeerACL role -> allowed methods:");
                        println!("  readonly:  {}", READONLY_PEER_METHODS.join(", "));
                        println!("  worker:    {}", WORKER_PEER_METHODS.join(", "));
                        println!("  connector: {}", CONNECTOR_PEER_METHODS.join(", "));
                        println!("Issued peer tokens ({}):", tokens.len());
                        for tk in tokens {
                            println!(
                                "  {:<18} role={:<9} scope={:<14} space={:<10} revoked={}",
                                tk.id, tk.role, tk.scope, tk.space_slug, tk.revoked
                            );
                        }
                    }
                    Ok(())
                }
                "issue" => {
                    validate_flags(
                        acl_rest,
                        &["--json"],
                        &["--role", "--scope", "--space", "--bot", "--label", "--ttl-secs"],
                    )?;
                    let role = flag_value(acl_rest, "--role")
                        .map(|s| PeerRole::from_str(&s))
                        .transpose()?
                        .unwrap_or(PeerRole::Readonly);
                    let scope = flag_value(acl_rest, "--scope").unwrap_or_else(|| "default".into());
                    let space = flag_value(acl_rest, "--space").unwrap_or_else(|| "main".into());
                    let bot_slug = flag_value(acl_rest, "--bot");
                    let label =
                        flag_value(acl_rest, "--label").unwrap_or_else(|| "cli_issued".into());
                    let ttl_secs = flag_value(acl_rest, "--ttl-secs")
                        .map(|s| {
                            s.parse::<u64>()
                                .map_err(|_| format!("invalid --ttl-secs '{s}'"))
                        })
                        .transpose()?
                        .unwrap_or(UDS_DEFAULT_TTL_SECS);
                    let (raw_token, summary) = issue_peer_token_for_bot(
                        home,
                        role,
                        &scope,
                        &space,
                        bot_slug.as_deref(),
                        &label,
                        ttl_secs,
                    )
                    .map_err(|e| e.to_string())?;
                    if has_flag(acl_rest, "--json") {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({
                                "token_once": raw_token,
                                "summary": summary,
                            }))
                            .unwrap()
                        );
                    } else {
                        println!("Issued peer token {} (shown once):", summary.id);
                        println!("  token: {raw_token}");
                        println!(
                            "  role={} scope={} space={} expires_at={}",
                            summary.role,
                            summary.scope,
                            summary.space_slug,
                            summary.expires_at.as_deref().unwrap_or("-")
                        );
                    }
                    Ok(())
                }
                "revoke" => {
                    validate_flags(acl_rest, &["--json"], &["--id"])?;
                    let id = flag_value(acl_rest, "--id")
                        .or_else(|| positionals(acl_rest).into_iter().next())
                        .ok_or_else(|| {
                            "usage: jeo-bot host acl revoke --id <peer_id>".to_string()
                        })?;
                    let revoked = revoke_peer_token(home, &id).map_err(|e| e.to_string())?;
                    if has_flag(acl_rest, "--json") {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({ "id": id, "revoked": revoked }))
                                .unwrap()
                        );
                    } else {
                        println!("Revoked peer token {id}: {revoked}");
                    }
                    if !revoked {
                        return Err(format!("peer token '{id}' not found"));
                    }
                    Ok(())
                }
                other => Err(format!(
                    "unknown host acl subcommand '{other}' (expected: show, issue, revoke)"
                )),
            }
        }
        "capture-resolve" => {
            validate_flags(rest, &["--dismiss", "--json"], &["--id"])?;
            let id = flag_value(rest, "--id")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| {
                    "usage: jeo-bot host capture-resolve <id> [--dismiss] [--json]".to_string()
                })?;
            let status = if has_flag(rest, "--dismiss") {
                "dismissed"
            } else {
                "resolved"
            };
            let resolved =
                resolve_peer_capture_request(home, &id, status).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": resolved,
                        "id": id,
                        "status": status,
                        "resolved": resolved,
                    }))
                    .unwrap()
                );
            } else {
                println!("Capture request {id} -> {status}: {resolved}");
            }
            if !resolved {
                return Err(format!("pending capture request '{id}' not found"));
            }
            Ok(())
        }
        "delegate" => crate::wave5b::handle_host_delegate(home, rest),
        "topology" => crate::wave5b::handle_host_topology(home, rest),
        other => Err(format!(
            "unknown host subcommand '{other}' (expected: serve, status, acl, capture-resolve, delegate, topology)"
        )),
    }
}

pub(crate) fn handle_cell(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "run" => {
            let split_idx = rest
                .iter()
                .position(|a| a == "--")
                .ok_or_else(|| {
                    "usage: jeo-bot cell run --uds <path> --role <readonly|worker|connector> [options] -- <cmd> [args...]".to_string()
                })?;
            let opt_args = &rest[..split_idx];
            let cmd_args = &rest[split_idx + 1..];
            if cmd_args.is_empty() {
                return Err("cell run requires a command after `--`".into());
            }
            validate_flags(
                opt_args,
                &["--json"],
                &[
                    "--uds",
                    "--role",
                    "--scope",
                    "--space",
                    "--workspace",
                    "--sandbox",
                    "--timeout-secs",
                    "--token-env",
                ],
            )?;
            let uds_path = flag_value(opt_args, "--uds")
                .map(PathBuf::from)
                .unwrap_or_else(|| default_host_uds_path(home));
            let role = flag_value(opt_args, "--role")
                .map(|s| PeerRole::from_str(&s))
                .transpose()?
                .unwrap_or(PeerRole::Readonly);
            let scope = flag_value(opt_args, "--scope").unwrap_or_else(|| "default".into());
            let space_slug = flag_value(opt_args, "--space").unwrap_or_else(|| "main".into());
            let workspace = flag_value(opt_args, "--workspace")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let sandbox_mode = match flag_value(opt_args, "--sandbox")
                .unwrap_or_else(|| "auto".into())
                .to_ascii_lowercase()
                .as_str()
            {
                "auto" => SandboxMode::Auto,
                "enforce" => SandboxMode::Enforce,
                "off" => SandboxMode::Off,
                other => {
                    return Err(format!(
                        "invalid --sandbox '{other}' (expected: auto, enforce, off)"
                    ))
                }
            };
            let timeout_secs = flag_value(opt_args, "--timeout-secs")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --timeout-secs '{s}'"))
                })
                .transpose()?
                .unwrap_or(60)
                .clamp(1, 3600);
            let preissued_token = match flag_value(opt_args, "--token-env") {
                Some(var) => {
                    validate_env_var_name("--token-env", &var).map_err(|e| e.to_string())?;
                    let val = std::env::var(&var)
                        .map_err(|_| format!("environment variable '{var}' is not set"))?;
                    let trimmed = val.trim();
                    if trimmed.is_empty() {
                        return Err(format!("environment variable '{var}' is empty"));
                    }
                    Some(trimmed.to_string())
                }
                None => None,
            };
            let res = run_cell_command(
                home,
                CellRunConfig {
                    uds_path,
                    role,
                    scope,
                    space_slug,
                    workspace,
                    sandbox_mode,
                    program: cmd_args[0].clone(),
                    args: cmd_args[1..].to_vec(),
                    timeout: Duration::from_secs(timeout_secs),
                    preissued_token,
                },
            )
            .map_err(|e| e.to_string())?;
            if has_flag(opt_args, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "exit_code": res.exit_code,
                        "stdout": res.stdout,
                        "stderr": res.stderr,
                        "stdout_truncated": res.stdout_truncated,
                        "stderr_truncated": res.stderr_truncated,
                        "token_id": res.token_id,
                        "sandbox_driver": res.sandbox_driver,
                        "sandbox_enforced": res.sandbox_enforced,
                    }))
                    .unwrap()
                );
            } else {
                print!("{}", res.stdout);
                eprint!("{}", res.stderr);
            }
            if res.exit_code != Some(0) {
                return Err(format!(
                    "cell command exited with status {:?}",
                    res.exit_code
                ));
            }
            Ok(())
        }
        "rpc" => {
            validate_flags(
                rest,
                &["--json"],
                &["--uds", "--method", "--params", "--token-env"],
            )?;
            let uds_path = flag_value(rest, "--uds")
                .map(PathBuf::from)
                .or_else(|| std::env::var("JEO_HOST_UDS").ok().map(PathBuf::from))
                .unwrap_or_else(|| default_host_uds_path(home));
            let method = flag_value(rest, "--method")
                .ok_or_else(|| "cell rpc requires --method".to_string())?;
            let params: Value = match flag_value(rest, "--params") {
                Some(raw) => {
                    serde_json::from_str(&raw).map_err(|e| format!("invalid --params JSON: {e}"))?
                }
                None => json!({}),
            };
            let token = if let Some(var) = flag_value(rest, "--token-env") {
                validate_env_var_name("--token-env", &var).map_err(|e| e.to_string())?;
                std::env::var(&var).map_err(|_| format!("env var '{var}' is not set"))?
            } else {
                std::env::var("JEO_CELL_TOKEN").map_err(|_| {
                    "missing cell token: set JEO_CELL_TOKEN or pass --token-env <VAR>".to_string()
                })?
            };
            let resp = uds_rpc_call(&uds_path, token.trim(), &method, params)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&resp).unwrap());
            if resp.get("ok").and_then(Value::as_bool) != Some(true) {
                return Err(format!(
                    "cell rpc denied/failed: {}",
                    resp.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                ));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown cell subcommand '{other}' (expected: run, rpc)"
        )),
    }
}

pub(crate) fn handle_db(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "status" => {
            validate_flags(rest, &["--json"], &[])?;
            let st = db_encryption_status(home);
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!("Database:            {}", st.db_path);
                println!("  exists:            {}", st.db_exists);
                println!("  sqlcipher_compiled: {}", st.sqlcipher_compiled);
                println!("  plaintext_sqlite:  {}", st.db_header_plaintext_sqlite);
                println!("  kg_db_encrypted:   {}", st.kg_db_encrypted);
                println!("  schema_version:    {:?}", st.schema_version);
                println!("  journal_mode:      {:?}", st.journal_mode);
                println!("  luks_helper:       {}", st.luks_helper_path);
                println!("  note:              {}", st.note);
            }
            Ok(())
        }
        "encrypt" => {
            validate_flags(
                rest,
                &["--json"],
                &["--passphrase-env", "--passphrase", "--out", "--db-path"],
            )?;
            let pass = read_passphrase_env_opt(rest)?
                .ok_or_else(|| "db encrypt requires --passphrase-env <VAR>".to_string())?;
            let src = flag_value(rest, "--db-path")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.db_path());
            let dst = flag_value(rest, "--out")
                .map(PathBuf::from)
                .ok_or_else(|| "db encrypt requires --out <path>".to_string())?;
            let cipher_ver = encrypt_database_file(&src, &dst, &pass).map_err(|e| e.to_string())?;
            let out = json!({
                "ok": true,
                "source": src.to_string_lossy(),
                "output": dst.to_string_lossy(),
                "cipher_version": cipher_ver,
            });
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            } else {
                println!(
                    "Encrypted database written to {} (cipher_version={cipher_ver})",
                    dst.display()
                );
            }
            Ok(())
        }
        "verify" => {
            validate_flags(
                rest,
                &["--json"],
                &["--passphrase-env", "--passphrase", "--db-path"],
            )?;
            let pass = read_passphrase_env_opt(rest)?;
            let path = flag_value(rest, "--db-path")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.db_path());
            let (integrity, ver) =
                verify_database_integrity(&path, pass.as_deref()).map_err(|e| e.to_string())?;
            let out = json!({
                "ok": integrity == "ok",
                "db_path": path.to_string_lossy(),
                "integrity_check": integrity,
                "schema_version": ver,
            });
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&out).unwrap());
            } else {
                println!(
                    "DB verify {}: integrity_check={} schema_version=v{}",
                    path.display(),
                    out["integrity_check"],
                    ver
                );
            }
            if integrity != "ok" {
                return Err(format!("integrity_check failed: {integrity}"));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown db subcommand '{other}' (expected: status, encrypt, verify)"
        )),
    }
}

pub(crate) fn handle_backup(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "create" => {
            validate_flags(
                rest,
                &["--encrypt", "--json"],
                &["--out", "--passphrase-env", "--passphrase"],
            )?;
            let out_path = flag_value(rest, "--out")
                .map(PathBuf::from)
                .ok_or_else(|| "backup create requires --out <path>".to_string())?;
            let encrypt = has_flag(rest, "--encrypt");
            let pass = read_passphrase_env_opt(rest)?;
            let manifest = orch
                .backup_create(&out_path, encrypt, pass.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "path": out_path.to_string_lossy(),
                        "manifest": manifest,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Created {} backup at {} ({} files, schema v{}, sha256={})",
                    if encrypt { "encrypted" } else { "plain" },
                    out_path.display(),
                    manifest.files.len(),
                    manifest.schema_version,
                    &manifest.manifest_sha256[..12]
                );
            }
            Ok(())
        }
        "verify" => {
            validate_flags(rest, &["--json"], &["--passphrase-env", "--passphrase"])?;
            let path = positionals(rest)
                .into_iter()
                .next()
                .map(PathBuf::from)
                .ok_or_else(|| {
                    "usage: jeo-bot backup verify <path> [--passphrase-env <VAR>]".to_string()
                })?;
            let pass = read_passphrase_env_opt(rest)?;
            let report = orch
                .backup_verify(&path, pass.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!(
                    "Backup verify ok={} encrypted={} files={} db_integrity={} errors={:?}",
                    report.ok,
                    report.encrypted,
                    report.file_count,
                    report.db_integrity,
                    report.errors
                );
            }
            if !report.ok {
                return Err(format!(
                    "backup verification failed: {}",
                    report.errors.join("; ")
                ));
            }
            Ok(())
        }
        "restore" => {
            validate_flags(
                rest,
                &["--force-nonempty", "--confirm-live-overwrite", "--json"],
                &["--target", "--passphrase-env", "--passphrase"],
            )?;
            let path = positionals(rest)
                .into_iter()
                .next()
                .map(PathBuf::from)
                .ok_or_else(|| {
                    "usage: jeo-bot backup restore <path> --target <dir> [options]".to_string()
                })?;
            let target = flag_value(rest, "--target")
                .map(PathBuf::from)
                .ok_or_else(|| "backup restore requires --target <dir>".to_string())?;
            let pass = read_passphrase_env_opt(rest)?;
            let report = orch
                .backup_restore(
                    &path,
                    &target,
                    pass.as_deref(),
                    has_flag(rest, "--force-nonempty"),
                    has_flag(rest, "--confirm-live-overwrite"),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "restored_to": target.to_string_lossy(),
                        "report": report,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Restored {} files to {} (db_integrity={})",
                    report.file_count,
                    target.display(),
                    report.db_integrity
                );
                // R2-L6: Surface excluded files and plaintext activity-chain warnings clearly.
                if !report.excluded_files.is_empty() {
                    eprintln!("Excluded files: {}", report.excluded_files.join(", "));
                }
                for note in &report.notes {
                    eprintln!("Warning: {note}");
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown backup subcommand '{other}' (expected: create, verify, restore)"
        )),
    }
}

pub(crate) fn handle_telemetry(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "status" => {
            validate_flags(rest, &["--json"], &[])?;
            let st = orch.telemetry_status().map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!("Telemetry sink: {}", st.sink_path);
                println!(
                    "  exists={} bytes={} lines={} activity_entries={} redacted={}",
                    st.sink_exists,
                    st.sink_bytes,
                    st.sink_lines,
                    st.activity_entries,
                    st.redaction_enabled
                );
            }
            Ok(())
        }
        "export" => {
            validate_flags(rest, &["--json"], &["--format", "--out", "--limit"])?;
            let fmt = flag_value(rest, "--format").unwrap_or_else(|| "otel-json".into());
            let limit = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(100);
            let exported = orch
                .telemetry_export(&fmt, limit)
                .map_err(|e| e.to_string())?;
            if let Some(out) = flag_value(rest, "--out") {
                jeo_bot_store::write_private_file(&PathBuf::from(&out), exported.as_bytes())
                    .map_err(|e| e.to_string())?;
                if has_flag(rest, "--json") {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "ok": true,
                            "format": fmt,
                            "out": out,
                            "bytes": exported.len(),
                        }))
                        .unwrap()
                    );
                } else {
                    println!(
                        "Exported {fmt} telemetry ({} bytes) to {out}",
                        exported.len()
                    );
                }
            } else {
                print!("{exported}");
                if !exported.ends_with('\n') {
                    println!();
                }
            }
            Ok(())
        }
        "tail" => {
            validate_flags(rest, &["--json"], &["--limit"])?;
            let limit = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(20);
            let recs = orch.telemetry_tail(limit).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "events": recs })).unwrap()
                );
            } else if recs.is_empty() {
                println!("No telemetry events yet.");
            } else {
                for r in recs {
                    println!(
                        "{} [{}] {} {} — {}",
                        r.get("timestamp").and_then(Value::as_str).unwrap_or("-"),
                        r.get("severityText")
                            .and_then(Value::as_str)
                            .unwrap_or("INFO"),
                        r.get("event").and_then(Value::as_str).unwrap_or("-"),
                        r.get("source").and_then(Value::as_str).unwrap_or("-"),
                        r.get("body").and_then(Value::as_str).unwrap_or(""),
                    );
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown telemetry subcommand '{other}' (expected: status, export, tail)"
        )),
    }
}

pub(crate) fn handle_self_update(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    validate_flags(
        args,
        &[
            "--check",
            "--apply",
            "--rollback",
            "--allow-downgrade",
            "--allow-loopback-http",
            "--json",
        ],
        &[
            "--manifest-url",
            "--pubkey-hex",
            "--target-bin",
            "--target",
            "--current-version",
        ],
    )?;
    let do_check = has_flag(args, "--check");
    let do_apply = has_flag(args, "--apply");
    let do_rollback = has_flag(args, "--rollback");
    let mode_count = u8::from(do_check) + u8::from(do_apply) + u8::from(do_rollback);
    if mode_count > 1 {
        return Err("pass only one of --check, --apply, or --rollback".into());
    }
    let target_bin = flag_value(args, "--target-bin")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_exe().unwrap_or_else(|_| PathBuf::from("jeo-bot")));
    let current_ver =
        flag_value(args, "--current-version").unwrap_or_else(|| env!("CARGO_PKG_VERSION").into());

    if do_rollback {
        let st = orch
            .self_update_rollback(&target_bin)
            .map_err(|e| e.to_string())?;
        if has_flag(args, "--json") {
            println!("{}", serde_json::to_string_pretty(&st).unwrap());
        } else {
            println!("{}", st.detail.as_deref().unwrap_or("Rollback completed."));
        }
        return Ok(());
    }

    if !do_check && !do_apply {
        let st = orch.self_update_status(Some(&target_bin), &current_ver);
        if has_flag(args, "--json") {
            println!("{}", serde_json::to_string_pretty(&st).unwrap());
        } else {
            println!(
                "self-update current={} target={} rollback_available={}",
                st.current_version, st.target, st.rollback_available
            );
            if let Some(d) = st.detail {
                println!("  {d}");
            }
        }
        return Ok(());
    }

    let manifest_url = flag_value(args, "--manifest-url")
        .ok_or_else(|| "self-update requires --manifest-url <url>".to_string())?;
    let pubkey_hex = flag_value(args, "--pubkey-hex")
        .ok_or_else(|| "self-update requires --pubkey-hex <ed25519-hex>".to_string())?;
    let target_triple = flag_value(args, "--target");
    let req = SelfUpdateRequest {
        manifest_url: &manifest_url,
        pubkey_hex: &pubkey_hex,
        target_bin: &target_bin,
        target_triple: target_triple.as_deref(),
        current_version: &current_ver,
        allow_downgrade: has_flag(args, "--allow-downgrade"),
        allow_loopback_http: has_flag(args, "--allow-loopback-http"),
    };
    if do_check {
        let (st, manifest) = orch.self_update_check(&req).map_err(|e| e.to_string())?;
        if has_flag(args, "--json") {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "status": st, "manifest": manifest }))
                    .unwrap()
            );
        } else {
            println!(
                "Update check OK: current={} latest={} available={} sig_verified={}",
                st.current_version,
                st.latest_version.as_deref().unwrap_or("-"),
                st.update_available,
                st.signature_verified
            );
        }
        Ok(())
    } else {
        let st = orch.self_update_apply(&req).map_err(|e| e.to_string())?;
        if has_flag(args, "--json") {
            println!("{}", serde_json::to_string_pretty(&st).unwrap());
        } else {
            println!("{}", st.detail.as_deref().unwrap_or("Update applied."));
        }
        Ok(())
    }
}

pub(crate) fn handle_artifacts(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--space", "--limit"])?;
            let limit = flag_value(rest, "--limit")
                .map(|s| s.parse::<usize>().map_err(|_| format!("invalid --limit '{s}'")))
                .transpose()?
                .unwrap_or(100);
            let list = orch
                .artifact_list(flag_value(rest, "--space").as_deref(), limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "artifacts": list })).unwrap()
                );
            } else if list.is_empty() {
                println!("No artifacts.");
            } else {
                for a in list {
                    println!(
                        "{:<22} {:<10} v{:<3} {:>7}B  space={:<10} {}",
                        a.id, a.format, a.current_version, a.size_bytes, a.space_slug, a.title
                    );
                }
            }
            Ok(())
        }
        "create" => {
            validate_flags(
                rest,
                &["--json"],
                &[
                    "--space",
                    "--bot",
                    "--title",
                    "--format",
                    "--language",
                    "--content",
                    "--content-file",
                    "--note",
                ],
            )?;
            let space = flag_value(rest, "--space").unwrap_or_else(|| "main".into());
            let title = flag_value(rest, "--title")
                .ok_or_else(|| "artifacts create requires --title".to_string())?;
            let fmt = flag_value(rest, "--format")
                .map(|s| ArtifactFormat::from_str(&s))
                .transpose()?
                .unwrap_or(ArtifactFormat::Markdown);
            let content = if let Some(p) = flag_value(rest, "--content-file") {
                fs::read_to_string(&p).map_err(|e| format!("failed to read '{p}': {e}"))?
            } else {
                flag_value(rest, "--content").unwrap_or_default()
            };
            let detail = orch
                .artifact_create(ArtifactCreateRequest {
                    space_slug: &space,
                    bot_slug: flag_value(rest, "--bot").as_deref(),
                    title: &title,
                    format: fmt,
                    language: flag_value(rest, "--language").as_deref(),
                    content: &content,
                    note: flag_value(rest, "--note").as_deref(),
                    actor: "owner_cli",
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!(
                    "Created artifact {} ({}) v{} sha256={}",
                    detail.artifact.id,
                    detail.artifact.format,
                    detail.version.version,
                    &detail.version.content_sha256[..12]
                );
            }
            Ok(())
        }
        "update" => {
            validate_flags(
                rest,
                &["--json"],
                &["--title", "--language", "--content", "--content-file", "--note"],
            )?;
            let id = positionals(rest)
                .into_iter()
                .next()
                .ok_or_else(|| {
                    "usage: jeo-bot artifacts update <id> --content|--content-file ...".to_string()
                })?;
            let content = if let Some(p) = flag_value(rest, "--content-file") {
                fs::read_to_string(&p).map_err(|e| format!("failed to read '{p}': {e}"))?
            } else {
                flag_value(rest, "--content")
                    .ok_or_else(|| {
                        "artifacts update requires --content or --content-file".to_string()
                    })?
            };
            let detail = orch
                .artifact_update(
                    &id,
                    flag_value(rest, "--title").as_deref(),
                    flag_value(rest, "--language").as_deref(),
                    &content,
                    flag_value(rest, "--note").as_deref(),
                    "owner_cli",
                )
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("artifact '{id}' not found"))?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!(
                    "Updated artifact {} to v{} sha256={}",
                    detail.artifact.id,
                    detail.version.version,
                    &detail.version.content_sha256[..12]
                );
            }
            Ok(())
        }
        "versions" => {
            validate_flags(rest, &["--json"], &[])?;
            let id = positionals(rest)
                .into_iter()
                .next()
                .ok_or_else(|| "usage: jeo-bot artifacts versions <id>".to_string())?;
            let vers = orch.artifact_versions(&id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "versions": vers })).unwrap()
                );
            } else {
                for v in vers {
                    println!(
                        "v{:<3} {:>7}B  {}  by={}  note={}",
                        v.version,
                        v.size_bytes,
                        &v.content_sha256[..12],
                        v.actor,
                        v.note.as_deref().unwrap_or("-")
                    );
                }
            }
            Ok(())
        }
        "show" => {
            validate_flags(rest, &["--json"], &["--version"])?;
            let id = positionals(rest)
                .into_iter()
                .next()
                .ok_or_else(|| "usage: jeo-bot artifacts show <id> [--version <n>]".to_string())?;
            let ver = flag_value(rest, "--version")
                .map(|s| s.parse::<u32>().map_err(|_| format!("invalid --version '{s}'")))
                .transpose()?;
            let detail = orch
                .artifact_show(&id, ver)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("artifact '{id}' (version {ver:?}) not found"))?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!("{}", detail.version.content);
            }
            Ok(())
        }
        "rollback" => {
            validate_flags(rest, &["--json"], &["--version"])?;
            let id = positionals(rest)
                .into_iter()
                .next()
                .ok_or_else(|| {
                    "usage: jeo-bot artifacts rollback <id> --version <n>".to_string()
                })?;
            let ver = flag_value(rest, "--version")
                .ok_or_else(|| "artifacts rollback requires --version <n>".to_string())?
                .parse::<u32>()
                .map_err(|_| "invalid --version".to_string())?;
            let detail = orch
                .artifact_rollback(&id, ver, "owner_cli")
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("artifact '{id}' version {ver} not found"))?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!(
                    "Rolled back {} to v{} (new head v{})",
                    detail.artifact.id, ver, detail.version.version
                );
            }
            Ok(())
        }
        "export" => {
            validate_flags(rest, &["--json"], &["--version", "--out"])?;
            let id = positionals(rest)
                .into_iter()
                .next()
                .ok_or_else(|| "usage: jeo-bot artifacts export <id> --out <path>".to_string())?;
            let out = flag_value(rest, "--out")
                .map(PathBuf::from)
                .ok_or_else(|| "artifacts export requires --out <path>".to_string())?;
            let ver = flag_value(rest, "--version")
                .map(|s| s.parse::<u32>().map_err(|_| format!("invalid --version '{s}'")))
                .transpose()?;
            let art = orch
                .artifact_export(&id, ver, &out)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "artifact": art,
                        "out": out.to_string_lossy(),
                    }))
                    .unwrap()
                );
            } else {
                println!("Exported artifact {} to {}", art.id, out.display());
            }
            Ok(())
        }
        "rm" | "remove" | "delete" => {
            validate_flags(rest, &["--json"], &[])?;
            let id = positionals(rest)
                .into_iter()
                .next()
                .ok_or_else(|| "usage: jeo-bot artifacts rm <id>".to_string())?;
            let deleted = orch.artifact_rm(&id).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "id": id, "deleted": deleted })).unwrap()
                );
            } else {
                println!("Deleted artifact {id}: {deleted}");
            }
            if !deleted {
                return Err(format!("artifact '{id}' not found"));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown artifacts subcommand '{other}' (expected: list, create, update, versions, show, rollback, export, rm)"
        )),
    }
}

pub(crate) fn handle_files(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "list" | "ls" => {
            validate_flags(rest, &["--json"], &["--space"])?;
            let space = flag_value(rest, "--space").unwrap_or_else(|| "main".into());
            let files = orch.space_files_list(&space).map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "space_slug": space, "files": files }))
                        .unwrap()
                );
            } else if files.is_empty() {
                println!("No files in space '{space}'.");
            } else {
                for f in files {
                    println!(
                        "{:<32} {:>8}B  {:<24} {}",
                        f.rel_path,
                        f.size_bytes,
                        f.mime_type,
                        &f.sha256[..12]
                    );
                }
            }
            Ok(())
        }
        "put" => {
            validate_flags(
                rest,
                &["--json"],
                &["--space", "--path", "--from", "--mime"],
            )?;
            let space = flag_value(rest, "--space").unwrap_or_else(|| "main".into());
            let rel = flag_value(rest, "--path")
                .ok_or_else(|| "files put requires --path <rel-path>".to_string())?;
            let from = flag_value(rest, "--from")
                .ok_or_else(|| "files put requires --from <local-file>".to_string())?;
            let bytes = fs::read(&from).map_err(|e| format!("failed to read '{from}': {e}"))?;
            let rec = orch
                .space_file_put(&space, &rel, &bytes, flag_value(rest, "--mime").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "file": rec })).unwrap()
                );
            } else {
                println!(
                    "Stored '{}/{}' ({}B, {}, sha256={})",
                    rec.space_slug,
                    rec.rel_path,
                    rec.size_bytes,
                    rec.mime_type,
                    &rec.sha256[..12]
                );
            }
            Ok(())
        }
        "get" => {
            validate_flags(rest, &["--json"], &["--space", "--path", "--out"])?;
            let space = flag_value(rest, "--space").unwrap_or_else(|| "main".into());
            let rel = flag_value(rest, "--path")
                .ok_or_else(|| "files get requires --path <rel-path>".to_string())?;
            let out = flag_value(rest, "--out")
                .ok_or_else(|| "files get requires --out <dest-file>".to_string())?;
            let (rec, bytes) = orch
                .space_file_get(&space, &rel)
                .map_err(|e| e.to_string())?;
            jeo_bot_store::write_private_file(&PathBuf::from(&out), &bytes)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "file": rec,
                        "out": out,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Retrieved '{}/{}' ({}B) -> {out}",
                    rec.space_slug, rec.rel_path, rec.size_bytes
                );
            }
            Ok(())
        }
        "rm" | "remove" | "delete" => {
            validate_flags(rest, &["--json"], &["--space", "--path"])?;
            let space = flag_value(rest, "--space").unwrap_or_else(|| "main".into());
            let rel = flag_value(rest, "--path")
                .or_else(|| positionals(rest).into_iter().next())
                .ok_or_else(|| "files rm requires --path <rel-path>".to_string())?;
            let deleted = orch
                .space_file_rm(&space, &rel)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "space_slug": space,
                        "path": rel,
                        "deleted": deleted,
                    }))
                    .unwrap()
                );
            } else {
                println!("Deleted '{space}/{rel}': {deleted}");
            }
            if !deleted {
                return Err(format!("file '{space}/{rel}' not found"));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown files subcommand '{other}' (expected: list, put, get, rm)"
        )),
    }
}
