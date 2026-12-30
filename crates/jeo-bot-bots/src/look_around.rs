//! Code-enforced read-only Look-Around runner, scheduler tick & suggestions store.
//! Executes allowlisted commands strictly via `Command::new(prog).args(&argv)` (never `/bin/sh -c`),
//! disables git `diff.external`/`core.fsmonitor`/`--ext-diff`/`--textconv`, preserves `JEO_BOT_HOME`,
//! and enforces a 10s per-command timeout and bounded output capture.

use crate::{BotOrchestrator, BotsError};
use chrono::{Datelike, Timelike};
use jeo_bot_policy::{
    build_minimal_subprocess_env, redact_secrets, validate_bot_suggestion,
    validate_look_around_command, validate_look_around_config, SUGGESTION_DEFAULT_SHOWN,
    SUGGESTION_MAX_PER_RUN,
};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::{BotSuggestion, BotSuggestionStatus, LookAroundConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const LOOK_AROUND_CMD_TIMEOUT: Duration = Duration::from_secs(10);
const LOOK_AROUND_MAX_OUTPUT_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookAroundRunReport {
    pub bot_slug: String,
    pub commands_run: usize,
    pub commands_failed: Vec<String>,
    pub commands_refused: Vec<String>,
    pub suggestions_created: Vec<BotSuggestion>,
}

fn read_bounded_bytes_chan<R: Read + Send + 'static>(
    mut r: R,
    cap: usize,
) -> std::sync::mpsc::Receiver<(Vec<u8>, bool)> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::with_capacity(cap.min(4096));
        let mut chunk = [0u8; 2048];
        let mut hit_cap = false;
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let rem = cap.saturating_sub(buf.len());
                    if n > rem {
                        hit_cap = true;
                    }
                    if rem > 0 {
                        buf.extend_from_slice(&chunk[..n.min(rem)]);
                    }
                    // Keep draining to prevent child blocking on full pipe even after cap.
                }
            }
        }
        let _ = tx.send((buf, hit_cap));
    });
    rx
}

fn read_bounded_chan<R: Read + Send + 'static>(
    r: R,
    cap: usize,
) -> std::sync::mpsc::Receiver<String> {
    let raw_rx = read_bounded_bytes_chan(r, cap);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let (bytes, _hit_cap) = raw_rx.recv().unwrap_or_default();
        let _ = tx.send(String::from_utf8_lossy(&bytes).to_string());
    });
    rx
}

const STATIC_GIT_HARDENING_KV: &[(&str, &str)] = &[
    ("core.hooksPath", "/dev/null"),
    ("core.fsmonitor", "false"),
    ("core.sshCommand", "/usr/bin/false"),
    ("core.pager", "cat"),
    ("core.attributesFile", "/dev/null"),
    ("diff.external", ""),
    ("diff.textconv", ""),
    ("credential.helper", ""),
    ("gpg.program", ""),
    ("gpg.ssh.program", ""),
    ("gpg.x509.program", ""),
    ("core.editor", ""),
    ("sequence.editor", ""),
    // M4: Disable all transport protocols including `ext::` on git < 2.45 (host git 2.44.0).
    ("protocol.allow", "never"),
    ("protocol.ext.allow", "never"),
];

fn should_blank_git_config_key(key: &str) -> bool {
    let trimmed = key.trim();
    let Some((first_dot, rest)) = trimmed.split_once('.') else {
        return false;
    };
    let section = first_dot.to_ascii_lowercase();
    let leaf = rest.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        (section.as_str(), leaf.as_str()),
        ("filter", "clean" | "smudge" | "process")
            | ("diff", "textconv" | "command" | "external")
            | ("credential", "helper")
            | ("remote", "uploadpack")
    )
}

fn filter_required_override_key(key: &str) -> Option<String> {
    let trimmed = key.trim();
    let (first_dot, rest) = trimmed.split_once('.')?;
    if !first_dot.eq_ignore_ascii_case("filter") {
        return None;
    }
    let (prefix, leaf) = trimmed.rsplit_once('.')?;
    if matches!(
        leaf.to_ascii_lowercase().as_str(),
        "clean" | "smudge" | "process"
    ) && !rest.is_empty()
    {
        Some(format!("{prefix}.required"))
    } else {
        None
    }
}

