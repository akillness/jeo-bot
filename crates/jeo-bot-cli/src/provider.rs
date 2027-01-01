//! CLI handlers for `jbs provider` (alias `jbs providers`).

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use jeo_bot_bots::{BotOrchestrator, ProviderSelectParams, ProviderSetParams};
use jeo_bot_policy::{
    redact_secrets, validate_api_vault_provider_name, validate_cli_agent_name,
    validate_router_provider_name,
};
use jeo_bot_types::{
    api_provider_default_base_url, api_provider_default_model, is_local_api_provider,
    ApiAuthSource, CliAgentKind, API_PROVIDER_NAMES,
};
use std::io::{self, BufRead, IsTerminal, Write};

use crate::{first_positional, flag_value, has_flag, positionals};

fn is_safe_unknown_provider_flag(flag: &str) -> bool {
    let Some(name) = flag.strip_prefix("--").or_else(|| flag.strip_prefix('-')) else {
        return false;
    };
    if name.is_empty() || name.len() > 24 {
        return false;
    }
    let bytes = name.as_bytes();
    if !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    const SECRET_PREFIXES: &[&str] = &[
        "sk-", "aiza", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "xox", "akia", "eyj", "hf_", "r8_",
        "gsk_", "pplx-", "ant-",
    ];
    if SECRET_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return false;
    }
    jeo_bot_policy::redact_secrets(flag).text == flag
        && jeo_bot_policy::redact_secrets(name).text == name
}

fn unknown_provider_flag_error(flag: &str) -> String {
    if is_safe_unknown_provider_flag(flag) {
        format!(
            "unknown option '{flag}' for 'jbs provider' (add --help instead to see all options)"
        )
    } else {
        "unknown option for 'jbs provider' (add --help instead to see all options; do not pass raw API keys on argv)"
            .to_string()
    }
}

fn validate_provider_flags(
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
                return Err(unknown_provider_flag_error(flag));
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
            return Err(unknown_provider_flag_error(a));
        }
        i += 1;
    }
    Ok(())
}

const FORBIDDEN_SECRET_FLAGS: &[&str] = &[
    "--api-key",
    "--key",
    "--token",
    "--secret",
    "--apikey",
    "--password",
];

fn reject_argv_secrets(args: &[String]) -> Result<(), String> {
    for a in args {
        if a == "--" {
            break;
        }
        let lower = a.to_ascii_lowercase();
        for flag in FORBIDDEN_SECRET_FLAGS {
            let eq_prefix = format!("{flag}=");
            if lower == *flag || lower.starts_with(&eq_prefix) {
                return Err(
                    "passing raw API keys on the command line is forbidden (leaks to shell history and ps); pass --api-key-stdin, use an interactive TTY prompt, or pass --api-key-env <VAR>"
                        .to_string(),
                );
            }
        }
    }
    Ok(())
}

fn read_secret_tty(prompt: &str) -> Result<String, String> {
    let mut stderr = io::stderr();
    write!(stderr, "{prompt}").map_err(|e| e.to_string())?;
    stderr.flush().map_err(|e| e.to_string())?;

    enable_raw_mode().map_err(|e| format!("failed to enable raw mode for secret input: {e}"))?;
    let mut buf = String::new();
    let res = loop {
        match event::read() {
            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && matches!(key.code, KeyCode::Char('c' | 'C'))
                {
                    break Err("cancelled".to_string());
                }
                match key.code {
                    KeyCode::Enter => break Ok(buf),
                    KeyCode::Backspace => {
                        if buf.pop().is_some() {
                            let _ = write!(stderr, "\x08 \x08");
                            let _ = stderr.flush();
                        }
                    }
                    KeyCode::Char(c) if !c.is_control() => {
                        buf.push(c);
                        let _ = write!(stderr, "*");
                        let _ = stderr.flush();
                    }
                    _ => {}
                }
            }
            Ok(_) => {}
            Err(e) => break Err(format!("failed reading secret input: {e}")),
        }
    };
    let _ = disable_raw_mode();
    let _ = writeln!(stderr);
    let _ = stderr.flush();
    res
}

pub fn handle_provider(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    if sub == "set" {
        let stdin = io::stdin();
        let is_tty = stdin.is_terminal();
        let mut reader = stdin.lock();
        let mut stdout = io::stdout();
        return handle_provider_io(orch, args, is_tty, &mut reader, &mut stdout);
    }
    let mut empty = io::Cursor::new("");
    let mut stdout = io::stdout();
    handle_provider_io(orch, args, false, &mut empty, &mut stdout)
}

