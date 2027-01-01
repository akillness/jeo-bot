//! Running this computer as a JeoBts host: stop signals, the token file, the proxy key and the
//! background service.

use crate::mobile::{who_answers, Who};
use crate::{flag_value, has_flag, positionals, validate_flags};
use jeo_bot_orch::service::{
    default_path_dirs, is_running_as_service, log_path, safe_path_env, ServiceCommand,
    ServicePlatform, ServiceSpec, SERVICE_ENV_FILE,
};
use jeo_bot_orch::{
    load_or_create_proxy_key, load_or_create_token, proxy_key_path, rotate_proxy_key,
    DEFAULT_UI_PORT,
};
use jeo_bot_policy::{redact_secrets, validate_env_var_name};
use jeo_bot_store::{ensure_private_dir, BotHome};
use std::fs;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Set by the first Ctrl+C or SIGTERM. The second one ends the process at once, except in the
/// background service.
#[cfg(unix)]
pub(crate) fn stop_flag() -> Result<Arc<AtomicBool>, String> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    let stop = Arc::new(AtomicBool::new(false));
    let failed = |e: std::io::Error| format!("cannot handle stop signals: {e}");
    for signal in [SIGINT, SIGTERM] {
        // A service manager restarts what exits with an error, so an impatient second
        // `jbs service stop` must not turn a clean stop into a restart.
        if !is_running_as_service() {
            // The order matters: this handler looks at the flag before the next one sets it.
            signal_hook::flag::register_conditional_shutdown(
                signal,
                128 + signal,
                Arc::clone(&stop),
            )
            .map_err(failed)?;
        }
        signal_hook::flag::register(signal, Arc::clone(&stop)).map_err(failed)?;
    }
    Ok(stop)
}

/// Windows ends the process on Ctrl+C or `schtasks /End`. We also poll an optional stop
/// sentinel file (`JEO_BOT_STOP_FILE`) so graceful shutdown works without FFI/`unsafe`.
#[cfg(not(unix))]
pub(crate) fn stop_flag() -> Result<Arc<AtomicBool>, String> {
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(path) = std::env::var("JEO_BOT_STOP_FILE") {
        let trimmed = path.trim().to_string();
        if !trimmed.is_empty() {
            spawn_stop_sentinel_watcher(PathBuf::from(trimmed), Arc::clone(&stop));
        }
    }
    Ok(stop)
}

#[cfg(any(not(unix), test))]
pub(crate) fn spawn_stop_sentinel_watcher(path: PathBuf, stop: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name("jbs-stop-sentinel".to_string())
        .spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if path.exists() {
                    stop.store(true, std::sync::atomic::Ordering::SeqCst);
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
}

/// Contents of a file only its owner can read, or `None` when it does not exist.
fn read_private_file(path: &Path) -> Result<Option<String>, String> {
    let shown = path.display();
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {shown}: {e}")),
    };
    if !meta.file_type().is_file() {
        return Err(format!("{shown} must be a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(format!(
                "{shown} can be read by other users; run: chmod 600 '{shown}'"
            ));
        }
    }
    fs::read_to_string(path)
        .map(Some)
        .map_err(|e| format!("cannot read {shown}: {e}"))
}

/// `--token-file`: a sign-in token that survives restarts. The host's own `daemon.token` is
/// created when it is missing.
pub(crate) fn token_from_file(home: &BotHome, path: &Path) -> Result<String, String> {
    if path == home.token_path() {
        load_or_create_token(home, None).map_err(|e| e.to_string())?;
    }
    read_token(path)
}

/// A token that somebody has saved.
pub(crate) fn read_token(path: &Path) -> Result<String, String> {
    let token = read_private_file(path)?
        .ok_or_else(|| format!("token file {} does not exist", path.display()))?
        .trim()
        .to_string();
    if token.is_empty() {
        return Err(format!("token file {} is empty", path.display()));
    }
    Ok(token)
}

/// `--token-env` or `--token-file`; `read` opens the file.
pub(crate) fn token_from_args(
    args: &[String],
    read: impl Fn(&Path) -> Result<String, String>,
) -> Result<Option<String>, String> {
    let file = flag_value(args, "--token-file").map(PathBuf::from);
    let Some(name) = flag_value(args, "--token-env") else {
        return file.map(|path| read(&path)).transpose();
    };
    validate_env_var_name("--token-env", &name).map_err(|e| e.to_string())?;
    let value = std::env::var(&name)
        .map_err(|_| format!("environment variable '{name}' is not set or not valid UTF-8"))?;
    let token = value.trim();
    if token.is_empty() {
        return Err(format!("environment variable '{name}' is empty"));
    }
    if file.is_some() {
        return Err("use either --token-env or --token-file".to_string());
    }
    Ok(Some(token.to_string()))
}

