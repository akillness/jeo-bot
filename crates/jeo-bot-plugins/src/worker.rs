//! TrustedWorker JSON-RPC 2.0 stdio runner with:
//! - strict allowlisted env scrubbing ALL host API keys/tokens/secrets
//! - bounded concurrency slot pool (`PLUGIN_WORKER_MAX_ACTIVE = 5`)
//! - POSIX PGID isolation (`process_group(0)`)
//! - 2s timeout + clean PGID kill (`SIGTERM` -> grace -> `SIGKILL` via `/bin/kill`, zero `unsafe`)

use crate::manifest::PluginWorkerSpec;
use crate::PluginError;
use jeo_bot_policy::{
    can_acquire_worker_slot, is_forbidden_env_key, PLUGIN_HOOK_TIMEOUT_MS, PLUGIN_WORKER_MAX_ACTIVE,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const WORKER_ENV_BASE_ALLOW: &[&str] =
    &["PATH", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TZ", "TMPDIR"];
const MAX_WORKER_LINE_BYTES: usize = 1024 * 1024;

fn is_secret_like_env_key(key: &str) -> bool {
    let u = key.to_ascii_uppercase();
    is_forbidden_env_key(key)
        || u.starts_with("LD_")
        || u.starts_with("DYLD_")
        || u.starts_with("JEO_BOT")
        || u.starts_with("JEO_CONFIG")
        || u.starts_with("HARNESS_")
        || u.starts_with("AWS_")
        || u.starts_with("OPENAI_")
        || u.starts_with("ANTHROPIC_")
        || u.starts_with("GEMINI_")
        || u.starts_with("GOOGLE_")
        || u.starts_with("OPENROUTER_")
        || u.starts_with("DEEPSEEK_")
        || u.starts_with("GITHUB_")
        || u.starts_with("SLACK_")
        || u.starts_with("DISCORD_")
        || u.starts_with("LINEAR_")
        || u.starts_with("TELEGRAM_")
        || u.ends_with("_TOKEN")
        || u.ends_with("_API_KEY")
        || u.ends_with("_SECRET")
        || u.ends_with("_PASSWORD")
        || u.ends_with("_KEY")
}

/// Strictly scrubs host secrets and allows only OS basics + explicit non-secret allowlist entries.
pub fn build_worker_scrubbed_env(
    base_env: &BTreeMap<String, String>,
    extra_allow: &[String],
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for k in WORKER_ENV_BASE_ALLOW {
        if let Some(v) = base_env.get(*k) {
            out.insert((*k).to_string(), v.clone());
        }
    }
    for k in extra_allow {
        if is_secret_like_env_key(k) {
            continue;
        }
        if let Some(v) = base_env.get(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

#[derive(Clone, Default)]
pub struct WorkerSlotPool {
    active: Arc<AtomicU32>,
}

pub struct WorkerSlotGuard {
    active: Arc<AtomicU32>,
}

impl Drop for WorkerSlotGuard {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
    }
}

impl WorkerSlotPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_count(&self) -> u32 {
        self.active.load(Ordering::SeqCst)
    }

    pub fn try_acquire(&self) -> Result<WorkerSlotGuard, PluginError> {
        loop {
            let cur = self.active.load(Ordering::SeqCst);
            if !can_acquire_worker_slot(cur) {
                return Err(PluginError::Worker(format!(
                    "worker slot pool exhausted (max {PLUGIN_WORKER_MAX_ACTIVE})"
                )));
            }
            if self
                .active
                .compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Ok(WorkerSlotGuard {
                    active: Arc::clone(&self.active),
                });
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerRpcResponse {
    pub allow: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub modified_payload: Option<Value>,
    #[serde(default)]
    pub raw_result: Value,
}

fn kill_pgid_safe(pgid: u32, signal: &str) {
    #[cfg(unix)]
    {
        if pgid <= 1 || pgid > i32::MAX as u32 {
            return;
        }
        let kill_bin = if Path::new("/bin/kill").is_file() {
            "/bin/kill"
        } else {
            "kill"
        };
        let neg = format!("-{pgid}");
        let _ = Command::new(kill_bin)
            .env("LC_ALL", "C")
            .args(["-s", signal, "--", &neg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    {
        let _ = (pgid, signal);
    }
}

fn cleanup_child_pgid(child: &mut Child) {
    let pid = child.id();
    kill_pgid_safe(pid, "TERM");
    for _ in 0..5 {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    kill_pgid_safe(pid, "KILL");
    let _ = child.kill();
    let _ = child.wait();
}

pub fn invoke_trusted_worker_rpc(
    pool: &WorkerSlotPool,
    plugin_root: &Path,
    spec: &PluginWorkerSpec,
    method: &str,
    params: &Value,
    timeout: Duration,
) -> Result<WorkerRpcResponse, PluginError> {
    let _slot = pool.try_acquire()?;
    let budget = timeout.min(Duration::from_millis(PLUGIN_HOOK_TIMEOUT_MS));
    let deadline = Instant::now() + budget;

    let base_env: BTreeMap<String, String> = std::env::vars().collect();
    let scrubbed = build_worker_scrubbed_env(&base_env, &spec.env_allow);

    let cmd_path = if spec.command.contains('/')
        || spec.command.starts_with('.')
        || plugin_root.join(&spec.command).is_file()
    {
        plugin_root.join(&spec.command)
    } else {
        std::path::PathBuf::from(&spec.command)
    };

    let mut cmd = Command::new(&cmd_path);
    cmd.args(&spec.args)
        .current_dir(plugin_root)
        .env_clear()
        .envs(&scrubbed)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd.spawn().map_err(|e| {
        PluginError::Worker(format!("failed to spawn worker '{}': {e}", spec.command))
    })?;

    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    let mut line = serde_json::to_vec(&req)?;
    line.push(b'\n');

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&line);
        let _ = stdin.flush();
    }

    let Some(stdout) = child.stdout.take() else {
        cleanup_child_pgid(&mut child);
        return Err(PluginError::Worker("worker stdout unavailable".into()));
    };

    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        let res = reader
            .by_ref()
            .take((MAX_WORKER_LINE_BYTES as u64) + 1)
            .read_until(b'\n', &mut buf);
        match res {
            Ok(0) => {
                let _ = tx.send(Err("worker exited without JSON-RPC response".into()));
            }
            Ok(_) if buf.len() > MAX_WORKER_LINE_BYTES => {
                let _ = tx.send(Err("worker response exceeded 1 MiB cap".into()));
            }
            Ok(_) => match String::from_utf8(buf) {
                Ok(s) => {
                    let _ = tx.send(Ok(s));
                }
                Err(_) => {
                    let _ = tx.send(Err("worker response was not valid UTF-8".into()));
                }
            },
            Err(e) => {
                let _ = tx.send(Err(format!("worker stdout read error: {e}")));
            }
        }
    });

    let wait = deadline.saturating_duration_since(Instant::now());
    let resp_line = match rx.recv_timeout(wait) {
        Ok(Ok(s)) => {
            cleanup_child_pgid(&mut child);
            s
        }
        Ok(Err(e)) => {
            cleanup_child_pgid(&mut child);
            return Err(PluginError::Worker(e));
        }
        Err(_) => {
            cleanup_child_pgid(&mut child);
            return Err(PluginError::Worker(format!(
                "worker timed out after {}ms (PGID killed)",
                budget.as_millis()
            )));
        }
    };

    let val: Value = serde_json::from_str(resp_line.trim())
        .map_err(|e| PluginError::Worker(format!("invalid worker JSON-RPC response: {e}")))?;
    if let Some(err) = val.get("error") {
        return Err(PluginError::Worker(format!("worker RPC error: {err}")));
    }
    let result = val.get("result").cloned().unwrap_or(Value::Null);
    let allow = result.get("allow").and_then(Value::as_bool).unwrap_or(true);
    let reason = result
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_string);
    let modified_payload = result.get("payload").cloned();
    Ok(WorkerRpcResponse {
        allow,
        reason,
        modified_payload,
        raw_result: result,
    })
}