pub fn handle_provider_io<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    args: &[String],
    stdin_is_tty: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };

    match sub {
        "list" | "ls" => {
            validate_provider_flags(
                rest,
                &["--json", "--refresh", "--skip-ollama-probe", "--skip-local-probe"],
                &["--claude-config-dir"],
            )?;
            let refresh = has_flag(rest, "--refresh");
            let probe_local =
                !has_flag(rest, "--skip-ollama-probe") && !has_flag(rest, "--skip-local-probe");
            let claude_cfg = flag_value(rest, "--claude-config-dir");
            let res = orch
                .provider_list(refresh, probe_local, claude_cfg.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                writeln!(writer, "{}", serde_json::to_string_pretty(&res).unwrap())
                    .map_err(|e| e.to_string())?;
            } else {
                writeln!(writer, "OAUTH CLI PROVIDERS ([OAuth]):").map_err(|e| e.to_string())?;
                writeln!(
                    writer,
                    "  {:<13} {:<10} {:<10} {:<14} {:<7} DEFAULT MODEL",
                    "PROVIDER", "INSTALLED", "LOGGED_IN", "ACCOUNT", "MODELS"
                )
                .map_err(|e| e.to_string())?;
                for st in &res.oauth_providers.agents {
                    let avail = st.models.iter().filter(|m| m.available).count();
                    let acct = st.active_managed_account.as_deref().unwrap_or("system");
                    let dm = if st.logged_in {
                        st.default_model.as_deref().unwrap_or("-")
                    } else {
                        "-"
                    };
                    writeln!(
                        writer,
                        "  {:<13} {:<10} {:<10} {:<14} {:<7} {}",
                        st.agent.provider_name(),
                        if st.installed { "yes" } else { "no" },
                        if st.logged_in { "yes" } else { "no" },
                        acct,
                        avail,
                        dm
                    )
                    .map_err(|e| e.to_string())?;
                }
                writeln!(writer, "\nAPI & LOCAL PROVIDERS ([API]/[Local]):")
                    .map_err(|e| e.to_string())?;
                writeln!(
                    writer,
                    "  {:<12} {:<7} {:<11} {:<11} {:<10} {:<24} ENV / BASE",
                    "PROVIDER", "KIND", "CONFIGURED", "AUTH_SRC", "STORED_KEY", "DEFAULT_MODEL"
                )
                .map_err(|e| e.to_string())?;
                for st in &res.api_providers {
                    let extra = if is_local_api_provider(&st.provider) {
                        let base = st
                            .base_url
                            .as_deref()
                            .unwrap_or(st.default_base_url.as_str());
                        if st.provider != "ollama"
                            && (st.env_key_present || st.auth_source == "env_var")
                        {
                            let env_s = st
                                .api_key_env
                                .as_deref()
                                .map(|e| {
                                    format!(
                                        "{e}={}",
                                        if st.env_key_present { "set" } else { "unset" }
                                    )
                                })
                                .unwrap_or_default();
                            format!("{base} ({env_s})")
                        } else {
                            base.to_string()
                        }
                    } else {
                        st.api_key_env
                            .as_deref()
                            .map(|e| {
                                format!("{e}={}", if st.env_key_present { "set" } else { "unset" })
                            })
                            .unwrap_or_else(|| "-".to_string())
                    };
                    writeln!(
                        writer,
                        "  {:<12} {:<7} {:<11} {:<11} {:<10} {:<24} {}",
                        st.provider,
                        if st.kind == "local" {
                            "[Local]"
                        } else {
                            "[API]"
                        },
                        if st.configured { "yes" } else { "no" },
                        st.auth_source,
                        if st.has_stored_key { "yes" } else { "no" },
                        st.default_model,
                        extra
                    )
                    .map_err(|e| e.to_string())?;
                }
                if let (Some(pp), Some(pm)) = (&res.primary_provider, &res.primary_model) {
                    writeln!(writer, "\nActive router primary: {pp}/{pm}")
                        .map_err(|e| e.to_string())?;
                } else {
                    writeln!(
                        writer,
                        "\nSummary: {} OAuth ready, {} API/Local ready (run `jbs auth login <agent>` or `jbs provider set <provider> ...`)",
                        res.ready_oauth_count, res.ready_api_count
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        }
        "set" => handle_provider_set_io(orch, rest, stdin_is_tty, reader, writer),
        "unset" | "rm" | "remove" => {
            validate_provider_flags(rest, &["--sync-router", "--json"], &[])?;
            let provider = first_positional(rest).ok_or_else(|| {
                "usage: jbs provider unset <openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm> [--sync-router] [--json]"
                    .to_string()
            })?;
            let res = orch
                .provider_unset(&provider, has_flag(rest, "--sync-router"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                writeln!(writer, "{}", serde_json::to_string_pretty(&res).unwrap())
                    .map_err(|e| e.to_string())?;
            } else {
                writeln!(
                    writer,
                    "Removed API provider '{}' (credentials_removed={}, routes_removed={})",
                    res.provider, res.removed_credentials, res.removed_routes
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        "test" | "probe" | "check" => {
            reject_argv_secrets(rest)?;
            validate_provider_flags(rest, &["--json"], &["--timeout-ms"])?;
            let provider = first_positional(rest).ok_or_else(|| {
                "usage: jbs provider test <provider> [--timeout-ms <ms>] [--json]".to_string()
            })?;
            let target_provider = match classify_login_target(&provider) {
                Some(LoginTarget::OAuth(agent)) => agent.provider_name().to_string(),
                Some(LoginTarget::ApiLocal(norm)) => norm,
                None => validate_router_provider_name(&provider).map_err(|e| e.to_string())?,
            };
            let timeout_ms = flag_value(rest, "--timeout-ms")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| "invalid --timeout-ms (expected positive integer)".to_string())
                })
                .transpose()?;
            let res = orch
                .provider_test(&target_provider, timeout_ms)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                writeln!(writer, "{}", serde_json::to_string_pretty(&res).unwrap())
                    .map_err(|e| e.to_string())?;
            } else {
                writeln!(
                    writer,
                    "{} {} [{}] auth={} latency={}ms{}",
                    if res.ok { "OK" } else { "FAILED" },
                    res.provider,
                    res.kind,
                    res.auth_source,
                    res.latency_ms,
                    res.base_url
                        .as_deref()
                        .map(|u| format!(" base={u}"))
                        .unwrap_or_default()
                )
                .map_err(|e| e.to_string())?;
                writeln!(writer, "  {}", res.message).map_err(|e| e.to_string())?;
                if !res.discovered_models.is_empty() {
                    let preview: Vec<&str> = res
                        .discovered_models
                        .iter()
                        .take(8)
                        .map(String::as_str)
                        .collect();
                    let tail = if res.discovered_models.len() > 8 {
                        ", ..."
                    } else {
                        ""
                    };
                    println!(
                        "  models ({}): {}{tail}",
                        res.discovered_models.len(),
                        preview.join(", ")
                    );
                }
            }
            if !res.ok {
                return Err(format!(
                    "provider test failed for '{}': {}",
                    res.provider, res.message
                ));
            }
            Ok(())
        }
        "select" => {
            validate_provider_flags(
                rest,
                &["--sync-router", "--json"],
                &["--model", "--bot", "--claude-config-dir"],
            )?;
            let provider = first_positional(rest).ok_or_else(|| {
                "usage: jbs provider select <provider> [--model <id>] [--bot <slug>] [--sync-router] [--json]"
                    .to_string()
            })?;
            let _ = validate_router_provider_name(&provider).map_err(|e| e.to_string())?;
            let res = orch
                .provider_select(ProviderSelectParams {
                    provider,
                    model: flag_value(rest, "--model"),
                    bot_slug: crate::bot_flag(rest),
                    sync_router: has_flag(rest, "--sync-router"),
                    claude_config_dir: flag_value(rest, "--claude-config-dir"),
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else if let Some(ref bot) = res.bot_slug {
                println!(
                    "Selected {}/{} [{}] for bot '@{}' (router_updated={})",
                    res.provider, res.model, res.kind, bot, res.updated_router
                );
            } else {
                println!(
                    "Selected primary route {}/{} [{}] in {}",
                    res.provider, res.model, res.kind, res.router_path
                );
            }
            if let Some(bot) = &res.bot_slug {
                crate::warn(orch.channel_warnings_for_bot(bot));
            }
            Ok(())
        }
        "models" => {
            validate_provider_flags(
                rest,
                &[
                    "--all",
                    "--refresh",
                    "--skip-ollama-probe",
                    "--skip-local-probe",
                    "--json",
                ],
                &["--claude-config-dir"],
            )?;
            let provider_filter = first_positional(rest);
            let res = orch
                .provider_models(
                    provider_filter.as_deref(),
                    has_flag(rest, "--all"),
                    has_flag(rest, "--refresh"),
                    !has_flag(rest, "--skip-ollama-probe") && !has_flag(rest, "--skip-local-probe"),
                    flag_value(rest, "--claude-config-dir").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else if res.models.is_empty() {
                println!(
                    "No ready models found. Configure an OAuth agent (`jbs auth login <agent>`) or API provider (`jbs provider set <provider> ...`), or pass `--all`."
                );
            } else {
                println!(
                    "{:<13} {:<8} {:<36} {:<9} {:<9} DEFAULT",
                    "PROVIDER", "KIND", "MODEL_ID", "SOURCE", "AVAIL"
                );
                for m in &res.models {
                    println!(
                        "{:<13} {:<8} {:<36} {:<9} {:<9} {}",
                        m.provider,
                        m.kind,
                        m.id,
                        m.source,
                        if m.available { "yes" } else { "no" },
                        if m.is_default { "*" } else { "-" }
                    );
                }
            }
            Ok(())
        }
        _ => Err(
            "unknown provider subcommand (expected: list, set, unset, select, models, test; do not pass raw API keys on argv)"
                .to_string(),
        ),
    }
}

enum LoginTarget {
    ApiLocal(String),
    OAuth(CliAgentKind),
}

fn classify_login_target(raw: &str) -> Option<LoginTarget> {
    let lower = raw.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "openai"
            | "codex-api"
            | "openai-compat"
            | "anthropic"
            | "gemini"
            | "google"
            | "openrouter"
            | "ollama"
            | "local"
            | "llama-cpp"
            | "llamacpp"
            | "llama.cpp"
            | "llama_cpp"
            | "llama-server"
            | "vllm"
            | "vllm-server"
            | "vllm_server"
    ) {
        let mapped = if lower == "codex-api" {
            "openai"
        } else {
            lower.as_str()
        };
        return validate_api_vault_provider_name(mapped)
            .ok()
            .map(LoginTarget::ApiLocal);
    }
    validate_cli_agent_name(&lower).ok().map(LoginTarget::OAuth)
}

fn run_interactive_api_login<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    norm: &str,
    stdin_is_tty: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), String> {
    let existing = orch
        .home
        .load_provider_credentials()
        .ok()
        .and_then(|f| f.providers.get(norm).cloned());
    let env_default_base = match norm {
        "ollama" => std::env::var("OLLAMA_HOST")
            .ok()
            .filter(|s| !s.trim().is_empty()),
        "llama-cpp" => std::env::var("LLAMA_CPP_BASE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty()),
        "vllm" => std::env::var("VLLM_BASE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty()),
        _ => None,
    };
    let def_base = existing
        .as_ref()
        .and_then(|e| e.base_url.as_deref())
        .filter(|s| !s.trim().is_empty())
        .or(env_default_base.as_deref())
        .unwrap_or_else(|| api_provider_default_base_url(norm));
    let def_model = existing
        .as_ref()
        .map(|e| e.default_model.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| api_provider_default_model(norm));
    writeln!(writer, "Configure provider '{norm}':").map_err(|e| e.to_string())?;
    let base_url = if is_local_api_provider(norm) {
        write!(writer, "  Base URL [{def_base}]: ").map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        let t = line.trim();
        if t.is_empty() {
            Some(def_base.to_string())
        } else {
            Some(t.to_string())
        }
    } else {
        existing.as_ref().and_then(|e| e.base_url.clone())
    };
    write!(writer, "  Default model [{def_model}]: ").map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())?;
    let mut model_line = String::new();
    reader
        .read_line(&mut model_line)
        .map_err(|e| e.to_string())?;
    let model = {
        let t = model_line.trim();
        if t.is_empty() {
            Some(def_model.to_string())
        } else {
            Some(t.to_string())
        }
    };

    let (auth_source, api_key, api_key_env) = if norm == "ollama" {
        (Some(ApiAuthSource::Local), None, None)
    } else if matches!(norm, "llama-cpp" | "vllm") {
        let def_src = existing
            .as_ref()
            .map(|e| e.auth_source.as_str())
            .unwrap_or("local");
        write!(
            writer,
            "  Auth source [local|stored_key|env_var] (default: {def_src}): "
        )
        .map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
        let mut src_line = String::new();
        reader.read_line(&mut src_line).map_err(|e| e.to_string())?;
        let picked = {
            let s = src_line.trim().to_ascii_lowercase();
            if s.is_empty() {
                def_src.to_string()
            } else {
                s
            }
        };
        match picked.as_str() {
            "local" | "none" => (Some(ApiAuthSource::Local), None, None),
            "env" | "env_var" | "env-var" => {
                let def_env = existing
                    .as_ref()
                    .and_then(|e| e.api_key_env.as_deref())
                    .or_else(|| jeo_bot_policy::default_api_key_env_for_provider(norm))
                    .unwrap_or("API_KEY");
                write!(writer, "  Env var [{def_env}]: ").map_err(|e| e.to_string())?;
                writer.flush().map_err(|e| e.to_string())?;
                let mut env_line = String::new();
                reader.read_line(&mut env_line).map_err(|e| e.to_string())?;
                let env_name = if env_line.trim().is_empty() {
                    def_env.to_string()
                } else {
                    env_line.trim().to_string()
                };
                (Some(ApiAuthSource::EnvVar), None, Some(env_name))
            }
            "stored" | "stored_key" | "stored-key" | "key" => {
                let can_keep = existing
                    .as_ref()
                    .is_some_and(jeo_bot_types::ProviderCredentialEntry::has_stored_key)
                    && jeo_bot_policy::base_url_origin_key(
                        api_provider_default_base_url(norm),
                        base_url.as_deref(),
                    ) == jeo_bot_policy::base_url_origin_key(
                        api_provider_default_base_url(norm),
                        existing.as_ref().and_then(|e| e.base_url.as_deref()),
                    );
                let prompt_lbl = if can_keep {
                    format!("  Enter API key for {norm} (hidden, blank keeps current): ")
                } else {
                    format!("  Enter API key for {norm} (hidden): ")
                };
                let key = if stdin_is_tty {
                    read_secret_tty(&prompt_lbl)?
                } else {
                    let mut kl = String::new();
                    reader.read_line(&mut kl).map_err(|e| e.to_string())?;
                    kl.trim().to_string()
                };
                if key.trim().is_empty() {
                    if can_keep {
                        (Some(ApiAuthSource::StoredKey), None, None)
                    } else {
                        return Err("API key cannot be empty".to_string());
                    }
                } else {
                    (Some(ApiAuthSource::StoredKey), Some(key), None)
                }
            }
            _ => {
                return Err(
                    "invalid auth source (expected: local, stored_key, env_var)".to_string()
                );
            }
        }
    } else {
        let can_keep = existing
            .as_ref()
            .is_some_and(jeo_bot_types::ProviderCredentialEntry::has_stored_key);
        let prompt_lbl = if can_keep {
            format!("  Enter API key for {norm} (hidden, blank keeps current): ")
        } else {
            format!("  Enter API key for {norm} (hidden): ")
        };
        let key = if stdin_is_tty {
            read_secret_tty(&prompt_lbl)?
        } else {
            let mut kl = String::new();
            reader.read_line(&mut kl).map_err(|e| e.to_string())?;
            kl.trim().to_string()
        };
        if key.trim().is_empty() {
            if can_keep {
                (Some(ApiAuthSource::StoredKey), None, None)
            } else {
                return Err("API key cannot be empty".to_string());
            }
        } else {
            (Some(ApiAuthSource::StoredKey), Some(key), None)
        }
    };

    let res = orch
        .provider_set(ProviderSetParams {
            provider: norm.to_string(),
            model,
            auth_source,
            api_key,
            api_key_env,
            base_url,
            enabled: Some(true),
            sync_router: true,
        })
        .map_err(|e| e.to_string())?;
    writeln!(
        writer,
        "Configured provider '{}' (auth_source={}, has_stored_key={}, default_model={}, synced_router={})",
        res.provider.provider,
        res.provider.auth_source,
        res.provider.has_stored_key,
        res.provider.default_model,
        res.synced_router
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn handle_login(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    handle_login_io(orch, args, is_tty, &mut reader, &mut stdout)
}

pub fn handle_login_io<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    args: &[String],
    stdin_is_tty: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), String> {
    reject_argv_secrets(args)?;
    let target_opt = first_positional(args);
    let Some(target_raw) = target_opt else {
        if !stdin_is_tty {
            return Err(
                "usage: jbs login <agy|claude|codex|jeo|gemini-cli|opencode|pi|openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm> [options]"
                    .to_string(),
            );
        }
        writeln!(writer, "Select provider to login/configure:").map_err(|e| e.to_string())?;
        writeln!(writer, "  OAuth CLI agents:").map_err(|e| e.to_string())?;
        let mut entries: Vec<LoginTarget> = Vec::new();
        for kind in CliAgentKind::ALL {
            entries.push(LoginTarget::OAuth(kind));
            writeln!(
                writer,
                "    {:>2}) [OAuth] {:<12} ({})",
                entries.len(),
                kind.as_str(),
                kind.display_name()
            )
            .map_err(|e| e.to_string())?;
        }
        writeln!(writer, "  API & Local providers:").map_err(|e| e.to_string())?;
        for prov in API_PROVIDER_NAMES {
            entries.push(LoginTarget::ApiLocal(prov.to_string()));
            let tag = if is_local_api_provider(prov) {
                "[Local]"
            } else {
                "[API]  "
            };
            writeln!(
                writer,
                "    {:>2}) {tag} {:<12} ({})",
                entries.len(),
                prov,
                api_provider_default_base_url(prov)
            )
            .map_err(|e| e.to_string())?;
        }
        write!(writer, "Choose [1-{}] (blank to cancel): ", entries.len())
            .map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let target = if let Ok(num) = trimmed.parse::<usize>() {
            entries
                .into_iter()
                .nth(num.saturating_sub(1))
                .filter(|_| num >= 1)
        } else {
            classify_login_target(trimmed)
        };
        let Some(chosen) = target else {
            return Err("invalid selection".to_string());
        };
        return match chosen {
            LoginTarget::OAuth(agent) => {
                crate::auth::handle_auth(orch, &["login".to_string(), agent.as_str().to_string()])
            }
            LoginTarget::ApiLocal(norm) => {
                run_interactive_api_login(orch, &norm, true, reader, writer)
            }
        };
    };

    let Some(target) = classify_login_target(&target_raw) else {
        if jeo_bot_policy::redact_secrets(&target_raw).text != target_raw {
            return Err("unknown login target (do not pass raw API keys on argv)".to_string());
        }
        return Err(
            "unknown login target (expected: agy, claude, codex, jeo, gemini-cli, opencode, pi, kimi, openai, anthropic, gemini, openrouter, ollama, llama-cpp, vllm)"
                .to_string(),
        );
    };

    match target {
        LoginTarget::OAuth(agent) => {
            let mut fwd = vec!["login".to_string(), agent.as_str().to_string()];
            let mut skipped_target = false;
            for a in args {
                if !skipped_target && a == &target_raw {
                    skipped_target = true;
                    continue;
                }
                fwd.push(a.clone());
            }
            crate::auth::handle_auth(orch, &fwd)
        }
        LoginTarget::ApiLocal(norm) => {
            let mut rest = Vec::new();
            let mut skipped_target = false;
            for a in args {
                if !skipped_target && a == &target_raw {
                    skipped_target = true;
                    continue;
                }
                rest.push(a.clone());
            }
            if rest.is_empty() && stdin_is_tty {
                run_interactive_api_login(orch, &norm, true, reader, writer)
            } else {
                let mut set_args = vec![norm];
                set_args.extend(rest);
                handle_provider_set_io(orch, &set_args, stdin_is_tty, reader, writer)
            }
        }
    }
}

pub fn handle_logout(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    reject_argv_secrets(args)?;
    validate_provider_flags(args, &["--json"], &[])?;
    let target_raw = first_positional(args).ok_or_else(|| {
        "usage: jbs logout <agy|claude|codex|jeo|gemini-cli|opencode|pi|kimi|openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm> [--json]"
            .to_string()
    })?;
    let Some(target) = classify_login_target(&target_raw) else {
        if redact_secrets(&target_raw).text != target_raw {
            return Err("unknown logout target (do not pass raw API keys on argv)".to_string());
        }
        return Err(
            "unknown logout target (expected: agy, claude, codex, jeo, gemini-cli, opencode, pi, openai, anthropic, gemini, openrouter, ollama, llama-cpp, vllm)"
                .to_string(),
        );
    };
    let json_flag = has_flag(args, "--json");
    match target {
        LoginTarget::OAuth(agent) => {
            let mut fwd = vec!["logout".to_string(), agent.as_str().to_string()];
            if json_flag {
                fwd.push("--json".to_string());
            }
            crate::auth::handle_auth(orch, &fwd)
        }
        LoginTarget::ApiLocal(norm) => {
            let mut fwd = vec!["unset".to_string(), norm, "--sync-router".to_string()];
            if json_flag {
                fwd.push("--json".to_string());
            }
            handle_provider(orch, &fwd)
        }
    }
}

pub fn handle_provider_set_io<R: BufRead, W: Write>(
    orch: &BotOrchestrator,
    rest: &[String],
    stdin_is_tty: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), String> {
    // Reject raw secrets on argv BEFORE flag validation so values never echo.
    reject_argv_secrets(rest)?;
    validate_provider_flags(
        rest,
        &["--api-key-stdin", "--local", "--sync-router", "--json"],
        &["--model", "--api-key-env", "--base-url"],
    )?;
    let pos = positionals(rest);
    if pos.is_empty() {
        return Err(
            "usage: jbs provider set <openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm> [--model <id>] [--api-key-env <VAR> | --api-key-stdin | --local] [--base-url <url>] [--sync-router] [--json]"
                .to_string(),
        );
    }
    if pos.len() > 1 {
        return Err(
            "provider set accepts exactly one provider positional argument (do not pass raw API keys on argv; use --api-key-stdin or --api-key-env <VAR>)"
                .to_string(),
        );
    }
    if matches!(
        pos[0].trim().to_ascii_lowercase().as_str(),
        "kimi" | "kimi-cli" | "kimi_cli"
    ) {
        if has_flag(rest, "--api-key-stdin") || flag_value(rest, "--api-key-env").is_some() {
            return Err("kimi uses OAuth/CLI credentials via jbs auth login kimi".to_string());
        }
        let res = orch
            .provider_select(ProviderSelectParams {
                provider: "kimi-cli".to_string(),
                model: flag_value(rest, "--model"),
                bot_slug: None,
                sync_router: true,
                claude_config_dir: None,
            })
            .map_err(|e| e.to_string())?;
        if has_flag(rest, "--json") {
            writeln!(writer, "{}", serde_json::to_string_pretty(&res).unwrap())
                .map_err(|e| e.to_string())?;
        } else {
            writeln!(
                writer,
                "Configured provider '{}' (auth_source=oauth, default_model={}, synced_router={})",
                res.provider, res.model, res.updated_router
            )
            .map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let norm = validate_api_vault_provider_name(&pos[0]).map_err(|e| e.to_string())?;
    let api_key_env = flag_value(rest, "--api-key-env");
    let use_stdin = has_flag(rest, "--api-key-stdin");
    let use_local = has_flag(rest, "--local");
    let mode_count =
        usize::from(use_stdin) + usize::from(api_key_env.is_some()) + usize::from(use_local);
    if mode_count > 1 {
        return Err("pass at most one of --api-key-stdin, --api-key-env, or --local".to_string());
    }
    if use_local && !is_local_api_provider(&norm) {
        return Err(format!(
            "--local is only valid for local providers (ollama, llama-cpp, vllm), not '{norm}'"
        ));
    }
    if norm == "ollama" && (use_stdin || api_key_env.is_some()) {
        return Err("ollama does not accept --api-key-stdin or --api-key-env".to_string());
    }

    let existing_cred = orch
        .home
        .load_provider_credentials()
        .map_err(|e| e.to_string())?
        .providers
        .get(&norm)
        .cloned();

    let (auth_source, api_key) = if norm == "ollama" || use_local {
        (Some(ApiAuthSource::Local), None)
    } else if use_stdin {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        let trimmed = line.trim().to_string();
        if trimmed.is_empty() {
            return Err("no API key received on stdin".to_string());
        }
        (Some(ApiAuthSource::StoredKey), Some(trimmed))
    } else if api_key_env.is_some() {
        (Some(ApiAuthSource::EnvVar), None)
    } else if existing_cred.is_some() {
        // Keep existing auth source & stored key when updating model/base_url only.
        (None, None)
    } else if matches!(norm.as_str(), "llama-cpp" | "vllm") {
        (Some(ApiAuthSource::Local), None)
    } else if stdin_is_tty {
        let secret = read_secret_tty(&format!("Enter API key for {norm} (input hidden): "))?;
        if secret.trim().is_empty() {
            return Err("API key cannot be empty".to_string());
        }
        (Some(ApiAuthSource::StoredKey), Some(secret))
    } else {
        return Err(format!(
            "missing credentials for '{norm}': pass --api-key-stdin, --api-key-env <VAR>, or run in an interactive TTY"
        ));
    };

    let res = orch
        .provider_set(ProviderSetParams {
            provider: norm,
            model: flag_value(rest, "--model"),
            auth_source,
            api_key,
            api_key_env,
            base_url: flag_value(rest, "--base-url"),
            enabled: Some(true),
            sync_router: has_flag(rest, "--sync-router"),
        })
        .map_err(|e| e.to_string())?;

    if has_flag(rest, "--json") {
        writeln!(writer, "{}", serde_json::to_string_pretty(&res).unwrap())
            .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            writer,
            "Configured provider '{}' (auth_source={}, has_stored_key={}, default_model={}, synced_router={})",
            res.provider.provider,
            res.provider.auth_source,
            res.provider.has_stored_key,
            res.provider.default_model,
            res.synced_router
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::{random_hex, BotHome};
    use std::fs;

    #[test]
    fn provider_set_rejects_raw_secret_on_argv_and_accepts_stdin() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-prov-cli-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        let raw_secret = "sk-proj-CLIARGVSECRET999888777";

        for bad_args in [
            vec![
                "openai".to_string(),
                "--api-key".to_string(),
                raw_secret.to_string(),
            ],
            vec!["openai".to_string(), format!("--api-key={raw_secret}")],
            vec!["openai".to_string(), raw_secret.to_string()],
            vec!["openai".to_string(), format!("--token={raw_secret}")],
        ] {
            let mut out = Vec::new();
            let err =
                handle_provider_set_io(&orch, &bad_args, false, &mut io::Cursor::new(""), &mut out)
                    .unwrap_err();
            assert!(!err.contains(raw_secret), "secret echoed in error: {err}");
            assert!(
                !err.contains("CLIARGVSECRET"),
                "secret fragment echoed: {err}"
            );
        }

        // Accepting via --api-key-stdin succeeds, stores 0600, and outputs ZERO key chars.
        let ok_args = vec![
            "openai".to_string(),
            "--model".to_string(),
            "gpt-custom-cli".to_string(),
            "--api-key-stdin".to_string(),
            "--sync-router".to_string(),
            "--json".to_string(),
        ];
        let mut out = Vec::new();
        handle_provider_set_io(
            &orch,
            &ok_args,
            false,
            &mut io::Cursor::new(format!("{raw_secret}\n")),
            &mut out,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains(raw_secret));
        assert!(!text.contains("CLIARGVSECRET"));
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["provider"]["provider"], "openai");
        assert_eq!(parsed["provider"]["has_stored_key"], true);
        assert_eq!(parsed["provider"]["default_model"], "gpt-custom-cli");
        assert_eq!(parsed["synced_router"], true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(home.credentials_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // L2: unknown provider subcommand and secret-looking/long unknown flag tokens must NEVER echo secrets.
        // N9: safe short unknown flag names (e.g. --modle) are named cleanly without echoing values.
        let argv_leak = "sk-proj-SUBCMDFLAGSECRET777666";
        for bad in [
            vec![argv_leak.to_string()],
            vec![
                "set".to_string(),
                "openai".to_string(),
                format!("--{argv_leak}"),
            ],
            vec!["list".to_string(), format!("--{argv_leak}")],
            vec![
                "set".to_string(),
                "openai".to_string(),
                format!("--{argv_leak}=1"),
            ],
            vec!["list".to_string(), "--AIzaSyTestKey12345".to_string()],
            vec!["list".to_string(), "--ghp_abc123456".to_string()],
            vec!["list".to_string(), "--xoxb-12345".to_string()],
            vec!["list".to_string(), "--eyJhbGciOiJIUzI1NiJ9".to_string()],
            vec![
                "list".to_string(),
                "--this-unknown-flag-is-way-too-long-to-echo".to_string(),
            ],
        ] {
            let err = handle_provider(&orch, &bad).unwrap_err();
            assert!(!err.contains(argv_leak), "token echoed: {err}");
            assert!(!err.contains("SUBCMDFLAGSECRET"), "fragment echoed: {err}");
            assert!(!err.contains("AIzaSyTestKey"), "token echoed: {err}");
            assert!(!err.contains("ghp_abc123456"), "token echoed: {err}");
            assert!(!err.contains("xoxb-12345"), "token echoed: {err}");
            assert!(!err.contains("eyJhbGciOiJIUzI1NiJ9"), "token echoed: {err}");
            assert!(
                !err.contains("way-too-long-to-echo"),
                "long token echoed: {err}"
            );
        }
        let typo_err =
            handle_provider(&orch, &["set".into(), "openai".into(), "--modle".into()]).unwrap_err();
        assert!(
            typo_err.contains("unknown option '--modle' for 'jbs provider'"),
            "{typo_err}"
        );
        let typo_val_err = handle_provider(
            &orch,
            &[
                "set".into(),
                "openai".into(),
                format!("--modle={argv_leak}"),
            ],
        )
        .unwrap_err();
        assert!(typo_val_err.contains("--modle"), "{typo_val_err}");
        assert!(!typo_val_err.contains("SUBCMDFLAGSECRET"), "{typo_val_err}");

        // L1: corrupt credentials.json must fail in list, set, and unset without leaking raw contents.
        fs::write(home.credentials_path(), "{corrupt sk-RAWVAULTCLI999").unwrap();
        let list_err = handle_provider(&orch, &["list".into()]).unwrap_err();
        assert!(list_err.contains("credentials.json"), "{list_err}");
        assert!(!list_err.contains("RAWVAULTCLI"), "{list_err}");

        let set_err = handle_provider_set_io(
            &orch,
            &["openai".into(), "--api-key-stdin".into()],
            false,
            &mut io::Cursor::new("sk-proj-NEWKEY123456\n"),
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(set_err.contains("credentials.json"), "{set_err}");
        assert!(!set_err.contains("RAWVAULTCLI"), "{set_err}");

        let unset_err = handle_provider(&orch, &["unset".into(), "openai".into()]).unwrap_err();
        assert!(unset_err.contains("credentials.json"), "{unset_err}");
        assert!(!unset_err.contains("RAWVAULTCLI"), "{unset_err}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_cli_llama_cpp_vllm_test_and_login_logout_routing() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let dir =
            std::env::temp_dir().join(format!("jeo-bot-prov-cli-local-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());

        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = srv.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let body = r#"{"object":"list","data":[{"id":"qwen2.5-coder"}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        // 1. Keyless llama-cpp normalizes missing /v1 and syncs router
        let mut out = Vec::new();
        handle_provider_set_io(
            &orch,
            &[
                "llama-cpp".into(),
                "--base-url".into(),
                format!("127.0.0.1:{port}"),
                "--model".into(),
                "qwen2.5-coder".into(),
                "--sync-router".into(),
                "--json".into(),
            ],
            false,
            &mut io::Cursor::new(""),
            &mut out,
        )
        .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(parsed["provider"]["provider"], "llama-cpp");
        assert_eq!(parsed["provider"]["auth_source"], "local");
        assert_eq!(
            parsed["provider"]["base_url"],
            format!("http://127.0.0.1:{port}/v1")
        );

        // 2. provider test llama-cpp succeeds against loopback /v1/models
        handle_provider(
            &orch,
            &[
                "test".into(),
                "llama-cpp".into(),
                "--timeout-ms".into(),
                "1500".into(),
                "--json".into(),
            ],
        )
        .unwrap();
        handle.join().unwrap();

        // 3. vLLM accepts stored key via stdin, then switches back with --local
        let secret = "sk-vllm-CLITESTSECRET112233";
        let mut vout = Vec::new();
        handle_provider_set_io(
            &orch,
            &[
                "vllm".into(),
                "--base-url".into(),
                format!("http://127.0.0.1:{port}/v1"),
                "--api-key-stdin".into(),
                "--sync-router".into(),
                "--json".into(),
            ],
            false,
            &mut io::Cursor::new(format!("{secret}\n")),
            &mut vout,
        )
        .unwrap();
        let vtext = String::from_utf8(vout).unwrap();
        assert!(!vtext.contains(secret));
        let vparsed: serde_json::Value = serde_json::from_str(&vtext).unwrap();
        assert_eq!(vparsed["provider"]["has_stored_key"], true);

        let mut lout = Vec::new();
        handle_provider_set_io(
            &orch,
            &["vllm".into(), "--local".into(), "--json".into()],
            false,
            &mut io::Cursor::new(""),
            &mut lout,
        )
        .unwrap();
        let lparsed: serde_json::Value = serde_json::from_slice(&lout).unwrap();
        assert_eq!(lparsed["provider"]["auth_source"], "local");
        assert_eq!(lparsed["provider"]["has_stored_key"], false);

        // 4. login rejects raw API keys on argv without echoing; logout removes API provider
        let bad_login =
            handle_login(&orch, &["openai".into(), "--api-key".into(), secret.into()]).unwrap_err();
        assert!(!bad_login.contains(secret));
        assert!(!bad_login.contains("CLITESTSECRET"));

        handle_logout(&orch, &["vllm".into(), "--json".into()]).unwrap();
        assert!(!home
            .load_provider_credentials()
            .unwrap()
            .providers
            .contains_key("vllm"));

        let _ = fs::remove_dir_all(&dir);
    }
}