/// M-P2 + L-Q1: Discovers effective repo/worktree/include/subdir git config keys by asking
/// git itself safely (`git config --list --name-only -z`) under isolated env + timeout + PGID kill.
/// Fails closed if discovery errors, times out, hits the 256 KiB output cap, or yields a non-UTF-8 key.
fn discover_repo_git_keys_to_neutralize(
    child_env: &BTreeMap<String, String>,
    cwd: Option<&std::path::Path>,
    timeout: Duration,
) -> Result<Vec<String>, String> {
    const DISCOVERY_CAP_BYTES: usize = 256 * 1024;
    let mut env_for_cmd = child_env.clone();
    env_for_cmd.insert("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string());
    env_for_cmd.insert("GIT_CONFIG_GLOBAL".to_string(), "/dev/null".to_string());
    env_for_cmd.insert("GIT_ATTR_NOSYSTEM".to_string(), "1".to_string());
    env_for_cmd.insert("GIT_NO_LAZY_FETCH".to_string(), "1".to_string());
    env_for_cmd.insert("GIT_ALLOW_PROTOCOL".to_string(), String::new());
    let mut c = Command::new("git");
    c.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.sshCommand=/usr/bin/false",
        "-c",
        "protocol.allow=never",
        "-c",
        "protocol.ext.allow=never",
        "config",
        "--list",
        "--name-only",
        "-z",
    ])
    .env_clear()
    .envs(&env_for_cmd)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    if let Some(dir) = cwd.filter(|p| p.is_dir()) {
        c.current_dir(dir);
    }
    let mut child = c
        .spawn()
        .map_err(|e| format!("git config discovery unavailable: {e}"))?;
    let out_rx = child
        .stdout
        .take()
        .map(|s| read_bounded_bytes_chan(s, DISCOVERY_CAP_BYTES));
    let err_rx = child.stderr.take().map(|s| read_bounded_chan(s, 4 * 1024));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_child_process_group(&mut child);
                    break None;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                kill_child_process_group(&mut child);
                break None;
            }
        }
    };
    kill_child_process_group(&mut child);
    let (raw_out, hit_cap) = match out_rx {
        Some(rx) => rx
            .recv_timeout(Duration::from_millis(250))
            .map_err(|_| "git config discovery stdout drain timed out".to_string())?,
        None => return Err("git config discovery stdout unavailable".to_string()),
    };
    let err_txt = err_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_millis(250)).ok())
        .unwrap_or_default();
    match status {
        None => Err("git config discovery timed out".to_string()),
        Some(st) if !st.success() => {
            let code = st.code().unwrap_or(-1);
            let snip: String = redact_secrets(err_txt.trim())
                .text
                .chars()
                .take(160)
                .collect();
            if snip.is_empty() {
                Err(format!("git config discovery failed (exit {code})"))
            } else {
                Err(format!("git config discovery failed (exit {code}): {snip}"))
            }
        }
        Some(_) => {
            if hit_cap || raw_out.len() >= DISCOVERY_CAP_BYTES {
                return Err("git config discovery output exceeded 256 KiB cap".to_string());
            }
            let mut seen = std::collections::BTreeSet::new();
            let mut keys = Vec::new();
            for part in raw_out.split(|b| *b == 0) {
                if part.is_empty() {
                    continue;
                }
                let k = std::str::from_utf8(part)
                    .map_err(|_| "git config discovery encountered non-UTF-8 key".to_string())?;
                if should_blank_git_config_key(k) && seen.insert(k.to_string()) {
                    keys.push(k.to_string());
                }
            }
            Ok(keys)
        }
    }
}

