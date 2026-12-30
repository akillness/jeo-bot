//! TrustedWorker JSON-RPC 2.0 stdio runner with:
//! - strict allowlisted env scrubbing ALL host API keys/tokens/secrets (`vars_os`, zero panic)
//! - shared global bounded concurrency slot pool (`PLUGIN_WORKER_MAX_ACTIVE = 5`)
//! - POSIX PGID isolation (`process_group(0)`)
//! - deadline started before stdin write + non-blocking stdin thread
//! - clean PGID kill polling `-pgid` liveness (`SIGTERM` -> poll `-pgid` -> `SIGKILL -pgid`)
//! - strict JSON-RPC 2.0 response validation (`jsonrpc == "2.0"`, `id == 1`, bool `result.allow`)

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
use std::sync::{mpsc, Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const WORKER_ENV_BASE_ALLOW: &[&str] =
    &["PATH", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TZ", "TMPDIR"];
const MAX_WORKER_LINE_BYTES: usize = 1024 * 1024;

pub fn is_secret_like_env_key(key: &str) -> bool {
    let u = key.to_ascii_uppercase();
    is_forbidden_env_key(key)
        || u.starts_with("LD_")
        || u.starts_with("DYLD_")
        || u.starts_with("JEO_BOT")
        || u.starts_with("JEO_CONFIG")
        || u.starts_with("HARNESS_")
        || u.starts_with("AWS_")
        || u.starts_with("GCP_")
        || u.starts_with("AZURE_")
        || u.starts_with("OPENAI_")
        || u.starts_with("ANTHROPIC_")
        || u.starts_with("GEMINI_")
        || u.starts_with("GOOGLE_")
        || u.starts_with("OPENROUTER_")
        || u.starts_with("DEEPSEEK_")
        || u.starts_with("GITHUB_")
        || u.starts_with("GH_")
        || u.starts_with("GITLAB_")
        || u.starts_with("STRIPE_")
        || u.starts_with("SLACK_")
        || u.starts_with("DISCORD_")
        || u.starts_with("LINEAR_")
        || u.starts_with("TELEGRAM_")
        || u.starts_with("SSH_")
        || u.starts_with("NPM_")
        || u.starts_with("PYPI_")
        || u.starts_with("PG")
        || u.starts_with("MYSQL_")
        || u.starts_with("DATABASE_")
        || u.starts_with("REDIS_")
        || u.starts_with("MONGO_")
        || u.starts_with("POSTGRES_")
        || matches!(
            u.as_str(),
            "DATABASE_URL"
                | "REDIS_URL"
                | "MONGO_URL"
                | "PGPASSWORD"
                | "MYSQL_PWD"
                | "GH_PAT"
                | "GH_TOKEN"
                | "STRIPE_SK"
                | "NPM_TOKEN"
                | "PYPI_TOKEN"
                | "SSH_AUTH_SOCK"
                | "API_KEY"
                | "SECRET"
                | "TOKEN"
                | "PASSWORD"
                | "PASSWD"
                | "CREDENTIALS"
        )
        || [
            "_TOKEN",
            "_API_KEY",
            "_SECRET",
            "_PASSWORD",
            "_PASSWD",
            "_PWD",
            "_KEY",
            "_PAT",
            "_SK",
            "_CREDENTIAL",
            "_CREDENTIALS",
            "_AUTH",
            "_DSN",
            "_CONNECTION_STRING",
            "PRIVATE_KEY",
            "SECRET_",
            "TOKEN_",
        ]
        .iter()
        .any(|pat| u.contains(pat))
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

/// Shared process-wide concurrency slot pool enforced across all `PluginHost` instances.
pub fn global_worker_slot_pool() -> &'static WorkerSlotPool {
    static GLOBAL_POOL: OnceLock<WorkerSlotPool> = OnceLock::new();
    GLOBAL_POOL.get_or_init(WorkerSlotPool::new)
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

fn kill_bin_path() -> &'static str {
    if Path::new("/bin/kill").is_file() {
        "/bin/kill"
    } else {
        "kill"
    }
}

fn kill_pgid_safe(pgid: u32, signal: &str) {
    #[cfg(unix)]
    {
        if pgid <= 1 || pgid > i32::MAX as u32 {
            return;
        }
        let neg = format!("-{pgid}");
        let _ = Command::new(kill_bin_path())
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

fn pgid_is_alive(pgid: u32) -> bool {
    #[cfg(unix)]
    {
        if pgid <= 1 || pgid > i32::MAX as u32 {
            return false;
        }
        let neg = format!("-{pgid}");
        Command::new(kill_bin_path())
            .env("LC_ALL", "C")
            .args(["-0", "--", &neg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = pgid;
        false
    }
}

fn cleanup_child_pgid(child: &mut Child) {
    let pid = child.id();
    kill_pgid_safe(pid, "TERM");
    let mut leader_exited = false;
    for _ in 0..5 {
        if !leader_exited {
            if let Ok(Some(_)) = child.try_wait() {
                leader_exited = true;
            }
        }
        if leader_exited && !pgid_is_alive(pid) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    // Always SIGKILL the entire process group even if the leader already exited so
    // TERM-ignoring grandchildren cannot survive past the timeout budget.
    kill_pgid_safe(pid, "KILL");
    let _ = child.kill();
    let _ = child.wait();
    // Brief reap check so -pgid kill propagates cleanly.
    for _ in 0..3 {
        if !pgid_is_alive(pid) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn validate_worker_rpc_envelope(
    val: &Value,
    expected_id: u64,
) -> Result<WorkerRpcResponse, PluginError> {
    let obj = val
        .as_object()
        .ok_or_else(|| PluginError::Worker("worker JSON-RPC response must be an object".into()))?;
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(PluginError::Worker(
            "worker JSON-RPC response missing jsonrpc '2.0'".into(),
        ));
    }
    if obj.get("id").and_then(Value::as_u64) != Some(expected_id) {
        return Err(PluginError::Worker(format!(
            "worker JSON-RPC response id mismatch (expected {expected_id})"
        )));
    }
    if let Some(err) = obj.get("error").filter(|v| !v.is_null()) {
        return Err(PluginError::Worker(format!("worker RPC error: {err}")));
    }
    let result = obj
        .get("result")
        .filter(|v| v.is_object())
        .cloned()
        .ok_or_else(|| {
            PluginError::Worker("worker JSON-RPC response missing object 'result'".into())
        })?;
    let allow = result
        .get("allow")
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            PluginError::Worker("worker JSON-RPC result missing strict boolean 'allow'".into())
        })?;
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

pub fn invoke_trusted_worker_rpc(
    pool: &WorkerSlotPool,
    plugin_root: &Path,
    spec: &PluginWorkerSpec,
    method: &str,
    params: &Value,
    timeout: Duration,
) -> Result<WorkerRpcResponse, PluginError> {
    let default_home = jeo_bot_store::BotHome::resolve_default();
    invoke_trusted_worker_rpc_with_context(
        pool,
        &default_home,
        plugin_root,
        spec,
        method,
        params,
        None,
        None,
        timeout,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn invoke_trusted_worker_rpc_with_context(
    pool: &WorkerSlotPool,
    jeo_home: &Path,
    plugin_root: &Path,
    spec: &PluginWorkerSpec,
    method: &str,
    params: &Value,
    bot_slug: Option<&str>,
    space_slug: Option<&str>,
    timeout: Duration,
) -> Result<WorkerRpcResponse, PluginError> {
    let _slot = pool.try_acquire()?;
    let budget = timeout.min(Duration::from_millis(PLUGIN_HOOK_TIMEOUT_MS));
    // M1: Start wall-clock deadline BEFORE spawning or writing stdin.
    let deadline = Instant::now() + budget;

    // L8: Use vars_os() so non-UTF-8 environment variables can never panic.
    let base_env: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    let scrubbed = build_worker_scrubbed_env(&base_env, &spec.env_allow);

    let cmd_path = if spec.command.contains('/')
        || spec.command.contains('.')
        || plugin_root.join(&spec.command).is_file()
    {
        plugin_root.join(&spec.command)
    } else {
        std::path::PathBuf::from(&spec.command)
    };

    let space_sb = jeo_bot_store::resolve_sandbox_mode_for_workspace(
        jeo_home,
        &[plugin_root],
        bot_slug,
        space_slug,
    )
    .map_err(|e| PluginError::Worker(e.to_string()))?;
    let (sb_mode, sb_egress) = jeo_bot_store::resolve_effective_sandbox_config(space_sb)
        .map_err(|e| PluginError::Worker(e.to_string()))?;
    let prog_s = cmd_path.to_string_lossy().to_string();
    let prepared = jeo_bot_store::prepare_sandboxed_command(
        sb_mode,
        sb_egress,
        plugin_root,
        jeo_home,
        &[],
        &[],
        &prog_s,
        &spec.args,
        &scrubbed,
    )
    .map_err(|e| PluginError::Worker(e.to_string()))?;
    let _sb_temp_guard = prepared.temp_dir_guard;

    let mut cmd = Command::new(&prepared.program);
    cmd.args(&prepared.args)
        .current_dir(plugin_root)
        .env_clear()
        .envs(&prepared.env)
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

    let req_id: u64 = 1;
    let req = json!({
        "jsonrpc": "2.0",
        "id": req_id,
        "method": method,
        "params": params,
    });
    let mut line = serde_json::to_vec(&req)?;
    line.push(b'\n');

    // M1: Write request on a dedicated background thread so a full pipe / hung worker
    // can never stall past the wall-clock deadline.
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let _ = stdin.write_all(&line);
            let _ = stdin.flush();
        });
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
    validate_worker_rpc_envelope(&val, req_id)
}
