//! Wave 4.5A additive SQLite v9 schema & CRUD operations (Pass 2 hardened):
//! - `sentinel_approvals` (D1 — H2 strict binding to `resource_digest`, `bot_slug`, `space_slug`, `session_id`; M18 revocable)
//! - `turn_taint_state` (D1)
//! - `vault_entries` (D3 — metadata ONLY, zero secret columns; L5 idempotent revoke)
//! - `activity_log` (D4 — H7 length-prefixed HMAC-SHA256 + external authenticated `activity-head.json`)
//! - `spaces` (D4)
//! - `goals` (D4 — M1 composite PK `(space_slug, slug)`)
//! - `browser_profiles` & `browser_sessions` (D5)

use crate::{
    ensure_private_dir, now_iso, random_hex, write_private_file, BotHome, StateDb, StoreError,
};
use jeo_bot_policy::{
    canonical_resource_digest, constant_time_eq, hex_decode, hex_encode, hmac_sha256,
    redact_secrets, sha256_hex,
};
use jeo_bot_types::{
    ActivityChainVerification, ActivityLogEntry, ApprovalDecisionStatus, ApprovalScope,
    BrowserProfileRecord, BrowserSessionRecord, GoalCriterion, GoalMilestone, GoalRecord,
    GoalStatus, SafetyVerdict, SandboxMode, SentinelApprovalRecord, SpaceRecord, TurnTaintRecord,
    VaultEntryMetadata,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub const ACTIVITY_GENESIS_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
pub const ACTIVITY_KEY_FILE_NAME: &str = "activity.key";
pub const ACTIVITY_HEAD_FILE_NAME: &str = "activity-head.json";
pub const ACTIVITY_HEAD_LOCK_FILE_NAME: &str = "activity-head.lock";
pub const ACTIVITY_HWM_META_KEY: &str = "activity_chain_hwm";

const IN_MEMORY_ACTIVITY_KEY: [u8; 32] = [0xA5u8; 32];

pub(crate) const SCHEMA_V9_SQL: &str = "
CREATE TABLE IF NOT EXISTS sentinel_approvals (
    id TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    action TEXT NOT NULL,
    resource TEXT NOT NULL DEFAULT '',
    resource_digest TEXT NOT NULL DEFAULT '',
    space_slug TEXT,
    bot_slug TEXT,
    session_id TEXT,
    provenance_tier TEXT NOT NULL DEFAULT 'untrusted',
    tainted INTEGER NOT NULL DEFAULT 0,
    risk_bps INTEGER NOT NULL DEFAULT 0,
    summary TEXT NOT NULL DEFAULT '',
    scope TEXT NOT NULL DEFAULT 'once',
    status TEXT NOT NULL DEFAULT 'pending',
    consumed INTEGER NOT NULL DEFAULT 0,
    decided_by TEXT,
    decision_note TEXT,
    expires_at TEXT,
    receipt_hash TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sentinel_approvals_status
    ON sentinel_approvals(status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_sentinel_approvals_scope
    ON sentinel_approvals(status, category, action, session_id, space_slug);
CREATE INDEX IF NOT EXISTS idx_sentinel_approvals_binding
    ON sentinel_approvals(status, category, action, resource_digest, bot_slug, space_slug, session_id);

CREATE TABLE IF NOT EXISTS turn_taint_state (
    session_id TEXT PRIMARY KEY,
    provenance_tier TEXT NOT NULL,
    source TEXT NOT NULL,
    tainted INTEGER NOT NULL DEFAULT 1,
    risk_bps INTEGER NOT NULL DEFAULT 0,
    reason TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS vault_entries (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL DEFAULT 'default',
    scope TEXT NOT NULL,
    kind TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    origin_pin TEXT,
    storage_backend TEXT NOT NULL,
    revocation_generation INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    revoked_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_vault_entries_space
    ON vault_entries(space_slug, kind, revoked_at);

CREATE TABLE IF NOT EXISTS activity_log (
    seq INTEGER PRIMARY KEY,
    prev_hash TEXT NOT NULL,
    entry_hash TEXT NOT NULL,
    space_slug TEXT,
    bot_slug TEXT,
    actor TEXT NOT NULL,
    category TEXT NOT NULL,
    action TEXT NOT NULL,
    provenance_tier TEXT NOT NULL,
    safety_verdict TEXT NOT NULL,
    summary TEXT NOT NULL,
    receipt_hash TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_activity_log_cat_time
    ON activity_log(category, seq DESC);
CREATE INDEX IF NOT EXISTS idx_activity_log_space
    ON activity_log(space_slug, seq DESC);

CREATE TABLE IF NOT EXISTS spaces (
    slug TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    workspace_path TEXT NOT NULL,
    default_bot TEXT,
    access_mode TEXT NOT NULL DEFAULT 'readonly',
    kg_namespace TEXT NOT NULL,
    browser_profile_id TEXT,
    sandbox_mode TEXT NOT NULL DEFAULT 'auto',
    archived INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS goals (
    slug TEXT NOT NULL,
    space_slug TEXT NOT NULL DEFAULT 'default',
    title TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active',
    progress_pct INTEGER NOT NULL DEFAULT 0,
    objective TEXT NOT NULL DEFAULT '',
    criteria_json TEXT NOT NULL DEFAULT '[]',
    milestones_json TEXT NOT NULL DEFAULT '[]',
    item_ids_json TEXT NOT NULL DEFAULT '[]',
    file_path TEXT NOT NULL,
    file_sha256 TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (space_slug, slug)
);
CREATE INDEX IF NOT EXISTS idx_goals_space_status
    ON goals(space_slug, status);

CREATE TABLE IF NOT EXISTS browser_profiles (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL UNIQUE,
    profile_dir TEXT NOT NULL,
    mode_octal TEXT NOT NULL DEFAULT '0700',
    reset_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS browser_sessions (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    last_url TEXT NOT NULL DEFAULT '',
    engine TEXT NOT NULL DEFAULT 'http',
    safety_verdict TEXT NOT NULL DEFAULT 'allow',
    tainted INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_browser_sessions_space
    ON browser_sessions(space_slug, updated_at DESC);
";

#[derive(Debug, Clone)]
pub struct NewActivityEvent {
    pub space_slug: Option<String>,
    pub bot_slug: Option<String>,
    pub actor: String,
    pub category: String,
    pub action: String,
    pub provenance_tier: String,
    pub safety_verdict: String,
    pub summary: String,
    pub receipt_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ActivityHeadCheckpoint {
    version: u32,
    last_seq: i64,
    row_count: usize,
    last_entry_hash: String,
    #[serde(default)]
    prev_seq: i64,
    #[serde(default)]
    prev_entry_hash: String,
    #[serde(default)]
    tamper_detected: bool,
    #[serde(default)]
    tamper_reason: Option<String>,
    hmac: String,
}

#[derive(Debug, Clone)]
enum CheckpointState {
    Missing,
    Corrupt(String),
    Valid(ActivityHeadCheckpoint),
}

fn compute_legacy_v1_activity_hash(e: &ActivityLogEntry) -> String {
    let payload = format!(
        "v1|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        e.seq,
        e.prev_hash,
        e.space_slug.as_deref().unwrap_or(""),
        e.bot_slug.as_deref().unwrap_or(""),
        e.actor,
        e.category,
        e.action,
        e.provenance_tier,
        e.safety_verdict,
        e.summary,
        e.receipt_hash.as_deref().unwrap_or(""),
        e.created_at
    );
    sha256_hex(payload.as_bytes())
}

fn push_lp_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u64).to_be_bytes());
    buf.extend_from_slice(s.as_bytes());
}

fn push_lp_opt(buf: &mut Vec<u8>, s: Option<&str>) {
    match s {
        None => buf.push(0u8),
        Some(v) => {
            buf.push(1u8);
            push_lp_str(buf, v);
        }
    }
}

/// H7: Length-prefixed canonical v2 encoding + HMAC-SHA256.
/// Eliminates delimiter-shifting (`|`) and `NULL` vs `""` ambiguities.
#[allow(clippy::too_many_arguments)]
pub fn compute_activity_hash_keyed(
    key: &[u8; 32],
    seq: i64,
    prev_hash: &str,
    space_slug: Option<&str>,
    bot_slug: Option<&str>,
    actor: &str,
    category: &str,
    action: &str,
    provenance_tier: &str,
    safety_verdict: &str,
    summary: &str,
    receipt_hash: Option<&str>,
    created_at: &str,
) -> String {
    let mut buf = Vec::with_capacity(256 + summary.len());
    push_lp_str(&mut buf, "jeo-activity-v2");
    buf.extend_from_slice(&seq.to_be_bytes());
    push_lp_str(&mut buf, prev_hash);
    push_lp_opt(&mut buf, space_slug);
    push_lp_opt(&mut buf, bot_slug);
    push_lp_str(&mut buf, actor);
    push_lp_str(&mut buf, category);
    push_lp_str(&mut buf, action);
    push_lp_str(&mut buf, provenance_tier);
    push_lp_str(&mut buf, safety_verdict);
    push_lp_str(&mut buf, summary);
    push_lp_opt(&mut buf, receipt_hash);
    push_lp_str(&mut buf, created_at);
    hex_encode(&hmac_sha256(key, &buf))
}

/// Back-compat wrapper using in-memory domain key (prefer `compute_activity_hash_keyed`).
#[allow(clippy::too_many_arguments)]
pub fn compute_activity_hash(
    seq: i64,
    prev_hash: &str,
    space_slug: Option<&str>,
    bot_slug: Option<&str>,
    actor: &str,
    category: &str,
    action: &str,
    provenance_tier: &str,
    safety_verdict: &str,
    summary: &str,
    receipt_hash: Option<&str>,
    created_at: &str,
) -> String {
    compute_activity_hash_keyed(
        &IN_MEMORY_ACTIVITY_KEY,
        seq,
        prev_hash,
        space_slug,
        bot_slug,
        actor,
        category,
        action,
        provenance_tier,
        safety_verdict,
        summary,
        receipt_hash,
        created_at,
    )
}

fn compute_head_hmac_v2(
    key: &[u8; 32],
    version: u32,
    last_seq: i64,
    row_count: usize,
    last_entry_hash: &str,
) -> String {
    let mut buf = Vec::with_capacity(128);
    push_lp_str(&mut buf, "jeo-activity-head-v2");
    buf.extend_from_slice(&version.to_be_bytes());
    buf.extend_from_slice(&last_seq.to_be_bytes());
    buf.extend_from_slice(&(row_count as u64).to_be_bytes());
    push_lp_str(&mut buf, last_entry_hash);
    hex_encode(&hmac_sha256(key, &buf))
}

#[allow(clippy::too_many_arguments)]
fn compute_checkpoint_hmac(
    key: &[u8; 32],
    domain: &str,
    version: u32,
    last_seq: i64,
    row_count: usize,
    last_entry_hash: &str,
    tamper_detected: bool,
    tamper_reason: Option<&str>,
) -> String {
    let mut buf = Vec::with_capacity(160);
    push_lp_str(&mut buf, domain);
    buf.extend_from_slice(&version.to_be_bytes());
    buf.extend_from_slice(&last_seq.to_be_bytes());
    buf.extend_from_slice(&(row_count as u64).to_be_bytes());
    push_lp_str(&mut buf, last_entry_hash);
    buf.push(u8::from(tamper_detected));
    push_lp_opt(&mut buf, tamper_reason);
    hex_encode(&hmac_sha256(key, &buf))
}

#[allow(clippy::too_many_arguments)]
fn compute_head_hmac_v4(
    key: &[u8; 32],
    last_seq: i64,
    row_count: usize,
    last_entry_hash: &str,
    prev_seq: i64,
    prev_entry_hash: &str,
    tamper_detected: bool,
    tamper_reason: Option<&str>,
) -> String {
    let mut buf = Vec::with_capacity(224);
    push_lp_str(&mut buf, "jeo-activity-head-v4");
    buf.extend_from_slice(&4u32.to_be_bytes());
    buf.extend_from_slice(&last_seq.to_be_bytes());
    buf.extend_from_slice(&(row_count as u64).to_be_bytes());
    push_lp_str(&mut buf, last_entry_hash);
    buf.extend_from_slice(&prev_seq.to_be_bytes());
    push_lp_str(&mut buf, prev_entry_hash);
    buf.push(u8::from(tamper_detected));
    push_lp_opt(&mut buf, tamper_reason);
    hex_encode(&hmac_sha256(key, &buf))
}

fn verify_head_checkpoint_hmac(key: &[u8; 32], cp: &ActivityHeadCheckpoint) -> bool {
    let expected = match cp.version {
        2 => compute_head_hmac_v2(key, 2, cp.last_seq, cp.row_count, &cp.last_entry_hash),
        3 => compute_checkpoint_hmac(
            key,
            "jeo-activity-head-v3",
            3,
            cp.last_seq,
            cp.row_count,
            &cp.last_entry_hash,
            cp.tamper_detected,
            cp.tamper_reason.as_deref(),
        ),
        4 => compute_head_hmac_v4(
            key,
            cp.last_seq,
            cp.row_count,
            &cp.last_entry_hash,
            cp.prev_seq,
            &cp.prev_entry_hash,
            cp.tamper_detected,
            cp.tamper_reason.as_deref(),
        ),
        _ => return false,
    };
    constant_time_eq(cp.hmac.as_bytes(), expected.as_bytes())
}

fn verify_hwm_checkpoint_hmac(key: &[u8; 32], cp: &ActivityHeadCheckpoint) -> bool {
    if cp.version != 1 {
        return false;
    }
    let expected = compute_checkpoint_hmac(
        key,
        "jeo-activity-hwm-v1",
        1,
        cp.last_seq,
        cp.row_count,
        &cp.last_entry_hash,
        cp.tamper_detected,
        cp.tamper_reason.as_deref(),
    );
    constant_time_eq(cp.hmac.as_bytes(), expected.as_bytes())
}

fn ensure_private_key_file_mode(path: &Path) -> Result<(), StoreError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(StoreError::InvalidArg(format!(
            "refusing symlink or non-regular activity key file '{}'",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if (mode & 0o077) != 0 {
            return Err(StoreError::InvalidArg(format!(
                "insecure permissions {mode:04o} on activity key '{}' (expected 0600)",
                path.display()
            )));
        }
    }
    Ok(())
}

fn load_activity_key_existing(home_root: &Path) -> Result<Option<[u8; 32]>, StoreError> {
    let key_path = home_root.join(ACTIVITY_KEY_FILE_NAME);
    if !key_path.exists() && fs::symlink_metadata(&key_path).is_err() {
        return Ok(None);
    }
    ensure_private_key_file_mode(&key_path)?;
    let raw = fs::read_to_string(&key_path)?;
    let bytes = hex_decode(raw.trim())
        .filter(|b| b.len() == 32)
        .ok_or_else(|| {
            StoreError::InvalidArg("corrupt activity.key (expected 64 hex chars)".into())
        })?;
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(Some(key))
}

fn is_fresh_genesis_head_file(head_path: &Path) -> bool {
    fs::symlink_metadata(head_path).is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
        && fs::read_to_string(head_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<ActivityHeadCheckpoint>(&raw).ok())
            .is_some_and(|cp| {
                cp.last_seq == 0
                    && cp.row_count == 0
                    && !cp.tamper_detected
                    && cp.last_entry_hash == ACTIVITY_GENESIS_HASH
            })
}

fn init_activity_key_and_genesis_head(
    home_root: &Path,
    allow_genesis_head: bool,
) -> Result<([u8; 32], bool), StoreError> {
    if let Some(k) = load_activity_key_existing(home_root)? {
        return Ok((k, true));
    }
    ensure_private_dir(home_root)?;
    let key_hex = random_hex(32)?;
    let bytes = hex_decode(&key_hex).expect("random_hex(32) yields 32 bytes");
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    let head_path = home_root.join(ACTIVITY_HEAD_FILE_NAME);
    let head_exists = head_path.exists() || fs::symlink_metadata(&head_path).is_ok();
    // M-2: Write & fsync genesis `activity-head.json` (seq=0) BEFORE atomically writing
    // `activity.key` (0600) so an existing `activity.key` with a missing head ALWAYS means tampering.
    // If a prior fresh-home SIGKILL landed between writing the genesis head and writing `activity.key`,
    // re-sign the fresh genesis head under the newly generated key (never overwriting seq>0 or tampered heads).
    if allow_genesis_head && (!head_exists || is_fresh_genesis_head_file(&head_path)) {
        write_activity_head_v4(
            home_root,
            &key,
            0,
            0,
            ACTIVITY_GENESIS_HASH,
            0,
            "",
            false,
            None,
        )?;
    }
    write_private_file(&home_root.join(ACTIVITY_KEY_FILE_NAME), key_hex.as_bytes())?;
    Ok((key, false))
}

fn load_or_create_activity_key(home_root: &Path) -> Result<[u8; 32], StoreError> {
    Ok(init_activity_key_and_genesis_head(home_root, false)?.0)
}

#[allow(clippy::too_many_arguments)]
fn write_activity_head_v4(
    home_root: &Path,
    key: &[u8; 32],
    last_seq: i64,
    row_count: usize,
    last_entry_hash: &str,
    prev_seq: i64,
    prev_entry_hash: &str,
    tamper_detected: bool,
    tamper_reason: Option<&str>,
) -> Result<(), StoreError> {
    let hmac = compute_head_hmac_v4(
        key,
        last_seq,
        row_count,
        last_entry_hash,
        prev_seq,
        prev_entry_hash,
        tamper_detected,
        tamper_reason,
    );
    let cp = ActivityHeadCheckpoint {
        version: 4,
        last_seq,
        row_count,
        last_entry_hash: last_entry_hash.to_string(),
        prev_seq,
        prev_entry_hash: prev_entry_hash.to_string(),
        tamper_detected,
        tamper_reason: tamper_reason.map(str::to_string),
        hmac,
    };
    let bytes = serde_json::to_vec_pretty(&cp)?;
    write_private_file(&home_root.join(ACTIVITY_HEAD_FILE_NAME), &bytes)?;
    // M-3: Clean up any orphaned `activity-head.tmp.*` files left behind by prior killed writes
    // (safe because caller holds exclusive `activity-head.lock`).
    if let Ok(entries) = fs::read_dir(home_root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("activity-head.tmp.") {
                let p = entry.path();
                if fs::symlink_metadata(&p)
                    .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
                {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
    Ok(())
}

fn write_activity_head(
    home_root: &Path,
    key: &[u8; 32],
    last_seq: i64,
    row_count: usize,
    last_entry_hash: &str,
    tamper_detected: bool,
    tamper_reason: Option<&str>,
) -> Result<(), StoreError> {
    write_activity_head_v4(
        home_root,
        key,
        last_seq,
        row_count,
        last_entry_hash,
        last_seq.saturating_sub(1),
        "",
        tamper_detected,
        tamper_reason,
    )
}

fn write_activity_hwm(
    conn: &Connection,
    key: &[u8; 32],
    last_seq: i64,
    row_count: usize,
    last_entry_hash: &str,
    tamper_detected: bool,
    tamper_reason: Option<&str>,
) -> Result<(), StoreError> {
    let hmac = compute_checkpoint_hmac(
        key,
        "jeo-activity-hwm-v1",
        1,
        last_seq,
        row_count,
        last_entry_hash,
        tamper_detected,
        tamper_reason,
    );
    let cp = ActivityHeadCheckpoint {
        version: 1,
        last_seq,
        row_count,
        last_entry_hash: last_entry_hash.to_string(),
        prev_seq: last_seq.saturating_sub(1),
        prev_entry_hash: String::new(),
        tamper_detected,
        tamper_reason: tamper_reason.map(str::to_string),
        hmac,
    };
    let json_s = serde_json::to_string(&cp)?;
    conn.execute(
        "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![ACTIVITY_HWM_META_KEY, json_s, now_iso()],
    )?;
    Ok(())
}

fn read_activity_head_state(home_root: &Path, key: &[u8; 32]) -> CheckpointState {
    let head_path = home_root.join(ACTIVITY_HEAD_FILE_NAME);
    if !head_path.exists() && fs::symlink_metadata(&head_path).is_err() {
        return CheckpointState::Missing;
    }
    let meta = match fs::symlink_metadata(&head_path) {
        Ok(m) => m,
        Err(e) => return CheckpointState::Corrupt(format!("activity-head.json stat failed: {e}")),
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return CheckpointState::Corrupt(
            "activity-head.json must be a regular non-symlink file".into(),
        );
    }
    let raw = match fs::read_to_string(&head_path) {
        Ok(s) => s,
        Err(e) => return CheckpointState::Corrupt(format!("activity-head.json read failed: {e}")),
    };
    let cp: ActivityHeadCheckpoint = match serde_json::from_str(&raw) {
        Ok(c) => c,
        Err(e) => return CheckpointState::Corrupt(format!("corrupt activity-head.json: {e}")),
    };
    if !verify_head_checkpoint_hmac(key, &cp) {
        return CheckpointState::Corrupt(
            "external activity-head.json HMAC verification failed".into(),
        );
    }
    CheckpointState::Valid(cp)
}

fn read_activity_hwm_state(conn: &Connection, key: &[u8; 32]) -> CheckpointState {
    let raw_opt: Option<String> = conn
        .query_row(
            "SELECT value FROM state_meta WHERE key = ?1",
            params![ACTIVITY_HWM_META_KEY],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(raw) = raw_opt else {
        return CheckpointState::Missing;
    };
    let cp: ActivityHeadCheckpoint = match serde_json::from_str(&raw) {
        Ok(c) => c,
        Err(e) => return CheckpointState::Corrupt(format!("corrupt activity_chain_hwm: {e}")),
    };
    if !verify_hwm_checkpoint_hmac(key, &cp) {
        return CheckpointState::Corrupt("activity_chain_hwm HMAC verification failed".into());
    }
    CheckpointState::Valid(cp)
}

fn read_activity_db_stats(conn: &Connection) -> Result<(i64, usize, String), StoreError> {
    let (count, max_seq): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(MAX(seq), 0) FROM activity_log",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let last_hash = if count == 0 {
        ACTIVITY_GENESIS_HASH.to_string()
    } else {
        conn.query_row(
            "SELECT entry_hash FROM activity_log WHERE seq = ?1",
            params![max_seq],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| ACTIVITY_GENESIS_HASH.to_string())
    };
    Ok((max_seq, count.max(0) as usize, last_hash))
}

fn verify_db_row_hmac_matches(
    conn: &Connection,
    key: &[u8; 32],
    seq: i64,
) -> Option<ActivityLogEntry> {
    let entry = conn
        .query_row(
            "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                    category, action, provenance_tier, safety_verdict, summary,
                    receipt_hash, created_at
             FROM activity_log WHERE seq = ?1",
            params![seq],
            row_to_activity,
        )
        .optional()
        .ok()??;
    let computed = compute_activity_hash_keyed(
        key,
        entry.seq,
        &entry.prev_hash,
        entry.space_slug.as_deref(),
        entry.bot_slug.as_deref(),
        &entry.actor,
        &entry.category,
        &entry.action,
        &entry.provenance_tier,
        &entry.safety_verdict,
        &entry.summary,
        entry.receipt_hash.as_deref(),
        &entry.created_at,
    );
    constant_time_eq(computed.as_bytes(), entry.entry_hash.as_bytes()).then_some(entry)
}

fn verify_full_db_chain_matches(
    conn: &Connection,
    key: &[u8; 32],
    anchor_seq: i64,
    anchor_hash: &str,
) -> bool {
    let Ok(mut stmt) = conn.prepare(
        "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                category, action, provenance_tier, safety_verdict, summary,
                receipt_hash, created_at
         FROM activity_log
         ORDER BY seq ASC",
    ) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], row_to_activity) else {
        return false;
    };
    let mut expected_seq = 1i64;
    let mut expected_prev = ACTIVITY_GENESIS_HASH.to_string();
    let mut saw_anchor = anchor_seq == 0 && anchor_hash == ACTIVITY_GENESIS_HASH;
    for r in rows {
        let Ok(e) = r else {
            return false;
        };
        if e.seq != expected_seq
            || !constant_time_eq(e.prev_hash.as_bytes(), expected_prev.as_bytes())
        {
            return false;
        }
        let computed = compute_activity_hash_keyed(
            key,
            e.seq,
            &e.prev_hash,
            e.space_slug.as_deref(),
            e.bot_slug.as_deref(),
            &e.actor,
            &e.category,
            &e.action,
            &e.provenance_tier,
            &e.safety_verdict,
            &e.summary,
            e.receipt_hash.as_deref(),
            &e.created_at,
        );
        if !constant_time_eq(computed.as_bytes(), e.entry_hash.as_bytes()) {
            return false;
        }
        if e.seq == anchor_seq && constant_time_eq(e.entry_hash.as_bytes(), anchor_hash.as_bytes())
        {
            saw_anchor = true;
        }
        expected_prev = e.entry_hash;
        expected_seq += 1;
    }
    saw_anchor
}

/// M-3: Verifies whether DB matches `head` exactly OR is 1 row ahead via a crash-recovered
/// post-COMMIT append whose keyed HMAC validly chains from `head.last_entry_hash`.
/// NEVER treats `db_max_seq < cp.last_seq` as clean (that detects R2 tail deletion!).
fn db_matches_head_or_crash_ahead(
    conn: &Connection,
    key: &[u8; 32],
    cp: &ActivityHeadCheckpoint,
    db_max_seq: i64,
    db_count: usize,
    db_last_hash: &str,
) -> bool {
    if cp.last_seq == db_max_seq
        && cp.row_count == db_count
        && constant_time_eq(cp.last_entry_hash.as_bytes(), db_last_hash.as_bytes())
    {
        return true;
    }
    if db_max_seq == cp.last_seq.saturating_add(1) && db_count == cp.row_count.saturating_add(1) {
        let anchor_ok = if cp.last_seq == 0 {
            constant_time_eq(
                cp.last_entry_hash.as_bytes(),
                ACTIVITY_GENESIS_HASH.as_bytes(),
            )
        } else {
            verify_db_row_hmac_matches(conn, key, cp.last_seq).is_some_and(|r| {
                constant_time_eq(r.entry_hash.as_bytes(), cp.last_entry_hash.as_bytes())
            })
        };
        if anchor_ok {
            if let Some(tip) = verify_db_row_hmac_matches(conn, key, db_max_seq) {
                return constant_time_eq(tip.prev_hash.as_bytes(), cp.last_entry_hash.as_bytes())
                    && constant_time_eq(tip.entry_hash.as_bytes(), db_last_hash.as_bytes());
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn assess_activity_consistency(
    conn: &Connection,
    key: &[u8; 32],
    head: &CheckpointState,
    hwm: &CheckpointState,
    db_max_seq: i64,
    db_count: usize,
    db_last_hash: &str,
    key_existed_before: bool,
) -> (bool, Option<String>) {
    // Sticky latch: preserve any pre-existing tamper marker until explicit owner reset-latch!
    if let CheckpointState::Valid(cp) = head {
        if cp.tamper_detected {
            return (
                true,
                Some(
                    cp.tamper_reason
                        .clone()
                        .unwrap_or_else(|| "persistent_tamper_latched".into()),
                ),
            );
        }
    }
    if let CheckpointState::Valid(h) = hwm {
        if h.tamper_detected {
            return (
                true,
                Some(
                    h.tamper_reason
                        .clone()
                        .unwrap_or_else(|| "persistent_tamper_latched".into()),
                ),
            );
        }
    }
    if let CheckpointState::Corrupt(r) = head {
        return (true, Some(r.clone()));
    }
    if let CheckpointState::Corrupt(r) = hwm {
        return (true, Some(r.clone()));
    }
    if let CheckpointState::Valid(cp) = head {
        if !db_matches_head_or_crash_ahead(conn, key, cp, db_max_seq, db_count, db_last_hash) {
            return (
                true,
                Some(format!(
                    "pre_append_head_mismatch: expected seq={}/count={}, db seq={db_max_seq}/count={db_count}",
                    cp.last_seq, cp.row_count
                )),
            );
        }
    }
    if let CheckpointState::Valid(h) = hwm {
        if db_max_seq < h.last_seq || db_count < h.row_count {
            return (
                true,
                Some(format!(
                    "pre_append_hwm_mismatch: expected seq={}/count={}, db seq={db_max_seq}/count={db_count}",
                    h.last_seq, h.row_count
                )),
            );
        } else if db_max_seq == h.last_seq {
            if h.row_count != db_count
                || !constant_time_eq(h.last_entry_hash.as_bytes(), db_last_hash.as_bytes())
            {
                return (
                    true,
                    Some(format!(
                        "pre_append_hwm_mismatch: expected seq={}/count={}, db seq={db_max_seq}/count={db_count}",
                        h.last_seq, h.row_count
                    )),
                );
            }
        } else {
            // M-3: `db_max_seq > h.last_seq` (e.g. Pass-2 daemon appended without updating HWM).
            // Accept ONLY when `head` is valid AND the full DB HMAC chain verifies through `h`.
            let head_valid = matches!(head, CheckpointState::Valid(_));
            if !head_valid
                || !verify_full_db_chain_matches(conn, key, h.last_seq, &h.last_entry_hash)
            {
                return (
                    true,
                    Some(format!(
                        "pre_append_hwm_mismatch: unverified rows ahead of hwm seq={}/count={}, db seq={db_max_seq}/count={db_count}",
                        h.last_seq, h.row_count
                    )),
                );
            }
        }
    }
    if matches!(head, CheckpointState::Missing) {
        if db_count > 0 {
            return (
                true,
                Some(format!(
                    "pre_append_missing_head: activity-head.json missing while db has {db_count} row(s)"
                )),
            );
        }
        if matches!(hwm, CheckpointState::Valid(h) if h.row_count > 0) {
            return (
                true,
                Some(
                    "pre_append_wipe_detected: activity-head.json missing and db empty despite hwm"
                        .into(),
                ),
            );
        }
        if key_existed_before {
            return (
                true,
                Some(
                    "pre_append_head_deleted: activity.key exists while activity-head.json missing"
                        .into(),
                ),
            );
        }
    }
    (false, None)
}

fn merge_tamper_latch(
    head: &CheckpointState,
    hwm: &CheckpointState,
    db_max_seq: i64,
    db_count: usize,
    db_last_hash: &str,
    key_existed_before: bool,
) -> (bool, Option<String>) {
    // Kept for schema v9 upgrade seeding when no connection-level HMAC check is needed.
    if let CheckpointState::Valid(cp) = head {
        if cp.tamper_detected {
            return (
                true,
                Some(
                    cp.tamper_reason
                        .clone()
                        .unwrap_or_else(|| "persistent_tamper_latched".into()),
                ),
            );
        }
    }
    if let CheckpointState::Valid(h) = hwm {
        if h.tamper_detected {
            return (
                true,
                Some(
                    h.tamper_reason
                        .clone()
                        .unwrap_or_else(|| "persistent_tamper_latched".into()),
                ),
            );
        }
    }
    if let CheckpointState::Corrupt(r) = head {
        return (true, Some(r.clone()));
    }
    if let CheckpointState::Corrupt(r) = hwm {
        return (true, Some(r.clone()));
    }
    if let CheckpointState::Valid(cp) = head {
        if cp.last_seq != db_max_seq
            || cp.row_count != db_count
            || !constant_time_eq(cp.last_entry_hash.as_bytes(), db_last_hash.as_bytes())
        {
            return (
                true,
                Some(format!(
                    "pre_append_head_mismatch: expected seq={}/count={}, db seq={db_max_seq}/count={db_count}",
                    cp.last_seq, cp.row_count
                )),
            );
        }
    }
    if let CheckpointState::Valid(h) = hwm {
        if h.last_seq != db_max_seq
            || h.row_count != db_count
            || !constant_time_eq(h.last_entry_hash.as_bytes(), db_last_hash.as_bytes())
        {
            return (
                true,
                Some(format!(
                    "pre_append_hwm_mismatch: expected seq={}/count={}, db seq={db_max_seq}/count={db_count}",
                    h.last_seq, h.row_count
                )),
            );
        }
    }
    if matches!(head, CheckpointState::Missing) {
        if db_count > 0 {
            return (
                true,
                Some(format!(
                    "pre_append_missing_head: activity-head.json missing while db has {db_count} row(s)"
                )),
            );
        }
        if matches!(hwm, CheckpointState::Valid(h) if h.row_count > 0) {
            return (
                true,
                Some(
                    "pre_append_wipe_detected: activity-head.json missing and db empty despite hwm"
                        .into(),
                ),
            );
        }
        if key_existed_before {
            return (
                true,
                Some(
                    "pre_append_head_deleted: activity.key exists while activity-head.json missing"
                        .into(),
                ),
            );
        }
    }
    (false, None)
}

fn row_to_sentinel(row: &Row<'_>) -> rusqlite::Result<SentinelApprovalRecord> {
    let scope_s: String = row.get(12)?;
    let status_s: String = row.get(13)?;
    Ok(SentinelApprovalRecord {
        id: row.get(0)?,
        category: row.get(1)?,
        action: row.get(2)?,
        resource: row.get(3)?,
        resource_digest: row.get(4)?,
        space_slug: row.get(5)?,
        bot_slug: row.get(6)?,
        session_id: row.get(7)?,
        provenance_tier: row.get(8)?,
        tainted: row.get::<_, i64>(9)? != 0,
        risk_bps: row.get::<_, i64>(10)?.clamp(0, 10_000) as u16,
        summary: row.get(11)?,
        scope: ApprovalScope::from_str(&scope_s).unwrap_or(ApprovalScope::Once),
        status: ApprovalDecisionStatus::from_str(&status_s)
            .unwrap_or(ApprovalDecisionStatus::Pending),
        consumed: row.get::<_, i64>(14)? != 0,
        decided_by: row.get(15)?,
        decision_note: row.get(16)?,
        expires_at: row.get(17)?,
        receipt_hash: row.get(18)?,
        created_at: row.get(19)?,
        updated_at: row.get(20)?,
    })
}

fn row_to_vault(row: &Row<'_>) -> rusqlite::Result<VaultEntryMetadata> {
    Ok(VaultEntryMetadata {
        id: row.get(0)?,
        space_slug: row.get(1)?,
        scope: row.get(2)?,
        kind: row.get(3)?,
        label: row.get(4)?,
        origin_pin: row.get(5)?,
        storage_backend: row.get(6)?,
        revocation_generation: row.get::<_, i64>(7)?.max(0) as u64,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        revoked_at: row.get(10)?,
    })
}

fn row_to_activity(row: &Row<'_>) -> rusqlite::Result<ActivityLogEntry> {
    Ok(ActivityLogEntry {
        seq: row.get(0)?,
        prev_hash: row.get(1)?,
        entry_hash: row.get(2)?,
        space_slug: row.get(3)?,
        bot_slug: row.get(4)?,
        actor: row.get(5)?,
        category: row.get(6)?,
        action: row.get(7)?,
        provenance_tier: row.get(8)?,
        safety_verdict: row.get(9)?,
        summary: row.get(10)?,
        receipt_hash: row.get(11)?,
        created_at: row.get(12)?,
    })
}

fn row_to_space(row: &Row<'_>) -> rusqlite::Result<SpaceRecord> {
    let sm_s: String = row.get(7)?;
    Ok(SpaceRecord {
        slug: row.get(0)?,
        display_name: row.get(1)?,
        workspace_path: row.get(2)?,
        default_bot: row.get(3)?,
        access_mode: row.get(4)?,
        kg_namespace: row.get(5)?,
        browser_profile_id: row.get(6)?,
        sandbox_mode: SandboxMode::from_str(&sm_s).unwrap_or(SandboxMode::Auto),
        archived: row.get::<_, i64>(8)? != 0,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn row_to_goal(row: &Row<'_>) -> rusqlite::Result<GoalRecord> {
    let st_s: String = row.get(3)?;
    let crit_s: String = row.get(6)?;
    let ms_s: String = row.get(7)?;
    let items_s: String = row.get(8)?;
    Ok(GoalRecord {
        slug: row.get(0)?,
        space_slug: row.get(1)?,
        title: row.get(2)?,
        status: GoalStatus::from_str(&st_s).unwrap_or(GoalStatus::Active),
        progress_pct: row.get::<_, i64>(4)?.clamp(0, 100) as u8,
        objective: row.get(5)?,
        criteria: serde_json::from_str::<Vec<GoalCriterion>>(&crit_s).unwrap_or_default(),
        milestones: serde_json::from_str::<Vec<GoalMilestone>>(&ms_s).unwrap_or_default(),
        item_ids: serde_json::from_str::<Vec<String>>(&items_s).unwrap_or_default(),
        file_path: row.get(9)?,
        file_sha256: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn parse_safety_verdict(s: &str) -> SafetyVerdict {
    match s {
        "quarantine_fence" => SafetyVerdict::QuarantineFence,
        "require_approval" => SafetyVerdict::RequireApproval,
        "deny" => SafetyVerdict::Deny,
        _ => SafetyVerdict::Allow,
    }
}

fn table_has_col(conn: &Connection, table: &str, col: &str) -> Result<bool, StoreError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table});"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for r in rows {
        if r? == col {
            return Ok(true);
        }
    }
    Ok(false)
}

impl StateDb {
    fn home_root_dir(&self) -> Option<PathBuf> {
        self.db_path
            .as_deref()
            .and_then(|p| p.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
    }

    /// Additive idempotent Pass-2 upgrade for existing Pass-1 `v9` databases (keeps `SCHEMA_VERSION = 9`).
    pub(crate) fn ensure_v9_enhancements_v2(&self) -> Result<(), StoreError> {
        let marker: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = 'wave45_v9_enhancements_v2'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if marker.is_some() {
            return Ok(());
        }
        let home_root_opt = self.home_root_dir();
        self.with_savepoint("sp_v9_enhancements_v2", |conn| {
            // H2: Add `resource_digest` to `sentinel_approvals` and backfill existing rows.
            if !table_has_col(conn, "sentinel_approvals", "resource_digest")? {
                conn.execute_batch(
                    "ALTER TABLE sentinel_approvals ADD COLUMN resource_digest TEXT NOT NULL DEFAULT '';",
                )?;
            }
            let pending_rows: Vec<(String, String)> = {
                let mut stmt = conn.prepare(
                    "SELECT id, resource FROM sentinel_approvals WHERE resource_digest = ''",
                )?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                let mut out = Vec::new();
                for r in rows {
                    out.push(r?);
                }
                out
            };
            for (id, res) in pending_rows {
                let digest = canonical_resource_digest(&res);
                conn.execute(
                    "UPDATE sentinel_approvals SET resource_digest = ?2 WHERE id = ?1",
                    params![id, digest],
                )?;
            }
            conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_sentinel_approvals_binding
                    ON sentinel_approvals(status, category, action, resource_digest, bot_slug, space_slug, session_id);",
            )?;

            // M1: Migrate `goals` from PRIMARY KEY(slug) -> PRIMARY KEY(space_slug, slug) losslessly.
            let goals_sql: Option<String> = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'goals'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            let needs_goals_rebuild = goals_sql
                .as_deref()
                .is_some_and(|s| !s.to_ascii_lowercase().contains("primary key (space_slug, slug)"));
            if needs_goals_rebuild {
                conn.execute_batch(
                    "CREATE TABLE goals_v2 (
                        slug TEXT NOT NULL,
                        space_slug TEXT NOT NULL DEFAULT 'default',
                        title TEXT NOT NULL,
                        status TEXT NOT NULL DEFAULT 'active',
                        progress_pct INTEGER NOT NULL DEFAULT 0,
                        objective TEXT NOT NULL DEFAULT '',
                        criteria_json TEXT NOT NULL DEFAULT '[]',
                        milestones_json TEXT NOT NULL DEFAULT '[]',
                        item_ids_json TEXT NOT NULL DEFAULT '[]',
                        file_path TEXT NOT NULL,
                        file_sha256 TEXT NOT NULL DEFAULT '',
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL,
                        PRIMARY KEY (space_slug, slug)
                    );
                    INSERT INTO goals_v2(
                        slug, space_slug, title, status, progress_pct, objective,
                        criteria_json, milestones_json, item_ids_json, file_path,
                        file_sha256, created_at, updated_at
                    )
                    SELECT
                        slug, space_slug, title, status, progress_pct, objective,
                        criteria_json, milestones_json, item_ids_json, file_path,
                        file_sha256, created_at, updated_at
                    FROM goals;
                    DROP TABLE goals;
                    ALTER TABLE goals_v2 RENAME TO goals;
                    CREATE INDEX IF NOT EXISTS idx_goals_space_status
                        ON goals(space_slug, status);",
                )?;
            }

            // H7: Re-key and checkpoint pre-existing Pass-1 `v9` activity_log rows with
            // length-prefixed HMAC-SHA256 + external `activity-head.json` when upgrading on disk.
            if let Some(ref home_root) = home_root_opt {
                let row_count: i64 =
                    conn.query_row("SELECT COUNT(*) FROM activity_log", [], |r| r.get(0))?;
                if row_count > 0 && load_activity_key_existing(home_root)?.is_none() {
                    let key = load_or_create_activity_key(home_root)?;
                    let existing_rows: Vec<ActivityLogEntry> = {
                        let mut stmt = conn.prepare(
                            "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                                    category, action, provenance_tier, safety_verdict, summary,
                                    receipt_hash, created_at
                             FROM activity_log
                             ORDER BY seq ASC",
                        )?;
                        let rows = stmt.query_map([], row_to_activity)?;
                        let mut out = Vec::new();
                        for r in rows {
                            out.push(r?);
                        }
                        out
                    };
                    // M-2: Verify legacy Pass-1 v1 SHA-256 chain BEFORE re-keying!
                    let mut v1_expected_seq = 1i64;
                    let mut v1_expected_prev = ACTIVITY_GENESIS_HASH.to_string();
                    let mut prior_v1_tamper: Option<String> = None;
                    for e in &existing_rows {
                        if e.seq != v1_expected_seq
                            || !constant_time_eq(
                                e.prev_hash.as_bytes(),
                                v1_expected_prev.as_bytes(),
                            )
                        {
                            prior_v1_tamper = Some(format!(
                                "prior_v1_tamper_detected at seq {} (expected seq {v1_expected_seq})",
                                e.seq
                            ));
                            break;
                        }
                        let exp_v1 = compute_legacy_v1_activity_hash(e);
                        if !constant_time_eq(e.entry_hash.as_bytes(), exp_v1.as_bytes()) {
                            prior_v1_tamper = Some(format!(
                                "prior_v1_tamper_detected: v1 SHA-256 mismatch at seq {}",
                                e.seq
                            ));
                            break;
                        }
                        v1_expected_prev = e.entry_hash.clone();
                        v1_expected_seq += 1;
                    }

                    let mut prev = ACTIVITY_GENESIS_HASH.to_string();
                    let mut last_seq = 0i64;
                    for e in &existing_rows {
                        let new_hash = compute_activity_hash_keyed(
                            &key,
                            e.seq,
                            &prev,
                            e.space_slug.as_deref(),
                            e.bot_slug.as_deref(),
                            &e.actor,
                            &e.category,
                            &e.action,
                            &e.provenance_tier,
                            &e.safety_verdict,
                            &e.summary,
                            e.receipt_hash.as_deref(),
                            &e.created_at,
                        );
                        conn.execute(
                            "UPDATE activity_log SET prev_hash = ?2, entry_hash = ?3 WHERE seq = ?1",
                            params![e.seq, prev, new_hash],
                        )?;
                        prev = new_hash;
                        last_seq = e.seq;
                    }
                    let td = prior_v1_tamper.is_some();
                    write_activity_hwm(
                        conn,
                        &key,
                        last_seq,
                        existing_rows.len(),
                        &prev,
                        td,
                        prior_v1_tamper.as_deref(),
                    )?;
                    write_activity_head(
                        home_root,
                        &key,
                        last_seq,
                        existing_rows.len(),
                        &prev,
                        td,
                        prior_v1_tamper.as_deref(),
                    )?;
                }
            }

            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at) VALUES ('wave45_v9_enhancements_v2', '1', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = '1', updated_at = excluded.updated_at",
                params![now_iso()],
            )?;
            Ok(())
        })
    }

    /// Additive idempotent Pass-3 upgrade for existing Pass-1 / Pass-2 `v9` databases:
    /// - L-9: Backfills finite `expires_at` (`created_at + 24h`) on `approved` grants where `expires_at IS NULL`.
    /// - M-9: Redacts any raw secrets stored in `sentinel_approvals.resource` (preserving `resource_digest`).
    /// - H-2: Seeds `state_meta['activity_chain_hwm']` from verified Pass-2 `activity-head.json` (latching tamper if mismatched).
    pub(crate) fn ensure_v9_enhancements_v3(&self) -> Result<(), StoreError> {
        let marker: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = 'wave45_v9_enhancements_v3'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if marker.is_some() {
            return Ok(());
        }
        let home_root_opt = self.home_root_dir();
        self.with_savepoint("sp_v9_enhancements_v3", |conn| {
            // L-9: Backfill finite expires_at on approved grants lacking one.
            let unexp: Vec<(String, String)> = {
                let mut stmt = conn.prepare(
                    "SELECT id, created_at FROM sentinel_approvals
                     WHERE status = 'approved' AND expires_at IS NULL",
                )?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                let mut out = Vec::new();
                for r in rows {
                    out.push(r?);
                }
                out
            };
            for (id, created_at) in unexp {
                let base_dt = chrono::DateTime::parse_from_rfc3339(&created_at)
                    .map(|dt| dt.with_timezone(&chrono::Utc))
                    .unwrap_or_else(|_| chrono::Utc::now());
                let exp = (base_dt + chrono::Duration::hours(24))
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                conn.execute(
                    "UPDATE sentinel_approvals SET expires_at = ?2 WHERE id = ?1",
                    params![id, exp],
                )?;
            }

            // M-9: Redact any raw secrets in sentinel_approvals.resource while preserving digest.
            let apr_rows: Vec<(String, String, String)> = {
                let mut stmt = conn.prepare(
                    "SELECT id, resource, resource_digest FROM sentinel_approvals",
                )?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                let mut out = Vec::new();
                for r in rows {
                    out.push(r?);
                }
                out
            };
            for (id, resource, digest) in apr_rows {
                let safe_res = redact_secrets(&resource).text;
                let final_digest = if digest.trim().is_empty() {
                    canonical_resource_digest(&resource)
                } else {
                    digest
                };
                if safe_res != resource {
                    conn.execute(
                        "UPDATE sentinel_approvals SET resource = ?2, resource_digest = ?3 WHERE id = ?1",
                        params![id, safe_res, final_digest],
                    )?;
                }
            }

            // H-2: Seed `activity_chain_hwm` for Pass-2 v9 DBs upgrading to Pass-3.
            if let Some(ref home_root) = home_root_opt {
                if let Some(key) = load_activity_key_existing(home_root)? {
                    let hwm_state = read_activity_hwm_state(conn, &key);
                    if matches!(hwm_state, CheckpointState::Missing) {
                        let (db_max_seq, db_count, db_last_hash) = read_activity_db_stats(conn)?;
                        let head_state = read_activity_head_state(home_root, &key);
                        let (td, tr) = merge_tamper_latch(
                            &head_state,
                            &hwm_state,
                            db_max_seq,
                            db_count,
                            &db_last_hash,
                            true,
                        );
                        write_activity_hwm(
                            conn,
                            &key,
                            db_max_seq,
                            db_count,
                            &db_last_hash,
                            td,
                            tr.as_deref(),
                        )?;
                        write_activity_head(
                            home_root,
                            &key,
                            db_max_seq,
                            db_count,
                            &db_last_hash,
                            td,
                            tr.as_deref(),
                        )?;
                    }
                }
            }

            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at) VALUES ('wave45_v9_enhancements_v3', '1', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = '1', updated_at = excluded.updated_at",
                params![now_iso()],
            )?;
            Ok(())
        })
    }

    // ---- D1: Sentinel Approvals ----

    pub fn insert_sentinel_approval(&self, rec: &SentinelApprovalRecord) -> Result<(), StoreError> {
        let clean_summary = redact_secrets(&rec.summary).text;
        // M-9: Compute canonical resource_digest BEFORE redacting secrets from the persisted text!
        let digest = if rec.resource_digest.trim().is_empty() {
            canonical_resource_digest(&rec.resource)
        } else {
            rec.resource_digest.clone()
        };
        let safe_resource = redact_secrets(&rec.resource).text;
        self.conn.execute(
            "INSERT INTO sentinel_approvals(
                id, category, action, resource, resource_digest, space_slug, bot_slug, session_id,
                provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
            params![
                rec.id,
                rec.category,
                rec.action,
                safe_resource,
                digest,
                rec.space_slug,
                rec.bot_slug,
                rec.session_id,
                rec.provenance_tier,
                i64::from(rec.tainted),
                i64::from(rec.risk_bps),
                clean_summary,
                rec.scope.as_str(),
                rec.status.as_str(),
                i64::from(rec.consumed),
                rec.decided_by,
                rec.decision_note,
                rec.expires_at,
                rec.receipt_hash,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_sentinel_approval(
        &self,
        id: &str,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, category, action, resource, resource_digest, space_slug, bot_slug, session_id,
                        provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                        decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
                 FROM sentinel_approvals WHERE id = ?1",
                params![id],
                row_to_sentinel,
            )
            .optional()?)
    }

    pub fn expire_stale_sentinel_approvals(&self) -> Result<usize, StoreError> {
        let now = now_iso();
        let mut expired = self.conn.execute(
            "UPDATE sentinel_approvals
             SET status = 'expired', updated_at = ?1
             WHERE status IN ('pending', 'approved')
               AND expires_at IS NOT NULL
               AND expires_at <= ?1",
            params![now],
        )?;
        // P4-L3: Also expire pending Sentinel approvals whose owning peer_acl_tokens row is revoked/expired.
        let has_peer_tokens: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'peer_acl_tokens'",
                [],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if has_peer_tokens {
            let now_utc = chrono::Utc::now();
            let mut stale_ids = Vec::new();
            {
                let mut stmt = self.conn.prepare(
                    "SELECT a.id, t.revoked, t.revoked_at, t.expires_at
                     FROM sentinel_approvals a
                     JOIN peer_acl_tokens t ON t.id = a.session_id
                     WHERE a.status = 'pending'",
                )?;
                let rows = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)? != 0,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                })?;
                for r in rows {
                    let (id, revoked, revoked_at, expires_at) = r?;
                    if !crate::wave5a::is_peer_token_active(
                        revoked,
                        revoked_at.as_deref(),
                        expires_at.as_deref(),
                        now_utc,
                    ) {
                        stale_ids.push(id);
                    }
                }
            }
            for id in stale_ids {
                expired += self.conn.execute(
                    "UPDATE sentinel_approvals
                     SET status = 'expired', updated_at = ?2
                     WHERE id = ?1 AND status = 'pending'",
                    params![id, now],
                )?;
            }
        }
        Ok(expired)
    }

    /// P3-L6: Counts unexpired `pending` Sentinel approvals owned by active (unrevoked, unexpired)
    /// `peer_acl_tokens` rows (filtered to `peer_token_id` when `Some`).
    pub fn count_pending_sentinel_approvals_for_peer_token(
        &self,
        peer_token_id: Option<&str>,
    ) -> Result<usize, StoreError> {
        let _ = self.expire_stale_sentinel_approvals()?;
        let now = chrono::Utc::now();
        let filter_id = peer_token_id.map(str::trim).filter(|s| !s.is_empty());
        let mut stmt = self.conn.prepare(
            "SELECT t.revoked, t.revoked_at, t.expires_at
             FROM sentinel_approvals a
             JOIN peer_acl_tokens t ON t.id = a.session_id
             WHERE a.status = 'pending' AND (?1 IS NULL OR a.session_id = ?1)",
        )?;
        let rows = stmt.query_map(params![filter_id], |row| {
            Ok((
                row.get::<_, i64>(0)? != 0,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut count = 0usize;
        for r in rows {
            let (revoked, revoked_at, expires_at) = r?;
            if crate::wave5a::is_peer_token_active(
                revoked,
                revoked_at.as_deref(),
                expires_at.as_deref(),
                now,
            ) {
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn list_sentinel_approvals(
        &self,
        status: Option<ApprovalDecisionStatus>,
        space_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SentinelApprovalRecord>, StoreError> {
        let _ = self.expire_stale_sentinel_approvals()?;
        let cap = limit.clamp(1, 500) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, category, action, resource, resource_digest, space_slug, bot_slug, session_id,
                    provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                    decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
             FROM sentinel_approvals
             WHERE (?1 IS NULL OR status = ?1)
               AND (?2 IS NULL OR space_slug = ?2)
             ORDER BY created_at DESC
             LIMIT ?3",
        )?;
        let st_s = status.map(|s| s.as_str().to_string());
        let rows = stmt.query_map(params![st_s, space_slug, cap], row_to_sentinel)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn decide_sentinel_approval(
        &self,
        id: &str,
        approve: bool,
        scope: ApprovalScope,
        decided_by: &str,
        note: Option<&str>,
        expires_at: Option<&str>,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        let _ = self.expire_stale_sentinel_approvals()?;
        // L-4: Refuse `--scope space` approval when the approval is not bound to any space.
        if approve && scope == ApprovalScope::Space {
            if let Some(cur) = self.get_sentinel_approval(id)? {
                let has_space = cur
                    .space_slug
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty());
                if !has_space {
                    return Err(StoreError::InvalidArg(
                        "cannot approve with --scope space because this approval is not bound to a space; use --scope once, 15m, or session instead".into(),
                    ));
                }
            }
        }
        let status = if approve {
            ApprovalDecisionStatus::Approved
        } else {
            ApprovalDecisionStatus::Denied
        };
        let now = now_iso();
        let clean_note = note.map(|n| redact_secrets(n).text);
        let changed = self.conn.execute(
            "UPDATE sentinel_approvals
             SET status = ?2, scope = ?3, decided_by = ?4, decision_note = ?5,
                 expires_at = ?6, updated_at = ?7
             WHERE id = ?1 AND status = 'pending'",
            params![
                id,
                status.as_str(),
                scope.as_str(),
                decided_by,
                clean_note,
                expires_at,
                now
            ],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_sentinel_approval(id)
    }

    /// M18: Revokes an approved or pending Sentinel approval grant immediately.
    pub fn revoke_sentinel_approval(
        &self,
        id: &str,
        actor: &str,
        note: Option<&str>,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        let now = now_iso();
        let clean_note = note.map(|n| redact_secrets(n).text);
        let changed = self.conn.execute(
            "UPDATE sentinel_approvals
             SET status = 'revoked', consumed = 1, decided_by = ?2, decision_note = ?3, updated_at = ?4
             WHERE id = ?1 AND status IN ('pending', 'approved')",
            params![id, actor, clean_note, now],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_sentinel_approval(id)
    }

    /// L-3: Atomically marks a `Once` Sentinel approval consumed (returns `true` if newly consumed).
    pub fn mark_sentinel_approval_consumed(&self, id: &str) -> Result<bool, StoreError> {
        let now = now_iso();
        let changed = self.conn.execute(
            "UPDATE sentinel_approvals SET consumed = 1, updated_at = ?2 WHERE id = ?1 AND consumed = 0",
            params![id, now],
        )?;
        Ok(changed > 0)
    }

    /// L-8: Finds an existing unexpired `pending` approval matching all 6 binding fields
    /// so repeated calls reuse the same pending ID instead of piling up duplicate rows.
    pub fn find_existing_pending_sentinel_approval(
        &self,
        category: &str,
        action: &str,
        resource_digest: &str,
        session_id: Option<&str>,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        let _ = self.expire_stale_sentinel_approvals()?;
        Ok(self
            .conn
            .query_row(
                "SELECT id, category, action, resource, resource_digest, space_slug, bot_slug, session_id,
                        provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                        decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
                 FROM sentinel_approvals
                 WHERE status = 'pending'
                   AND category = ?1
                   AND action = ?2
                   AND resource_digest = ?3
                   AND bot_slug IS ?4
                   AND space_slug IS ?5
                   AND session_id IS ?6
                 ORDER BY updated_at DESC
                 LIMIT 1",
                params![
                    category,
                    action,
                    resource_digest,
                    bot_slug,
                    space_slug,
                    session_id
                ],
                row_to_sentinel,
            )
            .optional()?)
    }

    /// M-8: Read-only check for an approved matching Sentinel grant (NEVER marks `Once` consumed).
    pub fn peek_matching_sentinel_approval(
        &self,
        category: &str,
        action: &str,
        resource_digest: &str,
        session_id: Option<&str>,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        self.find_matching_sentinel_approval_inner(
            category,
            action,
            resource_digest,
            session_id,
            space_slug,
            bot_slug,
            false,
        )
    }

    /// H2: Strict grant matching bound to `(category, action, resource_digest, bot_slug, space_slug, session_id)`.
    /// - `Once` / `Timed15m`: exact equality on ALL 6 fields (never treats `None` session as wildcard!).
    /// - `Session`: exact equality on `(category, action, bot_slug, space_slug, session_id)` with `session_id.is_some()`.
    /// - `Space`: exact equality on `(category, action, bot_slug, space_slug)` with `space_slug.is_some()`.
    ///
    /// Atomically marks `Once` grants consumed inside `BEGIN IMMEDIATE` so they cannot be replayed.
    pub fn consume_matching_sentinel_approval(
        &self,
        category: &str,
        action: &str,
        resource_digest: &str,
        session_id: Option<&str>,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        self.find_matching_sentinel_approval_inner(
            category,
            action,
            resource_digest,
            session_id,
            space_slug,
            bot_slug,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn find_matching_sentinel_approval_inner(
        &self,
        category: &str,
        action: &str,
        resource_digest: &str,
        session_id: Option<&str>,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
        consume_once: bool,
    ) -> Result<Option<SentinelApprovalRecord>, StoreError> {
        self.with_savepoint("sp_sentinel_consume", |conn| {
            let now = now_iso();
            conn.execute(
                "UPDATE sentinel_approvals
                 SET status = 'expired', updated_at = ?1
                 WHERE status = 'approved' AND expires_at IS NOT NULL AND expires_at <= ?1",
                params![now],
            )?;
            let mut stmt = conn.prepare(
                "SELECT id, category, action, resource, resource_digest, space_slug, bot_slug, session_id,
                        provenance_tier, tainted, risk_bps, summary, scope, status, consumed,
                        decided_by, decision_note, expires_at, receipt_hash, created_at, updated_at
                 FROM sentinel_approvals
                 WHERE status = 'approved'
                   AND consumed = 0
                   AND category = ?1
                   AND action = ?2
                 ORDER BY updated_at DESC
                 LIMIT 100",
            )?;
            let rows = stmt.query_map(params![category, action], row_to_sentinel)?;
            let mut matched: Option<SentinelApprovalRecord> = None;
            for r in rows {
                let rec = r?;
                let rec_digest = if rec.resource_digest.is_empty() {
                    canonical_resource_digest(&rec.resource)
                } else {
                    rec.resource_digest.clone()
                };
                if rec.bot_slug.as_deref() != bot_slug {
                    continue;
                }
                let ok = match rec.scope {
                    ApprovalScope::Once | ApprovalScope::Timed15m => {
                        rec_digest == resource_digest
                            && rec.session_id.as_deref() == session_id
                            && rec.space_slug.as_deref() == space_slug
                    }
                    ApprovalScope::Session => {
                        session_id.is_some()
                            && rec.session_id.as_deref() == session_id
                            && rec.space_slug.as_deref() == space_slug
                    }
                    ApprovalScope::Space => {
                        space_slug.is_some() && rec.space_slug.as_deref() == space_slug
                    }
                };
                if ok {
                    matched = Some(rec);
                    break;
                }
            }
            if consume_once {
                if let Some(ref mut rec) = matched {
                    if rec.scope == ApprovalScope::Once {
                        conn.execute(
                            "UPDATE sentinel_approvals SET consumed = 1, updated_at = ?2 WHERE id = ?1",
                            params![rec.id, now],
                        )?;
                        rec.consumed = true;
                    }
                }
            }
            Ok(matched)
        })
    }

    // ---- D1: Turn Taint State ----

    pub fn upsert_turn_taint(&self, rec: &TurnTaintRecord) -> Result<(), StoreError> {
        let now = now_iso();
        self.conn.execute(
            "INSERT INTO turn_taint_state(session_id, provenance_tier, source, tainted, risk_bps, reason, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(session_id) DO UPDATE SET
                provenance_tier = excluded.provenance_tier,
                source = excluded.source,
                tainted = MAX(turn_taint_state.tainted, excluded.tainted),
                risk_bps = MAX(turn_taint_state.risk_bps, excluded.risk_bps),
                reason = excluded.reason,
                updated_at = excluded.updated_at",
            params![
                rec.session_id,
                rec.provenance_tier,
                rec.source,
                i64::from(rec.tainted),
                i64::from(rec.risk_bps),
                redact_secrets(&rec.reason).text,
                now
            ],
        )?;
        Ok(())
    }

    pub fn get_turn_taint(&self, session_id: &str) -> Result<Option<TurnTaintRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT session_id, provenance_tier, source, tainted, risk_bps, reason, updated_at
                 FROM turn_taint_state WHERE session_id = ?1",
                params![session_id],
                |row| {
                    Ok(TurnTaintRecord {
                        session_id: row.get(0)?,
                        provenance_tier: row.get(1)?,
                        source: row.get(2)?,
                        tainted: row.get::<_, i64>(3)? != 0,
                        risk_bps: row.get::<_, i64>(4)?.clamp(0, 10_000) as u16,
                        reason: row.get(5)?,
                        updated_at: row.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn count_tainted_turns(&self) -> Result<usize, StoreError> {
        let c: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM turn_taint_state WHERE tainted = 1",
            [],
            |r| r.get(0),
        )?;
        Ok(c.max(0) as usize)
    }

    /// M-1: Owner-explicitly clears taint flags for the given session/bot keys.
    pub fn clear_turn_taint(&self, session_ids: &[String]) -> Result<usize, StoreError> {
        let now = now_iso();
        let mut total = 0usize;
        for sid in session_ids {
            let changed = self.conn.execute(
                "UPDATE turn_taint_state SET tainted = 0, updated_at = ?2
                 WHERE session_id = ?1 AND tainted = 1",
                params![sid, now],
            )?;
            total += changed;
        }
        Ok(total)
    }

    // ---- D3: Vault Metadata (ZERO raw secrets!) ----

    pub fn insert_vault_entry(&self, entry: &VaultEntryMetadata) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO vault_entries(
                id, space_slug, scope, kind, label, origin_pin, storage_backend,
                revocation_generation, created_at, updated_at, revoked_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                entry.id,
                entry.space_slug,
                entry.scope,
                entry.kind,
                redact_secrets(&entry.label).text,
                entry.origin_pin,
                entry.storage_backend,
                entry.revocation_generation as i64,
                entry.created_at,
                entry.updated_at,
                entry.revoked_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_vault_entry(&self, id: &str) -> Result<Option<VaultEntryMetadata>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space_slug, scope, kind, label, origin_pin, storage_backend,
                        revocation_generation, created_at, updated_at, revoked_at
                 FROM vault_entries WHERE id = ?1",
                params![id],
                row_to_vault,
            )
            .optional()?)
    }

    pub fn list_vault_entries(
        &self,
        space_slug: Option<&str>,
    ) -> Result<Vec<VaultEntryMetadata>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, space_slug, scope, kind, label, origin_pin, storage_backend,
                    revocation_generation, created_at, updated_at, revoked_at
             FROM vault_entries
             WHERE (?1 IS NULL OR space_slug = ?1)
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![space_slug], row_to_vault)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// L5: Idempotent revoke — double-revoke returns the existing revoked record without bumping
    /// `revocation_generation` a second time.
    pub fn revoke_vault_entry(&self, id: &str) -> Result<Option<VaultEntryMetadata>, StoreError> {
        let now = now_iso();
        self.conn.execute(
            "UPDATE vault_entries
             SET revocation_generation = revocation_generation + 1,
                 revoked_at = ?2,
                 updated_at = ?2
             WHERE id = ?1 AND revoked_at IS NULL",
            params![id, now],
        )?;
        self.get_vault_entry(id)
    }

    // ---- D4: Append-Only HMAC-Chained Activity Log + External Head ----

    pub fn append_activity_log(
        &self,
        ev: &NewActivityEvent,
    ) -> Result<ActivityLogEntry, StoreError> {
        let home_opt = self.home_root_dir();
        if let Some(ref home_root) = home_opt {
            let bh = BotHome::new(home_root.clone());
            let lock_path = home_root.join(ACTIVITY_HEAD_LOCK_FILE_NAME);
            return bh.with_private_file_lock(&lock_path, "activity log", || {
                let (pre_max_seq, pre_count, pre_last_hash) = read_activity_db_stats(&self.conn)?;
                let pre_hwm_exists: bool = self
                    .conn
                    .query_row(
                        "SELECT 1 FROM state_meta WHERE key = ?1",
                        params![ACTIVITY_HWM_META_KEY],
                        |_| Ok(true),
                    )
                    .optional()?
                    .unwrap_or(false);
                // M-2: First-run init creates genesis `activity-head.json` BEFORE `activity.key`.
                // If `activity.key` already exists and `activity-head.json` is missing, NEVER
                // recreate genesis — let `assess_activity_consistency` latch `pre_append_head_deleted`!
                let (key, key_existed_before) = init_activity_key_and_genesis_head(
                    home_root,
                    pre_count == 0 && !pre_hwm_exists,
                )?;
                let mut head_state = read_activity_head_state(home_root, &key);
                let pre_hwm_state = read_activity_hwm_state(&self.conn, &key);
                if let CheckpointState::Valid(ref cp) = head_state {
                    // M-3: If the prior append crashed after SQLite COMMIT but before renaming
                    // `activity-head.json`, flush the verified crash-ahead head FIRST before
                    // starting the next DB INSERT so consecutive kills can never push head >1 behind!
                    let hwm_latched =
                        matches!(pre_hwm_state, CheckpointState::Valid(ref h) if h.tamper_detected);
                    if !cp.tamper_detected
                        && !hwm_latched
                        && pre_max_seq == cp.last_seq.saturating_add(1)
                        && pre_count == cp.row_count.saturating_add(1)
                        && db_matches_head_or_crash_ahead(
                            &self.conn,
                            &key,
                            cp,
                            pre_max_seq,
                            pre_count,
                            &pre_last_hash,
                        )
                    {
                        write_activity_head_v4(
                            home_root,
                            &key,
                            pre_max_seq,
                            pre_count,
                            &pre_last_hash,
                            cp.last_seq,
                            &cp.last_entry_hash,
                            false,
                            None,
                        )?;
                        head_state = read_activity_head_state(home_root, &key);
                    }
                }
                // M-3: Commit SQLite (row + HWM) FIRST, and ONLY THEN atomically write `activity-head.json`.
                let (entry, prev_seq, next_count, tamper_detected, tamper_reason) = self
                    .with_savepoint("sp_activity_append", |conn| {
                        let (db_max_seq, db_count, db_last_hash) = read_activity_db_stats(conn)?;
                        let hwm_state = read_activity_hwm_state(conn, &key);
                        let (tamper_detected, tamper_reason) = assess_activity_consistency(
                            conn,
                            &key,
                            &head_state,
                            &hwm_state,
                            db_max_seq,
                            db_count,
                            &db_last_hash,
                            key_existed_before,
                        );

                        let seq = db_max_seq + 1;
                        let prev_hash = db_last_hash;
                        let clean_summary = redact_secrets(&ev.summary).text;
                        let created_at = now_iso();
                        let entry_hash = compute_activity_hash_keyed(
                            &key,
                            seq,
                            &prev_hash,
                            ev.space_slug.as_deref(),
                            ev.bot_slug.as_deref(),
                            &ev.actor,
                            &ev.category,
                            &ev.action,
                            &ev.provenance_tier,
                            &ev.safety_verdict,
                            &clean_summary,
                            ev.receipt_hash.as_deref(),
                            &created_at,
                        );
                        conn.execute(
                            "INSERT INTO activity_log(
                                seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                                category, action, provenance_tier, safety_verdict, summary,
                                receipt_hash, created_at
                             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                            params![
                                seq,
                                prev_hash,
                                entry_hash,
                                ev.space_slug,
                                ev.bot_slug,
                                ev.actor,
                                ev.category,
                                ev.action,
                                ev.provenance_tier,
                                ev.safety_verdict,
                                clean_summary,
                                ev.receipt_hash,
                                created_at,
                            ],
                        )?;
                        let next_count = db_count + 1;
                        write_activity_hwm(
                            conn,
                            &key,
                            seq,
                            next_count,
                            &entry_hash,
                            tamper_detected,
                            tamper_reason.as_deref(),
                        )?;
                        Ok((
                            ActivityLogEntry {
                                seq,
                                prev_hash,
                                entry_hash,
                                space_slug: ev.space_slug.clone(),
                                bot_slug: ev.bot_slug.clone(),
                                actor: ev.actor.clone(),
                                category: ev.category.clone(),
                                action: ev.action.clone(),
                                provenance_tier: ev.provenance_tier.clone(),
                                safety_verdict: ev.safety_verdict.clone(),
                                summary: clean_summary,
                                receipt_hash: ev.receipt_hash.clone(),
                                created_at,
                            },
                            db_max_seq,
                            next_count,
                            tamper_detected,
                            tamper_reason,
                        ))
                    })?;
                // SQLite COMMIT succeeded; now atomically fsync + rename `activity-head.json` v4!
                write_activity_head_v4(
                    home_root,
                    &key,
                    entry.seq,
                    next_count,
                    &entry.entry_hash,
                    prev_seq,
                    &entry.prev_hash,
                    tamper_detected,
                    tamper_reason.as_deref(),
                )?;
                Ok(entry)
            });
        }

        // In-memory test DB fallback (no home directory on disk)
        self.with_savepoint("sp_activity_append", |conn| {
            let (seq, _count, prev_hash) = read_activity_tail(conn)?;
            let clean_summary = redact_secrets(&ev.summary).text;
            let created_at = now_iso();
            let entry_hash = compute_activity_hash_keyed(
                &IN_MEMORY_ACTIVITY_KEY,
                seq,
                &prev_hash,
                ev.space_slug.as_deref(),
                ev.bot_slug.as_deref(),
                &ev.actor,
                &ev.category,
                &ev.action,
                &ev.provenance_tier,
                &ev.safety_verdict,
                &clean_summary,
                ev.receipt_hash.as_deref(),
                &created_at,
            );
            conn.execute(
                "INSERT INTO activity_log(
                    seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                    category, action, provenance_tier, safety_verdict, summary,
                    receipt_hash, created_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![
                    seq,
                    prev_hash,
                    entry_hash,
                    ev.space_slug,
                    ev.bot_slug,
                    ev.actor,
                    ev.category,
                    ev.action,
                    ev.provenance_tier,
                    ev.safety_verdict,
                    clean_summary,
                    ev.receipt_hash,
                    created_at,
                ],
            )?;
            Ok(ActivityLogEntry {
                seq,
                prev_hash,
                entry_hash,
                space_slug: ev.space_slug.clone(),
                bot_slug: ev.bot_slug.clone(),
                actor: ev.actor.clone(),
                category: ev.category.clone(),
                action: ev.action.clone(),
                provenance_tier: ev.provenance_tier.clone(),
                safety_verdict: ev.safety_verdict.clone(),
                summary: clean_summary,
                receipt_hash: ev.receipt_hash.clone(),
                created_at,
            })
        })
    }

    pub fn list_activity_log(
        &self,
        category: Option<&str>,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ActivityLogEntry>, StoreError> {
        let cap = limit.clamp(1, 1000) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                    category, action, provenance_tier, safety_verdict, summary,
                    receipt_hash, created_at
             FROM activity_log
             WHERE (?1 IS NULL OR category = ?1)
               AND (?2 IS NULL OR space_slug = ?2)
               AND (?3 IS NULL OR bot_slug = ?3)
             ORDER BY seq DESC
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![category, space_slug, bot_slug, cap],
            row_to_activity,
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// H7: Walks the entire `activity_log` verifying:
    /// 1) Length-prefixed HMAC-SHA256 using host `activity.key` (`0600`)
    /// 2) Exact sequence continuity `1..=last_seq` and `prev_hash` linkage
    /// 3) Exact match against external authenticated `activity-head.json` (`last_seq`,
    ///    `row_count`, `last_entry_hash`, and checkpoint HMAC) — catches tail deletion,
    ///    truncation, full wipe, forged appends, `NULL`/`""` swaps, and `|` shifts.
    pub fn verify_activity_chain(&self) -> Result<ActivityChainVerification, StoreError> {
        let home_opt = self.home_root_dir();
        let key_opt = if let Some(ref home_root) = home_opt {
            load_activity_key_existing(home_root)?
        } else {
            Some(IN_MEMORY_ACTIVITY_KEY)
        };

        let verify_key = match (key_opt, home_opt.is_some()) {
            (Some(k), _) => k,
            (None, true) => {
                let row_count: i64 =
                    self.conn
                        .query_row("SELECT COUNT(*) FROM activity_log", [], |r| r.get(0))?;
                let head_exists = home_opt.as_ref().is_some_and(|hr| {
                    let hp = hr.join(ACTIVITY_HEAD_FILE_NAME);
                    hp.exists() || fs::symlink_metadata(&hp).is_ok()
                });
                let hwm_exists: bool = self
                    .conn
                    .query_row(
                        "SELECT 1 FROM state_meta WHERE key = ?1",
                        params![ACTIVITY_HWM_META_KEY],
                        |_| Ok(true),
                    )
                    .optional()?
                    .unwrap_or(false);
                let is_fresh_genesis_head = head_exists
                    && home_opt.as_ref().is_some_and(|hr| {
                        is_fresh_genesis_head_file(&hr.join(ACTIVITY_HEAD_FILE_NAME))
                    });
                if row_count == 0 && !hwm_exists && (!head_exists || is_fresh_genesis_head) {
                    return Ok(ActivityChainVerification {
                        ok: true,
                        entries_checked: 0,
                        external_head_verified: true,
                        expected_count: Some(0),
                        first_bad_seq: None,
                        reason: None,
                        tip_hash: Some(ACTIVITY_GENESIS_HASH.to_string()),
                    });
                }
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: 0,
                    external_head_verified: false,
                    expected_count: None,
                    first_bad_seq: Some(1),
                    reason: Some("missing activity.key for non-empty log or checkpoint".into()),
                    tip_hash: None,
                });
            }
            (None, false) => IN_MEMORY_ACTIVITY_KEY,
        };

        let mut expected_count: Option<usize> = None;
        let mut external_head_verified = false;
        let mut head_cp_valid: Option<ActivityHeadCheckpoint> = None;
        let mut hwm_cp_valid: Option<ActivityHeadCheckpoint> = None;

        if let Some(ref home_root) = home_opt {
            match read_activity_head_state(home_root, &verify_key) {
                CheckpointState::Missing => {
                    // M-2: `activity.key` already exists on disk — a missing `activity-head.json`
                    // MUST always report tampered even when `activity_log` has 0 rows and HWM was deleted.
                    return Ok(ActivityChainVerification {
                        ok: false,
                        entries_checked: 0,
                        external_head_verified: false,
                        expected_count: None,
                        first_bad_seq: Some(1),
                        reason: Some(
                            "head_file_missing: missing external activity-head.json checkpoint while activity.key exists"
                                .into(),
                        ),
                        tip_hash: None,
                    });
                }
                CheckpointState::Corrupt(r) => {
                    return Ok(ActivityChainVerification {
                        ok: false,
                        entries_checked: 0,
                        external_head_verified: false,
                        expected_count: None,
                        first_bad_seq: None,
                        reason: Some(r),
                        tip_hash: None,
                    });
                }
                CheckpointState::Valid(cp) => {
                    expected_count = Some(cp.row_count);
                    if cp.tamper_detected {
                        return Ok(ActivityChainVerification {
                            ok: false,
                            entries_checked: 0,
                            external_head_verified: false,
                            expected_count: Some(cp.row_count),
                            first_bad_seq: None,
                            reason: Some(format!(
                                "persistent_tamper_latched: {}",
                                cp.tamper_reason
                                    .as_deref()
                                    .unwrap_or("prior tampering detected")
                            )),
                            tip_hash: Some(cp.last_entry_hash),
                        });
                    }
                    head_cp_valid = Some(cp);
                    external_head_verified = true;
                }
            }

            match read_activity_hwm_state(&self.conn, &verify_key) {
                CheckpointState::Missing => {}
                CheckpointState::Corrupt(r) => {
                    return Ok(ActivityChainVerification {
                        ok: false,
                        entries_checked: 0,
                        external_head_verified: false,
                        expected_count,
                        first_bad_seq: None,
                        reason: Some(r),
                        tip_hash: None,
                    });
                }
                CheckpointState::Valid(h) => {
                    if h.tamper_detected {
                        return Ok(ActivityChainVerification {
                            ok: false,
                            entries_checked: 0,
                            external_head_verified: false,
                            expected_count: Some(h.row_count),
                            first_bad_seq: None,
                            reason: Some(format!(
                                "persistent_tamper_latched: {}",
                                h.tamper_reason
                                    .as_deref()
                                    .unwrap_or("prior tampering detected")
                            )),
                            tip_hash: Some(h.last_entry_hash),
                        });
                    }
                    hwm_cp_valid = Some(h);
                }
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                    category, action, provenance_tier, safety_verdict, summary,
                    receipt_hash, created_at
             FROM activity_log
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], row_to_activity)?;
        let mut expected_seq = 1i64;
        let mut expected_prev = ACTIVITY_GENESIS_HASH.to_string();
        let mut checked = 0usize;

        for r in rows {
            let e = r?;
            checked += 1;
            if e.seq != expected_seq {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    external_head_verified,
                    expected_count,
                    first_bad_seq: Some(e.seq),
                    reason: Some(format!(
                        "sequence gap or deletion detected: expected seq {expected_seq}, got {}",
                        e.seq
                    )),
                    tip_hash: Some(expected_prev),
                });
            }
            if !constant_time_eq(e.prev_hash.as_bytes(), expected_prev.as_bytes()) {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    external_head_verified,
                    expected_count,
                    first_bad_seq: Some(e.seq),
                    reason: Some(format!("prev_hash mismatch at seq {}", e.seq)),
                    tip_hash: Some(expected_prev),
                });
            }
            let computed = compute_activity_hash_keyed(
                &verify_key,
                e.seq,
                &e.prev_hash,
                e.space_slug.as_deref(),
                e.bot_slug.as_deref(),
                &e.actor,
                &e.category,
                &e.action,
                &e.provenance_tier,
                &e.safety_verdict,
                &e.summary,
                e.receipt_hash.as_deref(),
                &e.created_at,
            );
            if !constant_time_eq(computed.as_bytes(), e.entry_hash.as_bytes()) {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    external_head_verified,
                    expected_count,
                    first_bad_seq: Some(e.seq),
                    reason: Some(format!("entry_hash HMAC tampered at seq {}", e.seq)),
                    tip_hash: Some(e.entry_hash),
                });
            }
            expected_prev = e.entry_hash;
            expected_seq += 1;
        }

        let actual_last_seq = expected_seq - 1;
        if let Some(cp) = head_cp_valid {
            if !db_matches_head_or_crash_ahead(
                &self.conn,
                &verify_key,
                &cp,
                actual_last_seq,
                checked,
                &expected_prev,
            ) {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    external_head_verified: false,
                    expected_count: Some(cp.row_count),
                    first_bad_seq: Some(actual_last_seq + 1),
                    reason: Some(format!(
                        "activity_log head mismatch vs activity-head.json (actual count={checked}/seq={actual_last_seq}, expected count={}/seq={})",
                        cp.row_count, cp.last_seq
                    )),
                    tip_hash: Some(expected_prev),
                });
            }
        }
        if let Some(h) = hwm_cp_valid {
            if actual_last_seq < h.last_seq || checked < h.row_count {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    external_head_verified: false,
                    expected_count: Some(h.row_count),
                    first_bad_seq: Some(actual_last_seq + 1),
                    reason: Some(format!(
                        "activity_log mismatch vs state_meta activity_chain_hwm (actual count={checked}/seq={actual_last_seq}, expected count={}/seq={})",
                        h.row_count, h.last_seq
                    )),
                    tip_hash: Some(expected_prev),
                });
            }
            if actual_last_seq == h.last_seq
                && (checked != h.row_count
                    || !constant_time_eq(expected_prev.as_bytes(), h.last_entry_hash.as_bytes()))
            {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    external_head_verified: false,
                    expected_count: Some(h.row_count),
                    first_bad_seq: Some(actual_last_seq + 1),
                    reason: Some(format!(
                        "activity_log mismatch vs state_meta activity_chain_hwm (actual count={checked}/seq={actual_last_seq}, expected count={}/seq={})",
                        h.row_count, h.last_seq
                    )),
                    tip_hash: Some(expected_prev),
                });
            }
            // M-3: If `actual_last_seq > h.last_seq`, require `head` verified AND anchor hash preserved.
            if actual_last_seq > h.last_seq
                && (!external_head_verified
                    || !verify_full_db_chain_matches(
                        &self.conn,
                        &verify_key,
                        h.last_seq,
                        &h.last_entry_hash,
                    ))
            {
                return Ok(ActivityChainVerification {
                    ok: false,
                    entries_checked: checked,
                    external_head_verified: false,
                    expected_count: Some(h.row_count),
                    first_bad_seq: Some(actual_last_seq + 1),
                    reason: Some(format!(
                        "activity_log mismatch vs state_meta activity_chain_hwm (actual count={checked}/seq={actual_last_seq}, expected count={}/seq={})",
                        h.row_count, h.last_seq
                    )),
                    tip_hash: Some(expected_prev),
                });
            }
        }

        Ok(ActivityChainVerification {
            ok: true,
            entries_checked: checked,
            external_head_verified,
            expected_count,
            first_bad_seq: None,
            reason: None,
            tip_hash: Some(expected_prev),
        })
    }

    /// M-3: Audited owner-only tamper latch reset. Refuses empty reason, re-chains any surviving
    /// rows if gaps/bad hashes remain, appends an audited `activity_tamper_latch_reset` row,
    /// commits SQLite FIRST, then atomically re-syncs `activity-head.json`.
    pub fn reset_activity_tamper_latch(
        &self,
        actor: &str,
        reason: &str,
    ) -> Result<ActivityLogEntry, StoreError> {
        let clean_reason = redact_secrets(reason.trim()).text;
        if clean_reason.is_empty() {
            return Err(StoreError::InvalidArg(
                "reset-latch ack reason must not be empty".into(),
            ));
        }
        let home_opt = self.home_root_dir();
        if let Some(ref home_root) = home_opt {
            let bh = BotHome::new(home_root.clone());
            let lock_path = home_root.join(ACTIVITY_HEAD_LOCK_FILE_NAME);
            return bh.with_private_file_lock(&lock_path, "activity log", || {
                // L-5: Capture prior verification and latch evidence BEFORE re-anchoring/re-chaining.
                let pre_verify = self.verify_activity_chain().ok();
                let key = load_or_create_activity_key(home_root)?;
                let pre_head_latch = match read_activity_head_state(home_root, &key) {
                    CheckpointState::Valid(cp) if cp.tamper_detected => cp.tamper_reason,
                    CheckpointState::Corrupt(r) => Some(r),
                    _ => None,
                };
                let pre_hwm_latch = match read_activity_hwm_state(&self.conn, &key) {
                    CheckpointState::Valid(h) if h.tamper_detected => h.tamper_reason,
                    CheckpointState::Corrupt(r) => Some(r),
                    _ => None,
                };
                let previous_latch_reason = pre_head_latch.or(pre_hwm_latch);
                let (entry, prev_seq, next_count) =
                    self.with_savepoint("sp_activity_reset_latch", |conn| {
                        let existing_rows: Vec<ActivityLogEntry> = {
                            let mut stmt = conn.prepare(
                                "SELECT seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                                        category, action, provenance_tier, safety_verdict, summary,
                                        receipt_hash, created_at
                                 FROM activity_log
                                 ORDER BY seq ASC",
                            )?;
                            let rows = stmt.query_map([], row_to_activity)?;
                            let mut out = Vec::new();
                            for r in rows {
                                out.push(r?);
                            }
                            out
                        };
                        let mut needs_rechain = false;
                        let mut first_bad_seq: Option<i64> = None;
                        let mut first_bad_action: Option<String> = None;
                        let mut exp_seq = 1i64;
                        let mut exp_prev = ACTIVITY_GENESIS_HASH.to_string();
                        for e in &existing_rows {
                            let h = compute_activity_hash_keyed(
                                &key,
                                e.seq,
                                &e.prev_hash,
                                e.space_slug.as_deref(),
                                e.bot_slug.as_deref(),
                                &e.actor,
                                &e.category,
                                &e.action,
                                &e.provenance_tier,
                                &e.safety_verdict,
                                &e.summary,
                                e.receipt_hash.as_deref(),
                                &e.created_at,
                            );
                            if e.seq != exp_seq
                                || !constant_time_eq(e.prev_hash.as_bytes(), exp_prev.as_bytes())
                                || !constant_time_eq(h.as_bytes(), e.entry_hash.as_bytes())
                            {
                                needs_rechain = true;
                                first_bad_seq = Some(e.seq);
                                first_bad_action = Some(format!("{}:{}", e.category, e.action));
                                break;
                            }
                            exp_prev = e.entry_hash.clone();
                            exp_seq += 1;
                        }
                        if first_bad_seq.is_none() {
                            first_bad_seq = pre_verify.as_ref().and_then(|v| v.first_bad_seq);
                        }
                        let mut prev_hash = ACTIVITY_GENESIS_HASH.to_string();
                        let mut last_seq = 0i64;
                        let surviving = existing_rows.len();
                        if needs_rechain {
                            conn.execute("DELETE FROM activity_log", [])?;
                            for (idx, e) in existing_rows.iter().enumerate() {
                                let new_seq = (idx as i64) + 1;
                                let new_hash = compute_activity_hash_keyed(
                                    &key,
                                    new_seq,
                                    &prev_hash,
                                    e.space_slug.as_deref(),
                                    e.bot_slug.as_deref(),
                                    &e.actor,
                                    &e.category,
                                    &e.action,
                                    &e.provenance_tier,
                                    &e.safety_verdict,
                                    &e.summary,
                                    e.receipt_hash.as_deref(),
                                    &e.created_at,
                                );
                                conn.execute(
                                    "INSERT INTO activity_log(
                                        seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                                        category, action, provenance_tier, safety_verdict, summary,
                                        receipt_hash, created_at
                                     ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                                    params![
                                        new_seq,
                                        prev_hash,
                                        new_hash,
                                        e.space_slug,
                                        e.bot_slug,
                                        e.actor,
                                        e.category,
                                        e.action,
                                        e.provenance_tier,
                                        e.safety_verdict,
                                        e.summary,
                                        e.receipt_hash,
                                        e.created_at,
                                    ],
                                )?;
                                prev_hash = new_hash;
                                last_seq = new_seq;
                            }
                        } else if let Some(last) = existing_rows.last() {
                            last_seq = last.seq;
                            prev_hash = last.entry_hash.clone();
                        }

                        let seq = last_seq + 1;
                        let audit_detail = serde_json::json!({
                            "ack_reason": clean_reason,
                            "previous_tamper_reason": pre_verify.as_ref().and_then(|v| v.reason.clone()),
                            "previous_latch_reason": previous_latch_reason,
                            "first_bad_seq": first_bad_seq,
                            "first_bad_action": first_bad_action,
                            "surviving_rows": surviving,
                            "rechained": needs_rechain,
                        });
                        let summary = format!(
                            "owner reset activity tamper latch: {}",
                            redact_secrets(&audit_detail.to_string()).text
                        );
                        let created_at = now_iso();
                        let entry_hash = compute_activity_hash_keyed(
                            &key,
                            seq,
                            &prev_hash,
                            None,
                            None,
                            actor,
                            "activity",
                            "activity_tamper_latch_reset",
                            "user_direct",
                            "allow",
                            &summary,
                            None,
                            &created_at,
                        );
                        conn.execute(
                            "INSERT INTO activity_log(
                                seq, prev_hash, entry_hash, space_slug, bot_slug, actor,
                                category, action, provenance_tier, safety_verdict, summary,
                                receipt_hash, created_at
                             ) VALUES (?1,?2,?3,NULL,NULL,?4,'activity','activity_tamper_latch_reset','user_direct','allow',?5,NULL,?6)",
                            params![seq, prev_hash, entry_hash, actor, summary, created_at],
                        )?;
                        let next_count = surviving + 1;
                        write_activity_hwm(conn, &key, seq, next_count, &entry_hash, false, None)?;
                        Ok((
                            ActivityLogEntry {
                                seq,
                                prev_hash,
                                entry_hash,
                                space_slug: None,
                                bot_slug: None,
                                actor: actor.to_string(),
                                category: "activity".to_string(),
                                action: "activity_tamper_latch_reset".to_string(),
                                provenance_tier: "user_direct".to_string(),
                                safety_verdict: "allow".to_string(),
                                summary,
                                receipt_hash: None,
                                created_at,
                            },
                            last_seq,
                            next_count,
                        ))
                    })?;
                write_activity_head_v4(
                    home_root,
                    &key,
                    entry.seq,
                    next_count,
                    &entry.entry_hash,
                    prev_seq,
                    &entry.prev_hash,
                    false,
                    None,
                )?;
                Ok(entry)
            });
        }
        self.append_activity_log(&NewActivityEvent {
            space_slug: None,
            bot_slug: None,
            actor: actor.to_string(),
            category: "activity".to_string(),
            action: "activity_tamper_latch_reset".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("owner reset activity tamper latch: {clean_reason}"),
            receipt_hash: None,
        })
    }

    // ---- D4: Spaces v1 ----

    pub fn insert_space(&self, rec: &SpaceRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO spaces(
                slug, display_name, workspace_path, default_bot, access_mode,
                kg_namespace, browser_profile_id, sandbox_mode, archived, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                rec.slug,
                rec.display_name,
                rec.workspace_path,
                rec.default_bot,
                rec.access_mode,
                rec.kg_namespace,
                rec.browser_profile_id,
                rec.sandbox_mode.as_str(),
                i64::from(rec.archived),
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_space(&self, slug: &str) -> Result<Option<SpaceRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT slug, display_name, workspace_path, default_bot, access_mode,
                        kg_namespace, browser_profile_id, sandbox_mode, archived, created_at, updated_at
                 FROM spaces WHERE slug = ?1",
                params![slug],
                row_to_space,
            )
            .optional()?)
    }

    pub fn list_spaces(&self, include_archived: bool) -> Result<Vec<SpaceRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT slug, display_name, workspace_path, default_bot, access_mode,
                    kg_namespace, browser_profile_id, sandbox_mode, archived, created_at, updated_at
             FROM spaces
             WHERE (?1 = 1 OR archived = 0)
             ORDER BY slug ASC",
        )?;
        let rows = stmt.query_map(params![i64::from(include_archived)], row_to_space)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn update_space(&self, rec: &SpaceRecord) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE spaces
             SET display_name = ?2, workspace_path = ?3, default_bot = ?4,
                 access_mode = ?5, kg_namespace = ?6, browser_profile_id = ?7,
                 sandbox_mode = ?8, archived = ?9, updated_at = ?10
             WHERE slug = ?1",
            params![
                rec.slug,
                rec.display_name,
                rec.workspace_path,
                rec.default_bot,
                rec.access_mode,
                rec.kg_namespace,
                rec.browser_profile_id,
                rec.sandbox_mode.as_str(),
                i64::from(rec.archived),
                rec.updated_at,
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn archive_space(&self, slug: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE spaces SET archived = 1, updated_at = ?2 WHERE slug = ?1",
            params![slug, now_iso()],
        )?;
        Ok(changed > 0)
    }

    // ---- D4: Goals (M1 composite PK `(space_slug, slug)`) ----

    pub fn upsert_goal(&self, g: &GoalRecord) -> Result<(), StoreError> {
        let crit_s = serde_json::to_string(&g.criteria)?;
        let ms_s = serde_json::to_string(&g.milestones)?;
        let items_s = serde_json::to_string(&g.item_ids)?;
        self.conn.execute(
            "INSERT INTO goals(
                slug, space_slug, title, status, progress_pct, objective,
                criteria_json, milestones_json, item_ids_json, file_path, file_sha256,
                created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(space_slug, slug) DO UPDATE SET
                title = excluded.title,
                status = excluded.status,
                progress_pct = excluded.progress_pct,
                objective = excluded.objective,
                criteria_json = excluded.criteria_json,
                milestones_json = excluded.milestones_json,
                item_ids_json = excluded.item_ids_json,
                file_path = excluded.file_path,
                file_sha256 = excluded.file_sha256,
                updated_at = excluded.updated_at",
            params![
                g.slug,
                g.space_slug,
                g.title,
                g.status.as_str(),
                i64::from(g.progress_pct.min(100)),
                g.objective,
                crit_s,
                ms_s,
                items_s,
                g.file_path,
                g.file_sha256,
                g.created_at,
                g.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_goal_in_space(
        &self,
        space_slug: &str,
        slug: &str,
    ) -> Result<Option<GoalRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT slug, space_slug, title, status, progress_pct, objective,
                        criteria_json, milestones_json, item_ids_json, file_path, file_sha256,
                        created_at, updated_at
                 FROM goals WHERE space_slug = ?1 AND slug = ?2",
                params![space_slug, slug],
                row_to_goal,
            )
            .optional()?)
    }

    /// Resolves a goal by slug across spaces; errors cleanly if ambiguous across multiple spaces.
    pub fn get_goal(&self, slug: &str) -> Result<Option<GoalRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT slug, space_slug, title, status, progress_pct, objective,
                    criteria_json, milestones_json, item_ids_json, file_path, file_sha256,
                    created_at, updated_at
             FROM goals WHERE slug = ?1
             ORDER BY space_slug ASC",
        )?;
        let rows = stmt.query_map(params![slug], row_to_goal)?;
        let mut matches = Vec::new();
        for r in rows {
            matches.push(r?);
        }
        match matches.len() {
            0 => Ok(None),
            1 => Ok(Some(matches.remove(0))),
            n => Err(StoreError::InvalidArg(format!(
                "goal slug '{slug}' exists in {n} spaces; specify --space <slug>"
            ))),
        }
    }

    pub fn list_goals(&self, space_slug: Option<&str>) -> Result<Vec<GoalRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT slug, space_slug, title, status, progress_pct, objective,
                    criteria_json, milestones_json, item_ids_json, file_path, file_sha256,
                    created_at, updated_at
             FROM goals
             WHERE (?1 IS NULL OR space_slug = ?1)
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map(params![space_slug], row_to_goal)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // ---- D5: Browser Profiles & Sessions ----

    pub fn upsert_browser_profile(&self, p: &BrowserProfileRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO browser_profiles(id, space_slug, profile_dir, mode_octal, reset_count, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(space_slug) DO UPDATE SET
                profile_dir = excluded.profile_dir,
                mode_octal = excluded.mode_octal,
                reset_count = excluded.reset_count,
                updated_at = excluded.updated_at",
            params![
                p.id,
                p.space_slug,
                p.profile_dir,
                p.mode_octal,
                p.reset_count as i64,
                p.created_at,
                p.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_browser_profile_by_space(
        &self,
        space_slug: &str,
    ) -> Result<Option<BrowserProfileRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space_slug, profile_dir, mode_octal, reset_count, created_at, updated_at
                 FROM browser_profiles WHERE space_slug = ?1",
                params![space_slug],
                |r| {
                    Ok(BrowserProfileRecord {
                        id: r.get(0)?,
                        space_slug: r.get(1)?,
                        profile_dir: r.get(2)?,
                        mode_octal: r.get(3)?,
                        reset_count: r.get::<_, i64>(4)?.max(0) as u64,
                        created_at: r.get(5)?,
                        updated_at: r.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn list_browser_profiles(&self) -> Result<Vec<BrowserProfileRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, space_slug, profile_dir, mode_octal, reset_count, created_at, updated_at
             FROM browser_profiles ORDER BY space_slug ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(BrowserProfileRecord {
                id: r.get(0)?,
                space_slug: r.get(1)?,
                profile_dir: r.get(2)?,
                mode_octal: r.get(3)?,
                reset_count: r.get::<_, i64>(4)?.max(0) as u64,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn touch_browser_profile_reset(
        &self,
        space_slug: &str,
    ) -> Result<Option<BrowserProfileRecord>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE browser_profiles
             SET reset_count = reset_count + 1, updated_at = ?2
             WHERE space_slug = ?1",
            params![space_slug, now_iso()],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_browser_profile_by_space(space_slug)
    }

    pub fn insert_browser_session(&self, s: &BrowserSessionRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO browser_sessions(id, space_slug, profile_id, last_url, engine, safety_verdict, tainted, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                last_url = excluded.last_url,
                engine = excluded.engine,
                safety_verdict = excluded.safety_verdict,
                tainted = excluded.tainted,
                updated_at = excluded.updated_at",
            params![
                s.id,
                s.space_slug,
                s.profile_id,
                s.last_url,
                s.engine,
                s.safety_verdict.as_str(),
                i64::from(s.tainted),
                s.created_at,
                s.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_browser_sessions(
        &self,
        space_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BrowserSessionRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, space_slug, profile_id, last_url, engine, safety_verdict, tainted, created_at, updated_at
             FROM browser_sessions
             WHERE (?1 IS NULL OR space_slug = ?1)
             ORDER BY updated_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![space_slug, cap], |r| {
            let sv_s: String = r.get(5)?;
            Ok(BrowserSessionRecord {
                id: r.get(0)?,
                space_slug: r.get(1)?,
                profile_id: r.get(2)?,
                last_url: r.get(3)?,
                engine: r.get(4)?,
                safety_verdict: parse_safety_verdict(&sv_s),
                tainted: r.get::<_, i64>(6)? != 0,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn read_activity_tail(conn: &Connection) -> Result<(i64, usize, String), StoreError> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM activity_log", [], |r| r.get(0))?;
    let tail: Option<(i64, String)> = conn
        .query_row(
            "SELECT seq, entry_hash FROM activity_log ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match tail {
        Some((s, h)) => (s + 1, count.max(0) as usize, h),
        None => (1, 0, ACTIVITY_GENESIS_HASH.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;

    /// Builds genuine pre-v9 schema fixtures (L11) starting from real `StateDb` core tables
    /// (never minimal stub schemas): v5, v6, v7, v8 without `started_at`, v8 with `started_at`,
    /// and Pass-1 v9 (single-PK `goals`, `sentinel_approvals` missing `resource_digest`, and
    /// un-keyed Pass-1 `activity_log` rows).
    fn create_genuine_pre_v9_db(home: &BotHome, target_ver: i64, v8_with_started_at: bool) {
        let db = home.open_db().unwrap();
        let conn = &db.conn;
        conn.execute_batch(
            "INSERT INTO bot_audit_events(category, action, bot_slug, room_id, detail_json, created_at)
             VALUES ('test', 'seed', 'alpha', NULL, '{\"keep\":true}', '2026-01-01T00:00:00Z');
             INSERT INTO tasks(bot_slug, title, prompt, mode, requested_thinking, state, created_at, updated_at)
             VALUES ('alpha', 'pre-v9 task', 'hello', 'auto', 'low', 'done', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
        )
        .unwrap();

        if target_ver <= 8 {
            conn.execute_batch(
                "DROP TABLE IF EXISTS browser_sessions;
                 DROP TABLE IF EXISTS browser_profiles;
                 DROP TABLE IF EXISTS goals;
                 DROP TABLE IF EXISTS spaces;
                 DROP TABLE IF EXISTS activity_log;
                 DROP TABLE IF EXISTS vault_entries;
                 DROP TABLE IF EXISTS sentinel_approvals;
                 DROP TABLE IF EXISTS turn_taint_state;
                 DELETE FROM state_meta WHERE key = 'wave45_v9_enhancements_v2';",
            )
            .unwrap();
            let _ = fs::remove_file(home.root.join(ACTIVITY_KEY_FILE_NAME));
            let _ = fs::remove_file(home.root.join(ACTIVITY_HEAD_FILE_NAME));
        }
        if target_ver <= 7 {
            conn.execute_batch(
                "DROP TABLE IF EXISTS active_turn_journals;
                 DROP TABLE IF EXISTS webhook_replay_dedup;
                 DROP TABLE IF EXISTS bot_memory_history;
                 DROP TABLE IF EXISTS bot_memory_ops_log;
                 DROP TABLE IF EXISTS bot_home_chats;
                 DROP TABLE IF EXISTS bot_suggestions;
                 DROP TABLE IF EXISTS webhook_calls;
                 DROP TABLE IF EXISTS webhook_hooks;
                 DROP TABLE IF EXISTS connector_reply_outbox;
                 DROP TABLE IF EXISTS external_conversation_links;
                 DROP TABLE IF EXISTS connector_bindings;
                 DELETE FROM state_meta WHERE key IN ('wave4_v8_enhancements_v1', 'wave4_v8_enhancements_v2');",
            )
            .unwrap();
        }
        if target_ver <= 6 {
            conn.execute_batch(
                "DROP TABLE IF EXISTS secret_relay_grants;
                 DROP TABLE IF EXISTS bot_mcp_tools;
                 DROP TABLE IF EXISTS plugin_registry_state;
                 DROP TABLE IF EXISTS provider_session_turns;
                 DROP TABLE IF EXISTS provider_sessions;",
            )
            .unwrap();
        }
        if target_ver <= 5 {
            conn.execute_batch(
                "DROP TABLE IF EXISTS automation_runs;
                 DROP TABLE IF EXISTS automations;
                 DROP TABLE IF EXISTS item_question_answers;
                 DROP TABLE IF EXISTS item_questions;
                 DROP TABLE IF EXISTS item_links;
                 DROP TABLE IF EXISTS item_events;
                 DROP TABLE IF EXISTS items;
                 DROP TABLE IF EXISTS agent_mail;
                 DROP TABLE IF EXISTS worker_dispatches;
                 DROP TABLE IF EXISTS orch_tasks;
                 DROP TABLE IF EXISTS orch_runs;
                 DROP TABLE IF EXISTS managed_worktrees;
                 DELETE FROM state_meta WHERE key = 'wave1_v6_enhancements_v1';",
            )
            .unwrap();
        }
        if target_ver == 8 && !v8_with_started_at {
            conn.execute_batch(
                "DROP TABLE IF EXISTS webhook_calls;
                 CREATE TABLE webhook_calls (
                     call_id TEXT PRIMARY KEY,
                     hook_id TEXT NOT NULL,
                     bot_slug TEXT NOT NULL,
                     state TEXT NOT NULL,
                     epoch INTEGER NOT NULL DEFAULT 1,
                     run_id TEXT,
                     subject TEXT,
                     envelope_path TEXT,
                     reason TEXT,
                     received_at TEXT NOT NULL,
                     updated_at TEXT NOT NULL
                 );
                 DELETE FROM state_meta WHERE key IN ('wave4_v8_enhancements_v1', 'wave4_v8_enhancements_v2');",
            )
            .unwrap();
        }
        if target_ver == 9 {
            // Pass-1 v9 shape: single-PK `goals`, `sentinel_approvals` without `resource_digest`,
            // and legacy `activity_log` row lacking `activity.key` / `activity-head.json`.
            conn.execute_batch(
                "DROP TABLE IF EXISTS sentinel_approvals;
                 CREATE TABLE sentinel_approvals (
                    id TEXT PRIMARY KEY, category TEXT NOT NULL, action TEXT NOT NULL,
                    resource TEXT NOT NULL DEFAULT '', space_slug TEXT, bot_slug TEXT,
                    session_id TEXT, provenance_tier TEXT NOT NULL DEFAULT 'untrusted',
                    tainted INTEGER NOT NULL DEFAULT 0, risk_bps INTEGER NOT NULL DEFAULT 0,
                    summary TEXT NOT NULL DEFAULT '', scope TEXT NOT NULL DEFAULT 'once',
                    status TEXT NOT NULL DEFAULT 'pending', consumed INTEGER NOT NULL DEFAULT 0,
                    decided_by TEXT, decision_note TEXT, expires_at TEXT, receipt_hash TEXT,
                    created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                );
                INSERT INTO sentinel_approvals(id, category, action, resource, created_at, updated_at)
                VALUES ('apr_legacy', 'tool', 'shell', 'ls README', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                DROP TABLE IF EXISTS goals;
                CREATE TABLE goals (
                    slug TEXT PRIMARY KEY, space_slug TEXT NOT NULL DEFAULT 'default',
                    title TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'active',
                    progress_pct INTEGER NOT NULL DEFAULT 0, objective TEXT NOT NULL DEFAULT '',
                    criteria_json TEXT NOT NULL DEFAULT '[]', milestones_json TEXT NOT NULL DEFAULT '[]',
                    item_ids_json TEXT NOT NULL DEFAULT '[]', file_path TEXT NOT NULL,
                    file_sha256 TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, updated_at TEXT NOT NULL
                );
                INSERT INTO goals(slug, space_slug, title, file_path, created_at, updated_at)
                VALUES ('ship', 'alpha', 'Legacy Goal', '/tmp/ship.md', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                DELETE FROM activity_log;
                DELETE FROM state_meta WHERE key IN ('wave45_v9_enhancements_v2', 'wave45_v9_enhancements_v3', 'activity_chain_hwm');",
            )
            .unwrap();
            let v1_hash = sha256_hex(
                b"v1|1|0000000000000000000000000000000000000000000000000000000000000000|alpha|a|owner|goal|create|user_direct|allow|legacy entry||2026-01-01T00:00:00Z",
            );
            conn.execute(
                "INSERT INTO activity_log(seq, prev_hash, entry_hash, space_slug, bot_slug, actor, category, action, provenance_tier, safety_verdict, summary, receipt_hash, created_at)
                 VALUES (1, '0000000000000000000000000000000000000000000000000000000000000000', ?1, 'alpha', 'a', 'owner', 'goal', 'create', 'user_direct', 'allow', 'legacy entry', NULL, '2026-01-01T00:00:00Z')",
                params![v1_hash],
            )
            .unwrap();
            let _ = fs::remove_file(home.root.join(ACTIVITY_KEY_FILE_NAME));
            let _ = fs::remove_file(home.root.join(ACTIVITY_HEAD_FILE_NAME));
        }
        conn.execute_batch(&format!("PRAGMA user_version = {target_ver};"))
            .unwrap();
        drop(db);
    }

    fn verify_migration_from(source_ver: i64, v8_with_started_at: bool) {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-w45-mig-v{source_ver}-{v8_with_started_at}-{}",
            random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.clone());
        ensure_private_dir(&dir).unwrap();
        create_genuine_pre_v9_db(&home, source_ver, v8_with_started_at);

        let migrated = home.open_db().unwrap();
        let ver1: i64 = migrated
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver1, SCHEMA_VERSION);
        let integrity: String = migrated
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let kept: i64 = migrated
            .conn
            .query_row(
                "SELECT COUNT(*) FROM bot_audit_events WHERE action = 'seed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
        if source_ver == 9 {
            let apr = migrated
                .get_sentinel_approval("apr_legacy")
                .unwrap()
                .unwrap();
            assert_eq!(apr.resource_digest, canonical_resource_digest("ls README"));
            let g = migrated
                .get_goal_in_space("alpha", "ship")
                .unwrap()
                .unwrap();
            assert_eq!(g.title, "Legacy Goal");
            // Composite PK allows same slug in second space!
            let mut g2 = g;
            g2.space_slug = "beta".into();
            g2.title = "Beta Goal".into();
            migrated.upsert_goal(&g2).unwrap();
            assert!(migrated
                .get_goal_in_space("alpha", "ship")
                .unwrap()
                .is_some());
            assert!(migrated
                .get_goal_in_space("beta", "ship")
                .unwrap()
                .is_some());
            // Bug B: Re-keyed Pass-1 activity_log row verifies cleanly against external head!
            let cv = migrated.verify_activity_chain().unwrap();
            assert!(cv.ok, "Pass-1 v9 upgraded activity chain failed: {cv:?}");
            assert!(cv.external_head_verified);
            assert_eq!(cv.entries_checked, 1);
        }
        drop(migrated);

        let reopened = home.open_db().unwrap();
        let ver2: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver2, SCHEMA_VERSION);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_v5_to_v9_lossless() {
        verify_migration_from(5, false);
    }
    #[test]
    fn migrate_v6_to_v9_lossless() {
        verify_migration_from(6, false);
    }
    #[test]
    fn migrate_v7_to_v9_lossless() {
        verify_migration_from(7, false);
    }
    #[test]
    fn migrate_v8_without_started_at_to_v9_lossless() {
        verify_migration_from(8, false);
    }
    #[test]
    fn migrate_v8_with_started_at_to_v9_lossless() {
        verify_migration_from(8, true);
    }
    #[test]
    fn migrate_pass1_v9_to_pass2_v9_lossless() {
        verify_migration_from(9, true);
    }

    #[test]
    fn h2_sentinel_approval_strict_binding() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w45-h2-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        let ts = now_iso();
        let rec = SentinelApprovalRecord {
            id: "apr_h2_1".into(),
            category: "tool".into(),
            action: "shell".into(),
            resource: "ls README".into(),
            resource_digest: canonical_resource_digest("ls README"),
            space_slug: Some("alpha".into()),
            bot_slug: Some("bot_a".into()),
            session_id: Some("s1".into()),
            provenance_tier: "untrusted".into(),
            tainted: true,
            risk_bps: 6500,
            summary: "ok".into(),
            scope: ApprovalScope::Once,
            status: ApprovalDecisionStatus::Pending,
            consumed: false,
            decided_by: None,
            decision_note: None,
            expires_at: None,
            receipt_hash: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        db.insert_sentinel_approval(&rec).unwrap();
        db.decide_sentinel_approval("apr_h2_1", true, ApprovalScope::Once, "owner", None, None)
            .unwrap();

        // 1. Different command refused
        assert!(db
            .consume_matching_sentinel_approval(
                "tool",
                "shell",
                &canonical_resource_digest("rm -rf ~"),
                Some("s1"),
                Some("alpha"),
                Some("bot_a")
            )
            .unwrap()
            .is_none());
        // 2. Different session refused
        assert!(db
            .consume_matching_sentinel_approval(
                "tool",
                "shell",
                &canonical_resource_digest("ls README"),
                Some("s2"),
                Some("alpha"),
                Some("bot_a")
            )
            .unwrap()
            .is_none());
        // 3. Different bot refused
        assert!(db
            .consume_matching_sentinel_approval(
                "tool",
                "shell",
                &canonical_resource_digest("ls README"),
                Some("s1"),
                Some("alpha"),
                Some("otherbot")
            )
            .unwrap()
            .is_none());
        // 4. Different space refused
        assert!(db
            .consume_matching_sentinel_approval(
                "tool",
                "shell",
                &canonical_resource_digest("ls README"),
                Some("s1"),
                Some("beta"),
                Some("bot_a")
            )
            .unwrap()
            .is_none());
        // 5. Exact match succeeds once, then consumed
        assert!(db
            .consume_matching_sentinel_approval(
                "tool",
                "shell",
                &canonical_resource_digest("ls README"),
                Some("s1"),
                Some("alpha"),
                Some("bot_a")
            )
            .unwrap()
            .is_some());
        assert!(db
            .consume_matching_sentinel_approval(
                "tool",
                "shell",
                &canonical_resource_digest("ls README"),
                Some("s1"),
                Some("alpha"),
                Some("bot_a")
            )
            .unwrap()
            .is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn h7_activity_log_hmac_detects_all_tampering_deletions_forgeries_and_shifts() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w45-chain-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        for i in 1..=4 {
            db.append_activity_log(&NewActivityEvent {
                space_slug: Some("default".into()),
                bot_slug: Some("alpha".into()),
                actor: "owner".into(),
                category: "safety".into(),
                action: format!("screen_{i}"),
                provenance_tier: "untrusted".into(),
                safety_verdict: "quarantine_fence".into(),
                summary: format!("event {i}"),
                receipt_hash: None,
            })
            .unwrap();
        }
        let ok = db.verify_activity_chain().unwrap();
        assert!(ok.ok && ok.external_head_verified && ok.expected_count == Some(4));

        // 1. Tail deletion detected
        db.conn
            .execute("DELETE FROM activity_log WHERE seq = 4", [])
            .unwrap();
        assert!(!db.verify_activity_chain().unwrap().ok);

        // 2. Truncation / full wipe detected
        db.conn.execute("DELETE FROM activity_log", []).unwrap();
        assert!(!db.verify_activity_chain().unwrap().ok);

        // 3. Re-seed fresh DB and test NULL vs "" swap, pipe shift, and forged append
        let dir2 =
            std::env::temp_dir().join(format!("jeo-bot-w45-chain2-{}", random_hex(6).unwrap()));
        let home2 = BotHome::new(dir2.clone());
        let db2 = home2.open_db().unwrap();
        let e1 = db2
            .append_activity_log(&NewActivityEvent {
                space_slug: None,
                bot_slug: Some("a".into()),
                actor: "o".into(),
                category: "c".into(),
                action: "x".into(),
                provenance_tier: "p".into(),
                safety_verdict: "allow".into(),
                summary: "hi".into(),
                receipt_hash: None,
            })
            .unwrap();
        assert!(db2.verify_activity_chain().unwrap().ok);
        // NULL -> "" detected!
        db2.conn
            .execute("UPDATE activity_log SET space_slug = '' WHERE seq = 1", [])
            .unwrap();
        assert!(!db2.verify_activity_chain().unwrap().ok);
        // Restore, then verify pipe-shift collision cannot happen
        db2.conn
            .execute(
                "UPDATE activity_log SET space_slug = NULL WHERE seq = 1",
                [],
            )
            .unwrap();
        assert!(db2.verify_activity_chain().unwrap().ok);
        let h_a = compute_activity_hash_keyed(
            &IN_MEMORY_ACTIVITY_KEY,
            1,
            ACTIVITY_GENESIS_HASH,
            None,
            None,
            "a",
            "b",
            "c",
            "d",
            "allow",
            "x|y",
            Some("z"),
            "t",
        );
        let h_b = compute_activity_hash_keyed(
            &IN_MEMORY_ACTIVITY_KEY,
            1,
            ACTIVITY_GENESIS_HASH,
            None,
            None,
            "a",
            "b",
            "c",
            "d",
            "allow|x",
            "y",
            Some("z"),
            "t",
        );
        assert_ne!(h_a, h_b);
        // Forged append detected!
        db2.conn
            .execute(
                "INSERT INTO activity_log(seq, prev_hash, entry_hash, actor, category, action, provenance_tier, safety_verdict, summary, created_at)
                 VALUES (2, ?1, 'forged', 'attacker', 'wire', 'approve', 'untrusted', 'allow', 'forged wire', '2026-01-01T00:00:00Z')",
                params![e1.entry_hash],
            )
            .unwrap();
        assert!(!db2.verify_activity_chain().unwrap().ok);

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn activity_tamper_latches_persistently_across_subsequent_appends_h2() {
        let ev = |s: &str| NewActivityEvent {
            space_slug: Some("alpha".into()),
            bot_slug: Some("coder".into()),
            actor: "owner".into(),
            category: "test".into(),
            action: "act".into(),
            provenance_tier: "user_direct".into(),
            safety_verdict: "allow".into(),
            summary: s.into(),
            receipt_hash: None,
        };
        for case in 0..6 {
            let dir = std::env::temp_dir()
                .join(format!("jeo-store-h2-{case}-{}", random_hex(6).unwrap()));
            fs::create_dir_all(&dir).unwrap();
            let db = StateDb::open(&dir.join("state.db")).unwrap();
            db.append_activity_log(&ev("one")).unwrap();
            db.append_activity_log(&ev("two")).unwrap();
            assert!(db.verify_activity_chain().unwrap().ok);

            match case {
                0 => {
                    // Delete last row
                    db.conn
                        .execute("DELETE FROM activity_log WHERE seq = 2", [])
                        .unwrap();
                }
                1 => {
                    // Truncate table (delete seq >= 2)
                    db.conn
                        .execute("DELETE FROM activity_log WHERE seq >= 2", [])
                        .unwrap();
                }
                2 => {
                    // Wipe table
                    db.conn.execute("DELETE FROM activity_log", []).unwrap();
                }
                3 => {
                    // Delete head file
                    let _ = fs::remove_file(dir.join(ACTIVITY_HEAD_FILE_NAME));
                }
                4 => {
                    // Modify head file
                    fs::write(dir.join(ACTIVITY_HEAD_FILE_NAME), "{corrupt").unwrap();
                }
                _ => {
                    // Wipe table + delete head file
                    db.conn.execute("DELETE FROM activity_log", []).unwrap();
                    let _ = fs::remove_file(dir.join(ACTIVITY_HEAD_FILE_NAME));
                }
            }
            // Normal subsequent logged action MUST NOT clear tamper evidence!
            db.append_activity_log(&ev("after")).unwrap();
            let ver = db.verify_activity_chain().unwrap();
            assert!(
                !ver.ok,
                "case {case}: append hid prior tampering! ver={ver:?}"
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn tampered_pass1_v9_upgrade_latches_m2_and_backfills_l9_and_redacts_m9() {
        let dir = std::env::temp_dir().join(format!("jeo-store-m2-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");
        let db = StateDb::open(&db_path).unwrap();
        // Simulate Pass-1 state: remove v2/v3 markers & activity.key/head/hwm, insert tampered v1 row
        db.conn
            .execute(
                "DELETE FROM state_meta WHERE key IN ('wave45_v9_enhancements_v2','wave45_v9_enhancements_v3','activity_chain_hwm')",
                [],
            )
            .unwrap();
        db.conn.execute("DELETE FROM activity_log", []).unwrap();
        db.conn
            .execute(
                "INSERT INTO activity_log(seq, prev_hash, entry_hash, actor, category, action, provenance_tier, safety_verdict, summary, created_at)
                 VALUES (1, ?1, 'bad_v1_sha256', 'owner', 'test', 'act', 'user_direct', 'allow', 'tampered', '2026-01-01T00:00:00Z')",
                params![ACTIVITY_GENESIS_HASH],
            )
            .unwrap();
        // Also insert Pass-1 approved grant with NULL expires_at (L-9) and raw secret (M-9)
        db.conn
            .execute(
                "INSERT INTO sentinel_approvals(id, category, action, resource, resource_digest, provenance_tier, tainted, risk_bps, summary, scope, status, consumed, expires_at, created_at, updated_at)
                 VALUES ('apr_legacy', 'worker_start', 'worker_start', 'echo sk-ant-api03-SUPERSECRET123456', '', 'untrusted', 1, 6000, 's', 'space', 'approved', 0, NULL, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
                [],
            )
            .unwrap();
        drop(db);

        let reopened = StateDb::open(&db_path).unwrap();
        let ver = reopened.verify_activity_chain().unwrap();
        assert!(
            !ver.ok,
            "tampered Pass-1 v9 must fail verify-chain: {ver:?}"
        );
        assert!(
            ver.reason
                .as_deref()
                .is_some_and(|r| r.contains("prior_v1_tamper_detected")),
            "expected prior_v1_tamper_detected, got: {ver:?}"
        );

        let leg = reopened
            .get_sentinel_approval("apr_legacy")
            .unwrap()
            .unwrap();
        assert!(leg.expires_at.is_some(), "L-9 expires_at backfill missing");
        assert!(
            !leg.resource.contains("SUPERSECRET123456"),
            "M-9 resource not redacted: {}",
            leg.resource
        );
        assert!(!leg.resource_digest.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sentinel_insert_redacts_after_digest_and_peek_does_not_consume_m8_m9_l8() {
        let dir = std::env::temp_dir().join(format!("jeo-store-m89-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let db = StateDb::open(&dir.join("state.db")).unwrap();
        let raw_res =
            "curl -H 'Authorization: Bearer sk-ant-api03-SECRETTOKEN999999' https://example.com";
        let expected_digest = canonical_resource_digest(raw_res);
        db.insert_sentinel_approval(&SentinelApprovalRecord {
            id: "apr_peek".into(),
            category: "browser_mutation".into(),
            action: "auth_click".into(),
            resource: raw_res.into(),
            resource_digest: expected_digest.clone(),
            space_slug: Some("alpha".into()),
            bot_slug: Some("web".into()),
            session_id: Some("bot:web".into()),
            provenance_tier: "untrusted".into(),
            tainted: true,
            risk_bps: 7000,
            summary: "click".into(),
            scope: ApprovalScope::Once,
            status: ApprovalDecisionStatus::Pending,
            consumed: false,
            decided_by: None,
            decision_note: None,
            expires_at: None,
            receipt_hash: None,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
        })
        .unwrap();
        let stored = db.get_sentinel_approval("apr_peek").unwrap().unwrap();
        assert_eq!(stored.resource_digest, expected_digest);
        assert!(!stored.resource.contains("SECRETTOKEN999999"));

        // L-8: Dedup finds existing pending row
        let dup = db
            .find_existing_pending_sentinel_approval(
                "browser_mutation",
                "auth_click",
                &expected_digest,
                Some("bot:web"),
                Some("alpha"),
                Some("web"),
            )
            .unwrap();
        assert_eq!(dup.as_ref().map(|r| r.id.as_str()), Some("apr_peek"));

        // M-8: Approve Once and peek -> does NOT consume!
        db.decide_sentinel_approval(
            "apr_peek",
            true,
            ApprovalScope::Once,
            "owner",
            None,
            Some("2099-01-01T00:00:00.000Z"),
        )
        .unwrap();
        let peeked = db
            .peek_matching_sentinel_approval(
                "browser_mutation",
                "auth_click",
                &expected_digest,
                Some("bot:web"),
                Some("alpha"),
                Some("web"),
            )
            .unwrap()
            .unwrap();
        assert!(!peeked.consumed);
        let again = db.get_sentinel_approval("apr_peek").unwrap().unwrap();
        assert!(!again.consumed);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn activity_commit_before_head_crash_recovery_sticky_tamper_and_reset_latch_m3() {
        let dir = std::env::temp_dir().join(format!("jeo-store-m3-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let db = StateDb::open(&dir.join("state.db")).unwrap();

        let mk = |summary: &str| NewActivityEvent {
            space_slug: Some("alpha".into()),
            bot_slug: Some("coder".into()),
            actor: "owner".into(),
            category: "test".into(),
            action: "ev".into(),
            provenance_tier: "user_direct".into(),
            safety_verdict: "allow".into(),
            summary: summary.into(),
            receipt_hash: None,
        };

        let e1 = db.append_activity_log(&mk("one")).unwrap();
        let head_path = dir.join(ACTIVITY_HEAD_FILE_NAME);
        let head_after_1 = fs::read_to_string(&head_path).unwrap();
        // Simulate SIGKILL right after SQLite COMMIT of e2, before writing activity-head.json!
        let _e2 = db.append_activity_log(&mk("two")).unwrap();
        fs::write(&head_path, &head_after_1).unwrap();
        let ver_crash = db.verify_activity_chain().unwrap();
        assert!(
            ver_crash.ok,
            "M-3 crash recovery (db == head + 1 with valid HMAC) must be ok: {ver_crash:?}"
        );
        // Next append syncs head FIRST cleanly without latching!
        let _e3 = db.append_activity_log(&mk("three")).unwrap();
        assert!(db.verify_activity_chain().unwrap().ok);
        // Simulate a 2nd consecutive crash right after e3 COMMIT (head=2, db=3), then append e4
        let head_after_3 = fs::read_to_string(&head_path).unwrap();
        let e4 = db.append_activity_log(&mk("four")).unwrap();
        fs::write(&head_path, &head_after_3).unwrap();
        assert!(db.verify_activity_chain().unwrap().ok);
        // Verify a forged +2 gap (head=1, db=4) STILL latches permanently!
        fs::write(&head_path, &head_after_1).unwrap();
        assert!(!db.verify_activity_chain().unwrap().ok);
        // Ordinary append MUST latch & keep failing!
        let _ = db.append_activity_log(&mk("after-gap-tamper")).unwrap();
        assert!(!db.verify_activity_chain().unwrap().ok);

        // Reset so we also exercise tail deletion (Attack #1): db_max_seq < head.last_seq -> MUST latch!
        let _ = db
            .reset_activity_tamper_latch("owner", "reset before tail delete test")
            .unwrap();
        assert!(db.verify_activity_chain().unwrap().ok);
        let tip_seq = db.list_activity_log(None, None, None, 1).unwrap()[0].seq;
        let _ = db
            .conn
            .execute("DELETE FROM activity_log WHERE seq = ?1", params![tip_seq]);
        let _ = e4;
        assert!(!db.verify_activity_chain().unwrap().ok);
        // Ordinary append MUST NOT clear the latch!
        let _ = db.append_activity_log(&mk("after-tamper")).unwrap();
        let still_bad = db.verify_activity_chain().unwrap();
        assert!(
            !still_bad.ok,
            "ordinary append must keep tamper latch active: {still_bad:?}"
        );

        // Empty ack reason refused
        assert!(db.reset_activity_tamper_latch("owner_cli", "   ").is_err());

        // Valid owner reset-latch recovers cleanly and writes audited row with L-5 details!
        let reset_ev = db
            .reset_activity_tamper_latch("owner_cli", "verified maintenance recovery")
            .unwrap();
        assert_eq!(reset_ev.action, "activity_tamper_latch_reset");
        assert!(
            reset_ev.summary.contains("previous_tamper_reason")
                && reset_ev.summary.contains("previous_latch_reason")
                && reset_ev.summary.contains("first_bad_seq")
                && reset_ev.summary.contains("first_bad_action")
                && reset_ev.summary.contains("surviving_rows"),
            "L-5 audit row must capture prior tamper evidence: {}",
            reset_ev.summary
        );
        let after_reset = db.verify_activity_chain().unwrap();
        assert!(
            after_reset.ok,
            "expected ok after reset-latch: {after_reset:?}"
        );

        // L-5: Editing a row's summary -> reset-latch records that row's seq & action!
        let target_row = db.list_activity_log(None, None, None, 1).unwrap()[0].clone();
        db.conn
            .execute(
                "UPDATE activity_log SET summary = 'edited-by-attacker' WHERE seq = ?1",
                params![target_row.seq],
            )
            .unwrap();
        assert!(!db.verify_activity_chain().unwrap().ok);
        let reset_ev2 = db
            .reset_activity_tamper_latch("owner_cli", "ack edited row")
            .unwrap();
        assert!(
            reset_ev2
                .summary
                .contains(&format!("\"first_bad_seq\":{}", target_row.seq))
                && reset_ev2.summary.contains(&format!(
                    "\"first_bad_action\":\"{}:{}\"",
                    target_row.category, target_row.action
                )),
            "L-5 must record edited row seq/action: {}",
            reset_ev2.summary
        );

        // R4 M-2: Exact full-wipe attack (delete all rows + hwm + head, KEEP activity.key)
        // MUST report ok: false BOTH before AND after a subsequent ordinary append!
        let _ = e1;
        db.conn.execute("DELETE FROM activity_log", []).unwrap();
        db.conn
            .execute(
                "DELETE FROM state_meta WHERE key = ?1",
                params![ACTIVITY_HWM_META_KEY],
            )
            .unwrap();
        fs::remove_file(&head_path).unwrap();
        assert!(dir.join(ACTIVITY_KEY_FILE_NAME).exists());
        let wipe_pre = db.verify_activity_chain().unwrap();
        assert!(
            !wipe_pre.ok,
            "R4 M-2 full wipe with existing activity.key must fail verify before append: {wipe_pre:?}"
        );
        let _ = db.append_activity_log(&mk("ordinary-after-wipe")).unwrap();
        let wipe_post = db.verify_activity_chain().unwrap();
        assert!(
            !wipe_post.ok,
            "R4 M-2 full wipe with existing activity.key must remain latched after append: {wipe_post:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn space_approval_refused_without_space_l4_and_stricter_space_wins_l7() {
        let dir = std::env::temp_dir().join(format!("jeo-store-l47-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let db = StateDb::open(&dir.join("state.db")).unwrap();

        db.insert_sentinel_approval(&SentinelApprovalRecord {
            id: "apr_nospace".into(),
            category: "worker_start".into(),
            action: "worker_start".into(),
            resource: "echo hi".into(),
            resource_digest: canonical_resource_digest("echo hi"),
            space_slug: None,
            bot_slug: Some("coder".into()),
            session_id: Some("bot:coder".into()),
            provenance_tier: "untrusted".into(),
            tainted: true,
            risk_bps: 7000,
            summary: "no space".into(),
            scope: ApprovalScope::Once,
            status: ApprovalDecisionStatus::Pending,
            consumed: false,
            decided_by: None,
            decision_note: None,
            expires_at: None,
            receipt_hash: None,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
        })
        .unwrap();
        assert!(db
            .decide_sentinel_approval(
                "apr_nospace",
                true,
                ApprovalScope::Space,
                "owner",
                None,
                Some("2099-01-01T00:00:00.000Z"),
            )
            .is_err());

        // L-7: explicit `--space weak` (Off) MUST NOT downgrade bot's `enforce` space!
        let ws_strict = dir.join("ws-strict");
        let ws_weak = dir.join("ws-weak");
        fs::create_dir_all(&ws_strict).unwrap();
        fs::create_dir_all(&ws_weak).unwrap();
        db.insert_space(&SpaceRecord {
            slug: "strict".into(),
            display_name: "Strict".into(),
            workspace_path: ws_strict.to_string_lossy().to_string(),
            default_bot: Some("coder".into()),
            access_mode: "readonly".into(),
            kg_namespace: "space:strict".into(),
            browser_profile_id: None,
            sandbox_mode: SandboxMode::Enforce,
            archived: false,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
        })
        .unwrap();
        db.insert_space(&SpaceRecord {
            slug: "weak".into(),
            display_name: "Weak".into(),
            workspace_path: ws_weak.to_string_lossy().to_string(),
            default_bot: None,
            access_mode: "readonly".into(),
            kg_namespace: "space:weak".into(),
            browser_profile_id: None,
            sandbox_mode: SandboxMode::Off,
            archived: false,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
        })
        .unwrap();
        assert_eq!(
            crate::resolve_sandbox_mode_for_home(&dir, Some("coder"), Some("weak")).unwrap(),
            Some(SandboxMode::Enforce)
        );
        assert_eq!(
            crate::resolve_sandbox_mode_for_workspace(&dir, &[ws_strict.as_path()], None, None,)
                .unwrap(),
            Some(SandboxMode::Enforce)
        );
        assert_eq!(
            crate::stricter_egress(
                jeo_bot_types::SandboxEgressPolicy::Allow,
                jeo_bot_types::SandboxEgressPolicy::Deny
            ),
            jeo_bot_types::SandboxEgressPolicy::Deny
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
