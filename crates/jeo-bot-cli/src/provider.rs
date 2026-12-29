//! CLI handlers for `jeo-bot provider` (alias `jeo-bot providers`).

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use jeo_bot_bots::{BotOrchestrator, ProviderSelectParams, ProviderSetParams};
use jeo_bot_policy::{validate_api_vault_provider_name, validate_router_provider_name};
use jeo_bot_types::ApiAuthSource;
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
        format!("unknown option '{flag}' for 'jeo-bot provider' (run `jeo-bot --help` for usage)")
    } else {
        "unknown option for 'jeo-bot provider' (run `jeo-bot --help` for usage; do not pass raw API keys on argv)"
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
    let rest = if args.is_empty() { args } else { &args[1..] };

    match sub {
        "list" | "ls" => {
            validate_provider_flags(
                rest,
                &["--json", "--refresh", "--skip-ollama-probe"],
                &["--claude-config-dir"],
            )?;
            let refresh = has_flag(rest, "--refresh");
            let probe_ollama = !has_flag(rest, "--skip-ollama-probe");
            let claude_cfg = flag_value(rest, "--claude-config-dir");
            let res = orch
                .provider_list(refresh, probe_ollama, claude_cfg.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("OAUTH CLI PROVIDERS ([OAuth]):");
                println!(
                    "  {:<13} {:<10} {:<10} {:<14} {:<7} DEFAULT MODEL",
                    "PROVIDER", "INSTALLED", "LOGGED_IN", "ACCOUNT", "MODELS"
                );
                for st in &res.oauth_providers.agents {
                    let avail = st.models.iter().filter(|m| m.available).count();
                    let acct = st.active_managed_account.as_deref().unwrap_or("system");
                    let dm = if st.logged_in {
                        st.default_model.as_deref().unwrap_or("-")
                    } else {
                        "-"
                    };
                    println!(
                        "  {:<13} {:<10} {:<10} {:<14} {:<7} {}",
                        st.agent.provider_name(),
                        if st.installed { "yes" } else { "no" },
                        if st.logged_in { "yes" } else { "no" },
                        acct,
                        avail,
                        dm
                    );
                }
                println!("\nAPI & LOCAL PROVIDERS ([API]/[Local]):");
                println!(
                    "  {:<13} {:<7} {:<11} {:<11} {:<10} {:<6} {:<6} {:<24} ENV / BASE",
                    "PROVIDER", "KIND", "CONFIGURED", "AUTH_SRC", "STORED_KEY", "LOCAL", "BOUND", "DEFAULT_MODEL"
                );
                for st in &res.api_providers {
                    let extra = match st.provider.as_str() {
                        "ollama" | "lmstudio" | "llama-cpp" | "vllm" => st
                            .base_url
                            .as_deref()
                            .unwrap_or(st.default_base_url.as_str())
                            .to_string(),
                        "openai-compat" if st.allow_local => st
                            .base_url
                            .as_deref()
                            .unwrap_or(st.default_base_url.as_str())
                            .to_string(),
                        _ => st
                            .api_key_env
                            .as_deref()
                            .map(|e| {
                                format!("{e}={}", if st.env_key_present { "set" } else { "unset" })
                            })
                            .unwrap_or_else(|| "-".to_string()),
                    };
                    println!(
                        "  {:<13} {:<7} {:<11} {:<11} {:<10} {:<6} {:<6} {:<24} {}",
                        st.provider,
                        if st.kind == "local" {
                            "[Local]"
                        } else {
                            "[API]"
                        },
                        if st.configured { "yes" } else { "no" },
                        st.auth_source,
                        if st.has_stored_key { "yes" } else { "no" },
                        if st.allow_local { "yes" } else { "no" },
                        if st.key_origin_bound { "yes" } else { "no" },
                        st.default_model,
                        extra
                    );
                }
                if let (Some(pp), Some(pm)) = (&res.primary_provider, &res.primary_model) {
                    println!("\nActive router primary: {pp}/{pm}");
                } else {
                    println!(
                        "\nSummary: {} OAuth ready, {} API/Local ready (run `jeo-bot auth login <agent>` or `jeo-bot provider set <provider> ...`)",
                        res.ready_oauth_count, res.ready_api_count
                    );
                }
            }
            Ok(())
        }
        "set" => {
            let stdin = io::stdin();
            let is_tty = stdin.is_terminal();
            let mut reader = stdin.lock();
            let mut stdout = io::stdout();
            handle_provider_set_io(orch, rest, is_tty, &mut reader, &mut stdout)
        }
        "unset" | "rm" | "remove" => {
            validate_provider_flags(rest, &["--sync-router", "--json"], &[])?;
            let provider = first_positional(rest).ok_or_else(|| {
                "usage: jeo-bot provider unset <openai|anthropic|gemini|openrouter|deepseek|ollama|lmstudio|llama-cpp|vllm|openai-compat> [--sync-router] [--json]"
                    .to_string()
            })?;
            let res = orch
                .provider_unset(&provider, has_flag(rest, "--sync-router"))
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Removed API provider '{}' (credentials_removed={}, routes_removed={})",
                    res.provider, res.removed_credentials, res.removed_routes
                );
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
                "usage: jeo-bot provider select <provider> [--model <id>] [--bot <slug>] [--sync-router] [--json]"
                    .to_string()
            })?;
            let _ = validate_router_provider_name(&provider).map_err(|e| e.to_string())?;
            let res = orch
                .provider_select(ProviderSelectParams {
                    provider,
                    model: flag_value(rest, "--model"),
                    bot_slug: flag_value(rest, "--bot"),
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
            Ok(())
        }
        "models" => {
            validate_provider_flags(
                rest,
                &["--all", "--refresh", "--skip-ollama-probe", "--json"],
                &["--claude-config-dir"],
            )?;
            let provider_filter = first_positional(rest);
            let res = orch
                .provider_models(
                    provider_filter.as_deref(),
                    has_flag(rest, "--all"),
                    has_flag(rest, "--refresh"),
                    !has_flag(rest, "--skip-ollama-probe"),
                    flag_value(rest, "--claude-config-dir").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else if res.models.is_empty() {
                println!(
                    "No ready models found. Configure an OAuth agent (`jeo-bot auth login <agent>`) or API provider (`jeo-bot provider set <provider> ...`), or pass `--all`."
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
            "unknown provider subcommand (expected: list, set, unset, select, models; do not pass raw API keys on argv)"
                .to_string(),
        ),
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
        &[
            "--api-key-stdin",
            "--allow-local",
            "--sync-router",
            "--json",
        ],
        &["--model", "--api-key-env", "--base-url"],
    )?;
    let pos = positionals(rest);
    if pos.is_empty() {
        return Err(
            "usage: jeo-bot provider set <openai|anthropic|gemini|openrouter|deepseek|ollama|lmstudio|llama-cpp|vllm|openai-compat> [--model <id>] [--api-key-env <VAR>] [--api-key-stdin] [--base-url <url>] [--allow-local] [--sync-router] [--json]"
                .to_string(),
        );
    }
    if pos.len() > 1 {
        return Err(
            "provider set accepts exactly one provider positional argument (do not pass raw API keys on argv; use --api-key-stdin or --api-key-env <VAR>)"
                .to_string(),
        );
    }
    let norm = validate_api_vault_provider_name(&pos[0]).map_err(|e| e.to_string())?;
    let api_key_env = flag_value(rest, "--api-key-env");
    let use_stdin = has_flag(rest, "--api-key-stdin");
    if use_stdin && api_key_env.is_some() {
        return Err("pass either --api-key-stdin or --api-key-env, not both".to_string());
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

    let allow_local = has_flag(rest, "--allow-local");
    let is_keyless_local = matches!(norm.as_str(), "lmstudio" | "llama-cpp" | "vllm")
        || (norm == "openai-compat" && allow_local);
    let (auth_source, api_key) = if norm == "ollama" {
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
    } else if is_keyless_local && existing_cred.is_none() {
        (Some(ApiAuthSource::Local), None)
    } else if existing_cred.is_some() {
        // Keep existing auth source & stored key when updating model/base_url only.
        (None, None)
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
            allow_local,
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
            typo_err.contains("unknown option '--modle' for 'jeo-bot provider'"),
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
}
