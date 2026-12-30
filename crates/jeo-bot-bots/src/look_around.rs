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

fn read_bounded_chan<R: Read + Send + 'static>(
    mut r: R,
    cap: usize,
) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::with_capacity(cap.min(4096));
        let mut chunk = [0u8; 2048];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let rem = cap.saturating_sub(buf.len());
                    if rem > 0 {
                        buf.extend_from_slice(&chunk[..n.min(rem)]);
                    }
                    // Keep draining to prevent child blocking on full pipe even after cap.
                }
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
    });
    rx
}

fn resolve_git_config_paths(cwd: &std::path::Path) -> Vec<PathBuf> {
    let dot_git = cwd.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else if dot_git.is_file() {
        let raw = std::fs::read_to_string(&dot_git).unwrap_or_default();
        if let Some(rel) = raw.lines().find_map(|l| l.strip_prefix("gitdir:")) {
            let p = PathBuf::from(rel.trim());
            if p.is_absolute() {
                p
            } else {
                cwd.join(p)
            }
        } else {
            return Vec::new();
        }
    } else {
        return Vec::new();
    };
    let mut paths = vec![git_dir.join("config")];
    let commondir_file = git_dir.join("commondir");
    if let Ok(raw) = std::fs::read_to_string(commondir_file) {
        let cd = PathBuf::from(raw.trim());
        let resolved = if cd.is_absolute() {
            cd
        } else {
            git_dir.join(cd)
        };
        paths.push(resolved.join("config"));
    }
    paths
}

fn parse_git_section_header(line: &str) -> Option<(String, Option<String>)> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let mut in_quotes = false;
    let mut escaped = false;
    let mut close_idx = None;
    for (idx, ch) in trimmed.char_indices().skip(1) {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if ch == ']' && !in_quotes {
            close_idx = Some(idx);
            break;
        }
    }
    let end = close_idx?;
    let tail = trimmed[end + 1..].trim();
    if !(tail.is_empty() || tail.starts_with('#') || tail.starts_with(';')) {
        return None;
    }
    let inner = trimmed[1..end].trim();
    let mut parts = inner.splitn(2, char::is_whitespace);
    let section = parts.next()?.trim().to_ascii_lowercase();
    let sub = parts
        .next()
        .map(|s| s.trim().trim_matches('"').trim().to_string())
        .filter(|s| !s.is_empty());
    Some((section, sub))
}

fn collect_git_config_overrides(
    cfg_path: &std::path::Path,
    depth: usize,
    visited: &mut std::collections::BTreeSet<PathBuf>,
    seen: &mut std::collections::BTreeSet<String>,
    overrides: &mut Vec<String>,
) {
    if depth > 4 {
        return;
    }
    let canon = std::fs::canonicalize(cfg_path).unwrap_or_else(|_| cfg_path.to_path_buf());
    if !visited.insert(canon) {
        return;
    }
    let Ok(raw) = std::fs::read_to_string(cfg_path) else {
        return;
    };
    let mut in_include = false;
    let base_dir = cfg_path.parent();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some((section, sub)) = parse_git_section_header(trimmed) {
            in_include = matches!(section.as_str(), "include" | "includeif");
            if let Some(name) = sub {
                if name.contains('\0') || name.contains('=') || name.contains('\n') {
                    continue;
                }
                let keys: &[&str] = match section.as_str() {
                    "filter" => &["clean", "smudge", "process"],
                    "diff" => &["textconv", "command", "external"],
                    _ => continue,
                };
                for k in keys {
                    let full = format!("{section}.{name}.{k}=");
                    if seen.insert(full.clone()) {
                        overrides.push("-c".to_string());
                        overrides.push(full);
                    }
                }
            }
            continue;
        }
        if in_include {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("path") {
                    let inc_raw = v.trim().trim_matches('"').trim();
                    if !inc_raw.is_empty() {
                        let p = PathBuf::from(inc_raw);
                        let resolved = if p.is_absolute() {
                            p
                        } else if let Some(parent) = base_dir {
                            parent.join(p)
                        } else {
                            p
                        };
                        collect_git_config_overrides(
                            &resolved,
                            depth + 1,
                            visited,
                            seen,
                            overrides,
                        );
                    }
                }
            }
        }
    }
}