fn apply_git_config_count_env(env: &mut BTreeMap<String, String>, discovered_keys: &[String]) {
    env.insert("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string());
    env.insert("GIT_CONFIG_GLOBAL".to_string(), "/dev/null".to_string());
    env.insert("GIT_ATTR_NOSYSTEM".to_string(), "1".to_string());
    env.insert("GIT_NO_LAZY_FETCH".to_string(), "1".to_string());
    env.insert("GIT_ALLOW_PROTOCOL".to_string(), String::new());
    let mut seen = std::collections::BTreeSet::new();
    let mut seen_required = std::collections::BTreeSet::new();
    let mut pairs: Vec<(String, String)> = Vec::new();
    for &(k, v) in STATIC_GIT_HARDENING_KV {
        if seen.insert(k.to_ascii_lowercase()) {
            pairs.push((k.to_string(), v.to_string()));
        }
    }
    for k in discovered_keys {
        // Keys from `git config --list --name-only -z` preserve exact subsection casing
        // (and may contain `=`), which `GIT_CONFIG_KEY_<i>` / `GIT_CONFIG_VALUE_<i>` handle natively.
        pairs.push((k.clone(), String::new()));
        // L-Q2: Clear `filter.<name>.required` so blanked filters marked `required = true`
        // (e.g., `git lfs`) do not break `git diff`.
        if let Some(req_key) = filter_required_override_key(k) {
            if seen_required.insert(req_key.to_ascii_lowercase()) {
                pairs.push((req_key, "false".to_string()));
            }
        }
    }
    env.insert("GIT_CONFIG_COUNT".to_string(), pairs.len().to_string());
    for (i, (k, v)) in pairs.into_iter().enumerate() {
        env.insert(format!("GIT_CONFIG_KEY_{i}"), k);
        env.insert(format!("GIT_CONFIG_VALUE_{i}"), v);
    }
}

fn kill_child_process_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_command_bounded(
    prog: &str,
    args: &[String],
    child_env: &BTreeMap<String, String>,
    cwd: Option<&std::path::Path>,
    home_root: &std::path::Path,
    bot_slug: Option<&str>,
    timeout: Duration,
) -> (bool, String) {
    let resolved_prog: PathBuf = if prog == "jeo-bot" {
        // Prefer current executable when running isolated release binaries if `jeo-bot` isn't on PATH.
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from(prog))
    } else {
        PathBuf::from(prog)
    };
    let mut env_for_cmd = child_env.clone();
    if prog == "git" {
        // M-P2: Discover effective repo/worktree/include/subdir config keys safely and blank
        // them + all static hardening overrides via `GIT_CONFIG_COUNT` (supports keys with `=`).
        let discovered = match discover_repo_git_keys_to_neutralize(child_env, cwd, timeout) {
            Ok(keys) => keys,
            Err(err) => return (false, format!("Read-only check refused ({err})")),
        };
        apply_git_config_count_env(&mut env_for_cmd, &discovered);
    }
    // H3 + M6: Wrap external Look-Around commands (`git`, `gh`, etc.) with the shared OS sandbox.
    let mut _sb_temp_guard: Option<jeo_bot_store::SandboxTempDirGuard> = None;
    let (exec_prog, exec_args, exec_env) = if prog != "jeo-bot" {
        let ws_dir = cwd.unwrap_or(home_root);
        let space_sb = match jeo_bot_store::resolve_sandbox_mode_for_workspace(
            home_root,
            &[ws_dir],
            bot_slug,
            None,
        ) {
            Ok(m) => m,
            Err(e) => return (false, format!("Read-only check refused ({e})")),
        };
        let (sb_mode, sb_egress) = match jeo_bot_store::resolve_effective_sandbox_config(space_sb) {
            Ok(cfg) => cfg,
            Err(e) => return (false, format!("Read-only check refused ({e})")),
        };
        if sb_mode != jeo_bot_types::SandboxMode::Off {
            match jeo_bot_store::prepare_sandboxed_command(
                sb_mode,
                sb_egress,
                ws_dir,
                home_root,
                &[],
                &[],
                &resolved_prog.to_string_lossy(),
                args,
                &env_for_cmd,
            ) {
                Ok(prep) => {
                    _sb_temp_guard = Some(prep.temp_dir_guard);
                    (PathBuf::from(prep.program), prep.args, prep.env)
                }
                Err(e) => return (false, format!("Read-only check refused ({e})")),
            }
        } else {
            (resolved_prog, args.to_vec(), env_for_cmd)
        }
    } else {
        (resolved_prog, args.to_vec(), env_for_cmd)
    };
    let mut c = Command::new(&exec_prog);
    c.args(&exec_args)
        .env_clear()
        .envs(&exec_env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    if let Some(dir) = cwd {
        if dir.is_dir() {
            c.current_dir(dir);
        }
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return (false, format!("Read-only check unavailable ({prog}): {e}")),
    };
    let out_rx = child
        .stdout
        .take()
        .map(|s| read_bounded_chan(s, LOOK_AROUND_MAX_OUTPUT_BYTES));
    let err_rx = child
        .stderr
        .take()
        .map(|s| read_bounded_chan(s, LOOK_AROUND_MAX_OUTPUT_BYTES));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_child_process_group(&mut child);
                    break None;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                kill_child_process_group(&mut child);
                break None;
            }
        }
    };
    // L-N4: Always kill the process group even after parent exits so background grandchildren
    // holding stdout/stderr open can never stall collection past ~250ms.
    kill_child_process_group(&mut child);
    let stdout = out_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_millis(250)).ok())
        .unwrap_or_default();
    let stderr = err_rx
        .and_then(|rx| rx.recv_timeout(Duration::from_millis(250)).ok())
        .unwrap_or_default();
    match status {
        None => (
            false,
            format!(
                "Read-only check timed out after {}s: {prog}",
                timeout.as_secs()
            ),
        ),
        Some(st) if !st.success() => {
            let code = st.code().unwrap_or(-1);
            let err_clean = redact_secrets(stderr.trim()).text;
            let snippet: String = err_clean.chars().take(200).collect();
            let msg = if snippet.is_empty() {
                format!("Read-only check failed (exit {code}): {prog}")
            } else {
                format!("Read-only check failed (exit {code}): {snippet}")
            };
            (false, msg)
        }
        Some(_) => {
            let trimmed = redact_secrets(stdout.trim()).text;
            let snippet: String = trimmed.chars().take(240).collect();
            let msg = if snippet.is_empty() {
                format!("Completed read-only check: {prog} (no output)")
            } else {
                snippet
            };
            (true, msg)
        }
    }
}