/// `--port` of a server that is there, so not 0.
pub(crate) fn port_from_args(args: &[String]) -> Result<Option<u16>, String> {
    flag_value(args, "--port")
        .map(|s| {
            s.parse::<u16>()
                .ok()
                .filter(|p| *p != 0)
                .ok_or_else(|| format!("invalid port '{s}'"))
        })
        .transpose()
}

/// A service does not see the variables of a shell profile, so channel secrets may live in
/// `service.env` (0600, `NAME=value` lines) in the JeoBts home. Call before starting threads.
pub(crate) fn load_service_env(home: &BotHome) -> Result<(), String> {
    if !is_running_as_service() {
        return Ok(());
    }
    let Some(raw) = read_private_file(&home.root.join(SERVICE_ENV_FILE))? else {
        return Ok(());
    };
    for (name, value) in parse_service_env(&raw)? {
        std::env::set_var(name, value);
    }
    Ok(())
}

/// Errors name the line, never its content.
fn parse_service_env(raw: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (i, line) in raw.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line
            .split_once('=')
            .map(|(n, v)| (n.trim(), v.trim().trim_matches('"')))
            .filter(|(n, v)| {
                validate_env_var_name(SERVICE_ENV_FILE, n).is_ok() && !v.contains('\0')
            })
            .ok_or_else(|| format!("{SERVICE_ENV_FILE} line {}: expected NAME=value", i + 1))?;
        out.push((name.to_string(), value.to_string()));
    }
    Ok(out)
}

pub(crate) fn handle_proxy_key(home: &BotHome, args: &[String]) -> Result<(), String> {
    validate_flags(args, &[], &[])?;
    let key = match positionals(args).first().map(String::as_str) {
        None | Some("show") => load_or_create_proxy_key(home),
        Some("rotate") => rotate_proxy_key(home),
        Some(_) => return Err("usage: jbs proxy-key [show|rotate]".to_string()),
    }
    .map_err(|e| e.to_string())?;
    // Only the key on stdout, so `$(jbs proxy-key show)` works.
    println!("{key}");
    eprintln!(
        "Proxy-only key ({}). It works for /v1/models, /v1/chat/completions and /v1/messages of `jbs serve`, and for nothing else.",
        proxy_key_path(home).display()
    );
    Ok(())
}

/// How long the service may take until it answers.
const ANSWER_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 15_000 });

const SERVICE_USAGE: &str =
    "usage: jbs service install|uninstall|start|stop|status|logs [--dry-run] [--port N] [--lines N]";

