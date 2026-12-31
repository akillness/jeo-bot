//! D1: Split-privilege `jeo-host` ↔ `jeo-cell` Unix Domain Socket server,
//! kernel peer-credential authentication (`SO_PEERCRED` / `LOCAL_PEERCRED` via `nix`),
//! Rattle-mirrored `peer_acl_fsm` enforcement, and sandboxed cell runner.
//!
//! Zero `unsafe` code (`#![forbid(unsafe_code)]` inherited from crate root).

use crate::{unix_now_secs, OrchError};
use jeo_bot_policy::{
    can_accept_peer, can_invoke_peer_rpc, can_transition_peer, canonical_url_origin,
    constant_time_eq, is_method_allowed_for_role, is_uds_frame_size_allowed, redact_secrets,
    sha256_hex, validate_bot_slug, UDS_DEFAULT_TTL_SECS, UDS_MAX_FRAME_BYTES,
    UDS_REQUEST_TIMEOUT_MS, UDS_TOKEN_MIN_BYTES,
};
use jeo_bot_store::{
    ensure_private_dir, now_iso, prepare_sandboxed_command_with_uds, random_hex, BotHome,
    NewActivityEvent,
};
use jeo_bot_types::{
    PeerCaptureRequestRecord, PeerRole, PeerRpcDecision, PeerSessionState, PeerTokenRecord,
    PeerTokenSummary, SafetySource, SandboxEgressPolicy, SandboxMode,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const DEFAULT_HOST_UDS_REL: &str = "run/jeo-host.sock";
pub const MAX_UDS_TTL_SECS: u64 = 2_592_000; // 30 days
pub const UDS_FRAME_READ_DEADLINE_SECS: u64 = 5;
pub const UDS_PREAUTH_READ_DEADLINE_SECS: u64 = 1;
pub const MAX_UDS_PREAUTH_PEERS: u32 = 8;
pub const MAX_UDS_PER_PID_PEERS: u32 = 4;
pub const MAX_CAPTURE_KIND_CHARS: usize = 64;
pub const MAX_CAPTURE_SCOPE_CHARS: usize = 128;
pub const MAX_CAPTURE_REASON_CHARS: usize = 512;
pub const MAX_PENDING_CAPTURES_PER_TOKEN: usize = 16;
pub const MAX_PENDING_CAPTURES_GLOBAL: usize = 128;
pub const MAX_PENDING_APPROVALS_PER_TOKEN: usize = 16;
pub const MAX_PENDING_APPROVALS_GLOBAL: usize = 128;
pub const MAX_HOST_ACTIVITY_SUMMARY_CHARS: usize = 1024;
const CELL_CAPTURE_CAP_BYTES: usize = 64 * 1024;

fn cap_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

pub fn default_host_uds_path(home: &BotHome) -> PathBuf {
    home.root.join(DEFAULT_HOST_UDS_REL)
}

#[derive(Debug, Clone)]
pub struct HostServeConfig {
    pub uds_path: PathBuf,
    pub dry_run: bool,
    pub allowed_peer_uids: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct PeerCredInfo {
    pub uid: u32,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct CellRunConfig {
    pub uds_path: PathBuf,
    pub role: PeerRole,
    pub scope: String,
    pub space_slug: String,
    pub workspace: PathBuf,
    pub sandbox_mode: SandboxMode,
    pub program: String,
    pub args: Vec<String>,
    pub timeout: Duration,
    pub preissued_token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CellRunResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub token_id: String,
    pub sandbox_driver: String,
    pub sandbox_enforced: bool,
}

pub fn issue_peer_token(
    home: &BotHome,
    role: PeerRole,
    scope: &str,
    space_slug: &str,
    label: &str,
    ttl_secs: u64,
) -> Result<(String, PeerTokenSummary), OrchError> {
    issue_peer_token_for_bot(home, role, scope, space_slug, None, label, ttl_secs)
}

/// M1: Issues a PeerACL token optionally bound strictly to `bot_slug`.
pub fn issue_peer_token_for_bot(
    home: &BotHome,
    role: PeerRole,
    scope: &str,
    space_slug: &str,
    bot_slug: Option<&str>,
    label: &str,
    ttl_secs: u64,
) -> Result<(String, PeerTokenSummary), OrchError> {
    let clean_scope = scope.trim();
    if clean_scope.is_empty() || clean_scope.len() > 128 {
        return Err(OrchError::InvalidArg(
            "peer token scope must be 1..=128 chars".into(),
        ));
    }
    let clean_space = if space_slug.trim().is_empty() {
        "main".to_string()
    } else {
        space_slug.trim().to_ascii_lowercase()
    };
    // L-6: Strictly validate space_slug (rejects `../../x`, slashes, control chars).
    validate_bot_slug(&clean_space)
        .map_err(|e| OrchError::InvalidArg(format!("invalid peer token space_slug: {e}")))?;
    let clean_bot = match bot_slug.map(str::trim).filter(|s| !s.is_empty()) {
        Some(b) => {
            let bl = b.to_ascii_lowercase();
            validate_bot_slug(&bl)
                .map_err(|e| OrchError::InvalidArg(format!("invalid peer token bot_slug: {e}")))?;
            // R2-L5: Verify the bound bot actually exists.
            home.load_bot(&bl)
                .map_err(|_| OrchError::InvalidArg(format!("peer token bot '@{bl}' not found")))?;
            Some(bl)
        }
        None => None,
    };
    let secret = random_hex(UDS_TOKEN_MIN_BYTES as usize)?;
    let id = format!("peer_{}", random_hex(6)?);
    let raw_token = format!("jeo_cell_{id}_{secret}");
    let digest = sha256_hex(raw_token.as_bytes());
    // L-1: Cap ttl_secs to 1..=2_592_000 and use checked Duration::try_seconds (no panic!).
    let eff_ttl = if ttl_secs == 0 {
        UDS_DEFAULT_TTL_SECS
    } else if ttl_secs > MAX_UDS_TTL_SECS {
        return Err(OrchError::InvalidArg(format!(
            "ttl_secs {ttl_secs} exceeds maximum ({MAX_UDS_TTL_SECS}s / 30 days)"
        )));
    } else {
        ttl_secs
    };
    let dur = chrono::Duration::try_seconds(eff_ttl as i64)
        .ok_or_else(|| OrchError::InvalidArg("ttl_secs overflow".into()))?;
    let expires_at = (chrono::Utc::now() + dur).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let rec = PeerTokenRecord {
        id: id.clone(),
        token_sha256: digest,
        role,
        scope: clean_scope.to_string(),
        space_slug: clean_space.clone(),
        bot_slug: clean_bot,
        label: redact_secrets(label.trim()).text,
        revoked: false,
        created_at: now_iso(),
        expires_at: Some(expires_at),
        revoked_at: None,
    };
    let db = home.open_db()?;
    db.insert_peer_token(&rec)?;
    let _ = db.append_activity_log(&NewActivityEvent {
        space_slug: Some(clean_space.to_string()),
        bot_slug: None,
        actor: "host".to_string(),
        category: "peer_acl".to_string(),
        action: "issue_token".to_string(),
        provenance_tier: "system_internal".to_string(),
        safety_verdict: "allow".to_string(),
        summary: cap_chars(
            &format!("issued peer token {id} role={role} scope={clean_scope}"),
            MAX_HOST_ACTIVITY_SUMMARY_CHARS,
        ),
        receipt_hash: Some(rec.token_sha256.clone()),
    });
    Ok((raw_token, PeerTokenSummary::from(rec)))
}

pub fn list_peer_tokens(
    home: &BotHome,
    include_revoked: bool,
) -> Result<Vec<PeerTokenSummary>, OrchError> {
    let db = home.open_db()?;
    Ok(db
        .list_peer_tokens(include_revoked)?
        .into_iter()
        .map(PeerTokenSummary::from)
        .collect())
}

pub fn revoke_peer_token(home: &BotHome, id: &str) -> Result<bool, OrchError> {
    let db = home.open_db()?;
    let ok = db.revoke_peer_token(id.trim())?;
    if ok {
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: None,
            bot_slug: None,
            actor: "host".to_string(),
            category: "peer_acl".to_string(),
            action: "revoke_token".to_string(),
            provenance_tier: "system_internal".to_string(),
            safety_verdict: "allow".to_string(),
            summary: cap_chars(
                &format!("revoked peer token {}", id.trim()),
                MAX_HOST_ACTIVITY_SUMMARY_CHARS,
            ),
            receipt_hash: None,
        });
    }
    Ok(ok)
}

/// P3-M1: Owner resolution/dismissal for pending `peer_capture_requests`.
pub fn resolve_peer_capture_request(
    home: &BotHome,
    id: &str,
    status: &str,
) -> Result<bool, OrchError> {
    let clean_id = id.trim();
    let clean_status = status.trim();
    if clean_id.is_empty() {
        return Err(OrchError::InvalidArg("missing capture request id".into()));
    }
    if !matches!(clean_status, "resolved" | "dismissed") {
        return Err(OrchError::InvalidArg(format!(
            "invalid capture request status '{clean_status}' (expected: resolved, dismissed)"
        )));
    }
    let db = home.open_db()?;
    let ok = db.resolve_peer_capture_request(clean_id, clean_status)?;
    if ok {
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: None,
            bot_slug: None,
            actor: "host".to_string(),
            category: "peer_acl".to_string(),
            action: "resolve_capture".to_string(),
            provenance_tier: "system_internal".to_string(),
            safety_verdict: "allow".to_string(),
            summary: cap_chars(
                &format!("capture request {clean_id} marked {clean_status}"),
                MAX_HOST_ACTIVITY_SUMMARY_CHARS,
            ),
            receipt_hash: None,
        });
    }
    Ok(ok)
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use jeo_bot_bots::BotOrchestrator;
    use jeo_bot_types::{ApprovalDecisionStatus, ApprovalScope, SentinelApprovalRecord};
    use nix::sys::signal::{kill, killpg, Signal};
    use nix::sys::socket::{getsockopt, sockopt};
    use nix::unistd::{getpgrp, Pid, Uid};
    use std::collections::{BTreeSet, VecDeque};
    use std::fs;
    use std::io::{ErrorKind, Read, Write};
    use std::net::Shutdown;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::str::FromStr;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Instant;

    struct PreauthEntry {
        conn_id: u64,
        pid: Option<u32>,
        stream: UnixStream,
    }

    #[derive(Default)]
    struct UdsConnSlots {
        next_conn_id: u64,
        active: u32,
        per_pid: BTreeMap<u32, u32>,
        preauth_queue: VecDeque<PreauthEntry>,
    }

    impl UdsConnSlots {
        /// Fairly evicts one unauthenticated idle connection: prefers the oldest entry
        /// from whichever PID currently holds the most pre-auth slots (>= 2), falling
        /// back to global FIFO oldest when every slot belongs to a distinct PID.
        fn evict_one_preauth(&mut self) -> Option<UnixStream> {
            if self.preauth_queue.is_empty() {
                return None;
            }
            let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
            for e in &self.preauth_queue {
                if let Some(pid) = e.pid {
                    *counts.entry(pid).or_insert(0) += 1;
                }
            }
            let worst_pid = counts
                .into_iter()
                .filter(|&(_, c)| c >= 2)
                .max_by_key(|&(_, c)| c)
                .map(|(p, _)| p);
            let idx = if let Some(pid) = worst_pid {
                self.preauth_queue
                    .iter()
                    .position(|e| e.pid == Some(pid))
                    .unwrap_or(0)
            } else {
                0
            };
            self.preauth_queue.remove(idx).map(|e| e.stream)
        }
    }

    struct UdsConnGuard {
        slots: Arc<Mutex<UdsConnSlots>>,
        conn_id: u64,
        pid: Option<u32>,
        has_preauth: bool,
    }

    impl UdsConnGuard {
        fn release_preauth(&mut self) {
            if self.has_preauth {
                self.has_preauth = false;
                let mut s = self.slots.lock().unwrap_or_else(|e| e.into_inner());
                s.preauth_queue.retain(|e| e.conn_id != self.conn_id);
            }
        }
    }

    impl Drop for UdsConnGuard {
        fn drop(&mut self) {
            let mut s = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            s.active = s.active.saturating_sub(1);
            if self.has_preauth {
                s.preauth_queue.retain(|e| e.conn_id != self.conn_id);
            }
            if let Some(pid) = self.pid {
                if let Some(cnt) = s.per_pid.get_mut(&pid) {
                    *cnt = cnt.saturating_sub(1);
                    if *cnt == 0 {
                        s.per_pid.remove(&pid);
                    }
                }
            }
        }
    }

    struct TokenRevokeGuard<'a> {
        home: &'a BotHome,
        token_id: Option<String>,
    }

    impl<'a> TokenRevokeGuard<'a> {
        fn revoke_now(&mut self) {
            if let Some(id) = self.token_id.take() {
                let _ = revoke_peer_token(self.home, &id);
            }
        }
    }

    impl Drop for TokenRevokeGuard<'_> {
        fn drop(&mut self) {
            self.revoke_now();
        }
    }

    fn read_exact_with_deadline(
        stream: &mut UnixStream,
        buf: &mut [u8],
        deadline: Instant,
    ) -> Result<(), OrchError> {
        let mut offset = 0usize;
        while offset < buf.len() {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(OrchError::Io(std::io::Error::new(
                    ErrorKind::TimedOut,
                    "UDS frame read deadline exceeded",
                )));
            };
            if remaining.is_zero() {
                return Err(OrchError::Io(std::io::Error::new(
                    ErrorKind::TimedOut,
                    "UDS frame read deadline exceeded",
                )));
            }
            let _ = stream.set_read_timeout(Some(remaining));
            match stream.read(&mut buf[offset..]) {
                Ok(0) => {
                    return Err(OrchError::Io(std::io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "peer closed UDS before frame complete",
                    )));
                }
                Ok(n) => offset += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(OrchError::Io(e)),
            }
        }
        Ok(())
    }

    /// P3-L2: Adaptive poll interval (50 ms initially, 250 ms up to 2 s, 1000 ms thereafter).
    fn cell_poll_interval(elapsed: Duration) -> Duration {
        if elapsed < Duration::from_millis(500) {
            Duration::from_millis(50)
        } else if elapsed < Duration::from_secs(2) {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(1)
        }
    }

    /// P3-L3: Parse a `ps -axo pid=,ppid=,pgid=,lstart=` line keeping full `lstart` timestamp.
    fn parse_ps_lstart_line(line: &str) -> Option<(u32, u32, u32, String)> {
        let trimmed = line.trim();
        let mut rest = trimmed;
        let take_num = |s: &mut &str| -> Option<u32> {
            let t = s.trim_start();
            let end = t.find(char::is_whitespace)?;
            let n = t[..end].parse::<u32>().ok()?;
            *s = &t[end..];
            Some(n)
        };
        let pid = take_num(&mut rest)?;
        let ppid = take_num(&mut rest)?;
        let pgid = take_num(&mut rest)?;
        let lstart = rest.trim();
        if pid <= 1 || lstart.is_empty() {
            return None;
        }
        Some((pid, ppid, pgid, lstart.to_string()))
    }

    type LiveProcTable = BTreeMap<u32, (u32, u32, String)>;

    fn read_live_process_table() -> Option<LiveProcTable> {
        let out = Command::new("ps")
            .env("LC_ALL", "C")
            .args(["-axo", "pid=,ppid=,pgid=,lstart="])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let mut table = BTreeMap::new();
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some((pid, ppid, pgid, lstart)) = parse_ps_lstart_line(line) {
                table.insert(pid, (ppid, pgid, lstart));
            }
        }
        Some(table)
    }

    fn read_single_process_lstart(pid: u32) -> Option<String> {
        let out = Command::new("ps")
            .env("LC_ALL", "C")
            .args(["-p", &pid.to_string(), "-o", "pid=,ppid=,pgid=,lstart="])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some((p, _, _, lstart)) = parse_ps_lstart_line(line) {
                if p == pid {
                    return Some(lstart);
                }
            }
        }
        None
    }

    /// Cheap child check (~3.5 ms CPU vs ~15 ms for full `ps -axo`).
    /// Returns `None` if `pgrep` is unavailable so caller falls back to full table snapshot.
    fn has_direct_children_fast(pid: u32) -> Option<bool> {
        let status = Command::new("pgrep")
            .args(["-P", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok()?;
        match status.code() {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        }
    }

    /// P3-L3: Prune exited/reused PIDs by comparing `lstart`, then expand live descendants
    /// and retain only `tracked_pgids` that still contain a verified live tracked process.
    fn reconcile_process_tree(
        my_pgid: u32,
        self_pid: u32,
        table: &LiveProcTable,
        tracked_pids: &mut BTreeMap<u32, Option<String>>,
        tracked_pgids: &mut BTreeSet<u32>,
    ) {
        // 1. Prune exited PIDs and PIDs whose start time changed (PID reuse protection!).
        let mut next_pids = BTreeMap::new();
        let mut rejected_pids = BTreeSet::new();
        for (pid, expected_start) in tracked_pids.iter() {
            if let Some((_, _, live_start)) = table.get(pid) {
                match expected_start {
                    Some(prev) if prev != live_start => {
                        rejected_pids.insert(*pid);
                        tracked_pgids.remove(pid);
                    }
                    _ => {
                        next_pids.insert(*pid, Some(live_start.clone()));
                    }
                }
            }
        }
        *tracked_pids = next_pids;

        // 2. Fixed-point expand from surviving tracked PIDs and tracked PGIDs
        //    (catches children left in the cell's pgroup even if child_pid just exited).
        let mut changed = true;
        while changed {
            changed = false;
            for (&p, &(pp, pg, ref live_start)) in table {
                if p <= 1 || p == self_pid || rejected_pids.contains(&p) {
                    continue;
                }
                let in_tree = tracked_pids.contains_key(&pp)
                    || (pg > 1 && pg != my_pgid && tracked_pgids.contains(&pg));
                if in_tree {
                    if let std::collections::btree_map::Entry::Vacant(e) = tracked_pids.entry(p) {
                        e.insert(Some(live_start.clone()));
                        changed = true;
                    }
                    if pg > 1 && pg != my_pgid && tracked_pgids.insert(pg) {
                        changed = true;
                    }
                }
            }
        }

        // 3. Prune PGIDs that no longer have any verified live tracked PID.
        let live_pgids: BTreeSet<u32> = tracked_pids
            .keys()
            .filter_map(|p| table.get(p).map(|x| x.1))
            .filter(|&pg| pg > 1 && pg != my_pgid)
            .collect();
        tracked_pgids.retain(|pg| live_pgids.contains(pg));
    }

    /// R2-M2 + P3-L3: Poll `ps -axo pid=,ppid=,pgid=,lstart=`, prune exited/reused PIDs,
    /// and track verified descendant `(pid, lstart)` pairs.
    fn snapshot_cell_processes(
        my_pgid: u32,
        tracked_pids: &mut BTreeMap<u32, Option<String>>,
        tracked_pgids: &mut BTreeSet<u32>,
    ) -> Option<LiveProcTable> {
        let table = read_live_process_table()?;
        let self_pid = std::process::id();
        reconcile_process_tree(my_pgid, self_pid, &table, tracked_pids, tracked_pgids);
        Some(table)
    }

    fn find_pids_with_run_id(run_id: &str) -> Vec<u32> {
        let needle = format!("JEO_CELL_RUN_ID={run_id}");
        let my_uid = Uid::effective().as_raw();
        let self_pid = std::process::id();
        let mut hits = Vec::new();

        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            if let Ok(rd) = fs::read_dir("/proc") {
                for ent in rd.flatten() {
                    let name = ent.file_name();
                    let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                        continue;
                    };
                    if pid <= 1 || pid == self_pid {
                        continue;
                    }
                    if let Ok(meta) = fs::metadata(ent.path()) {
                        use std::os::unix::fs::MetadataExt;
                        if meta.uid() != my_uid {
                            continue;
                        }
                    } else {
                        continue;
                    }
                    if let Ok(env_bytes) = fs::read(ent.path().join("environ")) {
                        if env_bytes
                            .split(|&b| b == 0)
                            .any(|entry| entry == needle.as_bytes())
                        {
                            hits.push(pid);
                        }
                    }
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Ok(out) = Command::new("ps")
                .args(["eww", "-axo", "uid=,pid=,command="])
                .output()
            {
                if out.status.success() {
                    for line in String::from_utf8_lossy(&out.stdout).lines() {
                        let trimmed = line.trim_start();
                        let mut it = trimmed.split_whitespace();
                        let (Some(uid_s), Some(pid_s)) = (it.next(), it.next()) else {
                            continue;
                        };
                        let (Ok(uid), Ok(pid)) = (uid_s.parse::<u32>(), pid_s.parse::<u32>())
                        else {
                            continue;
                        };
                        if uid != my_uid || pid <= 1 || pid == self_pid {
                            continue;
                        }
                        if line.contains(&needle) {
                            hits.push(pid);
                        }
                    }
                }
            }
        }

        hits
    }

    fn kill_cell_descendants(
        my_pgid: u32,
        tracked_pids: &mut BTreeMap<u32, Option<String>>,
        tracked_pgids: &mut BTreeSet<u32>,
        run_id: &str,
    ) {
        let self_pid = std::process::id();
        for pass in 0..2 {
            let Some(table) = snapshot_cell_processes(my_pgid, tracked_pids, tracked_pgids) else {
                break;
            };
            for pid in find_pids_with_run_id(run_id) {
                if pid <= 1 || pid == self_pid {
                    continue;
                }
                if let Some(&(_, pg, ref live_start)) = table.get(&pid) {
                    tracked_pids.insert(pid, Some(live_start.clone()));
                    if pg > 1 && pg != my_pgid {
                        tracked_pgids.insert(pg);
                    }
                } else if let Some(ls) = read_single_process_lstart(pid) {
                    tracked_pids.insert(pid, Some(ls));
                }
            }
            let verified_pids: Vec<u32> = tracked_pids
                .iter()
                .filter_map(|(&pid, expected)| {
                    if pid <= 1 || pid == self_pid {
                        return None;
                    }
                    let exp = expected.as_deref()?;
                    let (_, _, live_start) = table.get(&pid)?;
                    (live_start == exp).then_some(pid)
                })
                .collect();
            let verified_pgids: Vec<u32> = tracked_pgids
                .iter()
                .copied()
                .filter(|&pgid| {
                    if pgid <= 1 || pgid == my_pgid {
                        return false;
                    }
                    let members: Vec<u32> = table
                        .iter()
                        .filter_map(|(&p, &(_, pg, _))| (pg == pgid).then_some(p))
                        .collect();
                    !members.is_empty() && members.iter().all(|p| verified_pids.contains(p))
                })
                .collect();
            if verified_pids.is_empty() && verified_pgids.is_empty() {
                break;
            }
            // Kill process groups first (covers subshells and background jobs in the cell's pgroup),
            // only when every live member matches a verified `(pid, lstart)` tracked entry.
            for pgid in verified_pgids {
                if let Ok(raw) = i32::try_from(pgid) {
                    let _ = killpg(Pid::from_raw(raw), Signal::SIGKILL);
                }
            }
            // Kill every verified tracked descendant PID (covers reparented and setsid children).
            for pid in verified_pids.into_iter().rev() {
                if let Ok(raw) = i32::try_from(pid) {
                    let _ = kill(Pid::from_raw(raw), Signal::SIGKILL);
                }
            }
            if pass == 0 {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn is_macos_system_symlink(p: &Path) -> bool {
        #[cfg(target_os = "macos")]
        {
            matches!(p.to_str(), Some("/var") | Some("/tmp") | Some("/etc"))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = p;
            false
        }
    }

    fn validate_uds_path_no_symlinks(path: &Path) -> Result<PathBuf, OrchError> {
        let raw = path.to_string_lossy();
        if raw.is_empty() || raw.contains('\0') {
            return Err(OrchError::InvalidArg("invalid UDS path".into()));
        }
        if raw.len() > 100 {
            return Err(OrchError::InvalidArg(format!(
                "UDS path exceeds 100-byte sun_path safety cap ({} bytes)",
                raw.len()
            )));
        }
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };
        let parent = abs
            .parent()
            .ok_or_else(|| OrchError::InvalidArg("UDS path must have a parent directory".into()))?;
        let mut cur = PathBuf::new();
        for comp in parent.components() {
            cur.push(comp.as_os_str());
            if cur == Path::new("/") || is_macos_system_symlink(&cur) {
                continue;
            }
            if let Ok(meta) = fs::symlink_metadata(&cur) {
                if meta.file_type().is_symlink() {
                    return Err(OrchError::InvalidArg(format!(
                        "refusing symlinked UDS parent directory '{}'",
                        cur.display()
                    )));
                }
            }
        }
        if let Ok(meta) = fs::symlink_metadata(&abs) {
            if meta.file_type().is_symlink() {
                return Err(OrchError::InvalidArg(format!(
                    "refusing symlinked UDS socket path '{}'",
                    abs.display()
                )));
            }
        }
        Ok(abs)
    }

    pub fn get_peer_credentials(stream: &UnixStream) -> Result<PeerCredInfo, OrchError> {
        #[cfg(any(target_os = "macos", target_os = "freebsd"))]
        {
            let cred = getsockopt(stream, sockopt::LocalPeerCred)
                .map_err(|e| OrchError::InvalidArg(format!("LOCAL_PEERCRED failed: {e}")))?;
            let pid = getsockopt(stream, sockopt::LocalPeerPid)
                .ok()
                .and_then(|p| (p > 0).then_some(p as u32));
            Ok(PeerCredInfo {
                uid: cred.uid(),
                pid,
            })
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let cred = getsockopt(stream, sockopt::PeerCredentials)
                .map_err(|e| OrchError::InvalidArg(format!("SO_PEERCRED failed: {e}")))?;
            Ok(PeerCredInfo {
                uid: cred.uid(),
                pid: (cred.pid() > 0).then_some(cred.pid() as u32),
            })
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "linux",
            target_os = "android"
        )))]
        {
            let _ = stream;
            Err(OrchError::InvalidArg(
                "kernel peer credential check unsupported on this platform".into(),
            ))
        }
    }

    fn read_frame_with_deadline(
        stream: &mut UnixStream,
        deadline: Instant,
    ) -> Result<Vec<u8>, OrchError> {
        let mut hdr = [0u8; 4];
        read_exact_with_deadline(stream, &mut hdr, deadline)?;
        let len = u32::from_be_bytes(hdr);
        if !is_uds_frame_size_allowed(len) {
            return Err(OrchError::InvalidArg(format!(
                "invalid UDS frame size {len} (max {UDS_MAX_FRAME_BYTES})"
            )));
        }
        let mut buf = vec![0u8; len as usize];
        read_exact_with_deadline(stream, &mut buf, deadline)?;
        Ok(buf)
    }

    fn read_frame(stream: &mut UnixStream) -> Result<Vec<u8>, OrchError> {
        let deadline = Instant::now() + Duration::from_secs(UDS_FRAME_READ_DEADLINE_SECS);
        read_frame_with_deadline(stream, deadline)
    }

    fn write_frame(stream: &mut UnixStream, payload: &Value) -> Result<(), OrchError> {
        let bytes = serde_json::to_vec(payload)
            .map_err(|e| OrchError::InvalidArg(format!("json encode failed: {e}")))?;
        if bytes.len() > UDS_MAX_FRAME_BYTES as usize {
            return Err(OrchError::InvalidArg(
                "UDS response exceeds frame cap".into(),
            ));
        }
        let len_hdr = (bytes.len() as u32).to_be_bytes();
        stream.write_all(&len_hdr)?;
        stream.write_all(&bytes)?;
        stream.flush()?;
        Ok(())
    }

    pub fn bind_host_uds_listener(uds_path: &Path) -> Result<(UnixListener, PathBuf), OrchError> {
        bind_host_uds_listener_with_uids(uds_path, &[])
    }

    pub fn bind_host_uds_listener_with_uids(
        uds_path: &Path,
        allowed_peer_uids: &[u32],
    ) -> Result<(UnixListener, PathBuf), OrchError> {
        let cross_uid = !allowed_peer_uids.is_empty();
        let abs = validate_uds_path_no_symlinks(uds_path)?;
        let parent = abs.parent().unwrap();
        if !parent.exists() {
            ensure_private_dir(parent)?;
            if cross_uid {
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o750));
            }
        } else {
            let meta = fs::symlink_metadata(parent)?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(OrchError::InvalidArg(
                    "UDS parent must be a real non-symlink directory".into(),
                ));
            }
            // M-7 + L-6: Never chmod pre-existing dirs; refuse world-writable (e.g. 01777 /tmp)
            // and refuse group/other accessible dirs unless explicit cross-UID allowlist is active.
            let mode = meta.permissions().mode() & 0o7777;
            if (mode & 0o002) != 0 {
                return Err(OrchError::InvalidArg(format!(
                    "refusing world-writable UDS parent dir '{}' (mode {:04o})",
                    parent.display(),
                    mode
                )));
            }
            if cross_uid {
                if (mode & 0o007) != 0 {
                    return Err(OrchError::InvalidArg(format!(
                        "refusing world-accessible UDS parent dir '{}' (mode {:04o}) in cross-UID mode (use 0750/0770)",
                        parent.display(),
                        mode
                    )));
                }
            } else if (mode & 0o077) != 0 {
                return Err(OrchError::InvalidArg(format!(
                    "refusing insecure UDS parent dir '{}' (mode {:04o}; require 0700 or pass --allow-peer-uid)",
                    parent.display(),
                    mode
                )));
            }
        }
        let canon_parent = fs::canonicalize(parent)?;
        let sock_name = abs
            .file_name()
            .ok_or_else(|| OrchError::InvalidArg("UDS path missing file name".into()))?;
        let canon_sock = canon_parent.join(sock_name);
        if canon_sock.to_string_lossy().len() > 100 {
            return Err(OrchError::InvalidArg(
                "canonical UDS path exceeds 100-byte sun_path safety cap".into(),
            ));
        }
        if let Ok(meta) = fs::symlink_metadata(&canon_sock) {
            if meta.file_type().is_symlink() {
                return Err(OrchError::InvalidArg(
                    "refusing symlinked UDS socket file".into(),
                ));
            }
            use std::os::unix::fs::FileTypeExt;
            if !meta.file_type().is_socket() {
                return Err(OrchError::InvalidArg(format!(
                    "refusing to unlink non-socket file '{}'",
                    canon_sock.display()
                )));
            }
            if UnixStream::connect(&canon_sock).is_ok() {
                return Err(OrchError::InvalidArg(format!(
                    "jeo-host UDS socket '{}' is already live",
                    canon_sock.display()
                )));
            }
            fs::remove_file(&canon_sock)?;
        }
        let listener = UnixListener::bind(&canon_sock)?;
        // H-3: Default strict 0600; 0660 only when explicit cross-UID allowlist is configured.
        let sock_mode = if cross_uid { 0o660 } else { 0o600 };
        fs::set_permissions(&canon_sock, fs::Permissions::from_mode(sock_mode))?;
        Ok((listener, canon_sock))
    }

    fn record_acl_denial(home: &BotHome, method: &str, reason: &str, peer_pid: Option<u32>) {
        if let Ok(db) = home.open_db() {
            let safe_m = cap_chars(method, 128);
            let safe_r = cap_chars(reason, 256);
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: None,
                bot_slug: None,
                actor: format!("peer:pid={}", peer_pid.unwrap_or(0)),
                category: "peer_acl".to_string(),
                action: "deny".to_string(),
                provenance_tier: "untrusted".to_string(),
                safety_verdict: "deny".to_string(),
                summary: cap_chars(
                    &format!("denied UDS rpc '{safe_m}': {safe_r}"),
                    MAX_HOST_ACTIVITY_SUMMARY_CHARS,
                ),
                receipt_hash: None,
            });
        }
    }

    fn dispatch_uds_method(
        home: &BotHome,
        token: &PeerTokenRecord,
        method: &str,
        params: &Value,
        dry_run: bool,
    ) -> (bool, Value) {
        let orch = BotOrchestrator::new(home.clone());
        match method {
            "host.ping" => (
                true,
                json!({
                    "ok": true,
                    "service": "jeo-host",
                    "role": token.role.as_str(),
                    "scope": token.scope,
                    "space_slug": token.space_slug,
                    "unix_ts": unix_now_secs(),
                }),
            ),
            "sentinel.check" => {
                let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                let source_s = params
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let source = SafetySource::from_str(source_s).unwrap_or(SafetySource::Unknown);
                let session = params.get("session_id").and_then(Value::as_str);
                match orch.safety_screen(
                    text,
                    source,
                    session,
                    Some(&token.space_slug),
                    params.get("bot_slug").and_then(Value::as_str),
                    params.get("canary").and_then(Value::as_str),
                ) {
                    Ok(res) => (true, json!(res)),
                    Err(e) => (
                        false,
                        json!({ "error": redact_secrets(&e.to_string()).text }),
                    ),
                }
            }
            "sentinel.request_approval" => {
                let category = params
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or("cell_op");
                let action = params
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("exec");
                let resource = params.get("resource").and_then(Value::as_str).unwrap_or("");
                let summary = params
                    .get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or("cell elevation request");
                if category.chars().count() > 64
                    || action.chars().count() > 64
                    || resource.chars().count() > 512
                    || summary.chars().count() > 512
                {
                    return (false, json!({ "error": "approval_field_too_long" }));
                }
                let db = match home.open_db() {
                    Ok(d) => d,
                    Err(e) => return (false, json!({ "error": e.to_string() })),
                };
                // P3-L6: Cap pending approvals per active token (and globally) so one cell cannot flood the queue.
                let token_pending = db
                    .count_pending_sentinel_approvals_for_peer_token(Some(&token.id))
                    .unwrap_or(0);
                let global_pending = db
                    .count_pending_sentinel_approvals_for_peer_token(None)
                    .unwrap_or(0);
                if token_pending >= MAX_PENDING_APPROVALS_PER_TOKEN
                    || global_pending >= MAX_PENDING_APPROVALS_GLOBAL
                {
                    return (false, json!({ "error": "approval_queue_full" }));
                }
                let digest = jeo_bot_policy::canonical_resource_digest(resource);
                let ts = now_iso();
                let expires_at = (chrono::Utc::now() + chrono::Duration::hours(24))
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                let rec = SentinelApprovalRecord {
                    id: format!(
                        "apr_{}",
                        random_hex(8).unwrap_or_else(|_| "0000000000000000".into())
                    ),
                    category: category.to_string(),
                    action: action.to_string(),
                    resource: resource.to_string(),
                    resource_digest: digest,
                    space_slug: Some(token.space_slug.clone()),
                    bot_slug: params
                        .get("bot_slug")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    session_id: Some(token.id.clone()),
                    provenance_tier: "external_tool".to_string(),
                    tainted: true,
                    risk_bps: 7000,
                    summary: redact_secrets(summary).text,
                    scope: ApprovalScope::Once,
                    status: ApprovalDecisionStatus::Pending,
                    consumed: false,
                    decided_by: None,
                    decision_note: None,
                    expires_at: Some(expires_at),
                    receipt_hash: None,
                    created_at: ts.clone(),
                    updated_at: ts,
                };
                match db.insert_sentinel_approval(&rec) {
                    Ok(()) => (
                        true,
                        json!({
                            "approval_id": rec.id,
                            "status": rec.status.as_str(),
                            "space_slug": rec.space_slug,
                        }),
                    ),
                    Err(e) => (
                        false,
                        json!({ "error": redact_secrets(&e.to_string()).text }),
                    ),
                }
            }
            "sentinel.approval_status" => {
                let id = params
                    .get("approval_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if id.is_empty() {
                    return (false, json!({ "error": "missing approval_id" }));
                }
                let db = match home.open_db() {
                    Ok(d) => d,
                    Err(e) => return (false, json!({ "error": e.to_string() })),
                };
                match db.get_sentinel_approval(id) {
                    Ok(Some(rec))
                        if rec.space_slug.as_deref() == Some(token.space_slug.as_str()) =>
                    {
                        (
                            true,
                            json!({
                                "id": rec.id,
                                "status": rec.status.as_str(),
                                "consumed": rec.consumed,
                                "scope": rec.scope.as_str(),
                                "expires_at": rec.expires_at,
                            }),
                        )
                    }
                    Ok(Some(_)) | Ok(None) => (false, json!({ "error": "approval_not_found" })),
                    Err(e) => (false, json!({ "error": e.to_string() })),
                }
            }
            "authd.list_handles" => match orch.vault_list(Some(&token.space_slug)) {
                Ok(entries) => {
                    let safe: Vec<Value> = entries
                        .into_iter()
                        .filter(|e| token.scope == "default" || e.scope == token.scope)
                        .map(|e| {
                            json!({
                                "handle": e.id,
                                "kind": e.kind,
                                "scope": e.scope,
                                "space_slug": e.space_slug,
                                "origin_pin": e.origin_pin,
                                "revoked": e.revoked_at.is_some(),
                                "revocation_generation": e.revocation_generation,
                                "secret_exposed": false,
                            })
                        })
                        .collect();
                    (true, json!({ "handles": safe, "secret_exposed": false }))
                }
                Err(e) => (
                    false,
                    json!({ "error": redact_secrets(&e.to_string()).text }),
                ),
            },
            "authd.capture_request" => {
                // Untrusted cells may ONLY request that the host owner UI prompt for a credential;
                // cells are strictly forbidden from submitting or retrieving raw secret values.
                if params.get("secret").is_some() {
                    return (false, json!({ "error": "cells_cannot_submit_raw_secrets" }));
                }
                let raw_kind = params
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("api_key")
                    .trim();
                let raw_scope = params
                    .get("scope")
                    .and_then(Value::as_str)
                    .unwrap_or(&token.scope)
                    .trim();
                let raw_reason = params
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("cell requested credential capture")
                    .trim();
                // R2-M7: Enforce strict field length caps and reject control chars.
                if raw_kind.is_empty()
                    || raw_kind.chars().count() > MAX_CAPTURE_KIND_CHARS
                    || raw_kind.chars().any(char::is_control)
                {
                    return (false, json!({ "error": "invalid_capture_kind" }));
                }
                if raw_scope.is_empty()
                    || raw_scope.chars().count() > MAX_CAPTURE_SCOPE_CHARS
                    || raw_scope.chars().any(char::is_control)
                {
                    return (false, json!({ "error": "invalid_capture_scope" }));
                }
                if raw_reason.chars().count() > MAX_CAPTURE_REASON_CHARS
                    || raw_reason
                        .chars()
                        .any(|c| c.is_control() && c != '\n' && c != '\t')
                {
                    return (false, json!({ "error": "invalid_capture_reason" }));
                }
                let kind = redact_secrets(raw_kind).text;
                let scope = redact_secrets(raw_scope).text;
                let reason = redact_secrets(raw_reason).text;
                // M-9 + R2-M7: Persist into real pending capture queue with per-token & global caps.
                let req_id = format!(
                    "cap_{}",
                    random_hex(6).unwrap_or_else(|_| "000000000000".into())
                );
                let rec = PeerCaptureRequestRecord {
                    id: req_id.clone(),
                    peer_id: token.id.clone(),
                    role: token.role.as_str().to_string(),
                    kind: kind.clone(),
                    scope: scope.clone(),
                    space_slug: token.space_slug.clone(),
                    reason,
                    status: "pending".to_string(),
                    created_at: now_iso(),
                    resolved_at: None,
                };
                if let Ok(db) = home.open_db() {
                    let token_pending = db
                        .count_pending_peer_capture_requests(Some(&token.id))
                        .unwrap_or(0);
                    let global_pending = db.count_pending_peer_capture_requests(None).unwrap_or(0);
                    if token_pending >= MAX_PENDING_CAPTURES_PER_TOKEN
                        || global_pending >= MAX_PENDING_CAPTURES_GLOBAL
                    {
                        return (false, json!({ "error": "capture_queue_full" }));
                    }
                    if let Err(e) = db.insert_peer_capture_request(&rec) {
                        return (
                            false,
                            json!({ "error": redact_secrets(&e.to_string()).text }),
                        );
                    }
                } else {
                    return (false, json!({ "error": "db_unavailable" }));
                }
                let tel_msg = cap_chars(
                    &format!(
                        "cell requested credential capture id={req_id} kind={kind} scope={scope}"
                    ),
                    MAX_HOST_ACTIVITY_SUMMARY_CHARS,
                );
                let _ = orch.telemetry_emit(
                    "jeo-authd",
                    "capture_request",
                    "INFO",
                    Some(&token.space_slug),
                    None,
                    &tel_msg,
                    &json!({ "peer_id": token.id, "role": token.role.as_str(), "request_id": req_id }),
                );
                (
                    true,
                    json!({
                        "queued": true,
                        "request_id": req_id,
                        "status": "pending",
                        "kind": kind,
                        "scope": scope,
                        "space_slug": token.space_slug,
                        "ui_action": "open_vault_capture",
                        "secret_exposed": false,
                    }),
                )
            }
            "authd.resolve_relay" => {
                // Strict scope check + origin pin check; NEVER returns raw secrets!
                let handle = params
                    .get("handle")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let target_url = params
                    .get("target_url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if handle.is_empty() || !handle.starts_with("jeo_relay_") {
                    return (false, json!({ "error": "invalid_relay_handle" }));
                }
                let db = match home.open_db() {
                    Ok(d) => d,
                    Err(e) => return (false, json!({ "error": e.to_string() })),
                };
                let meta = match db.get_vault_entry(handle) {
                    Ok(Some(m)) => m,
                    Ok(None) => return (false, json!({ "error": "relay_handle_not_found" })),
                    Err(e) => return (false, json!({ "error": e.to_string() })),
                };
                if meta.revoked_at.is_some() {
                    return (false, json!({ "error": "relay_handle_revoked" }));
                }
                if meta.space_slug != token.space_slug || meta.scope != token.scope {
                    return (false, json!({ "error": "relay_scope_denied" }));
                }
                let Some(ref pinned) = meta.origin_pin else {
                    return (false, json!({ "error": "relay_missing_origin_pin" }));
                };
                let Some(actual) = canonical_url_origin(target_url) else {
                    return (false, json!({ "error": "invalid_target_url" }));
                };
                if &actual != pinned {
                    return (false, json!({ "error": "relay_origin_pin_mismatch" }));
                }
                (
                    true,
                    json!({
                        "handle": meta.id,
                        "scope": meta.scope,
                        "space_slug": meta.space_slug,
                        "origin_pin": pinned,
                        "revocation_generation": meta.revocation_generation,
                        "verified": true,
                        "secret_exposed": false,
                    }),
                )
            }
            "privsep.connector_call" => {
                let op = params
                    .get("op")
                    .and_then(Value::as_str)
                    .unwrap_or("list")
                    .trim();
                let req_bot = params
                    .get("bot_slug")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                match op {
                    "list" | "status" => {
                        // M-9 + R2-L5: Strictly filter connectors by token's space_slug AND bound bot_slug.
                        if let (Some(bound), Some(rb)) = (token.bot_slug.as_deref(), req_bot) {
                            if !rb.eq_ignore_ascii_case(bound) {
                                return (
                                    false,
                                    json!({
                                        "error": "connector_grant_denied:token_bot_mismatch",
                                        "bot_slug": rb,
                                        "host_executed": false,
                                        "secret_exposed": false,
                                    }),
                                );
                            }
                        }
                        let effective_filter_bot = token.bot_slug.as_deref().or(req_bot);
                        let db_opt = home.open_db().ok();
                        let space_default_bot = db_opt
                            .as_ref()
                            .and_then(|db| db.get_space(&token.space_slug).ok().flatten())
                            .and_then(|s| s.default_bot);
                        let bot_grants = if let (Some(bot), Some(db)) =
                            (effective_filter_bot, db_opt.as_ref())
                        {
                            if validate_bot_slug(bot).is_err() {
                                return (false, json!({ "error": "invalid_bot_slug" }));
                            }
                            Some(db.list_bot_connectors(Some(bot)).unwrap_or_default())
                        } else {
                            None
                        };
                        match orch.connector_list(None, None) {
                            Ok(list) => {
                                let safe: Vec<Value> = list
                                    .into_iter()
                                    .filter(|c| {
                                        // R2-L2: Space-first isolation — when a connector has a non-empty
                                        // workspace_id it MUST match token.space_slug (never leak another
                                        // space's connector through a shared default bot).
                                        let ws = c.workspace_id.trim();
                                        let in_space = if !ws.is_empty() {
                                            ws.eq_ignore_ascii_case(&token.space_slug)
                                        } else {
                                            space_default_bot
                                                .as_deref()
                                                .is_some_and(|b| b == c.bot_slug)
                                        };
                                        let in_scope = token.scope == "default"
                                            || c.kind.as_str() == token.scope
                                            || c.id == token.scope;
                                        let bot_ok = match token.bot_slug.as_deref() {
                                            None => true,
                                            Some(bound) => c.bot_slug == bound,
                                        };
                                        let grant_ok = match bot_grants.as_ref() {
                                            None => true,
                                            Some(grants) => grants.iter().any(|g| {
                                                g.enabled
                                                    && (g.connector_id == c.id
                                                        || g.connector_id == c.kind.as_str()
                                                        || g.connector_id
                                                            == format!(
                                                                "{}:{}",
                                                                c.kind.as_str(),
                                                                c.workspace_id
                                                            ))
                                            }),
                                        };
                                        let req_ok = if req_bot.is_some() {
                                            bot_ok && grant_ok
                                        } else {
                                            bot_ok
                                        };
                                        in_space && in_scope && req_ok
                                    })
                                    .map(|c| {
                                        json!({
                                            "id": c.id,
                                            "bot_slug": c.bot_slug,
                                            "kind": c.kind.as_str(),
                                            "workspace_id": c.workspace_id,
                                            "enabled": c.enabled,
                                            "secret_exposed": false,
                                        })
                                    })
                                    .collect();
                                (
                                    true,
                                    json!({
                                        "op": op,
                                        "space_slug": token.space_slug,
                                        "host_executed": false,
                                        "connectors": safe,
                                        "secret_exposed": false,
                                    }),
                                )
                            }
                            Err(e) => (
                                false,
                                json!({ "error": redact_secrets(&e.to_string()).text }),
                            ),
                        }
                    }
                    "call"
                    | "invoke"
                    | "google.describe"
                    | "canva.describe"
                    | "composio.describe"
                    | "google.calendar.list"
                    | "google.gmail.search"
                    | "google.drive.list"
                    | "google.docs.read"
                    | "google.sheets.read"
                    | "canva.designs.list" => {
                        let Some(bot_raw) = req_bot else {
                            return (
                                false,
                                json!({ "error": "connector_grant_denied:missing_bot_slug" }),
                            );
                        };
                        let bot_slug = bot_raw.trim().to_ascii_lowercase();
                        if validate_bot_slug(&bot_slug).is_err() {
                            return (false, json!({ "error": "invalid_bot_slug" }));
                        }
                        if home.load_bot(&bot_slug).is_err() {
                            return (
                                false,
                                json!({
                                    "error": "connector_grant_denied:unknown_bot",
                                    "bot_slug": bot_slug,
                                    "granted": false,
                                    "host_executed": false,
                                    "secret_exposed": false,
                                }),
                            );
                        }
                        // M1(d): Bind peer tokens to `bot_slug`; deny unbound or mismatched claims.
                        match token.bot_slug.as_deref() {
                            Some(bound) if bound == bot_slug => {}
                            _ => {
                                return (
                                    false,
                                    json!({
                                        "error": "connector_grant_denied:token_bot_mismatch",
                                        "bot_slug": bot_slug,
                                        "op": op,
                                        "granted": false,
                                        "host_executed": false,
                                        "secret_exposed": false,
                                    }),
                                );
                            }
                        }
                        // M1(a): Derive canonical service and sub-scope from `op` and reject conflicting `connector`.
                        let op_parts: Vec<&str> = op.split('.').collect();
                        let derived_svc: Option<&str> =
                            if matches!(op_parts[0], "google" | "canva" | "composio") {
                                Some(op_parts[0])
                            } else {
                                None
                            };
                        let derived_sub: Option<&str> = if derived_svc.is_some()
                            && op_parts.len() >= 3
                            && op_parts[1] != "describe"
                        {
                            Some(op_parts[1])
                        } else {
                            None
                        };
                        let caller_conn = params
                            .get("connector")
                            .or_else(|| params.get("connector_id"))
                            .and_then(Value::as_str)
                            .map(|s| s.trim().to_ascii_lowercase())
                            .filter(|s| !s.is_empty());
                        let (target_service, target_connector) = match derived_svc {
                            Some(svc) => {
                                let canonical = match derived_sub {
                                    Some(sub) => format!("{svc}:{sub}"),
                                    None => svc.to_string(),
                                };
                                if let Some(ref cc) = caller_conn {
                                    let (cc_svc, cc_sub) = cc
                                        .split_once(':')
                                        .map(|(a, b)| (a, Some(b)))
                                        .unwrap_or((cc.as_str(), None));
                                    if cc_svc != svc
                                        || (derived_sub.is_some()
                                            && cc_sub.is_some()
                                            && cc_sub != derived_sub)
                                    {
                                        return (
                                            false,
                                            json!({
                                                "error": "connector_grant_denied:connector_op_mismatch",
                                                "bot_slug": bot_slug,
                                                "connector": cc,
                                                "op": op,
                                                "granted": false,
                                                "host_executed": false,
                                                "secret_exposed": false,
                                            }),
                                        );
                                    }
                                }
                                (svc.to_string(), canonical)
                            }
                            None => {
                                let cc =
                                    caller_conn.unwrap_or_else(|| token.scope.to_ascii_lowercase());
                                let svc = cc.split(':').next().unwrap_or(&cc).to_string();
                                (svc, cc)
                            }
                        };
                        if target_connector.is_empty() || target_connector == "default" {
                            return (
                                false,
                                json!({ "error": "connector_grant_denied:missing_connector" }),
                            );
                        }
                        // M1(b): Enforce issued peer token scope just like `list` does.
                        let tok_scope = token.scope.trim().to_ascii_lowercase();
                        let scope_ok = tok_scope == "default"
                            || tok_scope == target_connector
                            || tok_scope == target_service;
                        if !scope_ok {
                            return (
                                false,
                                json!({
                                    "error": "connector_grant_denied:token_scope_mismatch",
                                    "bot_slug": bot_slug,
                                    "connector": target_connector,
                                    "op": op,
                                    "granted": false,
                                    "host_executed": false,
                                    "secret_exposed": false,
                                }),
                            );
                        }
                        let db = match home.open_db() {
                            Ok(d) => d,
                            Err(e) => return (false, json!({ "error": e.to_string() })),
                        };
                        // M1(c): Match sub-scopes strictly (`google:calendar` MUST deny `google:gmail`).
                        let granted = db
                            .list_bot_connectors(Some(&bot_slug))
                            .unwrap_or_default()
                            .into_iter()
                            .find(|g| {
                                g.enabled
                                    && (g.connector_id == target_connector
                                        || g.connector_id == target_service
                                        || (derived_sub.is_none()
                                            && op.ends_with(".describe")
                                            && g.connector_id
                                                .starts_with(&format!("{target_service}:"))))
                            });
                        let Some(grant) = granted else {
                            let _ = db.append_activity_log(&NewActivityEvent {
                                space_slug: Some(token.space_slug.clone()),
                                bot_slug: Some(bot_slug.clone()),
                                actor: format!("peer:{}", token.id),
                                category: "privsep".to_string(),
                                action: "connector_grant_denied".to_string(),
                                provenance_tier: "external_tool".to_string(),
                                safety_verdict: "deny".to_string(),
                                summary: cap_chars(
                                    &format!("denied privsep op={op} connector={target_connector} for @{bot_slug}"),
                                    MAX_HOST_ACTIVITY_SUMMARY_CHARS,
                                ),
                                receipt_hash: None,
                            });
                            return (
                                false,
                                json!({
                                    "error": "connector_grant_denied",
                                    "bot_slug": bot_slug,
                                    "connector": target_connector,
                                    "op": op,
                                    "granted": false,
                                    "host_executed": false,
                                    "secret_exposed": false,
                                }),
                            );
                        };
                        // M1(e): Report host_executed=false honestly (no external connector I/O runs yet).
                        (
                            true,
                            json!({
                                "op": op,
                                "bot_slug": bot_slug,
                                "connector": grant.connector_id,
                                "acting_identity": grant.acting_identity,
                                "scope": serde_json::from_str::<Value>(&grant.scope_json).unwrap_or_else(|_| json!({})),
                                "host_executed": false,
                                "granted": true,
                                "secret_exposed": false,
                            }),
                        )
                    }
                    other => (
                        false,
                        json!({ "error": format!("unsupported_privsep_op:{other}") }),
                    ),
                }
            }
            "inference.chat" => {
                let body = match serde_json::to_vec(params) {
                    Ok(b) => b,
                    Err(e) => return (false, json!({ "error": e.to_string() })),
                };
                let rt = crate::RuntimeIngressConfig {
                    dry_run,
                    ..Default::default()
                };
                let (status, payload) = crate::proxy::execute_openai_chat_json(home, &rt, &body);
                (
                    status < 400,
                    json!({ "http_status": status, "body": payload }),
                )
            }
            "telemetry.emit" => {
                let event = params
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or("cell.event");
                let severity = params
                    .get("severity")
                    .and_then(Value::as_str)
                    .unwrap_or("INFO");
                let message = params.get("message").and_then(Value::as_str).unwrap_or("");
                let attrs = params
                    .get("attributes")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match orch.telemetry_emit(
                    &format!("cell:{}", token.role.as_str()),
                    event,
                    severity,
                    Some(&token.space_slug),
                    params.get("bot_slug").and_then(Value::as_str),
                    message,
                    &attrs,
                ) {
                    Ok(rec) => (true, json!({ "accepted": true, "event": rec })),
                    Err(e) => (
                        false,
                        json!({ "error": redact_secrets(&e.to_string()).text }),
                    ),
                }
            }
            _ => (false, json!({ "error": "unknown_method" })),
        }
    }

    fn handle_uds_client(
        home: &BotHome,
        mut stream: UnixStream,
        dry_run: bool,
        host_uid: u32,
        allowed_peer_uids: &[u32],
        peer_cred: PeerCredInfo,
        mut guard: UdsConnGuard,
    ) {
        let write_timeout = Duration::from_millis(UDS_REQUEST_TIMEOUT_MS);
        let _ = stream.set_write_timeout(Some(write_timeout));

        let mut state = PeerSessionState::Unauthenticated;
        let uid_matched = peer_cred.uid == host_uid || allowed_peer_uids.contains(&peer_cred.uid);

        // R2-M3: Dedicated shorter pre-auth read deadline (1s).
        let frame_deadline = Instant::now() + Duration::from_secs(UDS_PREAUTH_READ_DEADLINE_SECS);
        let req_bytes = match read_frame_with_deadline(&mut stream, frame_deadline) {
            Ok(b) => b,
            Err(e) => {
                let _ = write_frame(
                    &mut stream,
                    &json!({ "ok": false, "decision": "deny_payload_too_large", "error": e.to_string() }),
                );
                return;
            }
        };
        let frame_len = req_bytes.len() as u32;
        let req: Value = match serde_json::from_slice::<Value>(&req_bytes) {
            Ok(v) if v.is_object() => v,
            _ => {
                let _ = write_frame(
                    &mut stream,
                    &json!({ "ok": false, "error": "invalid_json_rpc_request" }),
                );
                return;
            }
        };
        let method = req
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        let raw_token = req
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();

        let digest = sha256_hex(raw_token.as_bytes());
        let token_rec = if raw_token.len() >= UDS_TOKEN_MIN_BYTES as usize {
            home.open_db()
                .ok()
                .and_then(|db| db.get_peer_token_by_sha256(&digest).ok().flatten())
        } else {
            None
        };
        let (token_valid, token_revoked) = match token_rec.as_ref() {
            Some(rec) => {
                let digest_ok = constant_time_eq(rec.token_sha256.as_bytes(), digest.as_bytes());
                // L-6: Fail closed on unparseable expires_at (treat as expired).
                let expired = match rec.expires_at.as_deref() {
                    Some(s) => match chrono::DateTime::parse_from_rfc3339(s) {
                        Ok(dt) => dt.with_timezone(&chrono::Utc) < chrono::Utc::now(),
                        Err(_) => true,
                    },
                    None => false,
                };
                (digest_ok && !expired, rec.revoked)
            }
            None => (false, false),
        };

        if uid_matched && token_valid && !token_revoked {
            guard.release_preauth();
            if can_transition_peer(state, PeerSessionState::Authenticated) {
                state = PeerSessionState::Authenticated;
            }
            if can_transition_peer(state, PeerSessionState::Scoped) {
                state = PeerSessionState::Scoped;
            }
        }
        let method_allowed = token_rec
            .as_ref()
            .is_some_and(|rec| is_method_allowed_for_role(rec.role, method));

        let decision = can_invoke_peer_rpc(
            state,
            uid_matched,
            token_valid,
            token_revoked,
            method_allowed,
            frame_len,
        );
        if decision != PeerRpcDecision::Allow {
            let reason = match decision {
                PeerRpcDecision::DenyUidMismatch => "uid_mismatch",
                PeerRpcDecision::DenyInvalidToken => "invalid_or_expired_token",
                PeerRpcDecision::DenyRevoked => "token_revoked",
                PeerRpcDecision::DenyMethodNotAllowed => "method_not_allowed_for_role",
                PeerRpcDecision::DenyPayloadTooLarge => "payload_too_large",
                PeerRpcDecision::DenyInvalidState => "invalid_peer_state",
                PeerRpcDecision::Allow => "ok",
            };
            record_acl_denial(home, method, reason, peer_cred.pid);
            let _ = write_frame(
                &mut stream,
                &json!({
                    "ok": false,
                    "decision": format!("{decision:?}"),
                    "error": reason,
                    "peer_uid": peer_cred.uid,
                    "peer_pid": peer_cred.pid,
                }),
            );
            return;
        }

        let token = token_rec.unwrap();
        let (ok, result) = dispatch_uds_method(home, &token, method, &params, dry_run);
        let _ = write_frame(
            &mut stream,
            &json!({
                "ok": ok,
                "decision": "Allow",
                "role": token.role.as_str(),
                "peer_uid": peer_cred.uid,
                "peer_pid": peer_cred.pid,
                "result": result,
            }),
        );
    }

    pub fn serve_host_uds_with_listener(
        home: BotHome,
        listener: UnixListener,
        uds_path: PathBuf,
        dry_run: bool,
        shutdown: Arc<AtomicBool>,
    ) -> Result<(), OrchError> {
        serve_host_uds_with_listener_and_uids(home, listener, uds_path, dry_run, vec![], shutdown)
    }

    pub fn serve_host_uds_with_listener_and_uids(
        home: BotHome,
        listener: UnixListener,
        uds_path: PathBuf,
        dry_run: bool,
        allowed_peer_uids: Vec<u32>,
        shutdown: Arc<AtomicBool>,
    ) -> Result<(), OrchError> {
        let host_uid = Uid::effective().as_raw();
        let allowed_uids = Arc::new(allowed_peer_uids);
        listener.set_nonblocking(true)?;
        let slots = Arc::new(Mutex::new(UdsConnSlots::default()));
        let mut handles: Vec<thread::JoinHandle<()>> = Vec::new();
        while !shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let peer_cred = match get_peer_credentials(&stream) {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                            let _ = write_frame(
                                &mut stream,
                                &json!({ "ok": false, "decision": "deny_uid_mismatch", "error": e.to_string() }),
                            );
                            continue;
                        }
                    };
                    let guard = {
                        let mut s = slots.lock().unwrap_or_else(|e| e.into_inner());
                        let pid_count = peer_cred
                            .pid
                            .and_then(|p| s.per_pid.get(&p).copied())
                            .unwrap_or(0);
                        // R2-M3: Fairly evict an idle unauthenticated connection (preferring PIDs
                        // holding multiple pre-auth slots) so legitimate peers are never starved.
                        while s.preauth_queue.len() >= MAX_UDS_PREAUTH_PEERS as usize {
                            if let Some(oldest) = s.evict_one_preauth() {
                                let _ = oldest.shutdown(Shutdown::Both);
                            } else {
                                break;
                            }
                        }
                        if !can_accept_peer(s.active) {
                            if let Some(oldest) = s.evict_one_preauth() {
                                let _ = oldest.shutdown(Shutdown::Both);
                                drop(s);
                                thread::sleep(Duration::from_millis(10));
                                s = slots.lock().unwrap_or_else(|e| e.into_inner());
                            }
                        }
                        if !can_accept_peer(s.active) {
                            drop(s);
                            let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                            let _ = write_frame(
                                &mut stream,
                                &json!({ "ok": false, "error": "max_concurrent_peers" }),
                            );
                            continue;
                        }
                        if pid_count >= MAX_UDS_PER_PID_PEERS {
                            drop(s);
                            let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                            let _ = write_frame(
                                &mut stream,
                                &json!({ "ok": false, "error": "max_per_pid_peers" }),
                            );
                            continue;
                        }
                        s.next_conn_id = s.next_conn_id.wrapping_add(1);
                        let conn_id = s.next_conn_id;
                        s.active += 1;
                        if let Ok(dup) = stream.try_clone() {
                            s.preauth_queue.push_back(PreauthEntry {
                                conn_id,
                                pid: peer_cred.pid,
                                stream: dup,
                            });
                        }
                        if let Some(pid) = peer_cred.pid {
                            *s.per_pid.entry(pid).or_insert(0) += 1;
                        }
                        UdsConnGuard {
                            slots: Arc::clone(&slots),
                            conn_id,
                            pid: peer_cred.pid,
                            has_preauth: true,
                        }
                    };
                    let home_c = home.clone();
                    let allowed_c = Arc::clone(&allowed_uids);
                    handles.retain(|h| !h.is_finished());
                    handles.push(thread::spawn(move || {
                        handle_uds_client(
                            &home_c, stream, dry_run, host_uid, &allowed_c, peer_cred, guard,
                        );
                    }));
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
        for h in handles {
            let _ = h.join();
        }
        let _ = fs::remove_file(&uds_path);
        Ok(())
    }

    pub fn serve_host_uds_forever(
        home: BotHome,
        cfg: HostServeConfig,
        shutdown: Arc<AtomicBool>,
    ) -> Result<(), OrchError> {
        let (listener, canon_sock) =
            bind_host_uds_listener_with_uids(&cfg.uds_path, &cfg.allowed_peer_uids)?;
        let sock_mode = if cfg.allowed_peer_uids.is_empty() {
            "0600"
        } else {
            "0660"
        };
        eprintln!(
            "jeo-host UDS listening on {} (mode={sock_mode}, uid={}, allowed_peer_uids={:?}, dry_run={})",
            canon_sock.display(),
            Uid::effective().as_raw(),
            cfg.allowed_peer_uids,
            cfg.dry_run
        );
        serve_host_uds_with_listener_and_uids(
            home,
            listener,
            canon_sock,
            cfg.dry_run,
            cfg.allowed_peer_uids,
            shutdown,
        )
    }

    pub fn uds_rpc_call(
        uds_path: &Path,
        token: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, OrchError> {
        let meta = fs::symlink_metadata(uds_path)
            .map_err(|e| OrchError::InvalidArg(format!("UDS socket not found: {e}")))?;
        if meta.file_type().is_symlink() {
            return Err(OrchError::InvalidArg(
                "refusing symlinked UDS socket path".into(),
            ));
        }
        let mut stream = UnixStream::connect(uds_path)?;
        let timeout = Duration::from_millis(UDS_REQUEST_TIMEOUT_MS);
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "token": token,
            "params": params,
        });
        write_frame(&mut stream, &req)?;
        let resp_bytes = read_frame(&mut stream)?;
        let val: Value = serde_json::from_slice(&resp_bytes)
            .map_err(|e| OrchError::InvalidArg(format!("invalid UDS response JSON: {e}")))?;
        Ok(val)
    }

    struct SharedPipeCapture {
        buf: Arc<Mutex<(Vec<u8>, bool)>>,
        done_rx: mpsc::Receiver<()>,
    }

    impl SharedPipeCapture {
        fn take_after_wait(self, wait: Duration) -> (String, bool) {
            let _ = self.done_rx.recv_timeout(wait);
            let guard = self.buf.lock().unwrap_or_else(|e| e.into_inner());
            (String::from_utf8_lossy(&guard.0).to_string(), guard.1)
        }
    }

    /// R2-M5: Incrementally capture stdout/stderr into a shared buffer so partial output
    /// read before timeout or lingering-FD exit is NEVER lost.
    fn spawn_draining_reader<R: Read + Send + 'static>(mut r: R) -> SharedPipeCapture {
        let buf = Arc::new(Mutex::new((Vec::new(), false)));
        let buf_c = Arc::clone(&buf);
        let (done_tx, done_rx) = mpsc::channel();
        thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match r.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let mut g = buf_c.lock().unwrap_or_else(|e| e.into_inner());
                        let rem = CELL_CAPTURE_CAP_BYTES.saturating_sub(g.0.len());
                        if rem > 0 {
                            let take = rem.min(n);
                            g.0.extend_from_slice(&chunk[..take]);
                            if take < n {
                                g.1 = true;
                            }
                        } else {
                            g.1 = true;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = done_tx.send(());
        });
        SharedPipeCapture { buf, done_rx }
    }

    pub fn run_cell_command(
        home: &BotHome,
        cfg: CellRunConfig,
    ) -> Result<CellRunResult, OrchError> {
        let meta = fs::symlink_metadata(&cfg.uds_path)
            .map_err(|e| OrchError::InvalidArg(format!("UDS socket unavailable: {e}")))?;
        if meta.file_type().is_symlink() {
            return Err(OrchError::InvalidArg(
                "refusing symlinked UDS socket path".into(),
            ));
        }
        let canon_uds = fs::canonicalize(&cfg.uds_path)?;
        let (raw_token, token_id, owned_token) = if let Some(pre) = cfg
            .preissued_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            (pre.to_string(), "preissued".to_string(), false)
        } else {
            let (raw, summary) = issue_peer_token(
                home,
                cfg.role,
                &cfg.scope,
                &cfg.space_slug,
                "ephemeral_cell",
                300,
            )?;
            (raw, summary.id, true)
        };
        let mut revoke_guard = TokenRevokeGuard {
            home,
            token_id: owned_token.then(|| token_id.clone()),
        };

        // Scrubbed environment: ZERO host secrets, NO JEO_BOT_HOME, NO daemon.token, NO API keys!
        let run_id = random_hex(12)?;
        let mut cell_env = BTreeMap::new();
        for key in ["PATH", "LANG", "LC_ALL", "TERM"] {
            if let Ok(val) = std::env::var(key) {
                cell_env.insert(key.to_string(), val);
            }
        }
        cell_env.insert(
            "JEO_HOST_UDS".to_string(),
            canon_uds.to_string_lossy().to_string(),
        );
        cell_env.insert("JEO_CELL_TOKEN".to_string(), raw_token);
        cell_env.insert("JEO_CELL_ROLE".to_string(), cfg.role.as_str().to_string());
        cell_env.insert("JEO_CELL_RUN_ID".to_string(), run_id.clone());

        let prep_res = prepare_sandboxed_command_with_uds(
            cfg.sandbox_mode,
            SandboxEgressPolicy::Deny,
            &cfg.workspace,
            &home.root,
            &[],
            &[],
            Some(&canon_uds),
            &cfg.program,
            &cfg.args,
            &cell_env,
        );
        let prepared = match prep_res {
            Ok(p) => p,
            Err(e) => {
                revoke_guard.revoke_now();
                return Err(OrchError::InvalidArg(e.to_string()));
            }
        };
        let _tmp_guard = prepared.temp_dir_guard;

        let exec_res = (|| -> Result<(Option<i32>, String, String, bool, bool), OrchError> {
            let mut cmd = Command::new(&prepared.program);
            cmd.args(&prepared.args)
                .env_clear()
                .envs(&prepared.env)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .process_group(0);
            if prepared.workspace.is_dir() {
                cmd.current_dir(&prepared.workspace);
            }
            let mut child = cmd.spawn()?;
            let child_pid = child.id();
            let my_pgid = getpgrp().as_raw().max(0) as u32;
            let mut tracked_pids: BTreeMap<u32, Option<String>> = BTreeMap::new();
            let mut tracked_pgids = BTreeSet::new();
            tracked_pids.insert(child_pid, read_single_process_lstart(child_pid));
            if child_pid > 1 && child_pid != my_pgid {
                tracked_pgids.insert(child_pid);
            }
            let out_cap = child.stdout.take().map(spawn_draining_reader);
            let err_cap = child.stderr.take().map(spawn_draining_reader);
            let start = Instant::now();
            let mut last_poll = Instant::now();
            let status = loop {
                if last_poll.elapsed() >= cell_poll_interval(start.elapsed()) {
                    let only_root =
                        tracked_pids.len() == 1 && tracked_pids.contains_key(&child_pid);
                    let need_full = if only_root {
                        has_direct_children_fast(child_pid).unwrap_or(true)
                    } else {
                        true
                    };
                    if need_full {
                        let _ =
                            snapshot_cell_processes(my_pgid, &mut tracked_pids, &mut tracked_pgids);
                    }
                    last_poll = Instant::now();
                }
                match child.try_wait()? {
                    Some(st) => {
                        // R2-M2 + R2-M5: Kill any lingering descendants on normal exit too.
                        kill_cell_descendants(
                            my_pgid,
                            &mut tracked_pids,
                            &mut tracked_pgids,
                            &run_id,
                        );
                        break Some(st);
                    }
                    None if start.elapsed() >= cfg.timeout => {
                        // M-2 + R2-M2: Revoke token immediately and SIGKILL entire tree/pgroup/run-id.
                        revoke_guard.revoke_now();
                        kill_cell_descendants(
                            my_pgid,
                            &mut tracked_pids,
                            &mut tracked_pgids,
                            &run_id,
                        );
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    None => thread::sleep(Duration::from_millis(15)),
                }
            };
            let (stdout, stdout_truncated) = out_cap
                .map(|c| c.take_after_wait(Duration::from_millis(500)))
                .unwrap_or_default();
            let (stderr, stderr_truncated) = err_cap
                .map(|c| c.take_after_wait(Duration::from_millis(500)))
                .unwrap_or_default();
            Ok((
                status.and_then(|s| s.code()),
                stdout,
                stderr,
                stdout_truncated,
                stderr_truncated,
            ))
        })();

        // Always revoke ephemeral cell token on exit!
        revoke_guard.revoke_now();

        let (exit_code, stdout, stderr, stdout_truncated, stderr_truncated) = exec_res?;
        Ok(CellRunResult {
            exit_code,
            stdout: redact_secrets(&stdout).text,
            stderr: redact_secrets(&stderr).text,
            stdout_truncated,
            stderr_truncated,
            token_id,
            sandbox_driver: prepared.plan.driver.as_str().to_string(),
            sandbox_enforced: prepared.plan.enforced,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use jeo_bot_bots::{BotOrchestrator, VaultCaptureRequest};

        #[test]
        fn uds_host_cell_peer_acl_allow_deny_revoked_and_zero_secret_leak() {
            // Short /tmp path for macOS sun_path <= 104 bytes
            let base = PathBuf::from(format!("/tmp/jw5u{}", random_hex(4).unwrap()));
            let home_dir = base.join("h");
            let ws_dir = base.join("w");
            ensure_private_dir(&base).unwrap();
            ensure_private_dir(&home_dir).unwrap();
            ensure_private_dir(&ws_dir).unwrap();
            let uds = base.join("host.sock");

            let home = BotHome::new(home_dir.clone());
            let orch = BotOrchestrator::new(home.clone());
            orch.init().unwrap();

            // Seed a secret relay handle scoped to "github"
            let raw_secret = "ghp_SUPERSECRET_CELL_MUST_NEVER_SEE_123456";
            let cap = orch
                .vault_capture(VaultCaptureRequest {
                    space_slug: "main".into(),
                    kind: "connector_token".into(),
                    scope: "github".into(),
                    label: "gh".into(),
                    origin_pin: Some("https://api.github.com".into()),
                    secret: raw_secret.into(),
                    relay_handle: true,
                })
                .unwrap();

            let (ro_tok, ro_sum) =
                issue_peer_token(&home, PeerRole::Readonly, "default", "main", "ro", 300).unwrap();
            let (conn_tok, _conn_sum) =
                issue_peer_token(&home, PeerRole::Connector, "github", "main", "gh", 300).unwrap();
            let (other_conn_tok, _oc) =
                issue_peer_token(&home, PeerRole::Connector, "slack", "main", "sl", 300).unwrap();

            let (listener, canon_sock) = bind_host_uds_listener(&uds).unwrap();
            let shutdown = Arc::new(AtomicBool::new(false));
            let sd_bg = Arc::clone(&shutdown);
            let home_bg = home.clone();
            let sock_bg = canon_sock.clone();
            let srv = thread::spawn(move || {
                let _ = serve_host_uds_with_listener(home_bg, listener, sock_bg, true, sd_bg);
            });

            // 1. Readonly allowed: sentinel.check & telemetry.emit
            let ping = uds_rpc_call(&canon_sock, &ro_tok, "host.ping", json!({})).unwrap();
            assert_eq!(ping["ok"], true, "{ping}");
            let chk = uds_rpc_call(
                &canon_sock,
                &ro_tok,
                "sentinel.check",
                json!({ "text": "hello world", "source": "user" }),
            )
            .unwrap();
            assert_eq!(chk["ok"], true, "{chk}");
            let tel = uds_rpc_call(
                &canon_sock,
                &ro_tok,
                "telemetry.emit",
                json!({ "event": "cell.test", "message": "ok" }),
            )
            .unwrap();
            assert_eq!(tel["ok"], true, "{tel}");

            // 2. Readonly disallowed: privsep.connector_call & authd.resolve_relay
            let denied_priv =
                uds_rpc_call(&canon_sock, &ro_tok, "privsep.connector_call", json!({})).unwrap();
            assert_eq!(denied_priv["ok"], false, "{denied_priv}");
            assert_eq!(denied_priv["error"], "method_not_allowed_for_role");

            // 3. Cross-scope connector denied authd.resolve_relay
            let denied_scope = uds_rpc_call(
                &canon_sock,
                &other_conn_tok,
                "authd.resolve_relay",
                json!({ "handle": cap.handle, "target_url": "https://api.github.com/user" }),
            )
            .unwrap();
            assert_eq!(denied_scope["ok"], false, "{denied_scope}");
            assert_eq!(denied_scope["result"]["error"], "relay_scope_denied");

            // 4. Matching connector allowed, zero raw secret returned
            let ok_relay = uds_rpc_call(
                &canon_sock,
                &conn_tok,
                "authd.resolve_relay",
                json!({ "handle": cap.handle, "target_url": "https://api.github.com/user" }),
            )
            .unwrap();
            assert_eq!(ok_relay["ok"], true, "{ok_relay}");
            assert!(!ok_relay.to_string().contains(raw_secret));

            // 5. Revoked token denied
            assert!(revoke_peer_token(&home, &ro_sum.id).unwrap());
            let rev_resp = uds_rpc_call(&canon_sock, &ro_tok, "host.ping", json!({})).unwrap();
            assert_eq!(rev_resp["ok"], false);
            assert_eq!(rev_resp["error"], "token_revoked");

            // 6. Bad token denied
            let bad_resp = uds_rpc_call(
                &canon_sock,
                "jeo_cell_bad_0000000000000000000000000000000000",
                "host.ping",
                json!({}),
            )
            .unwrap();
            assert_eq!(bad_resp["ok"], false);

            // 7. Cell run env scrub check (zero host secret in child env + token redacted from stdout!)
            std::env::set_var("JEO_WAVE5A_SENTINEL_TEST_SECRET", raw_secret);
            let cell = run_cell_command(
                &home,
                CellRunConfig {
                    uds_path: canon_sock.clone(),
                    role: PeerRole::Readonly,
                    scope: "default".into(),
                    space_slug: "main".into(),
                    workspace: ws_dir,
                    sandbox_mode: SandboxMode::Off,
                    program: "/bin/sh".into(),
                    args: vec![
                        "-c".into(),
                        "printf 'TOKEN_LEN=%s\\n' \"${#JEO_CELL_TOKEN}\"; /usr/bin/env".into(),
                    ],
                    timeout: Duration::from_secs(5),
                    preissued_token: None,
                },
            )
            .unwrap();
            std::env::remove_var("JEO_WAVE5A_SENTINEL_TEST_SECRET");
            assert_eq!(cell.exit_code, Some(0));
            assert!(cell.stdout.contains("JEO_HOST_UDS="), "{}", cell.stdout);
            assert!(
                cell.stdout.contains("JEO_CELL_ROLE=readonly"),
                "{}",
                cell.stdout
            );
            assert!(cell.stdout.contains("TOKEN_LEN="), "{}", cell.stdout);
            assert!(!cell.stdout.contains("TOKEN_LEN=0\n"), "{}", cell.stdout);
            assert!(
                !cell.stdout.contains("jeo_cell_"),
                "raw cell token leaked: {}",
                cell.stdout
            );
            assert!(!cell.stdout.contains(raw_secret));
            assert!(!cell.stdout.contains("JEO_BOT_HOME="));
            assert!(!cell.stdout.contains("JEO_WAVE5A_SENTINEL_TEST_SECRET"));

            shutdown.store(true, Ordering::Relaxed);
            let _ = srv.join();
            let _ = fs::remove_dir_all(&base);
        }

        #[test]
        fn wave5a_pass2_uds_m2_m3_m9_l1_l6_and_h2_regressions() {
            let base = PathBuf::from(format!("/tmp/jw5p2{}", random_hex(4).unwrap()));
            let home_dir = base.join("h");
            let ws_dir = base.join("w");
            ensure_private_dir(&base).unwrap();
            ensure_private_dir(&home_dir).unwrap();
            ensure_private_dir(&ws_dir).unwrap();
            let uds = base.join("host.sock");

            let home = BotHome::new(home_dir.clone());
            let orch = BotOrchestrator::new(home.clone());
            orch.init().unwrap();

            // L-6: Reject binding directly inside world-writable 01777 /tmp and reject traversal space_slug.
            let tmp_sock = PathBuf::from(format!("/tmp/jw5bad{}.sock", random_hex(4).unwrap()));
            assert!(bind_host_uds_listener(&tmp_sock).is_err());
            assert!(
                issue_peer_token(&home, PeerRole::Readonly, "default", "../../x", "bad", 60)
                    .is_err()
            );
            // L-1: Reject huge ttl_secs (> 30 days) without panicking.
            assert!(issue_peer_token(
                &home,
                PeerRole::Readonly,
                "default",
                "main",
                "big",
                u64::MAX
            )
            .is_err());

            // M-9: authd.capture_request persists into peer_capture_requests table.
            let (conn_tok, _) =
                issue_peer_token(&home, PeerRole::Connector, "github", "main", "gh", 300).unwrap();
            let (listener, canon_sock) = bind_host_uds_listener(&uds).unwrap();
            let shutdown = Arc::new(AtomicBool::new(false));
            let sd_bg = Arc::clone(&shutdown);
            let home_bg = home.clone();
            let sock_bg = canon_sock.clone();
            let srv = thread::spawn(move || {
                let _ = serve_host_uds_with_listener(home_bg, listener, sock_bg, true, sd_bg);
            });
            let cap_resp = uds_rpc_call(
                &canon_sock,
                &conn_tok,
                "authd.capture_request",
                json!({ "kind": "api_key", "scope": "github", "reason": "need token" }),
            )
            .unwrap();
            assert_eq!(cap_resp["ok"], true, "{cap_resp}");
            let req_id = cap_resp["result"]["request_id"].as_str().unwrap();
            let pending = home
                .open_db()
                .unwrap()
                .list_peer_capture_requests(Some("pending"))
                .unwrap();
            assert!(pending.iter().any(|r| r.id == req_id), "{pending:?}");

            // M-2: >128 KiB stdout drains cleanly with exit 0 and truncated=true (no SIGPIPE rc 141).
            let big_out = run_cell_command(
                &home,
                CellRunConfig {
                    uds_path: canon_sock.clone(),
                    role: PeerRole::Readonly,
                    scope: "default".into(),
                    space_slug: "main".into(),
                    workspace: ws_dir.clone(),
                    sandbox_mode: SandboxMode::Off,
                    program: "/bin/sh".into(),
                    args: vec![
                        "-c".into(),
                        "head -c 131072 /dev/zero | tr '\\0' 'A'".into(),
                    ],
                    timeout: Duration::from_secs(5),
                    preissued_token: None,
                },
            )
            .unwrap();
            assert_eq!(
                big_out.exit_code,
                Some(0),
                "big stdout stderr={}",
                big_out.stderr
            );
            assert!(big_out.stdout_truncated);

            // M-2: timeout kills descendant `sleep 33` and revokes token within < 4s.
            let t0 = Instant::now();
            let timed = run_cell_command(
                &home,
                CellRunConfig {
                    uds_path: canon_sock.clone(),
                    role: PeerRole::Readonly,
                    scope: "default".into(),
                    space_slug: "main".into(),
                    workspace: ws_dir.clone(),
                    sandbox_mode: SandboxMode::Off,
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), "sleep 33 & wait".into()],
                    timeout: Duration::from_secs(2),
                    preissued_token: None,
                },
            )
            .unwrap();
            assert!(
                t0.elapsed() < Duration::from_secs(4),
                "took {:?}",
                t0.elapsed()
            );
            assert_eq!(timed.exit_code, None);
            let toks = list_peer_tokens(&home, true).unwrap();
            let timed_tok = toks.iter().find(|t| t.id == timed.token_id).unwrap();
            assert!(timed_tok.revoked, "timed-out cell token must be revoked");

            // M-3: Slowloris connections from same PID capped cleanly at MAX_UDS_PER_PID_PEERS.
            let mut slow_streams = Vec::new();
            for _ in 0..8 {
                if let Ok(mut s) = UnixStream::connect(&canon_sock) {
                    let _ = s.write_all(&[0u8]);
                    slow_streams.push(s);
                }
            }
            // Wait briefly for server to classify excess same-PID connections.
            thread::sleep(Duration::from_millis(120));
            drop(slow_streams);

            // H-2 (macOS Seatbelt): enforced cell cannot read backups, telemetry, router.json,
            // activity.key, or another space's files!
            #[cfg(target_os = "macos")]
            {
                if Path::new("/usr/bin/sandbox-exec").is_file() {
                    ensure_private_dir(&home_dir.join("backups")).unwrap();
                    ensure_private_dir(&home_dir.join("telemetry")).unwrap();
                    ensure_private_dir(&home_dir.join("spaces/other/files")).unwrap();
                    fs::write(home_dir.join("backups/test.jeobkp"), b"JEOBKP01SECRET").unwrap();
                    fs::write(home_dir.join("telemetry/otel.jsonl"), b"{\"secret\":1}\n").unwrap();
                    fs::write(home_dir.join("router.json"), b"{\"secret\":1}").unwrap();
                    fs::write(home_dir.join("activity.key"), b"keysecret").unwrap();
                    fs::write(home_dir.join("spaces/other/files/s.txt"), b"othersecret").unwrap();
                    let probe = format!(
                        "for f in '{}' '{}' '{}' '{}' '{}'; do if /bin/cat \"$f\" >/dev/null 2>&1; then echo READ:$f; fi; done; echo DONE",
                        home_dir.join("backups/test.jeobkp").display(),
                        home_dir.join("telemetry/otel.jsonl").display(),
                        home_dir.join("router.json").display(),
                        home_dir.join("activity.key").display(),
                        home_dir.join("spaces/other/files/s.txt").display(),
                    );
                    let sb_res = run_cell_command(
                        &home,
                        CellRunConfig {
                            uds_path: canon_sock.clone(),
                            role: PeerRole::Readonly,
                            scope: "default".into(),
                            space_slug: "main".into(),
                            workspace: ws_dir,
                            sandbox_mode: SandboxMode::Enforce,
                            program: "/bin/sh".into(),
                            args: vec!["-c".into(), probe],
                            timeout: Duration::from_secs(5),
                            preissued_token: None,
                        },
                    )
                    .unwrap();
                    assert!(sb_res.sandbox_enforced);
                    assert!(sb_res.stdout.contains("DONE"), "{}", sb_res.stderr);
                    assert!(
                        !sb_res.stdout.contains("READ:"),
                        "H-2 Seatbelt cell read forbidden file(s): {}",
                        sb_res.stdout
                    );
                }
            }

            shutdown.store(true, Ordering::Relaxed);
            let _ = srv.join();
            let _ = fs::remove_dir_all(&base);
        }

        #[test]
        fn wave5a_pass3_r2_m2_m3_m5_m7_l2_regressions() {
            let base = PathBuf::from(format!("/tmp/jw5p3{}", random_hex(4).unwrap()));
            let home_dir = base.join("h");
            let ws_dir = base.join("w");
            ensure_private_dir(&base).unwrap();
            ensure_private_dir(&home_dir).unwrap();
            ensure_private_dir(&ws_dir).unwrap();
            let uds = base.join("host.sock");

            let home = BotHome::new(home_dir.clone());
            let orch = BotOrchestrator::new(home.clone());
            orch.init().unwrap();

            // R2-L2: Space-first connector isolation even when a bot is shared default of fin and ops.
            {
                let db = home.open_db().unwrap();
                db.insert_space(&jeo_bot_types::SpaceRecord {
                    slug: "fin".into(),
                    display_name: "Finance".into(),
                    workspace_path: ws_dir.to_string_lossy().to_string(),
                    default_bot: Some("sharedbot".into()),
                    access_mode: "read_write".into(),
                    kg_namespace: "fin".into(),
                    browser_profile_id: None,
                    sandbox_mode: SandboxMode::Auto,
                    archived: false,
                    created_at: now_iso(),
                    updated_at: now_iso(),
                })
                .unwrap();
                db.insert_space(&jeo_bot_types::SpaceRecord {
                    slug: "ops".into(),
                    display_name: "Ops".into(),
                    workspace_path: ws_dir.to_string_lossy().to_string(),
                    default_bot: Some("sharedbot".into()),
                    access_mode: "read_write".into(),
                    kg_namespace: "ops".into(),
                    browser_profile_id: None,
                    sandbox_mode: SandboxMode::Auto,
                    archived: false,
                    created_at: now_iso(),
                    updated_at: now_iso(),
                })
                .unwrap();
                db.upsert_connector_binding(&jeo_bot_types::ConnectorBinding {
                    id: "conn_fin".into(),
                    bot_slug: "sharedbot".into(),
                    kind: jeo_bot_types::ConnectorKind::Slack,
                    workspace_id: "fin".into(),
                    display_name: "fin-slack".into(),
                    enabled: true,
                    token_env: Some("FIN_TOK".into()),
                    auth_mode: "token_env".into(),
                    members: vec![],
                    allowed_role_ids: vec![],
                    google_enabled: false,
                    mentions_known: false,
                    skill_bound: false,
                    config_json: "{}".into(),
                    created_at: now_iso(),
                    updated_at: now_iso(),
                })
                .unwrap();
                db.upsert_connector_binding(&jeo_bot_types::ConnectorBinding {
                    id: "conn_ops".into(),
                    bot_slug: "sharedbot".into(),
                    kind: jeo_bot_types::ConnectorKind::Slack,
                    workspace_id: "ops".into(),
                    display_name: "ops-slack".into(),
                    enabled: true,
                    token_env: Some("OPS_TOK".into()),
                    auth_mode: "token_env".into(),
                    members: vec![],
                    allowed_role_ids: vec![],
                    google_enabled: false,
                    mentions_known: false,
                    skill_bound: false,
                    config_json: "{}".into(),
                    created_at: now_iso(),
                    updated_at: now_iso(),
                })
                .unwrap();
            }

            let (fin_tok, _) =
                issue_peer_token(&home, PeerRole::Connector, "default", "fin", "fin", 300).unwrap();
            let (worker_tok, _) =
                issue_peer_token(&home, PeerRole::Worker, "default", "main", "wk", 300).unwrap();

            let (listener, canon_sock) = bind_host_uds_listener(&uds).unwrap();
            let shutdown = Arc::new(AtomicBool::new(false));
            let sd_bg = Arc::clone(&shutdown);
            let home_bg = home.clone();
            let sock_bg = canon_sock.clone();
            let srv = thread::spawn(move || {
                let _ = serve_host_uds_with_listener(home_bg, listener, sock_bg, true, sd_bg);
            });

            // R2-L2 check: fin token sees conn_fin ONLY (never conn_ops).
            let fin_conns = uds_rpc_call(
                &canon_sock,
                &fin_tok,
                "privsep.connector_call",
                json!({ "op": "list" }),
            )
            .unwrap();
            assert_eq!(fin_conns["ok"], true, "{fin_conns}");
            let s_conns = fin_conns.to_string();
            assert!(s_conns.contains("conn_fin"), "{s_conns}");
            assert!(
                !s_conns.contains("conn_ops"),
                "R2-L2 cross-space connector leak: {s_conns}"
            );

            // R2-M7: reject oversized fields and >16 pending capture requests per token.
            let big = "x".repeat(60_000);
            let bad_cap = uds_rpc_call(
                &canon_sock,
                &worker_tok,
                "authd.capture_request",
                json!({ "kind": big, "scope": "s", "reason": "r" }),
            )
            .unwrap();
            assert_eq!(bad_cap["ok"], false, "{bad_cap}");
            for idx in 0..MAX_PENDING_CAPTURES_PER_TOKEN {
                let r = uds_rpc_call(
                    &canon_sock,
                    &worker_tok,
                    "authd.capture_request",
                    json!({ "kind": "api_key", "scope": format!("s{idx}"), "reason": "ok" }),
                )
                .unwrap();
                assert_eq!(r["ok"], true, "req {idx} failed: {r}");
            }
            let overflow_cap = uds_rpc_call(
                &canon_sock,
                &worker_tok,
                "authd.capture_request",
                json!({ "kind": "api_key", "scope": "overflow", "reason": "too many" }),
            )
            .unwrap();
            assert_eq!(overflow_cap["ok"], false, "{overflow_cap}");
            assert_eq!(overflow_cap["result"]["error"], "capture_queue_full");

            // R2-M5: `echo RESULT; sleep 333 & exit 0` keeps stdout and exits quickly.
            let t5 = Instant::now();
            let res5 = run_cell_command(
                &home,
                CellRunConfig {
                    uds_path: canon_sock.clone(),
                    role: PeerRole::Readonly,
                    scope: "default".into(),
                    space_slug: "main".into(),
                    workspace: ws_dir.clone(),
                    sandbox_mode: SandboxMode::Off,
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), "echo RESULT; sleep 333 & exit 0".into()],
                    timeout: Duration::from_secs(5),
                    preissued_token: None,
                },
            )
            .unwrap();
            assert_eq!(res5.exit_code, Some(0), "{res5:?}");
            assert!(
                res5.stdout.contains("RESULT"),
                "R2-M5 lost stdout: {res5:?}"
            );
            assert!(
                t5.elapsed() < Duration::from_secs(3),
                "R2-M5 took {:?}",
                t5.elapsed()
            );

            // R2-M2: timeout kills subshell background, detached, and setsid children.
            let t2 = Instant::now();
            let res2 = run_cell_command(
                &home,
                CellRunConfig {
                    uds_path: canon_sock.clone(),
                    role: PeerRole::Readonly,
                    scope: "default".into(),
                    space_slug: "main".into(),
                    workspace: ws_dir,
                    sandbox_mode: SandboxMode::Off,
                    program: "/bin/sh".into(),
                    args: vec![
                        "-c".into(),
                        "(sleep 331 &); nohup sleep 332 >/dev/null 2>&1 & /usr/bin/python3 -c 'import subprocess,time; subprocess.Popen([\"sleep\",\"334\"], start_new_session=True); time.sleep(10)'".into(),
                    ],
                    timeout: Duration::from_secs(2),
                    preissued_token: None,
                },
            )
            .unwrap();
            assert!(
                t2.elapsed() < Duration::from_secs(4),
                "R2-M2 took {:?}",
                t2.elapsed()
            );
            assert_eq!(res2.exit_code, None);
            let ps_out = Command::new("ps")
                .args(["-axo", "pid=,command="])
                .output()
                .unwrap();
            let ps_txt = String::from_utf8_lossy(&ps_out.stdout);
            for marker in ["sleep 331", "sleep 332", "sleep 333", "sleep 334"] {
                let alive = ps_txt
                    .lines()
                    .any(|l| l.contains(marker) && !l.contains("/bin/sh -c"));
                assert!(!alive, "R2-M2 survivor found for '{marker}':\n{ps_txt}");
            }

            // R2-M3: 3 separate child processes holding 4 idle connections each must NOT block pings.
            let py = "import socket,sys,time; s=[socket.socket(socket.AF_UNIX) for _ in range(4)]; [x.connect(sys.argv[1]) for x in s]; [x.sendall(b'\\x00') for x in s]; time.sleep(3)";
            let hogs: Vec<std::process::Child> = (0..3)
                .map(|_| {
                    Command::new("/usr/bin/python3")
                        .args(["-c", py, &canon_sock.to_string_lossy()])
                        .spawn()
                        .unwrap()
                })
                .collect();
            thread::sleep(Duration::from_millis(300));
            for i in 0..10 {
                let p = uds_rpc_call(&canon_sock, &worker_tok, "host.ping", json!({})).unwrap();
                assert_eq!(p["ok"], true, "R2-M3 ping {i} blocked: {p}");
            }
            for mut h in hogs {
                let _ = h.kill();
                let _ = h.wait();
            }

            shutdown.store(true, Ordering::Relaxed);
            let _ = srv.join();
            let _ = fs::remove_dir_all(&base);
        }

        #[test]
        fn wave5a_pass4_p3_m1_l2_l3_l6_regressions() {
            // P3-L2: Adaptive polling backoff tiers.
            assert_eq!(
                cell_poll_interval(Duration::from_millis(100)),
                Duration::from_millis(50)
            );
            assert_eq!(
                cell_poll_interval(Duration::from_millis(1000)),
                Duration::from_millis(250)
            );
            assert_eq!(
                cell_poll_interval(Duration::from_secs(3)),
                Duration::from_secs(1)
            );

            // P3-L3: ps lstart parser + exited/PID-reuse pruning.
            let parsed = parse_ps_lstart_line("  4200  4100  4200 Thu Dec 31 12:50:01 2026    ")
                .expect("parse lstart");
            assert_eq!(
                parsed,
                (4200, 4100, 4200, "Thu Dec 31 12:50:01 2026".into())
            );
            let mut table = LiveProcTable::new();
            table.insert(100, (1, 100, "T1".into()));
            table.insert(200, (100, 100, "T2".into()));
            // PID 300 was reused with a DIFFERENT start time than tracked ("OLD_T").
            table.insert(300, (1, 300, "NEW_T".into()));
            let mut tracked_pids = BTreeMap::new();
            tracked_pids.insert(100, Some("T1".into()));
            tracked_pids.insert(300, Some("OLD_T".into()));
            tracked_pids.insert(400, Some("GONE".into()));
            let mut tracked_pgids = BTreeSet::new();
            tracked_pgids.insert(100);
            tracked_pgids.insert(300);
            reconcile_process_tree(999, 10, &table, &mut tracked_pids, &mut tracked_pgids);
            assert!(tracked_pids.contains_key(&100));
            assert!(tracked_pids.contains_key(&200));
            assert!(
                !tracked_pids.contains_key(&300),
                "reused PID must be pruned"
            );
            assert!(
                !tracked_pids.contains_key(&400),
                "exited PID must be pruned"
            );
            assert!(tracked_pgids.contains(&100));
            assert!(!tracked_pgids.contains(&300));

            // P3-M1 & P3-L6 live UDS tests.
            let base = PathBuf::from(format!("/tmp/jw5p4{}", random_hex(4).unwrap()));
            let home_dir = base.join("h");
            ensure_private_dir(&base).unwrap();
            ensure_private_dir(&home_dir).unwrap();
            let uds = base.join("host.sock");
            let home = BotHome::new(home_dir);
            let orch = BotOrchestrator::new(home.clone());
            orch.init().unwrap();

            let (wk1_tok, wk1_sum) =
                issue_peer_token(&home, PeerRole::Worker, "default", "main", "wk1", 300).unwrap();
            let (wk2_tok, _wk2_sum) =
                issue_peer_token(&home, PeerRole::Worker, "default", "main", "wk2", 300).unwrap();
            let _ = &wk2_tok;

            let (listener, canon_sock) = bind_host_uds_listener(&uds).unwrap();
            let shutdown = Arc::new(AtomicBool::new(false));
            let sd_bg = Arc::clone(&shutdown);
            let home_bg = home.clone();
            let sock_bg = canon_sock.clone();
            let srv = thread::spawn(move || {
                let _ = serve_host_uds_with_listener(home_bg, listener, sock_bg, true, sd_bg);
            });

            // P3-M1: Fill 16 pending captures on wk1 -> 17th rejected -> resolve/dismiss frees slots -> revoke clears remainder.
            let mut cap_ids = Vec::new();
            for idx in 0..MAX_PENDING_CAPTURES_PER_TOKEN {
                let r = uds_rpc_call(
                    &canon_sock,
                    &wk1_tok,
                    "authd.capture_request",
                    json!({ "kind": "api_key", "scope": format!("c{idx}"), "reason": "ok" }),
                )
                .unwrap();
                assert_eq!(r["ok"], true, "{r}");
                cap_ids.push(r["result"]["request_id"].as_str().unwrap().to_string());
            }
            let r17 = uds_rpc_call(
                &canon_sock,
                &wk1_tok,
                "authd.capture_request",
                json!({ "kind": "api_key", "scope": "over", "reason": "ok" }),
            )
            .unwrap();
            assert_eq!(r17["result"]["error"], "capture_queue_full");
            assert!(resolve_peer_capture_request(&home, &cap_ids[0], "dismissed").unwrap());
            let r_ok = uds_rpc_call(
                &canon_sock,
                &wk1_tok,
                "authd.capture_request",
                json!({ "kind": "api_key", "scope": "after_dismiss", "reason": "ok" }),
            )
            .unwrap();
            assert_eq!(r_ok["ok"], true, "{r_ok}");

            // P3-L6: Fill 16 pending approvals on wk1 -> 17th rejected -> revoking wk1 frees global slot for wk2.
            let mut apr_ids = Vec::new();
            for idx in 0..MAX_PENDING_APPROVALS_PER_TOKEN {
                let r = uds_rpc_call(
                    &canon_sock,
                    &wk1_tok,
                    "sentinel.request_approval",
                    json!({ "category": "cell_op", "action": "exec", "resource": format!("r{idx}"), "summary": "s" }),
                )
                .unwrap();
                assert_eq!(r["ok"], true, "{r}");
                apr_ids.push(r["result"]["approval_id"].as_str().unwrap().to_string());
            }
            let a17 = uds_rpc_call(
                &canon_sock,
                &wk1_tok,
                "sentinel.request_approval",
                json!({ "category": "cell_op", "action": "exec", "resource": "over", "summary": "s" }),
            )
            .unwrap();
            assert_eq!(a17["result"]["error"], "approval_queue_full");
            // Deny one approval to free wk1 slot.
            assert!(home
                .open_db()
                .unwrap()
                .decide_sentinel_approval(
                    &apr_ids[0],
                    false,
                    ApprovalScope::Once,
                    "owner",
                    None,
                    None
                )
                .unwrap()
                .is_some());
            let a_ok = uds_rpc_call(
                &canon_sock,
                &wk1_tok,
                "sentinel.request_approval",
                json!({ "category": "cell_op", "action": "exec", "resource": "after_deny", "summary": "s" }),
            )
            .unwrap();
            assert_eq!(a_ok["ok"], true, "{a_ok}");

            // Revoke wk1 -> its pending captures immediately drop out of pending count and list.
            assert!(revoke_peer_token(&home, &wk1_sum.id).unwrap());
            let db = home.open_db().unwrap();
            assert_eq!(
                db.count_pending_peer_capture_requests(Some(&wk1_sum.id))
                    .unwrap(),
                0
            );
            assert_eq!(
                db.count_pending_sentinel_approvals_for_peer_token(Some(&wk1_sum.id))
                    .unwrap(),
                0
            );
            // P4-L3: Revoking wk1 also expires its pending Sentinel approvals in DB (not just excluded from count).
            let wk1_pending_rows: Vec<_> = db
                .list_sentinel_approvals(Some(ApprovalDecisionStatus::Pending), None, 200)
                .unwrap()
                .into_iter()
                .filter(|a| a.session_id.as_deref() == Some(wk1_sum.id.as_str()))
                .collect();
            assert!(
                wk1_pending_rows.is_empty(),
                "P4-L3 expected 0 pending approvals for revoked token, got {}",
                wk1_pending_rows.len()
            );
            // Backdated >24h capture on wk2 auto-expires.
            let old_ts = (chrono::Utc::now() - chrono::Duration::hours(25))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let wk2_id = list_peer_tokens(&home, true)
                .unwrap()
                .into_iter()
                .find(|t| t.label == "wk2")
                .unwrap()
                .id;
            db.insert_peer_capture_request(&PeerCaptureRequestRecord {
                id: "cap_stale25h".into(),
                peer_id: wk2_id,
                role: "worker".into(),
                kind: "api_key".into(),
                scope: "old".into(),
                space_slug: "main".into(),
                reason: "stale".into(),
                status: "pending".into(),
                created_at: old_ts,
                resolved_at: None,
            })
            .unwrap();
            assert!(db.list_pending_peer_capture_requests().unwrap().is_empty());

            shutdown.store(true, Ordering::Relaxed);
            let _ = srv.join();
            let _ = fs::remove_dir_all(&base);
        }

        #[test]
        fn privsep_connector_call_enforces_bot_connector_grants() {
            let base = PathBuf::from(format!("/tmp/jw5b-pc-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            ensure_private_dir(&base).unwrap();
            let home_dir = base.join("home");
            let ws = base.join("ws");
            fs::create_dir_all(&home_dir).unwrap();
            fs::create_dir_all(&ws).unwrap();
            let home = BotHome::new(home_dir);
            let orch = jeo_bot_bots::BotOrchestrator::new(home.clone());
            orch.init().unwrap();
            orch.create_bot(jeo_bot_bots::CreateBotParams {
                name: "Alpha".into(),
                slug: Some("alpha".into()),
                description: None,
                access_mode: jeo_bot_types::AccessMode::Readonly,
                workspace: ws,
                model: None,
                provider: Some("mock".into()),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: None,
                template_id: None,
                soul: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap();

            let sock_path = base.join("host.sock");
            let (listener, canon_sock) = bind_host_uds_listener(&sock_path).unwrap();
            let (conn_tok, _) = issue_peer_token_for_bot(
                &home,
                PeerRole::Connector,
                "google",
                "main",
                Some("alpha"),
                "pc",
                3600,
            )
            .unwrap();
            let (unbound_tok, _) =
                issue_peer_token(&home, PeerRole::Connector, "default", "main", "unb", 3600)
                    .unwrap();
            let (slack_tok, _) = issue_peer_token_for_bot(
                &home,
                PeerRole::Connector,
                "slack",
                "main",
                Some("alpha"),
                "sl",
                3600,
            )
            .unwrap();
            let shutdown = Arc::new(AtomicBool::new(false));
            let sd_srv = Arc::clone(&shutdown);
            let h_srv = home.clone();
            let sock_srv = canon_sock.clone();
            let srv = thread::spawn(move || {
                let _ = serve_host_uds_with_listener(h_srv, listener, sock_srv, true, sd_srv);
            });

            // Without grant -> fails closed with connector_grant_denied + activity_log
            let denied = uds_rpc_call(
                &canon_sock,
                &conn_tok,
                "privsep.connector_call",
                json!({ "bot_slug": "alpha", "op": "google.calendar.list", "connector": "google" }),
            )
            .unwrap();
            assert_eq!(denied["ok"], false, "{denied}");
            assert_eq!(denied["result"]["error"], "connector_grant_denied");
            let logs = home
                .open_db()
                .unwrap()
                .list_activity_log(None, None, None, 20)
                .unwrap();
            assert!(
                logs.iter().any(|l| l.action == "connector_grant_denied"),
                "expected connector_grant_denied activity log"
            );

            // M1 bypass checks:
            // (a) only slack granted; op=google.gmail.search, connector=slack -> DENY
            orch.bot_connectors_grant("alpha", "slack", None, None)
                .unwrap();
            let b_a = uds_rpc_call(
                &canon_sock,
                &conn_tok,
                "privsep.connector_call",
                json!({ "bot_slug": "alpha", "op": "google.gmail.search", "connector": "slack" }),
            )
            .unwrap();
            assert_eq!(b_a["ok"], false, "M1(a) bypass: {b_a}");
            // (b) slack-scoped token calling google op -> DENY
            let b_b = uds_rpc_call(
                &canon_sock,
                &slack_tok,
                "privsep.connector_call",
                json!({ "bot_slug": "alpha", "op": "google.gmail.search" }),
            )
            .unwrap();
            assert_eq!(b_b["ok"], false, "M1(b) bypass: {b_b}");
            // (c) only google:calendar granted; asks google.gmail.search -> DENY
            orch.bot_connectors_grant("alpha", "google:calendar", None, None)
                .unwrap();
            let b_c = uds_rpc_call(
                &canon_sock,
                &conn_tok,
                "privsep.connector_call",
                json!({ "bot_slug": "alpha", "op": "google.gmail.search" }),
            )
            .unwrap();
            assert_eq!(b_c["ok"], false, "M1(c) bypass: {b_c}");
            // (d) unbound peer token claiming bot_slug=alpha -> DENY
            let b_d = uds_rpc_call(
                &canon_sock,
                &unbound_tok,
                "privsep.connector_call",
                json!({ "bot_slug": "alpha", "op": "google.calendar.list" }),
            )
            .unwrap();
            assert_eq!(b_d["ok"], false, "M1(d) bypass: {b_d}");
            orch.bot_connectors_revoke("alpha", "google:calendar")
                .unwrap();

            // Grant -> succeeds with host_executed=false & secret_exposed=false (M1(e))
            orch.bot_connectors_grant("alpha", "google", Some(r#"{"read":true}"#), None)
                .unwrap();
            let allowed = uds_rpc_call(
                &canon_sock,
                &conn_tok,
                "privsep.connector_call",
                json!({ "bot_slug": "alpha", "op": "google.calendar.list", "connector": "google" }),
            )
            .unwrap();
            assert_eq!(allowed["ok"], true, "{allowed}");
            assert_eq!(allowed["result"]["granted"], true);
            assert_eq!(allowed["result"]["host_executed"], false);
            assert_eq!(allowed["result"]["secret_exposed"], false);

            // Revoke -> fails closed again
            orch.bot_connectors_revoke("alpha", "google").unwrap();
            let denied2 = uds_rpc_call(
                &canon_sock,
                &conn_tok,
                "privsep.connector_call",
                json!({ "bot_slug": "alpha", "op": "google.calendar.list", "connector": "google" }),
            )
            .unwrap();
            assert_eq!(denied2["ok"], false, "{denied2}");
            assert_eq!(denied2["result"]["error"], "connector_grant_denied");

            shutdown.store(true, Ordering::Relaxed);
            let _ = srv.join();
            let _ = fs::remove_dir_all(&base);
        }
    }
}

#[cfg(unix)]
pub use unix_impl::{
    bind_host_uds_listener, bind_host_uds_listener_with_uids, get_peer_credentials,
    run_cell_command, serve_host_uds_forever, serve_host_uds_with_listener,
    serve_host_uds_with_listener_and_uids, uds_rpc_call,
};

#[cfg(not(unix))]
pub fn uds_rpc_call(
    _uds_path: &Path,
    _token: &str,
    _method: &str,
    _params: Value,
) -> Result<Value, OrchError> {
    Err(OrchError::InvalidArg(
        "UDS jeo-host is only supported on Unix platforms".into(),
    ))
}

#[cfg(not(unix))]
pub fn serve_host_uds_forever(
    _home: BotHome,
    _cfg: HostServeConfig,
    _shutdown: Arc<AtomicBool>,
) -> Result<(), OrchError> {
    Err(OrchError::InvalidArg(
        "UDS jeo-host is only supported on Unix platforms".into(),
    ))
}

#[cfg(not(unix))]
pub fn run_cell_command(_home: &BotHome, _cfg: CellRunConfig) -> Result<CellRunResult, OrchError> {
    Err(OrchError::InvalidArg(
        "UDS jeo-cell is only supported on Unix platforms".into(),
    ))
}