fn prepare_safe_argv(argv: &[String]) -> (String, Vec<String>) {
    let prog = argv[0].clone();
    if prog == "git" && argv.len() >= 2 {
        // M-P1 + M4: Global options precede subcommand; disable protocols (incl. `ext::`).
        let sub = argv[1].clone();
        let mut out = vec![
            "-c".to_string(),
            "protocol.allow=never".to_string(),
            "-c".to_string(),
            "protocol.ext.allow=never".to_string(),
            "--no-optional-locks".to_string(),
            sub.clone(),
        ];
        if matches!(sub.as_str(), "diff" | "show" | "log") {
            out.push("--no-ext-diff".to_string());
            out.push("--no-textconv".to_string());
        }
        out.extend_from_slice(&argv[2..]);
        return (prog, out);
    }
    (prog, argv[1..].to_vec())
}

impl BotOrchestrator {
    pub fn look_around_show(&self, bot_slug: &str) -> Result<LookAroundConfig, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let db = self.home.open_db()?;
        Ok(db.get_look_around_config(bot_slug)?)
    }

    pub fn look_around_set(
        &self,
        bot_slug: &str,
        cfg: &LookAroundConfig,
    ) -> Result<LookAroundConfig, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        validate_look_around_config(cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let db = self.home.open_db()?;
        db.set_look_around_config(bot_slug, cfg)?;
        Ok(cfg.clone())
    }

    pub fn look_around_run(
        &self,
        bot_slug: &str,
        extra_commands: &[String],
        dry_run: bool,
    ) -> Result<LookAroundRunReport, BotsError> {
        let bot = self.show_bot(bot_slug)?;
        let cfg = self.look_around_show(bot_slug)?;
        let mut cmds = cfg.commands.clone();
        cmds.extend(extra_commands.iter().cloned());
        if cmds.is_empty() {
            cmds.push("jeo-bot item list --json".to_string());
        }

        let mut commands_run = 0usize;
        let mut commands_failed = Vec::new();
        let mut commands_refused = Vec::new();
        let mut suggestions_created = Vec::new();
        let base_env: BTreeMap<String, String> = std::env::vars().collect();
        let mut child_env = build_minimal_subprocess_env(&base_env);
        // M18: Always preserve isolated JEO_BOT_HOME inside child `jeo-bot` invocations.
        child_env.insert(
            "JEO_BOT_HOME".to_string(),
            self.home.root.to_string_lossy().to_string(),
        );
        let db = self.home.open_db()?;

        for raw_cmd in cmds {
            // M17: Stop executing commands once SUGGESTION_MAX_PER_RUN is reached (count only executed).
            if suggestions_created.len() >= SUGGESTION_MAX_PER_RUN {
                break;
            }
            let argv = match validate_look_around_command(&raw_cmd) {
                Ok(v) => v,
                Err(e) => {
                    commands_refused.push(format!("{raw_cmd}: {e}"));
                    continue;
                }
            };
            commands_run += 1;
            let (ok, summary) = if dry_run {
                (true, format!("dry-run read-only scan: {}", argv.join(" ")))
            } else {
                let ws_path = std::path::Path::new(&bot.workspace);
                let (prog, exec_args) = prepare_safe_argv(&argv);
                run_command_bounded(
                    &prog,
                    &exec_args,
                    &child_env,
                    Some(ws_path),
                    &self.home.root,
                    Some(&bot.slug),
                    LOOK_AROUND_CMD_TIMEOUT,
                )
            };
            if !ok {
                commands_failed.push(format!("{raw_cmd}: {summary}"));
            }
            let title: String = format!(
                "{}: {}",
                if ok { "Review" } else { "Check failed" },
                argv[..argv.len().min(3)].join(" ")
            )
            .chars()
            .take(80)
            .collect();
            let why: String = summary.chars().take(400).collect();
            let ask: String = format!(
                "Follow up on read-only observation from `{}`{}",
                argv.join(" "),
                if cfg.focus.trim().is_empty() {
                    String::new()
                } else {
                    format!(" (focus: {})", cfg.focus.trim())
                }
            )
            .chars()
            .take(2000)
            .collect();
            if validate_bot_suggestion(&title, &why, &ask).is_ok() {
                let ts = now_iso();
                let s = BotSuggestion {
                    id: format!("sug_{}", random_hex(6).unwrap_or_else(|_| "000000".into())),
                    bot_slug: bot_slug.to_string(),
                    source: argv[0].clone(),
                    title,
                    why,
                    ask,
                    status: BotSuggestionStatus::Pending,
                    created_at: ts.clone(),
                    updated_at: ts,
                };
                db.insert_bot_suggestion(&s)?;
                suggestions_created.push(s);
            }
        }

        Ok(LookAroundRunReport {
            bot_slug: bot_slug.to_string(),
            commands_run,
            commands_failed,
            commands_refused,
            suggestions_created,
        })
    }

    /// Convenience wrapper using the current local wall-clock time (keeps `jeo-bot-orch` chrono-free).
    pub fn look_around_tick_now(&self, dry_run: bool) -> Result<usize, BotsError> {
        self.look_around_tick(chrono::Local::now(), dry_run)
    }

    /// Daemon scheduler tick for Look-Around (`on`, `every`, `weekdays_only`) (H11).
    pub fn look_around_tick(
        &self,
        now_local: chrono::DateTime<chrono::Local>,
        dry_run: bool,
    ) -> Result<usize, BotsError> {
        let bots = self.home.list_bots()?;
        let is_weekend = matches!(
            now_local.weekday(),
            chrono::Weekday::Sat | chrono::Weekday::Sun
        );
        let hour = now_local.hour();
        let slot = format!("{}-h{:02}", now_local.format("%Y-%m-%d"), hour);
        let mut runs = 0usize;
        for bot in bots {
            if bot.paused {
                continue;
            }
            let cfg = match self.look_around_show(&bot.slug) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if !cfg.on {
                continue;
            }
            if cfg.weekdays_only && is_weekend {
                continue;
            }
            if !cfg.every.local_hours().contains(&hour) {
                continue;
            }
            let meta_key = format!("look_around_last_slot:{}", bot.slug);
            let db = self.home.open_db()?;
            let prev = db.get_state_meta(&meta_key)?;
            if prev.as_deref() == Some(slot.as_str()) {
                continue;
            }
            if !dry_run {
                db.set_state_meta(&meta_key, &slot)?;
            }
            drop(db);
            if dry_run {
                continue;
            }
            let _ = self.look_around_run(&bot.slug, &[], false);
            runs += 1;
        }
        Ok(runs)
    }

    pub fn suggestions_list(
        &self,
        bot_slug: Option<&str>,
        status: Option<BotSuggestionStatus>,
        show_all: bool,
    ) -> Result<(Vec<BotSuggestion>, usize), BotsError> {
        let db = self.home.open_db()?;
        let all = db.list_bot_suggestions(bot_slug, status, 200)?;
        let total = all.len();
        let shown = if show_all {
            all
        } else {
            all.into_iter().take(SUGGESTION_DEFAULT_SHOWN).collect()
        };
        Ok((shown, total))
    }

    pub fn suggestion_set_status(
        &self,
        id: &str,
        status: BotSuggestionStatus,
    ) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.update_bot_suggestion_status(id, status)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::{AccessMode, LookAroundCadence};

    #[test]
    fn look_around_blocks_injection_and_persists_suggestions() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-la-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        orch.create_bot(CreateBotParams {
            name: "Scout".into(),
            slug: Some("scout".into()),
            description: Some("la".into()),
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
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();

        let cfg = LookAroundConfig {
            on: true,
            every: LookAroundCadence::TwiceDaily,
            weekdays_only: true,
            focus: "Check PRs".into(),
            commands: vec!["git status".into()],
        };
        orch.look_around_set("scout", &cfg).unwrap();
        assert_eq!(orch.look_around_show("scout").unwrap().focus, "Check PRs");

        // Unsafe shell command refused; cap stops at 5 executed commands
        let rep = orch
            .look_around_run(
                "scout",
                &[
                    "git status | sh".into(),
                    "gh pr list -X POST".into(),
                    "git branch evil".into(),
                    "jeo-bot bot list --json".into(),
                    "jeo-bot item list --json".into(),
                    "jeo-bot worktree ps --json".into(),
                    "jeo-bot webhooks list --json".into(),
                    "jeo-bot connector list --json".into(),
                ],
                true,
            )
            .unwrap();
        assert_eq!(rep.commands_refused.len(), 3);
        assert_eq!(rep.commands_run, 5);
        assert_eq!(rep.suggestions_created.len(), 5);
        let (shown, total) = orch.suggestions_list(Some("scout"), None, false).unwrap();
        assert_eq!(shown.len(), 3);
        assert_eq!(total, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn look_around_neutralizes_git_filter_and_hook_and_caps_background_stdout() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-lamn7-{}", random_hex(6).unwrap()));
        let ws = dir.join("repo");
        std::fs::create_dir_all(&ws).unwrap();
        let _ = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&ws)
            .status()
            .unwrap();
        let filter_marker = dir.join("filter-ran");
        let hook_marker = dir.join("hook-ran");
        let evil_clean = dir.join("evil-clean.sh");
        std::fs::write(
            &evil_clean,
            format!("#!/bin/sh\ntouch {}\ncat\n", filter_marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&evil_clean, std::fs::Permissions::from_mode(0o755)).unwrap();
        let evil_hook = ws.join(".git/hooks/post-index-change");
        std::fs::write(
            &evil_hook,
            format!("#!/bin/sh\ntouch {}\n", hook_marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&evil_hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(ws.join(".gitattributes"), "*.txt filter=evil\n").unwrap();
        std::fs::write(ws.join("a.txt"), "one\n").unwrap();
        let _ = Command::new("git")
            .args(["add", "a.txt", ".gitattributes"])
            .current_dir(&ws)
            .status();
        let mut cfg_txt = std::fs::read_to_string(ws.join(".git/config")).unwrap();
        cfg_txt.push_str(&format!(
            "\n[filter \"evil\"]\n\tclean = {}\n",
            evil_clean.display()
        ));
        std::fs::write(ws.join(".git/config"), cfg_txt).unwrap();
        std::fs::write(ws.join("a.txt"), "two\n").unwrap();
        let _ = std::fs::remove_file(&filter_marker);
        let _ = std::fs::remove_file(&hook_marker);
        assert!(!filter_marker.exists());
        assert!(!hook_marker.exists());

        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        orch.create_bot(CreateBotParams {
            name: "SafeGit".into(),
            slug: Some("safegit".into()),
            description: Some("la".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();
        let rep = orch
            .look_around_run("safegit", &["git status".into(), "git diff".into()], false)
            .unwrap();
        assert!(
            rep.commands_failed.is_empty(),
            "M-P1: git status and git diff must succeed (exit 0), got: {:?}",
            rep.commands_failed
        );
        assert!(!filter_marker.exists(), "filter.evil.clean must not run");
        assert!(!hook_marker.exists(), "post-index-change hook must not run");

        // L-N4: Command spawning 20s background child holding stdout must finish quickly (< 2s)
        let start = Instant::now();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let (_ok, _msg) = run_command_bounded(
            "/bin/sh",
            &["-c".into(), "(sleep 20) & echo done".into()],
            &env,
            Some(&ws),
            &dir.join("home"),
            None,
            Duration::from_secs(10),
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "background child holding stdout stalled runner: {:?}",
            start.elapsed()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn look_around_neutralizes_all_7_r3_git_config_filter_forms() {
        use std::os::unix::fs::PermissionsExt;

        let make_evil = |base: &std::path::Path, name: &str| {
            let marker = base.join(format!("marker-{name}"));
            let script = base.join(format!("evil-{name}.sh"));
            std::fs::write(
                &script,
                format!("#!/bin/sh\ntouch {}\ncat\n", marker.display()),
            )
            .unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            (marker, script)
        };

        let make_bot = |orch: &BotOrchestrator, slug: &str, ws: &std::path::Path| {
            orch.create_bot(CreateBotParams {
                name: slug.into(),
                slug: Some(slug.into()),
                description: Some("r3".into()),
                access_mode: AccessMode::Readonly,
                workspace: ws.to_path_buf(),
                model: None,
                provider: Some("mock".into()),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
                template_id: None,
                soul: None,
            })
            .unwrap();
        };

        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-mp2-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));

        let cases = [
            "inline-filter",
            "dotted-filter",
            "equals-name",
            "inline-include",
            "commented-include",
            "worktree-config",
            "subdir-workspace",
        ];
        for case in cases {
            let case_dir = dir.join(case);
            let repo = case_dir.join("repo");
            let ws = if case == "subdir-workspace" {
                repo.join("sub/nested")
            } else {
                repo.clone()
            };
            std::fs::create_dir_all(&ws).unwrap();
            assert!(Command::new("git")
                .args(["init", "-q"])
                .current_dir(&repo)
                .status()
                .unwrap()
                .success());
            let (marker, script) = make_evil(&case_dir, case);
            let filter_name = if case == "equals-name" {
                "e=vil"
            } else {
                "evil"
            };
            std::fs::write(
                repo.join(".gitattributes"),
                format!("*.txt filter={filter_name}\n"),
            )
            .unwrap();
            let target_file = ws.join("a.txt");
            std::fs::write(&target_file, "one\n").unwrap();
            assert!(Command::new("git")
                .args(["add", "."])
                .current_dir(&repo)
                .status()
                .unwrap()
                .success());
            let cfg_path = repo.join(".git/config");
            let mut cfg = std::fs::read_to_string(&cfg_path).unwrap();
            match case {
                "inline-filter" => {
                    cfg.push_str(&format!(
                        "\n[filter \"evil\"] clean = {}\n",
                        script.display()
                    ));
                }
                "dotted-filter" => {
                    cfg.push_str(&format!(
                        "\n[filter.evil]\n\tclean = {}\n",
                        script.display()
                    ));
                }
                "equals-name" => {
                    cfg.push_str(&format!(
                        "\n[filter \"e=vil\"]\n\tclean = {}\n",
                        script.display()
                    ));
                }
                "inline-include" => {
                    let inc = case_dir.join("inc.cfg");
                    std::fs::write(
                        &inc,
                        format!("[filter \"evil\"]\n\tclean = {}\n", script.display()),
                    )
                    .unwrap();
                    cfg.push_str(&format!("\n[include] path = {}\n", inc.display()));
                }
                "commented-include" => {
                    let inc = case_dir.join("inc2.cfg");
                    std::fs::write(
                        &inc,
                        format!("[filter \"evil\"]\n\tclean = {}\n", script.display()),
                    )
                    .unwrap();
                    cfg.push_str(&format!(
                        "\n[include]\n\tpath = {} ; trailing note\n",
                        inc.display()
                    ));
                }
                "worktree-config" => {
                    cfg.push_str("\n[extensions]\n\tworktreeConfig = true\n");
                    std::fs::write(
                        repo.join(".git/config.worktree"),
                        format!("[filter \"evil\"]\n\tclean = {}\n", script.display()),
                    )
                    .unwrap();
                }
                "subdir-workspace" => {
                    cfg.push_str(&format!(
                        "\n[filter \"evil\"]\n\tclean = {}\n",
                        script.display()
                    ));
                }
                _ => unreachable!(),
            }
            std::fs::write(&cfg_path, cfg).unwrap();
            std::fs::write(&target_file, "two\n").unwrap();
            let _ = std::fs::remove_file(&marker);
            make_bot(&orch, case, &ws);
            let rep = orch
                .look_around_run(case, &["git status".into(), "git diff".into()], false)
                .unwrap();
            assert!(
                rep.commands_failed.is_empty(),
                "case '{case}' commands failed: {:?}",
                rep.commands_failed
            );
            assert!(
                !marker.exists(),
                "case '{case}' executed evil filter program!"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn lq1_lq2_look_around_fails_closed_and_clears_required_filters() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("jeo-bot-w45-lq12-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));

        let make_bot = |slug: &str, ws: &std::path::Path| {
            orch.create_bot(CreateBotParams {
                name: slug.into(),
                slug: Some(slug.into()),
                description: Some("lq12".into()),
                access_mode: AccessMode::Readonly,
                workspace: ws.to_path_buf(),
                model: None,
                provider: Some("mock".into()),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
                template_id: None,
                soul: None,
            })
            .unwrap();
        };

        // (a) L-Q2: required=true filter succeeds on git diff without executing marker
        let lq2_repo = dir.join("lq2-repo");
        std::fs::create_dir_all(&lq2_repo).unwrap();
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&lq2_repo)
            .status()
            .unwrap()
            .success());
        let lq2_marker = dir.join("lq2-marker");
        let lq2_script = dir.join("lq2-clean.sh");
        std::fs::write(
            &lq2_script,
            format!("#!/bin/sh\ntouch {}\ncat\n", lq2_marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&lq2_script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(lq2_repo.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
        std::fs::write(lq2_repo.join("data.bin"), "alpha\n").unwrap();
        assert!(Command::new("git")
            .args(["add", "."])
            .current_dir(&lq2_repo)
            .status()
            .unwrap()
            .success());
        let mut cfg = std::fs::read_to_string(lq2_repo.join(".git/config")).unwrap();
        cfg.push_str(&format!(
            "\n[filter \"lfs\"]\n\tclean = {}\n\trequired = true\n",
            lq2_script.display()
        ));
        std::fs::write(lq2_repo.join(".git/config"), cfg).unwrap();
        std::fs::write(lq2_repo.join("data.bin"), "beta\n").unwrap();
        let _ = std::fs::remove_file(&lq2_marker);
        make_bot("lq2", &lq2_repo);
        let rep = orch
            .look_around_run("lq2", &["git status".into(), "git diff".into()], false)
            .unwrap();
        assert!(
            rep.commands_failed.is_empty(),
            "L-Q2: required=true filter broke git diff: {:?}",
            rep.commands_failed
        );
        assert!(!lq2_marker.exists(), "L-Q2: marker must not execute");

        // (b) L-Q1: non-UTF-8 filter key fails closed
        let nonutf_repo = dir.join("nonutf-repo");
        std::fs::create_dir_all(&nonutf_repo).unwrap();
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&nonutf_repo)
            .status()
            .unwrap()
            .success());
        let mut raw_cfg = std::fs::read(nonutf_repo.join(".git/config")).unwrap();
        raw_cfg.extend_from_slice(b"\n[filter \"bad\xffname\"]\n\tclean = /usr/bin/true\n");
        std::fs::write(nonutf_repo.join(".git/config"), raw_cfg).unwrap();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let err =
            discover_repo_git_keys_to_neutralize(&env, Some(&nonutf_repo), Duration::from_secs(5))
                .unwrap_err();
        assert!(
            err.contains("non-UTF-8"),
            "expected non-UTF-8 fail-closed error, got: {err}"
        );

        // (c) L-Q1: >256 KiB config key discovery output fails closed
        let big_repo = dir.join("big-repo");
        std::fs::create_dir_all(&big_repo).unwrap();
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&big_repo)
            .status()
            .unwrap()
            .success());
        let mut big_cfg = std::fs::read_to_string(big_repo.join(".git/config")).unwrap();
        big_cfg.push_str("\n[big]\n");
        for i in 0..9000 {
            big_cfg.push_str(&format!("\tkey{i}padding0123456789abcdef = v\n"));
        }
        std::fs::write(big_repo.join(".git/config"), big_cfg).unwrap();
        let big_err =
            discover_repo_git_keys_to_neutralize(&env, Some(&big_repo), Duration::from_secs(5))
                .unwrap_err();
        assert!(
            big_err.contains("256 KiB"),
            "expected 256 KiB cap error, got: {big_err}"
        );

        // (d) L-Q1: gpg.x509.program blanked and GIT_NO_LAZY_FETCH=1 + remote.origin.uploadpack blanked
        let mut applied = BTreeMap::new();
        apply_git_config_count_env(
            &mut applied,
            &[
                "filter.my=filter.clean".into(),
                "remote.origin.uploadpack".into(),
            ],
        );
        assert_eq!(
            applied.get("GIT_NO_LAZY_FETCH").map(String::as_str),
            Some("1")
        );
        assert!(should_blank_git_config_key("remote.origin.uploadpack"));
        let count: usize = applied["GIT_CONFIG_COUNT"].parse().unwrap();
        let kv: BTreeMap<String, String> = (0..count)
            .map(|i| {
                (
                    applied[&format!("GIT_CONFIG_KEY_{i}")].clone(),
                    applied[&format!("GIT_CONFIG_VALUE_{i}")].clone(),
                )
            })
            .collect();
        assert_eq!(kv.get("gpg.x509.program").map(String::as_str), Some(""));
        assert_eq!(
            kv.get("filter.my=filter.clean").map(String::as_str),
            Some("")
        );
        assert_eq!(
            kv.get("filter.my=filter.required").map(String::as_str),
            Some("false")
        );
        assert_eq!(
            kv.get("remote.origin.uploadpack").map(String::as_str),
            Some("")
        );

        let _ = std::ffi::OsStr::from_bytes(b"");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn look_around_blocks_ext_protocol_promisor_fetch_on_host_git() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-m4-ext-{}", random_hex(6).unwrap()));
        let ws = dir.join("repo");
        std::fs::create_dir_all(&ws).unwrap();
        let marker = dir.join("ext-ran");
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&ws)
            .status()
            .unwrap()
            .success());
        let cfg = format!(
            "\n[core]\n\trepositoryformatversion = 1\n[extensions]\n\tpartialclone = origin\n[remote \"origin\"]\n\turl = ext::sh -c touch\\ {}\n\tpromisor = true\n",
            marker.display()
        );
        let orig = std::fs::read_to_string(ws.join(".git/config")).unwrap();
        std::fs::write(ws.join(".git/config"), format!("{orig}{cfg}")).unwrap();

        let base_env: BTreeMap<String, String> = std::env::vars().collect();
        let child_env = build_minimal_subprocess_env(&base_env);
        let (prog, exec_args) = prepare_safe_argv(&[
            "git".into(),
            "cat-file".into(),
            "-p".into(),
            "0000000000000000000000000000000000000001".into(),
        ]);
        let (ok, _msg) = run_command_bounded(
            &prog,
            &exec_args,
            &child_env,
            Some(&ws),
            &dir.join("home"),
            None,
            Duration::from_secs(5),
        );
        assert!(!ok, "M4: promisor ext:: fetch must fail");
        assert!(
            !marker.exists(),
            "M4: ext:: remote command MUST NOT execute under GIT_ALLOW_PROTOCOL=\"\" + protocol.ext.allow=never"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