pub(crate) fn handle_service(home: &BotHome, args: &[String]) -> Result<(), String> {
    validate_flags(args, &["--dry-run", "--json"], &["--port", "--lines"])?;
    let pos = positionals(args);
    let action_owned = pos.first().cloned().unwrap_or_else(|| "status".to_string());
    if pos.len() > 1 {
        return Err(SERVICE_USAGE.to_string());
    }
    let action = &action_owned;
    let port = port_from_args(args)?;
    let lines = flag_value(args, "--lines")
        .map(|s| {
            s.parse::<usize>()
                .map_err(|_| format!("invalid number of lines '{s}'"))
        })
        .transpose()?
        .unwrap_or(100);
    if action == "logs" {
        return print_log(home, lines);
    }
    let mut spec = current_spec(home)?;
    let installed = installed_text(&spec);
    let installed_port = installed.as_deref().and_then(port_in_unit);
    spec.port = port.or(installed_port).unwrap_or(DEFAULT_UI_PORT);
    spec.validate()?;
    let dry_run = has_flag(args, "--dry-run");
    let needs_install = || {
        if installed.is_none() && !dry_run {
            return Err(
                "the JeoBts service is not installed; run `jbs service install`".to_string(),
            );
        }
        Ok(())
    };
    match action.as_str() {
        "install" if dry_run => {
            for (path, body) in spec.files() {
                println!("# {}\n{}", path.display(), display_text(&body));
            }
            print_commands(&spec.install_commands());
            Ok(())
        }
        "install" => install(home, &spec, installed.is_some()),
        "uninstall" => {
            needs_install()?;
            if dry_run {
                print_commands(&spec.uninstall_commands());
                for (path, _) in spec.files() {
                    println!("remove {}", path.display());
                }
                return Ok(());
            }
            run_all(&spec.uninstall_commands())?;
            for (path, _) in spec.files() {
                match fs::remove_file(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(format!("cannot remove {}: {e}", path.display()));
                    }
                    _ => {}
                }
            }
            if spec.platform == ServicePlatform::Systemd {
                run_all(&[ServiceCommand {
                    argv: ["systemctl", "--user", "daemon-reload"]
                        .map(str::to_string)
                        .to_vec(),
                    may_fail: true,
                }])?;
            }
            println!("Removed the JeoBts service. Your bots, token and logs are untouched.");
            let config = home.load_hosting_config().ok().flatten();
            if config.is_some_and(|config| config.phone.is_some()) {
                println!("Phone access is still on. To switch it off: jbs mobile off");
            }
            Ok(())
        }
        "start" | "stop" => {
            needs_install()?;
            let commands = if action == "start" {
                spec.start_commands()
            } else {
                spec.stop_commands()
            };
            if dry_run {
                print_commands(&commands);
                return Ok(());
            }
            run_all(&commands)?;
            if action == "stop" {
                println!("Stopping JeoBts. It starts again at your next login; `jbs service uninstall` removes it.");
                return Ok(());
            }
            report_answer(home, spec.port)
        }
        "status" if dry_run => {
            print_commands(&[spec.status_command()]);
            Ok(())
        }
        "status" => {
            if has_flag(args, "--json") {
                print_status_json(home, &spec, installed.as_deref());
            } else {
                print_status(home, &spec, installed.as_deref());
            }
            Ok(())
        }
        _ => Err(SERVICE_USAGE.to_string()),
    }
}

fn current_spec(home: &BotHome) -> Result<ServiceSpec, String> {
    let platform = ServicePlatform::current()
        .ok_or("background services are supported on macOS, Linux and Windows")?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the jbs binary: {e}"))?;
    if !exe.is_file() {
        return Err("jbs was updated while running; run the command again".to_string());
    }
    let user_home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("cannot find your home folder")?;
    let bot_home = std::path::absolute(&home.root)
        .map_err(|e| format!("cannot resolve {}: {e}", home.root.display()))?;
    let uid = if platform == ServicePlatform::Launchd {
        let out = Command::new("id").arg("-u").output();
        out.ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .ok_or("cannot find your user id (`id -u`)")?
    } else {
        String::new()
    };
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    Ok(ServiceSpec {
        platform,
        exe,
        bot_home,
        user_home,
        config_home: std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        port: DEFAULT_UI_PORT,
        path_env: safe_path_env(std::env::var_os("PATH"), default_path_dirs()),
        uid,
        windows_user: format!("{}\\{}", env("USERDOMAIN"), env("USERNAME")),
    })
}

/// Text of the installed file that names the binary and the port.
fn installed_text(spec: &ServiceSpec) -> Option<String> {
    if !spec.unit_path().is_file() {
        return None;
    }
    let (path, _) = spec.files().pop()?;
    fs::read(path)
        .ok()
        .map(|raw| String::from_utf8_lossy(&raw).into_owned())
}

/// The background service of this computer. There is only one, whatever home it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Service {
    Missing,
    /// For this home, with its port.
    Ours(Option<u16>),
    /// For another `JEO_BOT_HOME`.
    OfAnotherHome,
}

pub(crate) fn installed_service(home: &BotHome) -> Service {
    let Ok(spec) = current_spec(home) else {
        return Service::Missing;
    };
    match installed_text(&spec) {
        None => Service::Missing,
        Some(unit) if spec.names_this_home(&unit) => Service::Ours(port_in_unit(&unit)),
        Some(_) => Service::OfAnotherHome,
    }
}