/// M-N7: Reads repo-local `.git/config` (and `[include]`/`[includeIf]` files up to depth 4,
/// tolerating trailing `#`/`;` comments) and produces `-c <key>=` overrides neutralizing every
/// `filter.<name>.{clean,smudge,process}` and `diff.<name>.{textconv,command,external}`.
fn neutralize_repo_git_config(cwd: Option<&std::path::Path>) -> Vec<String> {
    let Some(dir) = cwd.filter(|p| p.is_dir()) else {
        return Vec::new();
    };
    let mut visited = std::collections::BTreeSet::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut overrides = Vec::new();
    for cfg_path in resolve_git_config_paths(dir) {
        collect_git_config_overrides(&cfg_path, 0, &mut visited, &mut seen, &mut overrides);
    }
    overrides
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
    timeout: Duration,
) -> (bool, String) {
    let resolved_prog: PathBuf = if prog == "jeo-bot" {
        // Prefer current executable when running isolated release binaries if `jeo-bot` isn't on PATH.
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from(prog))
    } else {
        PathBuf::from(prog)
    };
    let mut c = Command::new(&resolved_prog);
    let mut env_for_cmd = child_env.clone();
    if prog == "git" {
        // M-N7: Ignore system/global git config & attributes completely.
        env_for_cmd.insert("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string());
        env_for_cmd.insert("GIT_CONFIG_GLOBAL".to_string(), "/dev/null".to_string());
        env_for_cmd.insert("GIT_ATTR_NOSYSTEM".to_string(), "1".to_string());
    }
    c.args(args)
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

fn prepare_safe_argv(argv: &[String], cwd: Option<&std::path::Path>) -> (String, Vec<String>) {
    let prog = argv[0].clone();
    if prog == "git" && argv.len() >= 2 {
        // H10 + M-N7: Neutralize hooks, fsmonitor, ssh, pager, attributes, diff.external,
        // credential helpers, and every repo-defined filter.*/diff.* section.
        let sub = argv[1].clone();
        let mut out = vec![
            "-c".to_string(),
            "core.hooksPath=/dev/null".to_string(),
            "-c".to_string(),
            "core.fsmonitor=false".to_string(),
            "-c".to_string(),
            "core.sshCommand=/usr/bin/false".to_string(),
            "-c".to_string(),
            "core.pager=cat".to_string(),
            "-c".to_string(),
            "core.attributesFile=/dev/null".to_string(),
            "-c".to_string(),
            "diff.external=".to_string(),
            "-c".to_string(),
            "diff.textconv=".to_string(),
            "-c".to_string(),
            "credential.helper=".to_string(),
            "-c".to_string(),
            "gpg.program=".to_string(),
            "-c".to_string(),
            "gpg.ssh.program=".to_string(),
            "-c".to_string(),
            "core.editor=".to_string(),
            "-c".to_string(),
            "sequence.editor=".to_string(),
        ];
        out.extend(neutralize_repo_git_config(cwd));
        out.push(sub.clone());
        if sub == "status" {
            out.push("--no-optional-locks".to_string());
        }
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
                let (prog, exec_args) = prepare_safe_argv(&argv, Some(ws_path));
                run_command_bounded(
                    &prog,
                    &exec_args,
                    &child_env,
                    Some(ws_path),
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
        let _ = orch
            .look_around_run("safegit", &["git status".into(), "git diff".into()], false)
            .unwrap();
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
            Duration::from_secs(10),
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "background child holding stdout stalled runner: {:?}",
            start.elapsed()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
