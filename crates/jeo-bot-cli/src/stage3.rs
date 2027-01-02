//! Stage 3 CLI subcommands (`--json`-capable):
//! - `jbs plugin list|install|verify|enable|disable|remove|rm`
//! - `jbs sandbox status|check|run`

use crate::{flag_value, has_flag};
use jeo_bot_orch::sandbox::{
    detect_sandbox_status, run_sandbox_self_check, run_sandboxed, SandboxEgressMode,
    SandboxRunRequest,
};
use jeo_bot_plugins::PluginManager;
use jeo_bot_policy::SandboxPolicyMode;
use jeo_bot_store::BotHome;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

fn emit_json(val: &serde_json::Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(val).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub(crate) fn run_plugin(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let db = home.open_db().map_err(|e| e.to_string())?;
    let mgr = PluginManager::new(&db);

    match sub {
        "list" => {
            let plugins = mgr.list().map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "plugins": plugins }));
            }
            if plugins.is_empty() {
                println!("no plugins installed");
                return Ok(());
            }
            for p in plugins {
                println!(
                    "{:<20} v{:<8} state={:<12} enabled={} lint={}",
                    p.slug, p.version, p.state, p.enabled, p.lint_status
                );
            }
            Ok(())
        }
        "install" => {
            let folder = flag_value(rest, "--folder");
            let manifest_file = flag_value(rest, "--manifest-file");
            let manifest_json = flag_value(rest, "--manifest");
            let out = if let Some(dir) = folder {
                mgr.install_from_folder(Path::new(&dir), "cli")
            } else if let Some(path) = manifest_file {
                let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
                mgr.install_from_manifest_json(&raw, "cli")
            } else if let Some(raw) = manifest_json {
                mgr.install_from_manifest_json(&raw, "cli")
            } else if let Some(first) = rest.first().filter(|a| !a.starts_with("--")) {
                let p = Path::new(first);
                if p.is_dir() {
                    mgr.install_from_folder(p, "cli")
                } else {
                    let raw = fs::read_to_string(p).map_err(|e| e.to_string())?;
                    mgr.install_from_manifest_json(&raw, "cli")
                }
            } else {
                return Err(
                    "usage: jbs plugin install (--folder <dir> | --manifest-file <path> | --manifest <json>) [--json]"
                        .to_string(),
                );
            }
            .map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(out));
            }
            println!(
                "installed plugin '{}' v{} state={} sha256={}",
                out.plugin.slug, out.plugin.version, out.plugin.state, out.plugin.content_sha256
            );
            Ok(())
        }
        "verify" => {
            let slug = flag_value(rest, "--slug")
                .or_else(|| rest.first().filter(|a| !a.starts_with("--")).cloned())
                .ok_or("usage: jbs plugin verify <slug> [--json]")?;
            let out = mgr.verify(&slug, "cli").map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!(out));
            }
            println!(
                "verify plugin '{}' ok={} state={} detail={}",
                out.plugin.slug, out.ok, out.plugin.state, out.detail
            );
            Ok(())
        }
        "enable" => {
            let slug = flag_value(rest, "--slug")
                .or_else(|| rest.first().filter(|a| !a.starts_with("--")).cloned())
                .ok_or("usage: jbs plugin enable <slug> [--json]")?;
            let p = mgr.enable(&slug, "cli").map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "plugin": p }));
            }
            println!("enabled plugin '{}' state={}", p.slug, p.state);
            Ok(())
        }
        "disable" => {
            let slug = flag_value(rest, "--slug")
                .or_else(|| rest.first().filter(|a| !a.starts_with("--")).cloned())
                .ok_or("usage: jbs plugin disable <slug> [--json]")?;
            let p = mgr.disable(&slug, "cli").map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "plugin": p }));
            }
            println!("disabled plugin '{}' state={}", p.slug, p.state);
            Ok(())
        }
        "remove" | "rm" => {
            let slug = flag_value(rest, "--slug")
                .or_else(|| rest.first().filter(|a| !a.starts_with("--")).cloned())
                .ok_or("usage: jbs plugin remove <slug> [--json]")?;
            let removed = mgr.remove(&slug).map_err(|e| e.to_string())?;
            if as_json {
                return emit_json(&json!({ "removed": removed, "slug": slug }));
            }
            println!("removed plugin '{}' ok={removed}", slug);
            Ok(())
        }
        other => Err(format!(
            "unknown plugin subcommand '{other}' (expected: list|install|verify|enable|disable|remove)"
        )),
    }
}