fn port_in_unit(unit: &str) -> Option<u16> {
    let rest = &unit[unit.find("--port")? + "--port".len()..];
    let digits: String = rest
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Unit files as text for `--dry-run`; the Windows task file is UTF-16.
fn display_text(body: &[u8]) -> String {
    match body.strip_prefix(&[0xFF, 0xFE]) {
        Some(utf16) => {
            let units: Vec<u16> = utf16
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        None => String::from_utf8_lossy(body).into_owned(),
    }
}

fn shell_words(argv: &[String]) -> String {
    argv.iter()
        .map(|a| {
            let plain = !a.is_empty()
                && a.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./:@=\\".contains(c));
            if plain {
                a.clone()
            } else if cfg!(windows) {
                format!("\"{a}\"")
            } else {
                format!("'{}'", a.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn print_commands(commands: &[ServiceCommand]) {
    for cmd in commands {
        println!("{}", shell_words(&cmd.argv));
    }
}

fn run_all(commands: &[ServiceCommand]) -> Result<(), String> {
    for cmd in commands {
        let out = Command::new(&cmd.argv[0])
            .args(&cmd.argv[1..])
            .stdin(Stdio::null())
            .output();
        let problem = match out {
            Ok(out) if out.status.success() => continue,
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if text.is_empty() {
                    out.status.to_string()
                } else {
                    text
                }
            }
            Err(e) => e.to_string(),
        };
        if !cmd.may_fail {
            return Err(format!(
                "`{}` failed: {}",
                shell_words(&cmd.argv),
                redact_secrets(&problem).text
            ));
        }
    }
    Ok(())
}

fn install(home: &BotHome, spec: &ServiceSpec, replaces_older: bool) -> Result<(), String> {
    if spec.exe.components().any(|c| c.as_os_str() == "_npx") {
        return Err(
            "this copy of jbs lives in the npx cache and can disappear; install JeoBts first (https://github.com/akillness/jeo-bot#installation), then run `jbs service install`"
                .to_string(),
        );
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, spec.port));
    if !replaces_older && TcpListener::bind(address).is_err() {
        return Err(format!(
            "port {} is already in use; stop the other `jbs ui` first, or choose a port with --port",
            spec.port
        ));
    }
    load_or_create_token(home, None).map_err(|e| e.to_string())?;
    prepare_log(&home.root)?;
    for (path, body) in spec.files() {
        write_unit_file(&path, &body)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        println!("Wrote {}", path.display());
    }
    let commands = spec.install_commands();
    // launchd refuses to load a service while the previous one is still stopping.
    let deadline = Instant::now() + Duration::from_secs(if replaces_older { 35 } else { 0 });
    while let Err(e) = run_all(&commands) {
        if spec.platform != ServicePlatform::Launchd || Instant::now() >= deadline {
            return Err(e);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    if spec.platform == ServicePlatform::Systemd {
        println!("To keep it running after you log out, run once: loginctl enable-linger");
    }
    report_answer(home, spec.port)
}

/// Written beside the target and moved into place. Folders like `~/Library/LaunchAgents` belong
/// to the user, so their permissions stay as they are.
fn write_unit_file(path: &Path, body: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let written = opts
        .open(&tmp)
        .and_then(|mut f| f.write_all(body).and_then(|()| f.sync_all()))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// The service manager appends to this file; create it first so that it is private.
fn prepare_log(bot_home: &Path) -> Result<(), String> {
    let path = log_path(bot_home);
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        if let Some(dir) = path.parent() {
            ensure_private_dir(dir)?;
        }
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
            return Err("not a regular file".into());
        }
        let mut opts = fs::OpenOptions::new();
        opts.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            opts.mode(0o600);
            opts.open(&path)?
                .set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        opts.open(&path)?;
        Ok(())
    })();
    result.map_err(|e| format!("cannot prepare {}: {e}", path.display()))
}

/// Only with a proof is the owner sent there with the token: another program can take the port
/// and call itself JeoBts.
fn report_answer(home: &BotHome, port: u16) -> Result<(), String> {
    let deadline = Instant::now() + ANSWER_LIMIT;
    loop {
        let who = who_answers(port, Some(home));
        if who == Who::JeoBts {
            break;
        }
        if Instant::now() >= deadline {
            return Err(match who {
                Who::Older | Who::Another => format!(
                    "port {port}: {}. Do not give it your token. End it and run `jbs service install` again, or add `--port <n>` for another port.",
                    answers(who)
                ),
                _ => format!("the service does not answer on port {port} yet; see `jbs service logs`"),
            });
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    println!(
        "JeoBts is running at http://127.0.0.1:{port}\nSign in with the token in {}",
        home.token_path().display()
    );
    Ok(())
}

fn answers(who: Who) -> &'static str {
    match who {
        Who::JeoBts => "answering",
        Who::Older => "another program answers, or an older JeoBts",
        Who::Another => "another program answers",
        Who::Silent | Who::Nobody => "not answering",
    }
}

fn print_status_json(home: &BotHome, spec: &ServiceSpec, installed: Option<&str>) {
    let (state, binary_matches) = if let Some(unit) = installed {
        let cmd = spec.status_command();
        let out = Command::new(&cmd.argv[0])
            .args(&cmd.argv[1..])
            .stdin(Stdio::null())
            .output();
        let text = out
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        (
            summarize_state(spec.platform, &text),
            spec.names_this_binary(unit),
        )
    } else {
        ("not_installed".to_string(), false)
    };
    let who = who_answers(spec.port, Some(home));
    let payload = serde_json::json!({
        "installed": installed.is_some(),
        "unit_path": spec.unit_path().to_string_lossy(),
        "platform": spec.platform.as_str(),
        "state": state,
        "port": spec.port,
        "address": format!("http://127.0.0.1:{}", spec.port),
        "reachable": answers(who),
        "log_path": log_path(&home.root).to_string_lossy(),
        "binary_matches": binary_matches,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
    );
}

fn print_status(home: &BotHome, spec: &ServiceSpec, installed: Option<&str>) {
    let Some(unit) = installed else {
        println!("Installed: no (run `jbs service install`)");
        return;
    };
    println!("Installed: yes ({})", spec.unit_path().display());
    let cmd = spec.status_command();
    let out = Command::new(&cmd.argv[0])
        .args(&cmd.argv[1..])
        .stdin(Stdio::null())
        .output();
    let text = out
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    println!("State:     {}", summarize_state(spec.platform, &text));
    println!(
        "Address:   http://127.0.0.1:{} ({})",
        spec.port,
        answers(who_answers(spec.port, Some(home)))
    );
    println!("Log:       {}", log_path(&home.root).display());
    if !spec.names_this_binary(unit) {
        println!("Note:      the service starts another jbs than this one; run `jbs service install` to update it.");
    }
}

fn summarize_state(platform: ServicePlatform, text: &str) -> String {
    let field = |name: &str| {
        text.lines().find_map(|l| {
            l.trim()
                .strip_prefix(name)
                .map(|v| v.trim_start_matches([' ', '=', ':']).trim().to_string())
        })
    };
    let state = match platform {
        ServicePlatform::Launchd => {
            let state = field("state =");
            match (state, field("pid =")) {
                (Some(s), Some(pid)) => Some(format!("{s} (pid {pid})")),
                (state, _) => state,
            }
        }
        ServicePlatform::Systemd => Some(text.trim().to_string()),
        ServicePlatform::WindowsTask => field("Status:"),
    };
    state
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "not loaded".to_string())
}

fn print_log(home: &BotHome, lines: usize) -> Result<(), String> {
    let path = log_path(&home.root);
    let raw = fs::read(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            let installed = current_spec(home).is_ok_and(|spec| installed_text(&spec).is_some());
            let start = if installed { "start" } else { "install" };
            format!("the service has not written a log yet; start it with `jbs service {start}`")
        }
        _ => format!("cannot read {}: {e}", path.display()),
    })?;
    let text = String::from_utf8_lossy(&raw);
    let all: Vec<&str> = text.lines().collect();
    for line in &all[all.len().saturating_sub(lines)..] {
        println!("{}", redact_secrets(line).text);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn service_env_lines_are_parsed_without_echoing_values() {
        let parsed =
            parse_service_env("# channels\n\nSLACK_TOKEN = \"abc=1\"\nDISCORD_TOKEN=x y\n")
                .unwrap();
        assert_eq!(
            parsed,
            vec![
                ("SLACK_TOKEN".to_string(), "abc=1".to_string()),
                ("DISCORD_TOKEN".to_string(), "x y".to_string())
            ]
        );
        for bad in ["oops-secret-value", "9BAD=oops-secret-value", "=v"] {
            let err = parse_service_env(&format!("A_TOKEN=1\n{bad}")).unwrap_err();
            assert!(err.contains("line 2"), "{err}");
            assert!(!err.contains("oops"), "{err}");
        }
    }

    fn spec(platform: ServicePlatform, exe: &str) -> ServiceSpec {
        ServiceSpec {
            platform,
            exe: exe.into(),
            bot_home: "/home/2 b/.jeo-bot".into(),
            user_home: "/home/2 b".into(),
            config_home: None,
            port: 5123,
            path_env: "/usr/bin".into(),
            uid: "501".into(),
            windows_user: "PC\\me".into(),
        }
    }

    #[test]
    fn a_copy_in_the_npx_cache_is_not_installed() {
        let home = BotHome::new("/nonexistent/jeo-bot".into());
        let npx = spec(ServicePlatform::Launchd, "/home/2 b/.npm/_npx/1/jbs");
        let err = install(&home, &npx, true).unwrap_err();
        assert!(err.contains("/jeo-bot#installation"), "{err}");
        assert!(!err.contains("npm install"), "{err}");
    }

    #[test]
    fn nobody_is_sent_to_a_program_that_only_calls_itself_jeobts() {
        let id = jeo_bot_store::random_hex(6).unwrap();
        let home = BotHome::new(std::env::temp_dir().join(format!("jeo-bot-answer-{id}")));
        load_or_create_token(&home, None).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let is_real = Arc::new(AtomicBool::new(false));
        let (real, ours) = (Arc::clone(&is_real), home.clone());
        std::thread::spawn(move || {
            use std::io::Read;
            for mut stream in listener.incoming().flatten() {
                let mut part = [0; 1024];
                let n = stream.read(&mut part).unwrap_or(0);
                let request = String::from_utf8_lossy(&part[..n]);
                let nonce = request.split_once("nonce=").unwrap().1;
                let mut says = serde_json::json!({ "service": "jeo-bot" });
                if real.load(Ordering::SeqCst) {
                    says["proof"] =
                        jeo_bot_orch::home_proof::home_proof(&ours, port, &nonce[..64]).into();
                }
                let _ = write!(stream, "HTTP/1.1 200 OK\r\n\r\n{says}");
            }
        });
        let err = report_answer(&home, port).unwrap_err();
        assert!(err.contains("another program answers"), "{err}");
        assert!(err.contains("Do not give it your token"), "{err}");
        is_real.store(true, Ordering::SeqCst);
        assert_eq!(report_answer(&home, port), Ok(()));
        let _ = fs::remove_dir_all(&home.root);
    }

    #[test]
    fn port_is_read_back_from_every_unit_format() {
        for platform in [
            ServicePlatform::Launchd,
            ServicePlatform::Systemd,
            ServicePlatform::WindowsTask,
        ] {
            let spec = spec(platform, "/opt/a 1/jbs");
            let text = display_text(&spec.files().pop().unwrap().1);
            assert_eq!(port_in_unit(&text), Some(5123), "{text}");
            assert!(spec.names_this_binary(&text));
            let moved = ServiceSpec {
                exe: "/opt/b/jbs".into(),
                ..spec
            };
            assert!(!moved.names_this_binary(&text));
        }
    }

    #[test]
    fn launchd_state_is_summarised() {
        let print =
            "gui/501/com.jeobts.host = {\n\tactive count = 1\n\tstate = running\n\tpid = 42\n}";
        assert_eq!(
            summarize_state(ServicePlatform::Launchd, print),
            "running (pid 42)"
        );
        assert_eq!(
            summarize_state(ServicePlatform::Systemd, "active\n"),
            "active"
        );
        assert_eq!(summarize_state(ServicePlatform::Launchd, ""), "not loaded");
    }

    #[cfg(unix)]
    #[test]
    fn token_file_must_be_private() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-tokfile-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let created = token_from_file(&home, &home.token_path()).unwrap();
        assert_eq!(
            token_from_file(&home, &home.token_path()).unwrap(),
            created,
            "the token survives restarts"
        );
        let open = base.join("open.token");
        fs::write(&open, "sekret-value-123456").unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o644)).unwrap();
        let err = token_from_file(&home, &open).unwrap_err();
        assert!(err.contains("chmod 600"), "{err}");
        assert!(!err.contains("sekret"), "{err}");
        assert!(token_from_file(&home, &base.join("missing")).is_err());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn stop_sentinel_watcher_sets_atomic_flag() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-stop-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&base).unwrap();
        let flag_file = base.join("stop.flag");
        let stop = Arc::new(AtomicBool::new(false));
        spawn_stop_sentinel_watcher(flag_file.clone(), Arc::clone(&stop));
        assert!(!stop.load(std::sync::atomic::Ordering::SeqCst));
        fs::write(&flag_file, b"stop").unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !stop.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(stop.load(std::sync::atomic::Ordering::SeqCst));
        let _ = fs::remove_dir_all(base);
    }
}