pub(crate) fn run_sandbox(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let as_json = has_flag(rest, "--json");
    let db = home.open_db().map_err(|e| e.to_string())?;

    match sub {
        "status" => {
            let mode = match flag_value(rest, "--mode") {
                Some(raw) => SandboxPolicyMode::from_str(&raw)?,
                None => db
                    .get_sandbox_mode_setting()
                    .unwrap_or(SandboxPolicyMode::Observe),
            };
            let status = detect_sandbox_status(mode);
            let audit = db.list_sandbox_audit(10).unwrap_or_default();
            if as_json {
                return emit_json(&json!({ "status": status, "audit": audit }));
            }
            println!(
                "backend={} mode={} kernel_isolated={} note={}",
                status.backend.as_str(),
                status.mode.as_str(),
                status.kernel_isolated,
                status.note
            );
            Ok(())
        }
        "check" => {
            let mode = match flag_value(rest, "--mode") {
                Some(raw) => SandboxPolicyMode::from_str(&raw)?,
                None => db
                    .get_sandbox_mode_setting()
                    .unwrap_or(SandboxPolicyMode::Observe),
            };
            let ws = match flag_value(rest, "--workspace") {
                Some(p) => PathBuf::from(p),
                None => {
                    let d = home.root.join("workspaces").join("sandbox-check");
                    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                    d
                }
            };
            let uh = std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from);
            let report = run_sandbox_self_check(&home.root, &ws, uh.as_deref(), mode, Some(&db));
            if as_json {
                return emit_json(&json!(report));
            }
            println!(
                "sandbox check ok={} backend={} mode={}",
                report.ok,
                report.status.backend.as_str(),
                report.status.mode.as_str()
            );
            for p in &report.probes {
                println!(
                    "  [{}] {} — {}",
                    if p.passed { "ok" } else { "fail" },
                    p.name,
                    p.detail
                );
            }
            Ok(())
        }
        "run" => {
            let sep = rest.iter().position(|a| a == "--");
            let (opt_slice, cmd_slice) = match sep {
                Some(idx) => (&rest[..idx], &rest[idx + 1..]),
                None => return Err("usage: jbs sandbox run [--mode off|observe|enforce] [--egress deny|loopback_only|allow] [--workspace <dir>] [--timeout <secs>] [--json] -- <cmd> [args...]".to_string()),
            };
            if cmd_slice.is_empty() {
                return Err("missing command after '--'".to_string());
            }
            let mode = match flag_value(opt_slice, "--mode") {
                Some(raw) => SandboxPolicyMode::from_str(&raw)?,
                None => db
                    .get_sandbox_mode_setting()
                    .unwrap_or(SandboxPolicyMode::Observe),
            };
            let egress = match flag_value(opt_slice, "--egress") {
                Some(raw) => SandboxEgressMode::from_str(&raw)?,
                None => SandboxEgressMode::Deny,
            };
            let timeout_secs = match flag_value(opt_slice, "--timeout") {
                Some(raw) => raw
                    .parse::<u64>()
                    .map_err(|e| format!("invalid --timeout: {e}"))?,
                None => 30,
            };
            let workspace = match flag_value(opt_slice, "--workspace") {
                Some(p) => PathBuf::from(p),
                None => std::env::current_dir().map_err(|e| e.to_string())?,
            };
            let uh = std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from);
            let req = SandboxRunRequest {
                mode,
                egress,
                workspace,
                jeo_bot_home: home.root.clone(),
                user_home: uh,
                program: cmd_slice[0].clone(),
                args: cmd_slice[1..].to_vec(),
                env: BTreeMap::new(),
                timeout_secs,
            };
            let res = run_sandboxed(&req, Some(&db)).map_err(|e| e.to_string())?;
            if as_json || has_flag(opt_slice, "--json") {
                return emit_json(&json!(res));
            }
            print!("{}", res.stdout);
            if !res.stderr.is_empty() {
                eprint!("{}", res.stderr);
            }
            if res.timed_out {
                return Err("sandboxed command timed out".to_string());
            }
            if res.exit_code != Some(0) {
                return Err(format!("sandboxed command exited with {:?}", res.exit_code));
            }
            Ok(())
        }
        other => Err(format!(
            "unknown sandbox subcommand '{other}' (expected: status|check|run)"
        )),
    }
}
