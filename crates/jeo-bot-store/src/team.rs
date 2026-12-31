//! Hosted team persistence: `team.json` and `hosting.json` (leased, compare-and-swap),
//! delegation runs with their items and tasks, and paired devices.

use super::{
    fetch_task_in_conn, now_iso, random_hex, redact_json_value, table_exists, table_has_column,
    write_private_file, BotHome, Conversation, ConversationMark, NewTaskInput, StateDb, StoreError,
};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use jeo_bot_policy::{
    assert_no_raw_bot_secrets, clamp_task_title, normalize_public_origin,
    redact_and_collapse_single_line, redact_secrets, strip_ansi_bidi_and_controls,
    validate_bot_slug, validate_hosting_config, validate_team_config,
};
use jeo_bot_types::{
    Acceptance, AgentRole, AttemptOutcome, DelegationItem, DelegationOrigin, DelegationProvenance,
    DelegationRun, DelegationState, DelegationTaskKind, GateDecision, HostingConfigFile,
    OwnerQuestion, PairedDevice, RouteReason, TaskRecord, TaskState, TeamConfigFile,
    MAX_DEVICE_TTL_DAYS, MAX_LIVE_TEAM_TASKS, MAX_OPEN_TEAM_RUNS, MAX_TEAM_REQUEST_CHARS,
    MIN_DEVICE_TTL_DAYS,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

mod care;
mod routing;
pub use care::{ChatTurn, RunChat};
use routing::live_team_tasks;
pub(crate) use routing::{create_v10_schema, create_v11_schema, TeamClaimGate};
pub use routing::{LiveTeamTask, RunExchange, ITEM_NEEDS_OWNER, RECENT_ATTEMPTS_PER_WORKER};

pub const DELEGATIONS_MAX_TERMINAL_RUNS: usize = 200;
/// Longest stored copy of a run or item result.
pub const DELEGATION_TEXT_MAX_CHARS: usize = 32_000;
/// Follows a text that was cut to its limit.
const CUT_MARK: &str = "\n[truncated]";
pub const MAX_DEVICE_LABEL_CHARS: usize = 64;
const DEVICE_TOUCH_INTERVAL_SECS: i64 = 60;
const DEVICE_HISTORY_DAYS: i64 = 30;
const TEAM_REV_KEY: &str = "team_rev";
/// The error of a part whose bot was removed. Whoever shows it to a person says it in words.
pub const BOT_REMOVED: &str = "bot_removed";

pub(super) fn create_v9_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delegations (
            id TEXT PRIMARY KEY,
            host_bot_slug TEXT NOT NULL,
            session_id TEXT,
            origin TEXT NOT NULL,
            dry_run INTEGER NOT NULL DEFAULT 0,
            request_text TEXT NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('planning','awaiting_approval','running','synthesizing','done','failed','cancelled')),
            plan_task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
            synthesis_task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
            result_text TEXT,
            error_text TEXT,
            config_json TEXT NOT NULL,
            options_json TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            finished_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_delegations_created
            ON delegations(created_at DESC, id DESC);
        CREATE INDEX IF NOT EXISTS idx_delegations_host
            ON delegations(host_bot_slug);
        CREATE INDEX IF NOT EXISTS idx_delegations_active
            ON delegations(created_at, id) WHERE state NOT IN ('done','failed','cancelled');
        CREATE INDEX IF NOT EXISTS idx_delegations_plan_task
            ON delegations(plan_task_id) WHERE plan_task_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_delegations_synthesis_task
            ON delegations(synthesis_task_id) WHERE synthesis_task_id IS NOT NULL;
        CREATE TABLE IF NOT EXISTS delegation_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            delegation_id TEXT NOT NULL REFERENCES delegations(id) ON DELETE CASCADE,
            ordinal INTEGER NOT NULL,
            title TEXT NOT NULL,
            prompt TEXT NOT NULL,
            skills_json TEXT NOT NULL DEFAULT '[]',
            depends_on_json TEXT NOT NULL DEFAULT '[]',
            wants_coding INTEGER NOT NULL DEFAULT 0,
            suggested_worker TEXT,
            worker_slug TEXT,
            route_json TEXT,
            attempt INTEGER NOT NULL DEFAULT 0,
            task_id INTEGER UNIQUE REFERENCES tasks(id) ON DELETE SET NULL,
            final_state TEXT CHECK (final_state IN ('done','failed','cancelled','skipped')),
            result_text TEXT,
            error_text TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            UNIQUE (delegation_id, ordinal)
        );
        CREATE TABLE IF NOT EXISTS paired_devices (
            id TEXT PRIMARY KEY,
            label TEXT NOT NULL,
            secret_sha256 TEXT NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            revoked_at TEXT
        );",
    )?;
    if table_exists(conn, "tasks")? {
        if !table_has_column(conn, "tasks", "delegation_id")? {
            conn.execute_batch(
                "ALTER TABLE tasks ADD COLUMN delegation_id TEXT
                     REFERENCES delegations(id) ON DELETE SET NULL;",
            )?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_tasks_delegation
                 ON tasks(delegation_id, id) WHERE delegation_id IS NOT NULL;",
        )?;
    }
    Ok(())
}

/// A JSON settings file guarded by a lease and by `updated_at` compare-and-swap.
trait LeasedConfig: Default + Serialize + DeserializeOwned {
    const FILE: &'static str;
    const CATEGORY: &'static str;
    const LEASE: &'static str;
    const LABEL: &'static str;

    fn tidied(&self) -> Self;
    fn check(&self) -> Result<(), StoreError>;
    /// Adjust a new version to what `stored` had, before it is checked. Returns what was
    /// removed, in words for the owner.
    fn follow(&mut self, _stored: &Self) -> Vec<String> {
        Vec::new()
    }
    fn stamp(&mut self) -> &mut String;
    fn audit_detail(&self) -> Value;
    /// How trouble with the stored file is reported.
    fn unusable(e: StoreError) -> StoreError {
        e
    }
}

impl LeasedConfig for TeamConfigFile {
    const FILE: &'static str = "team.json";
    const CATEGORY: &'static str = "team";
    const LEASE: &'static str = "team-config";
    const LABEL: &'static str = "team settings";

    fn tidied(&self) -> Self {
        self.normalized()
    }

    fn check(&self) -> Result<(), StoreError> {
        Ok(validate_team_config(self)?)
    }

    /// A bot taken off the roster leaves pools and rules in the same write; otherwise the
    /// check would make removing it fail.
    fn follow(&mut self, stored: &Self) -> Vec<String> {
        self.remove_missing_workers(stored)
    }

    fn stamp(&mut self) -> &mut String {
        &mut self.updated_at
    }

    fn audit_detail(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "worker_count": self.workers.len(),
            "routing": self.routing.as_str(),
            "approval": self.approval.as_str(),
            "group_count": self.pools.len(),
            "rule_count": self.rules.len(),
        })
    }

    /// Shown far away from the team's own screens too, so it names the file.
    fn unusable(e: StoreError) -> StoreError {
        StoreError::TeamFile(match e {
            StoreError::Json(e) => e.to_string(),
            StoreError::Io(e) => e.to_string(),
            StoreError::InvalidArg(why) => why,
            e => e.to_string(),
        })
    }
}

impl LeasedConfig for HostingConfigFile {
    const FILE: &'static str = "hosting.json";
    const CATEGORY: &'static str = "hosting";
    const LEASE: &'static str = "hosting-config";
    const LABEL: &'static str = "hosting settings";

    fn tidied(&self) -> Self {
        Self {
            public_origin: self
                .public_origin
                .as_deref()
                .map(normalize_public_origin)
                .filter(|o| !o.is_empty()),
            ..self.clone()
        }
    }

    fn check(&self) -> Result<(), StoreError> {
        Ok(validate_hosting_config(self)?)
    }

    fn stamp(&mut self) -> &mut String {
        &mut self.updated_at
    }

    fn audit_detail(&self) -> Value {
        json!({
            "has_public_origin": self.public_origin.is_some(),
            "device_ttl_days": self.device_ttl_days,
            "run_schedules": self.run_schedules,
            "resume_channels": self.resume_channels,
        })
    }
}

fn read_config<C: LeasedConfig>(path: &Path) -> Result<Option<C>, StoreError> {
    parse_config(path).map_err(C::unusable)
}

fn parse_config<C: LeasedConfig>(path: &Path) -> Result<Option<C>, StoreError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(StoreError::InvalidArg(format!(
            "{} must be a regular file",
            C::FILE
        )));
    }
    let value: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
    assert_no_raw_bot_secrets(&value)?;
    let cfg: C = serde_json::from_value(value)?;
    cfg.check()?;
    Ok(Some(cfg))
}

/// A timestamp later than `previous`, even for two saves within one millisecond. Without
/// that, the second writer's compare-and-swap would not notice the first save.
fn next_stamp(previous: &str) -> String {
    let now = Utc::now();
    DateTime::parse_from_rfc3339(previous)
        .map_or(now, |p| {
            now.max(p.with_timezone(&Utc) + Duration::milliseconds(1))
        })
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

impl BotHome {
    pub fn team_config_path(&self) -> PathBuf {
        self.root.join(TeamConfigFile::FILE)
    }

    pub fn hosting_config_path(&self) -> PathBuf {
        self.root.join(HostingConfigFile::FILE)
    }

    pub fn load_team_config(&self) -> Result<Option<TeamConfigFile>, StoreError> {
        read_config(&self.team_config_path())
    }

    pub fn load_hosting_config(&self) -> Result<Option<HostingConfigFile>, StoreError> {
        read_config(&self.hosting_config_path())
    }

    /// Save `team.json`. With `expected_updated_at`, fails with `Conflict` when the file has
    /// changed since the caller read it (`""` means "there was no file"); `None` overwrites.
    pub fn save_team_config(
        &self,
        cfg: &TeamConfigFile,
        expected_updated_at: Option<&str>,
    ) -> Result<TeamConfigFile, StoreError> {
        Ok(self.save_team_config_and_clean(cfg, expected_updated_at)?.0)
    }

    /// `save_team_config`, which also says what a bot that left the roster took with it from
    /// pools and rules.
    pub fn save_team_config_and_clean(
        &self,
        cfg: &TeamConfigFile,
        expected_updated_at: Option<&str>,
    ) -> Result<(TeamConfigFile, Vec<String>), StoreError> {
        self.save_config(cfg, expected_updated_at)
    }

    /// Save `hosting.json`; see `save_team_config` for `expected_updated_at`.
    pub fn save_hosting_config(
        &self,
        cfg: &HostingConfigFile,
        expected_updated_at: Option<&str>,
    ) -> Result<HostingConfigFile, StoreError> {
        Ok(self.save_config(cfg, expected_updated_at)?.0)
    }

    /// Edit `team.json` under its lease and return the result. `op` returns whether to save.
    pub fn update_team_config<F>(&self, op: F) -> Result<TeamConfigFile, StoreError>
    where
        F: FnOnce(&mut TeamConfigFile) -> Result<bool, StoreError>,
    {
        self.update_config(op)
    }

    /// Edit `hosting.json` under its lease and return the result. `op` returns whether to save.
    pub fn update_hosting_config<F>(&self, op: F) -> Result<HostingConfigFile, StoreError>
    where
        F: FnOnce(&mut HostingConfigFile) -> Result<bool, StoreError>,
    {
        self.update_config(op)
    }

    fn save_config<C: LeasedConfig>(
        &self,
        cfg: &C,
        expected: Option<&str>,
    ) -> Result<(C, Vec<String>), StoreError> {
        let mut next = cfg.tidied();
        self.with_db_config_lease(C::LEASE, C::LABEL, || {
            let mut current = match read_config::<C>(&self.root.join(C::FILE)) {
                Ok(found) => found.unwrap_or_default(),
                // An unconditional save may replace a file that no longer loads.
                Err(_) if expected.is_none() => C::default(),
                Err(e) => return Err(e),
            };
            let previous = std::mem::take(current.stamp());
            if expected.is_some_and(|e| e != previous) {
                return Err(StoreError::Conflict(format!(
                    "{} changed somewhere else; reload and try again",
                    C::LABEL
                )));
            }
            let removed = next.follow(&current);
            next.check()?;
            Ok((self.write_config(next, &previous)?, removed))
        })
    }

    fn update_config<C, F>(&self, op: F) -> Result<C, StoreError>
    where
        C: LeasedConfig,
        F: FnOnce(&mut C) -> Result<bool, StoreError>,
    {
        self.with_db_config_lease(C::LEASE, C::LABEL, || {
            let mut cfg = read_config::<C>(&self.root.join(C::FILE))?.unwrap_or_default();
            let previous = cfg.stamp().clone();
            if !op(&mut cfg)? {
                return Ok(cfg);
            }
            let next = cfg.tidied();
            next.check()?;
            self.write_config(next, &previous)
        })
    }

    fn write_config<C: LeasedConfig>(&self, mut cfg: C, previous: &str) -> Result<C, StoreError> {
        *cfg.stamp() = next_stamp(previous);
        write_private_file(&self.root.join(C::FILE), &serde_json::to_vec_pretty(&cfg)?)?;
        if let Ok(db) = self.open_db() {
            let _ = bump_team_rev(&db.conn);
            let _ =
                db.append_audit_event(C::CATEGORY, "save_config", None, None, cfg.audit_detail());
        }
        Ok(cfg)
    }

    /// Forget a removed bot. A team that loses its host is switched off.
    pub(super) fn drop_bot_from_team(&self, slug: &str) -> Result<(), StoreError> {
        let mentions = |c: &TeamConfigFile| c.is_host(slug) || c.worker(slug).is_some();
        if !self.load_team_config()?.as_ref().is_some_and(mentions) {
            return Ok(());
        }
        self.update_team_config(|cfg| {
            if cfg.is_host(slug) {
                cfg.host_slug = None;
                cfg.enabled = false;
            }
            cfg.remove_worker(slug);
            Ok(true)
        })?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewDelegationInput {
    pub host_slug: String,
    pub session_id: Option<String>,
    pub origin: DelegationOrigin,
    pub dry_run: bool,
    pub request: String,
    /// Snapshot of the team settings; the run keeps using it.
    pub config: TeamConfigFile,
    /// What the gate decided; `None` when the owner asked for the team.
    pub gate: Option<GateDecision>,
    /// Canned model replies for tests and demos, read back with `delegation_mock_replies`.
    pub mock_replies: BTreeMap<String, String>,
}

/// A planned item. Its ordinal is its 1-based position in the inserted slice, and
/// `depends_on` may only name earlier ordinals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewDelegationItem {
    pub title: String,
    pub prompt: String,
    pub skills: Vec<String>,
    pub depends_on: Vec<u32>,
    pub wants_coding: bool,
    pub suggested_worker: Option<String>,
    pub done_when: Vec<String>,
}

/// Which part of a run a new task serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelegatedTaskLink<'a> {
    Plan,
    /// `lane` is the login or account the bot will use: `<agent>:<account>`, a provider name,
    /// or `auto`.
    Item {
        item_id: i64,
        lane: &'a str,
    },
    Synthesis,
}

const RUN_COLUMNS: &str =
    "id, host_bot_slug, session_id, origin, dry_run, request_text, state, plan_task_id,
     synthesis_task_id, result_text, error_text, config_json, created_at, updated_at, finished_at,
     gate_json";

impl StateDb {
    /// Persist a new run in state `planning`. Fails with `Conflict` when `MAX_OPEN_TEAM_RUNS`
    /// are open already.
    pub fn create_delegation(
        &self,
        input: NewDelegationInput,
    ) -> Result<DelegationRun, StoreError> {
        validate_bot_slug(&input.host_slug)?;
        let request = bounded_text("request", &input.request)?;
        let config = redact_json_value(&serde_json::to_value(&input.config)?);
        let gate = match &input.gate {
            Some(g) => Some(redact_json_value(&serde_json::to_value(g)?).to_string()),
            None => None,
        };
        let options = if input.mock_replies.is_empty() {
            None
        } else {
            let value = json!({ "mock_replies": input.mock_replies });
            Some(redact_json_value(&value).to_string())
        };
        let id = format!("run-{}", random_hex(6)?);
        let ts = now_iso();
        self.with_savepoint("sp_create_delegation", |conn| {
            if let Some(sid) = &input.session_id {
                self.require_session_of(sid, &input.host_slug)?;
            }
            if self.list_active_delegation_ids()?.len() >= MAX_OPEN_TEAM_RUNS {
                let waiting = self.list_delegations_waiting_for_owner()?;
                let hint = if waiting.is_empty() {
                    "wait for one to finish or cancel it".to_string()
                } else {
                    format!("waiting for you: {}", waiting.join(", "))
                };
                return Err(StoreError::Conflict(format!(
                    "{MAX_OPEN_TEAM_RUNS} team runs are already open; {hint}"
                )));
            }
            conn.execute(
                "INSERT INTO delegations(
                    id, host_bot_slug, session_id, origin, dry_run, request_text, state,
                    config_json, options_json, created_at, updated_at, gate_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'planning', ?7, ?8, ?9, ?9, ?10)",
                params![
                    id,
                    input.host_slug,
                    input.session_id,
                    input.origin.as_str(),
                    input.dry_run,
                    request,
                    config.to_string(),
                    options,
                    ts,
                    gate
                ],
            )?;
            bump_team_rev(conn)?;
            self.require_delegation(&id)
        })
    }

    pub fn get_delegation(&self, id: &str) -> Result<Option<DelegationRun>, StoreError> {
        let sql = format!("SELECT {RUN_COLUMNS} FROM delegations WHERE id = ?1");
        let run = self
            .conn
            .query_row(&sql, params![id], map_run_row)
            .optional()?;
        run.map(|r| self.with_items(r)).transpose()
    }

    /// Newest runs first, items included. `limit` is capped at the retention size.
    pub fn list_delegations(&self, limit: usize) -> Result<Vec<DelegationRun>, StoreError> {
        let sql = format!(
            "SELECT {RUN_COLUMNS} FROM delegations ORDER BY created_at DESC, rowid DESC LIMIT ?1"
        );
        let capped = limit.min(DELEGATIONS_MAX_TERMINAL_RUNS) as i64;
        let runs = self
            .conn
            .prepare(&sql)?
            .query_map(params![capped], map_run_row)?
            .collect::<Result<Vec<_>, _>>()?;
        runs.into_iter()
            .map(|r| self.with_readable_items(r))
            .collect()
    }

    /// The runs of a conversation that are older than `before`, newest first, items included.
    /// With each comes its `rowid`, which a `ConversationMark` needs.
    pub fn list_conversation_delegations(
        &self,
        of: Conversation<'_>,
        before: Option<&ConversationMark>,
        limit: usize,
    ) -> Result<Vec<(DelegationRun, i64)>, StoreError> {
        let place = match of {
            Conversation::Session(_) => "session_id = ?1",
            Conversation::First(_) => "host_bot_slug = ?1 AND session_id IS NULL",
        };
        let sql = format!(
            "SELECT {RUN_COLUMNS}, rowid FROM delegations
             WHERE {place} AND (created_at, rowid) < (?2, ?3)
             ORDER BY created_at DESC, rowid DESC LIMIT ?4"
        );
        let (at, below) = ConversationMark::run_bound(before);
        let capped = limit.min(500) as i64;
        let runs = self
            .conn
            .prepare(&sql)?
            .query_map(params![of.id(), at, below, capped], |r| {
                Ok((map_run_row(r)?, r.get(16)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        runs.into_iter()
            .map(|(run, rowid)| Ok((self.with_readable_items(run)?, rowid)))
            .collect()
    }

    /// How many runs each bot has led, open or finished. They go with the bot when it is removed.
    pub fn count_delegations_by_host(&self) -> Result<BTreeMap<String, usize>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT host_bot_slug, COUNT(*) FROM delegations GROUP BY host_bot_slug")?;
        let counts = stmt.query_map([], |r| {
            let runs: i64 = r.get(1)?;
            Ok((r.get(0)?, runs.max(0) as usize))
        })?;
        Ok(counts.collect::<Result<_, _>>()?)
    }

    /// Runs that still need the coordinator, or the owner's approval, oldest first.
    pub fn list_active_delegation_ids(&self) -> Result<Vec<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM delegations WHERE state NOT IN ('done','failed','cancelled')
             ORDER BY created_at, rowid",
        )?;
        let ids = stmt.query_map([], |r| r.get(0))?;
        Ok(ids.collect::<Result<Vec<_>, _>>()?)
    }

    /// The same runs with their items.
    pub fn list_active_delegations(&self) -> Result<Vec<DelegationRun>, StoreError> {
        let ids = self.list_active_delegation_ids()?;
        let runs = ids.iter().map(|id| self.get_delegation(id));
        Ok(runs
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect())
    }

    /// Open runs that cannot go on without the owner: a plan to approve, a task to confirm or
    /// an item with a question. Oldest first.
    pub fn list_delegations_waiting_for_owner(&self) -> Result<Vec<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT d.id FROM delegations d
             WHERE d.state NOT IN ('done','failed','cancelled') AND (
                 d.state = 'awaiting_approval'
                 OR EXISTS (SELECT 1 FROM tasks t
                            WHERE t.delegation_id = d.id AND t.state = 'needs_confirm')
                 OR EXISTS (SELECT 1 FROM delegation_items i
                            WHERE i.delegation_id = d.id AND i.ask_owner IS NOT NULL
                              AND i.final_state IS NULL)
             )
             ORDER BY d.created_at, d.rowid",
        )?;
        let ids = stmt.query_map([], |r| r.get(0))?;
        Ok(ids.collect::<Result<Vec<_>, _>>()?)
    }

    /// Canned replies given to `create_delegation`.
    pub fn delegation_mock_replies(
        &self,
        id: &str,
    ) -> Result<BTreeMap<String, String>, StoreError> {
        let raw: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT options_json FROM delegations WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(raw) = raw else {
            return Err(delegation_not_found(id));
        };
        let options: Value = match raw {
            Some(s) => serde_json::from_str(&s)?,
            None => return Ok(BTreeMap::new()),
        };
        Ok(serde_json::from_value(options["mock_replies"].clone())?)
    }

    /// Every task created for a run, oldest first, including earlier attempts.
    pub fn list_delegation_tasks(&self, id: &str) -> Result<Vec<TaskRecord>, StoreError> {
        let mut tasks = Vec::new();
        for task_id in delegation_task_ids(&self.conn, id, false)? {
            tasks.extend(fetch_task_in_conn(&self.conn, task_id)?);
        }
        Ok(tasks)
    }

    /// Move a run from `expected` to `next`. Returns `false` when another writer moved it
    /// first. Reaching a terminal state cancels tasks that are still live, so a finished run
    /// never leaves work behind. A note of `note_run_trouble` ends here.
    pub fn update_delegation_state(
        &self,
        id: &str,
        expected: DelegationState,
        next: DelegationState,
        result: Option<&str>,
        error: Option<&str>,
    ) -> Result<bool, StoreError> {
        if !expected.can_transition_to(next) {
            return Err(StoreError::InvalidArg(format!(
                "a team run cannot go from '{expected}' to '{next}'"
            )));
        }
        let ts = now_iso();
        self.with_savepoint("sp_update_delegation_state", |conn| {
            let changed = conn.execute(
                "UPDATE delegations
                 SET state = ?3,
                     result_text = COALESCE(?4, result_text),
                     error_text = ?5,
                     updated_at = ?6,
                     finished_at = CASE WHEN ?7 THEN ?6 ELSE finished_at END
                 WHERE id = ?1 AND state = ?2",
                params![
                    id,
                    expected.as_str(),
                    next.as_str(),
                    result.map(stored_text),
                    error.map(stored_text),
                    ts,
                    next.is_terminal()
                ],
            )?;
            if changed == 0 {
                self.require_delegation(id)?;
                return Ok(false);
            }
            if next.is_terminal() {
                self.cancel_live_tasks(conn, id, error.unwrap_or("team run ended"))?;
                conn.execute(
                    "DELETE FROM delegations WHERE id IN (
                        SELECT id FROM delegations WHERE state IN ('done','failed','cancelled')
                        ORDER BY finished_at DESC, created_at DESC, rowid DESC LIMIT -1 OFFSET ?1
                     )",
                    params![DELEGATIONS_MAX_TERMINAL_RUNS as i64],
                )?;
            }
            bump_team_rev(conn)?;
            Ok(true)
        })
    }

    /// Cancel a run together with its live tasks. Fails with `Conflict` when it has ended.
    pub fn cancel_delegation(
        &self,
        id: &str,
        reason: Option<&str>,
    ) -> Result<DelegationRun, StoreError> {
        let reason = reason.map(str::trim).filter(|r| !r.is_empty());
        self.with_savepoint("sp_cancel_delegation", |_conn| {
            let state = self.require_delegation(id)?.state;
            if state.is_terminal() {
                return Err(StoreError::Conflict(format!(
                    "team run '{id}' has already ended ({state})"
                )));
            }
            self.update_delegation_state(
                id,
                state,
                DelegationState::Cancelled,
                None,
                Some(reason.unwrap_or("team run cancelled")),
            )?;
            self.require_delegation(id)
        })
    }

    /// Store the plan of a run that is still `planning`, once.
    pub fn insert_delegation_items(
        &self,
        run_id: &str,
        items: &[NewDelegationItem],
    ) -> Result<Vec<DelegationItem>, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_insert_delegation_items", |conn| {
            let run = self.require_delegation(run_id)?;
            if run.state != DelegationState::Planning || !run.items.is_empty() {
                return Err(StoreError::Conflict(format!(
                    "team run '{run_id}' already has a plan"
                )));
            }
            if items.is_empty() || items.len() > usize::from(run.config.max_items) {
                return Err(StoreError::InvalidArg(format!(
                    "a plan needs 1 to {} items (found {})",
                    run.config.max_items,
                    items.len()
                )));
            }
            for (idx, item) in items.iter().enumerate() {
                let ordinal = idx as u32 + 1;
                let depends_on: BTreeSet<u32> = item.depends_on.iter().copied().collect();
                if depends_on.iter().any(|d| *d == 0 || *d >= ordinal) {
                    return Err(StoreError::InvalidArg(format!(
                        "item {ordinal} may only depend on earlier items"
                    )));
                }
                if let Some(slug) = &item.suggested_worker {
                    require_in_roster(&run, slug)?;
                }
                let skills = redact_json_value(&json!(item.skills));
                let done_when = redact_json_value(&json!(item.done_when));
                conn.execute(
                    "INSERT INTO delegation_items(
                        delegation_id, ordinal, title, prompt, skills_json, depends_on_json,
                        wants_coding, suggested_worker, created_at, updated_at, done_when_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)",
                    params![
                        run_id,
                        ordinal,
                        clamp_task_title(&item.title),
                        bounded_text("item prompt", &item.prompt)?,
                        skills.to_string(),
                        json!(depends_on).to_string(),
                        item.wants_coding,
                        item.suggested_worker,
                        ts,
                        done_when.to_string()
                    ],
                )?;
            }
            touch_run(conn, run_id, &ts)?;
            Ok(self.require_delegation(run_id)?.items)
        })
    }

    /// Assign a worker to an item, or reassign it before a retry. The slug must be on the
    /// run's roster or be the host. Refused while the item runs or waits for the owner.
    pub fn set_item_route(
        &self,
        item_id: i64,
        worker_slug: &str,
        route: &RouteReason,
    ) -> Result<(), StoreError> {
        let route_json = redact_json_value(&serde_json::to_value(route)?).to_string();
        let ts = now_iso();
        self.with_savepoint("sp_set_item_route", |conn| {
            let run = self.require_run_of_item(item_id)?;
            require_in_roster(&run, worker_slug)?;
            let taken = run.items.iter().any(|i| {
                i.id == item_id
                    && (i.ask_owner.is_some()
                        || TaskState::from_str(&i.state).is_ok_and(|s| !s.is_terminal()))
            });
            let changed = conn.execute(
                "UPDATE delegation_items SET worker_slug = ?2, route_json = ?3, updated_at = ?4
                 WHERE id = ?1 AND final_state IS NULL",
                params![item_id, worker_slug, route_json, ts],
            )?;
            if taken || changed == 0 {
                return Err(StoreError::Conflict(format!(
                    "item {item_id} is already running, finished or waiting for the owner"
                )));
            }
            touch_run(conn, &run.id, &ts)
        })
    }

    /// Create a task for a run and link both sides in one transaction, so no executor can
    /// claim the task before the run knows about it. The run must be in the matching state,
    /// the task must go to the bot the run chose, and the slot must not hold a live task.
    /// The task inherits the run's dry-run flag and carries its provenance. An item task also
    /// opens a row in `delegation_attempts`.
    ///
    /// Fails with `Conflict("team is busy")` while `MAX_LIVE_TEAM_TASKS` team tasks are queued
    /// or running, over all runs. A task that parks for confirmation uses no slot and is
    /// exempt; `claim_next_queued_task_with_lease` checks the limit again once it is confirmed.
    ///
    /// This is the last line against privilege escalation: `execution_options.role` must be
    /// `Some(Chat)`, or `Some(Coding)` for an item whose worker has `allow_coding`, and then
    /// only with `confirm` unless it is a dry run. `confirm_owner` is always reset, because
    /// only the owner's answer to the confirmation may set it.
    pub fn create_delegated_task(
        &self,
        run_id: &str,
        link: DelegatedTaskLink<'_>,
        mut input: NewTaskInput,
        confirm: Option<(&str, &[String])>,
        session_id: Option<&str>,
    ) -> Result<TaskRecord, StoreError> {
        self.with_savepoint("sp_create_delegated_task", |conn| {
            let run = self.require_delegation(run_id)?;
            let (kind, needed, bot, current, item_ordinal) = match link {
                DelegatedTaskLink::Plan => (
                    DelegationTaskKind::Plan,
                    DelegationState::Planning,
                    Some(&run.host_slug),
                    run.plan_task_id,
                    None,
                ),
                DelegatedTaskLink::Synthesis => (
                    DelegationTaskKind::Synthesis,
                    DelegationState::Synthesizing,
                    Some(&run.host_slug),
                    run.synthesis_task_id,
                    None,
                ),
                DelegatedTaskLink::Item { item_id, .. } => {
                    let item = run.items.iter().find(|i| i.id == item_id).ok_or_else(|| {
                        StoreError::InvalidArg(format!(
                            "item {item_id} is not part of team run '{run_id}'"
                        ))
                    })?;
                    if item.ask_owner.is_some() {
                        return Err(StoreError::Conflict(format!(
                            "item {} of team run '{run_id}' is waiting for the owner",
                            item.ordinal
                        )));
                    }
                    (
                        DelegationTaskKind::Item,
                        DelegationState::Running,
                        item.worker_slug.as_ref(),
                        item.task_id,
                        Some(item.ordinal),
                    )
                }
            };
            if run.state != needed {
                return Err(StoreError::Conflict(format!(
                    "team run '{run_id}' is '{}', not '{needed}'",
                    run.state
                )));
            }
            if bot != Some(&input.bot_slug) {
                return Err(StoreError::InvalidArg(format!(
                    "this {kind} task is not assigned to '@{}'",
                    input.bot_slug
                )));
            }
            if let Some(previous) = current {
                if self
                    .get_task(previous)?
                    .is_some_and(|t| !t.state.is_terminal())
                {
                    return Err(StoreError::Conflict(format!(
                        "team run '{run_id}' already has a live {kind} task (#{previous})"
                    )));
                }
            }
            if let Some(sid) = session_id {
                self.require_session_of(sid, &input.bot_slug)?;
            }
            input.execution_options.dry_run |= run.dry_run;
            input.execution_options.confirm_owner = false;
            let may_code = kind == DelegationTaskKind::Item
                && (confirm.is_some() || input.execution_options.dry_run)
                && run
                    .config
                    .worker(&input.bot_slug)
                    .is_some_and(|w| w.allow_coding);
            match input.execution_options.role {
                Some(AgentRole::Chat) => {}
                Some(AgentRole::Coding) if may_code => {}
                _ => {
                    return Err(StoreError::InvalidArg(
                        "a delegated task must use the chat role, unless its worker may code and the owner confirms first"
                            .to_string(),
                    ));
                }
            }
            if confirm.is_none() && live_team_tasks(conn)? >= i64::from(MAX_LIVE_TEAM_TASKS) {
                return Err(StoreError::Conflict("team is busy".to_string()));
            }
            input.execution_options.delegation = Some(DelegationProvenance {
                run_id: run.id.clone(),
                kind,
                item_ordinal,
            });
            let bot_slug = input.bot_slug.clone();
            let task = match confirm {
                Some((question, options)) => self
                    .create_task_needing_confirm_in_session(input, question, options, session_id)?,
                None => self.create_task_in_session(input, session_id)?,
            };
            let task_id = task.id as i64;
            let ts = now_iso();
            conn.execute(
                "UPDATE tasks SET delegation_id = ?2 WHERE id = ?1",
                params![task_id, run_id],
            )?;
            let linked = match link {
                DelegatedTaskLink::Plan => conn.execute(
                    "UPDATE delegations SET plan_task_id = ?2 WHERE id = ?1",
                    params![run_id, task_id],
                )?,
                DelegatedTaskLink::Synthesis => conn.execute(
                    "UPDATE delegations SET synthesis_task_id = ?2 WHERE id = ?1",
                    params![run_id, task_id],
                )?,
                DelegatedTaskLink::Item { item_id, .. } => conn.execute(
                    "UPDATE delegation_items
                     SET task_id = ?2, attempt = attempt + 1, updated_at = ?3
                     WHERE id = ?1 AND final_state IS NULL",
                    params![item_id, task_id, ts],
                )?,
            };
            if linked == 0 {
                return Err(StoreError::Conflict("item is already finished".to_string()));
            }
            if let DelegatedTaskLink::Item { item_id, lane } = link {
                let lane = redact_and_collapse_single_line(lane);
                let lane = lane.trim();
                conn.execute(
                    "INSERT INTO delegation_attempts(
                        delegation_id, item_id, attempt, worker_slug, lane, task_id, started_at
                     ) SELECT delegation_id, id, attempt, ?2, ?3, ?4, ?5
                       FROM delegation_items WHERE id = ?1",
                    params![
                        item_id,
                        bot_slug,
                        if lane.is_empty() { "auto" } else { lane },
                        task_id,
                        Utc::now().timestamp()
                    ],
                )?;
            }
            touch_run(conn, run_id, &ts)?;
            Ok(task)
        })
    }

    /// Freeze an item's outcome (`done`, `failed`, `cancelled` or `skipped`), so that it no
    /// longer depends on the task row. Returns `false` when the item was already frozen.
    pub fn snapshot_item_result(
        &self,
        item_id: i64,
        state: &str,
        result: Option<&str>,
        error: Option<&str>,
    ) -> Result<bool, StoreError> {
        if !matches!(state, "done" | "failed" | "cancelled" | "skipped") {
            return Err(StoreError::InvalidArg(
                "an item can only end as done, failed, cancelled or skipped".to_string(),
            ));
        }
        let ts = now_iso();
        self.with_savepoint("sp_snapshot_item_result", |conn| {
            let run = self.require_run_of_item(item_id)?;
            let changed = conn.execute(
                "UPDATE delegation_items
                 SET final_state = ?2, result_text = ?3, error_text = ?4, updated_at = ?5
                 WHERE id = ?1 AND final_state IS NULL",
                params![
                    item_id,
                    state,
                    result.map(stored_text),
                    error.map(stored_text),
                    ts
                ],
            )?;
            if changed > 0 {
                touch_run(conn, &run.id, &ts)?;
            }
            Ok(changed > 0)
        })
    }

    /// An opaque value that changes whenever a run, one of its live tasks or a settings file
    /// changes, in any process. Compare it for equality only.
    pub fn latest_delegation_watermark(&self) -> Result<String, StoreError> {
        let rev: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = ?1",
                params![TEAM_REV_KEY],
                |r| r.get(0),
            )
            .optional()?;
        // CROSS JOIN pins the order, so only the tasks of active runs are read.
        let event: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(e.id), 0)
             FROM delegations d
             CROSS JOIN tasks t ON t.delegation_id = d.id
             CROSS JOIN task_events e ON e.task_id = t.id
             WHERE d.state NOT IN ('done','failed','cancelled')",
            [],
            |r| r.get(0),
        )?;
        Ok(format!("{}:{event}", rev.as_deref().unwrap_or("0")))
    }

    /// Part of `purge_bot_data`: a host takes its runs with it, a worker leaves its results.
    pub(super) fn detach_bot_from_delegations(
        &self,
        conn: &Connection,
        slug: &str,
    ) -> Result<(), StoreError> {
        let hosted: Vec<String> = conn
            .prepare("SELECT id FROM delegations WHERE host_bot_slug = ?1")?
            .query_map(params![slug], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for run_id in &hosted {
            self.cancel_live_tasks(conn, run_id, "host bot removed")?;
        }
        let mut changed = conn.execute(
            "DELETE FROM delegations WHERE host_bot_slug = ?1",
            params![slug],
        )?;
        let open: Vec<(i64, String, Option<String>, Option<String>)> = conn
            .prepare(
                "SELECT i.id, t.state, t.result_text, t.error_text
                 FROM delegation_items i JOIN tasks t ON t.id = i.task_id
                 WHERE t.bot_slug = ?1 AND i.final_state IS NULL",
            )?
            .query_map(params![slug], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_, _>>()?;
        for (item_id, state, result, error) in open {
            let ended = TaskState::from_str(&state).is_ok_and(TaskState::is_terminal);
            let final_state = if ended { state.as_str() } else { "failed" };
            let error = error.or_else(|| (final_state != "done").then(|| BOT_REMOVED.to_string()));
            self.snapshot_item_result(item_id, final_state, result.as_deref(), error.as_deref())?;
        }
        conn.execute(
            "UPDATE delegation_attempts SET ended_at = ?2, outcome = ?3, code = ?4
             WHERE worker_slug = ?1 AND ended_at IS NULL",
            params![
                slug,
                Utc::now().timestamp(),
                AttemptOutcome::Unavailable.as_str(),
                BOT_REMOVED
            ],
        )?;
        // What is still open here was routed to the bot but never started by it.
        changed += conn.execute(
            "UPDATE delegation_items SET worker_slug = NULL, route_json = NULL
             WHERE worker_slug = ?1 AND final_state IS NULL",
            params![slug],
        )?;
        changed += conn.execute(
            "UPDATE delegation_items SET suggested_worker = NULL
             WHERE suggested_worker = ?1 AND final_state IS NULL",
            params![slug],
        )?;
        if changed > 0 {
            bump_team_rev(conn)?;
        }
        Ok(())
    }

    fn cancel_live_tasks(
        &self,
        conn: &Connection,
        run_id: &str,
        reason: &str,
    ) -> Result<(), StoreError> {
        for task_id in delegation_task_ids(conn, run_id, true)? {
            self.cancel_task(task_id as u64, Some(reason))?;
            // The run is over, so the coordinator will not close this attempt any more.
            conn.execute(
                "UPDATE delegation_attempts SET ended_at = ?2, outcome = ?3, code = 'cancelled'
                 WHERE task_id = ?1 AND ended_at IS NULL",
                params![
                    task_id,
                    Utc::now().timestamp(),
                    AttemptOutcome::Owner.as_str()
                ],
            )?;
        }
        Ok(())
    }

    /// Like `get_delegation`, but an unknown id is `DelegationNotFound`.
    pub fn require_delegation(&self, id: &str) -> Result<DelegationRun, StoreError> {
        self.get_delegation(id)?
            .ok_or_else(|| delegation_not_found(id))
    }

    fn require_run_of_item(&self, item_id: i64) -> Result<DelegationRun, StoreError> {
        let run_id: Option<String> = self
            .conn
            .query_row(
                "SELECT delegation_id FROM delegation_items WHERE id = ?1",
                params![item_id],
                |r| r.get(0),
            )
            .optional()?;
        match run_id {
            Some(id) => self.require_delegation(&id),
            None => Err(StoreError::InvalidArg(format!(
                "team run item {item_id} not found"
            ))),
        }
    }

    fn require_session_of(&self, session_id: &str, bot_slug: &str) -> Result<(), StoreError> {
        let session = self
            .get_session(session_id)?
            .ok_or_else(|| StoreError::InvalidArg("session not found".to_string()))?;
        if session.bot_slug != bot_slug {
            return Err(StoreError::InvalidArg(format!(
                "session belongs to '@{}', not '@{bot_slug}'",
                session.bot_slug
            )));
        }
        Ok(())
    }

    /// For lists: a run whose parts cannot be read stays in its place without them, so that one
    /// damaged row does not close a whole conversation. `get_delegation` still reports it.
    fn with_readable_items(&self, run: DelegationRun) -> Result<DelegationRun, StoreError> {
        match self.with_items(run.clone()) {
            Err(StoreError::Json(_)) => Ok(run),
            read => read,
        }
    }

    fn with_items(&self, mut run: DelegationRun) -> Result<DelegationRun, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT i.id, i.ordinal, i.title, i.prompt, i.skills_json, i.depends_on_json,
                    i.wants_coding, i.suggested_worker, i.worker_slug, i.route_json, i.attempt,
                    i.task_id, i.created_at, MAX(i.updated_at, COALESCE(t.updated_at, '')),
                    i.final_state, t.state,
                    CASE WHEN i.final_state IS NULL THEN t.result_text ELSE i.result_text END,
                    CASE WHEN i.final_state IS NULL
                         THEN COALESCE(t.error_text, i.error_text) ELSE i.error_text END,
                    i.done_when_json,
                    -- 0.0.4 stored 'unverified' also where nobody wanted a check.
                    CASE WHEN i.acceptance = 'unverified' AND NOT EXISTS
                              (SELECT 1 FROM task_events e
                               WHERE e.task_id = i.task_id AND e.event_kind = 'eval_run')
                         THEN NULL ELSE i.acceptance END,
                    i.ask_owner, i.owner_worker,
                    i.cleared_attempts, i.owner_retry
             FROM delegation_items i LEFT JOIN tasks t ON t.id = i.task_id
             WHERE i.delegation_id = ?1 ORDER BY i.ordinal",
        )?;
        let mut rows = stmt.query(params![run.id])?;
        // Ordinals of items whose failure is final; the items that need them are skipped.
        let mut broken: BTreeSet<u32> = BTreeSet::new();
        while let Some(r) = rows.next()? {
            let depends_on: Vec<u32> = json_column(r, 5)?;
            let final_state: Option<String> = r.get(14)?;
            let task_state: Option<String> = r.get(15)?;
            let is_final = final_state.is_some();
            let acceptance: Option<String> = r.get(19)?;
            let ask_owner: Option<String> = r.get(20)?;
            let ask_owner = ask_owner.and_then(|q| OwnerQuestion::parse(&q).ok());
            // An open question comes before the state of the task that raised it.
            let asks = ask_owner.is_some() && !run.state.is_terminal();
            let task_state = if asks {
                Some(ITEM_NEEDS_OWNER.to_string())
            } else {
                task_state
            };
            let state = final_state.or(task_state).unwrap_or_else(|| {
                let blocked = depends_on.iter().any(|d| broken.contains(d));
                match run.state {
                    DelegationState::Cancelled => "cancelled",
                    s if blocked || s.is_terminal() => "skipped",
                    _ => "waiting",
                }
                .to_string()
            });
            let ordinal: u32 = r.get(1)?;
            if state == "skipped" || (is_final && state != "done") {
                broken.insert(ordinal);
            }
            let task_id: Option<i64> = r.get(11)?;
            let route: Option<String> = r.get(9)?;
            let result: Option<String> = r.get(16)?;
            run.items.push(DelegationItem {
                id: r.get(0)?,
                run_id: run.id.clone(),
                ordinal,
                title: r.get(2)?,
                prompt: r.get(3)?,
                skills: json_column(r, 4)?,
                depends_on,
                wants_coding: r.get(6)?,
                suggested_worker: r.get(7)?,
                worker_slug: r.get(8)?,
                route: route.and_then(|s| serde_json::from_str(&s).ok()),
                attempt: r.get(10)?,
                task_id: task_id.and_then(|v| u64::try_from(v).ok()),
                state,
                done_when: json_column(r, 18)?,
                acceptance: acceptance.and_then(|a| Acceptance::parse(&a).ok()),
                ask_owner,
                owner_worker: r.get(21)?,
                cleared_attempts: r.get(22)?,
                owner_retry: r.get(23)?,
                result: result.map(|s| clip(&s)),
                error: r.get(17)?,
                created_at: r.get(12)?,
                updated_at: r.get(13)?,
            });
        }
        run.partial =
            run.state == DelegationState::Done && run.items.iter().any(|i| i.state != "done");
        Ok(run)
    }

    /// Store a paired browser. Only the SHA-256 of its secret is kept.
    pub fn add_paired_device(
        &self,
        label: &str,
        secret_sha256: &str,
        ttl_days: u16,
    ) -> Result<PairedDevice, StoreError> {
        let is_hash = secret_sha256.len() == 64
            && secret_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !is_hash {
            return Err(StoreError::InvalidArg(
                "device hash must be 64 lower-case hex characters".to_string(),
            ));
        }
        if !(MIN_DEVICE_TTL_DAYS..=MAX_DEVICE_TTL_DAYS).contains(&ttl_days) {
            return Err(StoreError::InvalidArg(format!(
                "device lifetime must be {MIN_DEVICE_TTL_DAYS} to {MAX_DEVICE_TTL_DAYS} days"
            )));
        }
        let now = Utc::now();
        let device = PairedDevice {
            id: format!("dev-{}", random_hex(8)?),
            label: device_label(label),
            created_at: iso(now),
            last_seen_at: iso(now),
            expires_at: iso(now + Duration::days(i64::from(ttl_days))),
            revoked_at: None,
        };
        self.with_savepoint("sp_add_paired_device", |conn| {
            let forget_before = iso(now - Duration::days(DEVICE_HISTORY_DAYS));
            conn.execute(
                "DELETE FROM paired_devices WHERE COALESCE(revoked_at, expires_at) < ?1",
                params![forget_before],
            )?;
            let inserted = conn.execute(
                "INSERT OR IGNORE INTO paired_devices(
                    id, label, secret_sha256, created_at, last_seen_at, expires_at
                 ) VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
                params![
                    device.id,
                    device.label,
                    secret_sha256,
                    device.created_at,
                    device.expires_at
                ],
            )?;
            if inserted == 0 {
                return Err(StoreError::Conflict("device is already paired".to_string()));
            }
            self.audit_device("pair_device", &device.id)
        })?;
        Ok(device)
    }

    /// The device with this secret hash, unless it was revoked or has expired.
    pub fn find_paired_device_by_hash(
        &self,
        secret_sha256: &str,
    ) -> Result<Option<PairedDevice>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, label, created_at, last_seen_at, expires_at, revoked_at
                 FROM paired_devices
                 WHERE secret_sha256 = ?1 AND revoked_at IS NULL AND expires_at > ?2",
                params![secret_sha256, now_iso()],
                map_device_row,
            )
            .optional()?)
    }

    /// Record that a device was seen, at most once a minute. Returns whether it wrote.
    pub fn touch_paired_device(&self, id: &str) -> Result<bool, StoreError> {
        let now = Utc::now();
        let stale = iso(now - Duration::seconds(DEVICE_TOUCH_INTERVAL_SECS));
        let due: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM paired_devices
                 WHERE id = ?1 AND revoked_at IS NULL AND last_seen_at < ?2",
                params![id, stale],
                |r| r.get(0),
            )
            .optional()?;
        if due.is_none() {
            return Ok(false);
        }
        let changed = self.conn.execute(
            "UPDATE paired_devices SET last_seen_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
            params![id, iso(now)],
        )?;
        Ok(changed > 0)
    }

    /// All remembered devices, newest first, including revoked and expired ones.
    pub fn list_paired_devices(&self) -> Result<Vec<PairedDevice>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, created_at, last_seen_at, expires_at, revoked_at
             FROM paired_devices ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], map_device_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Revoke a device. Returns `false` when it is unknown or already revoked.
    pub fn revoke_paired_device(&self, id: &str) -> Result<bool, StoreError> {
        self.with_savepoint("sp_revoke_paired_device", |conn| {
            let changed = conn.execute(
                "UPDATE paired_devices SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
                params![id, now_iso()],
            )?;
            if changed > 0 {
                self.audit_device("revoke_device", id)?;
            }
            Ok(changed > 0)
        })
    }

    fn audit_device(&self, action: &str, id: &str) -> Result<(), StoreError> {
        self.append_audit_event("hosting", action, None, None, json!({ "device": id }))?;
        Ok(())
    }
}

/// The name of a device the way it is stored.
pub fn device_label(raw: &str) -> String {
    let label = redact_and_collapse_single_line(&strip_ansi_bidi_and_controls(raw));
    let label: String = label.trim().chars().take(MAX_DEVICE_LABEL_CHARS).collect();
    if label.is_empty() {
        return "device".to_string();
    }
    label
}

fn iso(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn delegation_not_found(id: &str) -> StoreError {
    StoreError::DelegationNotFound(id.chars().take(64).collect())
}

/// Reject blank or oversized input, then redact it for storage. The marks of a redaction can
/// make a text longer than the limit; then its end is cut, so that a stored text always fits.
fn bounded_text(label: &str, raw: &str) -> Result<String, StoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(StoreError::InvalidArg(format!("{label} cannot be empty")));
    }
    if trimmed.chars().count() > MAX_TEAM_REQUEST_CHARS {
        return Err(StoreError::InvalidArg(format!(
            "{label} must be at most {MAX_TEAM_REQUEST_CHARS} characters"
        )));
    }
    let text = redact_secrets(trimmed).text;
    if text.chars().count() <= MAX_TEAM_REQUEST_CHARS {
        return Ok(text);
    }
    let keep = MAX_TEAM_REQUEST_CHARS - CUT_MARK.len();
    let end = text.char_indices().nth(keep).map_or(text.len(), |(i, _)| i);
    Ok(format!("{}{CUT_MARK}", &text[..end]))
}

/// Redact first: clipping could otherwise cut a secret into an unrecognizable half.
fn stored_text(raw: &str) -> String {
    clip(&redact_secrets(raw).text)
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(DELEGATION_TEXT_MAX_CHARS) {
        Some((end, _)) => format!("{}{CUT_MARK}", &text[..end]),
        None => text.to_string(),
    }
}

fn require_in_roster(run: &DelegationRun, slug: &str) -> Result<(), StoreError> {
    if run.host_slug == slug || run.config.worker(slug).is_some() {
        return Ok(());
    }
    Err(StoreError::InvalidArg(format!(
        "'@{slug}' is not on the team of this run"
    )))
}

fn delegation_task_ids(
    conn: &Connection,
    run_id: &str,
    live_only: bool,
) -> Result<Vec<i64>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id FROM tasks
         WHERE delegation_id = ?1
           AND (NOT ?2 OR state IN ('queued','running','needs_confirm'))
         ORDER BY id",
    )?;
    let ids = stmt.query_map(params![run_id, live_only], |r| r.get(0))?;
    Ok(ids.collect::<Result<Vec<_>, _>>()?)
}

fn touch_run(conn: &Connection, run_id: &str, ts: &str) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE delegations SET updated_at = ?2 WHERE id = ?1",
        params![run_id, ts],
    )?;
    bump_team_rev(conn)
}

fn bump_team_rev(conn: &Connection) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, '1', ?2)
         ON CONFLICT(key) DO UPDATE
         SET value = CAST(value AS INTEGER) + 1, updated_at = excluded.updated_at",
        params![TEAM_REV_KEY, now_iso()],
    )?;
    Ok(())
}

fn json_column<T: DeserializeOwned>(r: &Row<'_>, idx: usize) -> Result<T, StoreError> {
    let raw: String = r.get(idx)?;
    Ok(serde_json::from_str(&raw)?)
}

fn map_run_row(r: &Row<'_>) -> rusqlite::Result<DelegationRun> {
    let origin: String = r.get(3)?;
    let state: String = r.get(6)?;
    let plan_task_id: Option<i64> = r.get(7)?;
    let synthesis_task_id: Option<i64> = r.get(8)?;
    let config: String = r.get(11)?;
    let gate: Option<String> = r.get(15)?;
    Ok(DelegationRun {
        id: r.get(0)?,
        host_slug: r.get(1)?,
        session_id: r.get(2)?,
        origin: DelegationOrigin::parse(&origin).unwrap_or(DelegationOrigin::Web),
        dry_run: r.get(4)?,
        request: r.get(5)?,
        state: DelegationState::parse(&state).unwrap_or(DelegationState::Failed),
        plan_task_id: plan_task_id.and_then(|v| u64::try_from(v).ok()),
        synthesis_task_id: synthesis_task_id.and_then(|v| u64::try_from(v).ok()),
        result: r.get(9)?,
        error: r.get(10)?,
        gate: gate.and_then(|s| serde_json::from_str(&s).ok()),
        partial: false,
        config: serde_json::from_str(&config).unwrap_or_default(),
        items: Vec::new(),
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
        finished_at: r.get(14)?,
    })
}

fn map_device_row(r: &Row<'_>) -> rusqlite::Result<PairedDevice> {
    Ok(PairedDevice {
        id: r.get(0)?,
        label: r.get(1)?,
        created_at: r.get(2)?,
        last_seen_at: r.get(3)?,
        expires_at: r.get(4)?,
        revoked_at: r.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompleteTaskInput, CONVERSATION_PAGE_BYTES, SCHEMA_VERSION};
    use jeo_bot_types::{
        AccessMode, BotConfig, TaskExecutionOptions, TeamApproval, TeamWorker, ThinkingLevel,
    };

    mod care;
    mod routing;

    struct TempHome {
        dir: PathBuf,
        home: BotHome,
    }

    impl TempHome {
        fn new(tag: &str) -> Self {
            let suffix = random_hex(6).unwrap();
            let dir = std::env::temp_dir().join(format!("jeo-bot-store-team-{tag}-{suffix}"));
            fs::create_dir_all(dir.join("ws")).unwrap();
            let home = BotHome::new(dir.join("home"));
            home.init().unwrap();
            Self { dir, home }
        }

        fn with_team(tag: &str) -> Self {
            let t = Self::new(tag);
            for slug in ["host", "ann", "bob"] {
                t.home.create_bot(&t.bot(slug), "Be kind.").unwrap();
            }
            t.home.save_team_config(&team(), None).unwrap();
            t
        }

        fn bot(&self, slug: &str) -> BotConfig {
            BotConfig {
                version: 1,
                slug: slug.into(),
                name: slug.into(),
                description: String::new(),
                avatar: None,
                access_mode: AccessMode::Readonly,
                workspace: self.dir.join("ws").to_string_lossy().to_string(),
                model: None,
                provider: None,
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
                paused: false,
                template_id: None,
                imported_from: None,
                created_at: now_iso(),
                updated_at: now_iso(),
            }
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn worker(slug: &str) -> TeamWorker {
        TeamWorker {
            slug: slug.into(),
            ..TeamWorker::default()
        }
    }

    fn team() -> TeamConfigFile {
        TeamConfigFile {
            enabled: true,
            host_slug: Some("host".into()),
            workers: vec![worker("ann"), worker("bob")],
            ..TeamConfigFile::default()
        }
    }

    fn run_input(request: &str) -> NewDelegationInput {
        NewDelegationInput {
            host_slug: "host".into(),
            session_id: None,
            origin: DelegationOrigin::Web,
            dry_run: false,
            request: request.into(),
            config: team(),
            gate: None,
            mock_replies: BTreeMap::new(),
        }
    }

    fn item(title: &str, depends_on: &[u32]) -> NewDelegationItem {
        NewDelegationItem {
            title: title.into(),
            prompt: format!("do {title}"),
            depends_on: depends_on.to_vec(),
            ..NewDelegationItem::default()
        }
    }

    fn task_for(slug: &str) -> NewTaskInput {
        NewTaskInput {
            bot_slug: slug.into(),
            title: "delegated".into(),
            prompt: "please help".into(),
            mode: "auto".into(),
            requested_thinking: ThinkingLevel::Auto,
            parent_task_id: None,
            execution_options: TaskExecutionOptions {
                role: Some(AgentRole::Chat),
                ..TaskExecutionOptions::default()
            },
        }
    }

    fn route() -> RouteReason {
        RouteReason {
            source: "skills".into(),
            confidence: 0.75,
            detail: "matched: research".into(),
            ..RouteReason::default()
        }
    }

    /// A run in state `running` with the given items, all routed to `ann`.
    fn running(db: &StateDb, items: &[NewDelegationItem]) -> DelegationRun {
        let run = db.create_delegation(run_input("plan my week")).unwrap();
        for it in db.insert_delegation_items(&run.id, items).unwrap() {
            db.set_item_route(it.id, "ann", &route()).unwrap();
        }
        assert!(db
            .update_delegation_state(
                &run.id,
                DelegationState::Planning,
                DelegationState::Running,
                None,
                None
            )
            .unwrap());
        db.get_delegation(&run.id).unwrap().unwrap()
    }

    fn start_item(db: &StateDb, run: &DelegationRun, idx: usize) -> TaskRecord {
        let item_id = run.items[idx].id;
        db.create_delegated_task(
            &run.id,
            DelegatedTaskLink::Item {
                item_id,
                lane: "auto",
            },
            task_for("ann"),
            None,
            None,
        )
        .unwrap()
    }

    fn set_running(db: &StateDb, task: &TaskRecord) {
        db.conn
            .execute(
                "UPDATE tasks SET state = 'running' WHERE id = ?1",
                params![task.id as i64],
            )
            .unwrap();
    }

    fn finish(db: &StateDb, task: &TaskRecord, text: &str) {
        set_running(db, task);
        db.complete_task(
            task.id,
            CompleteTaskInput {
                provider: None,
                model: None,
                effective_thinking: None,
                thinking_note: None,
                route_summary: None,
                fallback_count: 0,
                latency_ms: None,
                result_text: text.into(),
            },
        )
        .unwrap();
    }

    fn states(db: &StateDb, id: &str) -> Vec<String> {
        let run = db.get_delegation(id).unwrap().unwrap();
        run.items.into_iter().map(|i| i.state).collect()
    }

    #[test]
    fn migrates_v8_partial_fixture_and_keeps_tasks() {
        let suffix = random_hex(6).unwrap();
        let dir = std::env::temp_dir().join(format!("jeo-bot-store-v9-{suffix}"));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE state_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL);
                 INSERT INTO state_meta VALUES ('pending_wal_scrub', '0', '2026-12-01T00:00:00Z');
                 CREATE TABLE tasks (id INTEGER PRIMARY KEY AUTOINCREMENT, bot_slug TEXT NOT NULL, title TEXT NOT NULL, prompt TEXT NOT NULL, state TEXT NOT NULL, mode TEXT NOT NULL, provider TEXT, model TEXT, requested_thinking TEXT NOT NULL DEFAULT 'auto', effective_thinking TEXT, thinking_note TEXT, stage TEXT NOT NULL DEFAULT 'queued', route_summary TEXT, fallback_count INTEGER NOT NULL DEFAULT 0, latency_ms INTEGER, result_text TEXT, error_text TEXT, confirm_question TEXT, confirm_options_json TEXT NOT NULL DEFAULT '[]', confirm_choice_index INTEGER, confirm_choice_label TEXT, parent_task_id INTEGER, owner_pid INTEGER, options_json TEXT, created_at TEXT NOT NULL, started_at TEXT, updated_at TEXT NOT NULL, finished_at TEXT, session_id TEXT);
                 CREATE TABLE task_events (id INTEGER PRIMARY KEY AUTOINCREMENT, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE, event_kind TEXT NOT NULL, stage TEXT, message TEXT NOT NULL, payload_json TEXT, created_at TEXT NOT NULL);
                 INSERT INTO tasks(bot_slug, title, prompt, state, mode, created_at, updated_at)
                     VALUES ('ann', 'old', 'hi', 'done', 'auto', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
                 PRAGMA user_version = 8;",
            )
            .unwrap();
        }
        for _ in 0..2 {
            let db = StateDb::open(&db_path).unwrap();
            let ver: i64 = db
                .conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(ver, SCHEMA_VERSION);
            assert!(table_has_column(&db.conn, "tasks", "delegation_id").unwrap());
            for table in ["delegations", "delegation_items", "paired_devices"] {
                assert!(table_exists(&db.conn, table).unwrap(), "{table}");
            }
            assert_eq!(db.get_task(1).unwrap().unwrap().title, "old");
        }

        // The upgraded database is usable, and its lookups use the new indexes.
        let db = StateDb::open(&db_path).unwrap();
        let run = running(&db, &[item("one", &[])]);
        let task = start_item(&db, &run, 0);
        assert_eq!(db.list_delegation_tasks(&run.id).unwrap(), [task]);
        for (sql, index) in [
            (
                "SELECT id FROM tasks WHERE delegation_id = 'x' ORDER BY id",
                "idx_tasks_delegation",
            ),
            (
                "SELECT id FROM delegations WHERE state NOT IN ('done','failed','cancelled')
                 ORDER BY created_at, id",
                "idx_delegations_active",
            ),
        ] {
            let plan: String = db
                .conn
                .query_row(&format!("EXPLAIN QUERY PLAN {sql}"), [], |r| r.get(3))
                .unwrap();
            assert!(plan.contains(index), "{plan}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn team_json_is_private_and_compare_and_swap_stops_lost_updates() {
        let t = TempHome::new("cas");
        assert_eq!(t.home.load_team_config().unwrap(), None);

        // "" stands for the missing file, so only one of two first saves wins.
        let first = t.home.save_team_config(&team(), Some("")).unwrap();
        assert!(!first.updated_at.is_empty());
        let err = t.home.save_team_config(&team(), Some("")).unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)), "{err}");

        let mut mine = first.clone();
        mine.max_items = 3;
        let second = t
            .home
            .save_team_config(&mine, Some(&first.updated_at))
            .unwrap();
        assert!(second.updated_at > first.updated_at);
        let mut stale = first.clone();
        stale.max_items = 8;
        assert!(matches!(
            t.home.save_team_config(&stale, Some(&first.updated_at)),
            Err(StoreError::Conflict(_))
        ));
        assert_eq!(t.home.load_team_config().unwrap(), Some(second));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(t.home.team_config_path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn back_to_back_saves_never_share_a_stamp() {
        let t = TempHome::new("stamp");
        let mut last = String::new();
        for _ in 0..5 {
            let saved = t.home.save_team_config(&team(), Some(&last)).unwrap();
            assert!(saved.updated_at > last);
            last = saved.updated_at;
        }
        assert_eq!(
            next_stamp("2999-01-01T00:00:00.000Z"),
            "2999-01-01T00:00:00.001Z"
        );
    }

    #[test]
    fn concurrent_team_edits_keep_every_change() {
        let t = TempHome::new("race");
        let add = |i: usize| {
            t.home.update_team_config(|cfg| {
                cfg.workers.push(worker(&format!("w{i}")));
                Ok(true)
            })
        };
        let first = std::thread::scope(|s| {
            let adding: Vec<_> = (0..6).map(|i| s.spawn(move || add(i))).collect();
            adding
                .into_iter()
                .map(|t| t.join().unwrap())
                .collect::<Vec<_>>()
        });
        for (i, done) in first.into_iter().enumerate() {
            match done {
                // On a very busy machine the others may take longer than one call waits. Now
                // they are done.
                Err(StoreError::Conflict(_)) => drop(add(i).unwrap()),
                done => drop(done.unwrap()),
            }
        }
        let cfg = t.home.load_team_config().unwrap().unwrap();
        assert_eq!(cfg.workers.len(), 6);
    }

    #[test]
    fn bad_team_settings_are_never_written() {
        let t = TempHome::new("bad");
        let good = t.home.save_team_config(&team(), None).unwrap();
        let mut secret = good.clone();
        secret.host_instructions = "sk-ant-api03-SUPERSECRETVALUE123456".into();
        let mut twice = good.clone();
        twice.workers.push(worker("ann"));
        for bad in [secret, twice] {
            assert!(t.home.save_team_config(&bad, None).is_err());
        }
        let refused = t.home.update_team_config(|c| {
            c.max_items = 0;
            Ok(true)
        });
        assert!(refused.is_err());
        let unsaved = t.home.update_team_config(|c| {
            c.max_items = 1;
            Ok(false)
        });
        assert_eq!(unsaved.unwrap().max_items, 1);
        assert_eq!(t.home.load_team_config().unwrap(), Some(good));

        // A damaged file is reported, and only an unconditional save replaces it.
        fs::write(t.home.team_config_path(), "{ not json").unwrap();
        let edited = t.home.update_team_config(|_| Ok(true));
        for refused in [
            t.home.load_team_config().map(|_| ()),
            t.home.save_team_config(&team(), Some("")).map(|_| ()),
            edited.map(|_| ()),
        ] {
            let why = refused.unwrap_err().to_string();
            let why = why.strip_prefix("team.json cannot be used (").unwrap();
            assert!(why.starts_with("key must be a string at line 1"), "{why}");
        }
        t.home.save_team_config(&team(), None).unwrap();
        assert!(t.home.load_team_config().unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_settings_files_are_refused() {
        let t = TempHome::new("symlink");
        let outside = t.dir.join("outside.json");
        fs::write(&outside, "{}").unwrap();
        std::os::unix::fs::symlink(&outside, t.home.team_config_path()).unwrap();
        std::os::unix::fs::symlink(&outside, t.home.hosting_config_path()).unwrap();
        assert!(t.home.load_team_config().is_err());
        assert!(t.home.load_hosting_config().is_err());
        t.home.save_team_config(&team(), None).unwrap();
        assert_eq!(fs::read_to_string(&outside).unwrap(), "{}");
    }

    #[test]
    fn hosting_json_tidies_the_origin_and_checks_the_stamp() {
        let t = TempHome::new("hosting");
        assert_eq!(t.home.load_hosting_config().unwrap(), None);
        let cfg = HostingConfigFile {
            public_origin: Some(" https://Bots.Example.com/ ".into()),
            ..HostingConfigFile::default()
        };
        let saved = t.home.save_hosting_config(&cfg, Some("")).unwrap();
        assert_eq!(
            saved.public_origin.as_deref(),
            Some("https://bots.example.com")
        );
        assert!(matches!(
            t.home.save_hosting_config(&cfg, Some("")),
            Err(StoreError::Conflict(_))
        ));
        let cleared = t
            .home
            .update_hosting_config(|c| {
                c.public_origin = Some("  ".into());
                Ok(true)
            })
            .unwrap();
        assert_eq!(cleared.public_origin, None);
        let http = HostingConfigFile {
            public_origin: Some("http://bots.example.com".into()),
            ..HostingConfigFile::default()
        };
        assert!(matches!(
            t.home.save_hosting_config(&http, None),
            Err(StoreError::TeamPolicy(_))
        ));
    }

    #[test]
    fn delegated_task_and_link_are_created_together_or_not_at_all() {
        let t = TempHome::with_team("atomic");
        let db = t.home.open_db().unwrap();
        let mut input = run_input("compare two laptops");
        input.dry_run = true;
        input.mock_replies = BTreeMap::from([("plan".to_string(), "[]".to_string())]);
        let run = db.create_delegation(input.clone()).unwrap();
        assert_eq!(run.state, DelegationState::Planning);
        assert_eq!(
            db.delegation_mock_replies(&run.id).unwrap(),
            input.mock_replies
        );

        let plan = db
            .create_delegated_task(
                &run.id,
                DelegatedTaskLink::Plan,
                task_for("host"),
                None,
                None,
            )
            .unwrap();
        assert!(plan.dry_run, "a dry run stays dry in every task");
        let provenance = plan.execution_options.delegation.clone().unwrap();
        assert_eq!(provenance.run_id, run.id);
        assert_eq!(provenance.kind, DelegationTaskKind::Plan);
        let linked = db.get_delegation(&run.id).unwrap().unwrap();
        assert_eq!(linked.plan_task_id, Some(plan.id));

        let items = db
            .insert_delegation_items(&run.id, &[item("one", &[]), item("two", &[1])])
            .unwrap();
        let link = DelegatedTaskLink::Item {
            item_id: items[0].id,
            lane: "auto",
        };
        let create =
            |link, slug: &str| db.create_delegated_task(&run.id, link, task_for(slug), None, None);
        let count = || db.list_tasks(None, None, 100).unwrap().len();
        let before = count();
        // Second live plan task, run not running yet, unrouted item, wrong bot.
        assert!(matches!(
            create(DelegatedTaskLink::Plan, "host"),
            Err(StoreError::Conflict(_))
        ));
        assert!(matches!(create(link, "ann"), Err(StoreError::Conflict(_))));
        db.cancel_task(plan.id, None).unwrap();
        db.update_delegation_state(
            &run.id,
            DelegationState::Planning,
            DelegationState::Running,
            None,
            None,
        )
        .unwrap();
        assert!(matches!(
            create(link, "ann"),
            Err(StoreError::InvalidArg(_))
        ));
        db.set_item_route(items[0].id, "ann", &route()).unwrap();
        assert!(matches!(
            create(link, "bob"),
            Err(StoreError::InvalidArg(_))
        ));
        assert!(matches!(
            create(
                DelegatedTaskLink::Item {
                    item_id: 999,
                    lane: "auto"
                },
                "ann"
            ),
            Err(StoreError::InvalidArg(_))
        ));
        assert_eq!(count(), before, "a refused task leaves no row behind");

        let options = vec!["Yes".to_string(), "No".to_string()];
        let parked = db
            .create_delegated_task(
                &run.id,
                link,
                task_for("ann"),
                Some(("Run it?", &options)),
                None,
            )
            .unwrap();
        assert_eq!(parked.state, TaskState::NeedsConfirm);
        let got = db.get_delegation(&run.id).unwrap().unwrap();
        assert_eq!(got.items[0].task_id, Some(parked.id));
        assert_eq!(got.items[0].attempt, 1);
        assert_eq!(got.items[0].state, "needs_confirm");
        assert_eq!(got.items[0].route, Some(route()));
        assert_eq!(got.items[1].state, "waiting");
        assert!(matches!(create(link, "ann"), Err(StoreError::Conflict(_))));
        assert!(matches!(
            db.set_item_route(items[0].id, "bob", &route()),
            Err(StoreError::Conflict(_))
        ));

        // A retry replaces the link and counts as the next attempt.
        db.cancel_task(parked.id, None).unwrap();
        db.set_item_route(items[0].id, "bob", &route()).unwrap();
        let retry = create(link, "bob").unwrap();
        let got = db.get_delegation(&run.id).unwrap().unwrap();
        assert_eq!(got.items[0].task_id, Some(retry.id));
        assert_eq!(got.items[0].attempt, 2);
        assert_eq!(db.list_delegation_tasks(&run.id).unwrap().len(), 3);

        // A frozen item accepts no more work, and the task insert is rolled back.
        db.cancel_task(retry.id, None).unwrap();
        assert!(db
            .snapshot_item_result(items[0].id, "failed", None, Some("gave up"))
            .unwrap());
        let before = count();
        assert!(matches!(create(link, "bob"), Err(StoreError::Conflict(_))));
        assert_eq!(count(), before);
    }

    #[test]
    fn delegated_coding_needs_permission_and_confirmation() {
        let t = TempHome::with_team("coding");
        let db = t.home.open_db().unwrap();
        let options = vec!["Yes".to_string(), "No".to_string()];
        let confirm = Some(("Run it?", options.as_slice()));
        let start = |allow_coding: bool, dry_run: bool| {
            let mut input = run_input("fix the bug");
            input.dry_run = dry_run;
            input.config.workers[0].allow_coding = allow_coding;
            let run = db.create_delegation(input).unwrap();
            let items = db
                .insert_delegation_items(&run.id, &[item("a", &[])])
                .unwrap();
            let link = DelegatedTaskLink::Item {
                item_id: items[0].id,
                lane: "auto",
            };
            db.set_item_route(items[0].id, "ann", &route()).unwrap();
            db.update_delegation_state(
                &run.id,
                DelegationState::Planning,
                DelegationState::Running,
                None,
                None,
            )
            .unwrap();
            (run.id, link)
        };
        let task = |role: Option<AgentRole>| {
            let mut input = task_for("ann");
            input.execution_options.role = role;
            input.execution_options.confirm_owner = true;
            input
        };
        let coding = Some(AgentRole::Coding);

        let (run, link) = start(false, false);
        for role in [coding, None] {
            let refused = db.create_delegated_task(&run, link, task(role), confirm, None);
            assert!(
                matches!(refused, Err(StoreError::InvalidArg(_))),
                "{role:?}"
            );
        }
        let chat = task(Some(AgentRole::Chat));
        let chat = db.create_delegated_task(&run, link, chat, None, None);
        assert!(!chat.unwrap().execution_options.confirm_owner);

        let (run, link) = start(true, false);
        let unconfirmed = db.create_delegated_task(&run, link, task(coding), None, None);
        assert!(matches!(unconfirmed, Err(StoreError::InvalidArg(_))));
        let parked = db
            .create_delegated_task(&run, link, task(coding), confirm, None)
            .unwrap();
        assert_eq!(parked.state, TaskState::NeedsConfirm);
        assert!(!parked.execution_options.confirm_owner);

        let (run, link) = start(true, true);
        let dry = db.create_delegated_task(&run, link, task(coding), None, None);
        assert!(dry.unwrap().dry_run);
    }

    #[test]
    fn plans_are_bounded_ordered_and_stay_on_the_roster() {
        let t = TempHome::with_team("plan");
        let db = t.home.open_db().unwrap();
        let run = db.create_delegation(run_input("hello")).unwrap();
        let stranger = NewDelegationItem {
            suggested_worker: Some("mallory".into()),
            ..item("x", &[])
        };
        let blank = NewDelegationItem {
            prompt: "  ".into(),
            ..item("x", &[])
        };
        for bad in [
            vec![],
            vec![item("x", &[]); 6],
            vec![item("a", &[1])],
            vec![item("a", &[2]), item("b", &[])],
            vec![item("a", &[]), stranger],
            vec![item("a", &[]), blank],
        ] {
            assert!(db.insert_delegation_items(&run.id, &bad).is_err());
        }
        assert!(db
            .get_delegation(&run.id)
            .unwrap()
            .unwrap()
            .items
            .is_empty());
        let items = db
            .insert_delegation_items(&run.id, &[item("a", &[]), item("b", &[1, 1])])
            .unwrap();
        assert_eq!(items[1].ordinal, 2);
        assert_eq!(items[1].depends_on, [1]);
        assert!(matches!(
            db.insert_delegation_items(&run.id, &[item("again", &[])]),
            Err(StoreError::Conflict(_))
        ));
        assert!(matches!(
            db.set_item_route(items[0].id, "mallory", &route()),
            Err(StoreError::InvalidArg(_))
        ));
        db.set_item_route(items[0].id, "host", &route())
            .expect("the host is always a valid fallback");
    }

    #[test]
    fn run_state_is_compare_and_swap_and_never_reopens() {
        let t = TempHome::with_team("state");
        let db = t.home.open_db().unwrap();
        use DelegationState::*;
        let run = running(&db, &[item("one", &[])]);
        let step = |from, to| db.update_delegation_state(&run.id, from, to, Some("ok"), None);
        assert!(!step(Planning, Running).unwrap(), "someone moved it first");
        assert!(matches!(
            step(Running, Planning),
            Err(StoreError::InvalidArg(_))
        ));
        assert!(step(Running, Synthesizing).unwrap());
        assert_eq!(db.list_active_delegation_ids().unwrap(), [run.id.as_str()]);
        assert!(step(Synthesizing, Done).unwrap());
        assert!(!step(Synthesizing, Done).unwrap());
        assert!(matches!(
            step(Done, Running),
            Err(StoreError::InvalidArg(_))
        ));
        let done = db.get_delegation(&run.id).unwrap().unwrap();
        assert_eq!(done.result.as_deref(), Some("ok"));
        assert!(done.finished_at.is_some());
        assert!(db.list_active_delegation_ids().unwrap().is_empty());
        assert!(matches!(
            db.update_delegation_state("run-none", Planning, Running, None, None),
            Err(StoreError::DelegationNotFound(_))
        ));
    }

    #[test]
    fn cancelling_a_run_cancels_its_live_tasks_and_blocks_new_ones() {
        let t = TempHome::with_team("cancel");
        let db = t.home.open_db().unwrap();
        let run = running(&db, &[item("a", &[]), item("b", &[]), item("c", &[2])]);
        let done = start_item(&db, &run, 0);
        finish(&db, &done, "kept");
        let live = start_item(&db, &run, 1);

        let cancelled = db
            .cancel_delegation(&run.id, Some(" changed my mind "))
            .unwrap();
        assert_eq!(cancelled.state, DelegationState::Cancelled);
        assert_eq!(cancelled.error.as_deref(), Some("changed my mind"));
        let live = db.get_task(live.id).unwrap().unwrap();
        assert_eq!(live.state, TaskState::Cancelled);
        assert_eq!(live.error_text.as_deref(), Some("changed my mind"));
        assert_eq!(states(&db, &run.id), ["done", "cancelled", "cancelled"]);
        assert_eq!(cancelled.items[0].result.as_deref(), Some("kept"));

        let late = db.create_delegated_task(
            &run.id,
            DelegatedTaskLink::Item {
                item_id: run.items[2].id,
                lane: "auto",
            },
            task_for("ann"),
            None,
            None,
        );
        assert!(matches!(late, Err(StoreError::Conflict(_))));
        assert!(matches!(
            db.cancel_delegation(&run.id, None),
            Err(StoreError::Conflict(_))
        ));
    }

    #[test]
    fn items_behind_a_final_failure_are_skipped() {
        let t = TempHome::with_team("skip");
        let db = t.home.open_db().unwrap();
        let run = running(&db, &[item("a", &[]), item("b", &[1]), item("c", &[2])]);
        let task = start_item(&db, &run, 0);
        set_running(&db, &task);
        db.fail_task(task.id, "boom", None).unwrap();
        assert_eq!(
            states(&db, &run.id),
            ["failed", "waiting", "waiting"],
            "a failed attempt may still be retried"
        );
        db.snapshot_item_result(run.items[0].id, "failed", None, Some("boom"))
            .unwrap();
        assert_eq!(states(&db, &run.id), ["failed", "skipped", "skipped"]);
        assert!(!db
            .snapshot_item_result(run.items[0].id, "done", Some("late"), None)
            .unwrap());
        assert!(db
            .snapshot_item_result(run.items[1].id, "waiting", None, None)
            .is_err());
    }

    #[test]
    fn removing_a_worker_keeps_results_and_fails_open_items() {
        let t = TempHome::with_team("rm-worker");
        let db = t.home.open_db().unwrap();
        let run = running(&db, &[item("a", &[]), item("b", &[]), item("c", &[])]);
        let done = start_item(&db, &run, 0);
        finish(&db, &done, "useful findings");
        start_item(&db, &run, 1);

        t.home.remove_bot("ann").unwrap();
        let got = db.get_delegation(&run.id).unwrap().unwrap();
        assert_eq!(got.state, DelegationState::Running);
        assert_eq!(got.items[0].state, "done");
        assert_eq!(got.items[0].result.as_deref(), Some("useful findings"));
        assert_eq!(got.items[0].task_id, None);
        assert_eq!(got.items[1].state, "failed");
        assert_eq!(got.items[1].error.as_deref(), Some(BOT_REMOVED));
        assert_eq!(got.items[2].state, "waiting");
        assert_eq!(got.items[2].worker_slug, None, "free to be routed again");

        let cfg = t.home.load_team_config().unwrap().unwrap();
        assert!(cfg.enabled);
        assert!(cfg.worker("ann").is_none() && cfg.worker("bob").is_some());
    }

    #[test]
    fn removing_the_host_ends_its_runs_and_switches_the_team_off() {
        let t = TempHome::with_team("rm-host");
        let db = t.home.open_db().unwrap();
        let run = running(&db, &[item("a", &[])]);
        let child = start_item(&db, &run, 0);
        let led = db.count_delegations_by_host().unwrap();
        assert_eq!(led, BTreeMap::from([("host".to_string(), 1)]));

        t.home.remove_bot("host").unwrap();
        assert!(db.count_delegations_by_host().unwrap().is_empty());
        assert_eq!(db.get_delegation(&run.id).unwrap(), None);
        let child = db.get_task(child.id).unwrap().unwrap();
        assert_eq!(child.state, TaskState::Cancelled);
        assert!(db.list_delegation_tasks(&run.id).unwrap().is_empty());
        let cfg = t.home.load_team_config().unwrap().unwrap();
        assert_eq!(cfg.host_slug, None);
        assert!(!cfg.enabled);
        assert_eq!(cfg.workers.len(), 2);

        // A damaged team.json does not stop a bot from being removed.
        fs::write(t.home.team_config_path(), "nope").unwrap();
        t.home.remove_bot("bob").unwrap();
    }

    #[test]
    fn stored_run_text_is_redacted_and_bounded() {
        let t = TempHome::with_team("redact");
        let db = t.home.open_db().unwrap();
        let secret = "sk-ant-api03-SUPERSECRETVALUE123456";
        let mut input = run_input(&format!("summarize\n{secret}"));
        input.mock_replies = BTreeMap::from([("plan".to_string(), secret.to_string())]);
        let run = db.create_delegation(input).unwrap();
        let leaky = NewDelegationItem {
            title: secret.into(),
            prompt: secret.into(),
            skills: vec![secret.into()],
            ..NewDelegationItem::default()
        };
        let items = db.insert_delegation_items(&run.id, &[leaky]).unwrap();
        let mut reason = route();
        reason.detail = secret.into();
        db.set_item_route(items[0].id, "ann", &reason).unwrap();
        let long = "가".repeat(DELEGATION_TEXT_MAX_CHARS + 5);
        db.snapshot_item_result(items[0].id, "done", Some(&long), Some(secret))
            .unwrap();
        db.update_delegation_state(
            &run.id,
            DelegationState::Planning,
            DelegationState::Failed,
            Some(secret),
            Some(secret),
        )
        .unwrap();

        let got = db.get_delegation(&run.id).unwrap().unwrap();
        assert!(got.request.starts_with("summarize"));
        let result = got.items[0].result.as_deref().unwrap();
        assert!(result.ends_with("[truncated]"));
        assert!(result.chars().count() < DELEGATION_TEXT_MAX_CHARS + 20);
        for table in ["delegations", "delegation_items"] {
            let mut stmt = db.conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = stmt.column_count();
            let mut rows = stmt.query([]).unwrap();
            while let Some(r) = rows.next().unwrap() {
                for c in 0..columns {
                    let cell = format!("{:?}", r.get_ref(c).unwrap());
                    let text = r.get::<_, String>(c).unwrap_or_default();
                    assert!(!text.contains("SUPERSECRET"), "{table}: {cell}");
                }
            }
        }

        assert!(db.create_delegation(run_input("  ")).is_err());
        assert!(db
            .create_delegation(run_input(&"x".repeat(MAX_TEAM_REQUEST_CHARS + 1)))
            .is_err());
    }

    #[test]
    fn only_finished_runs_are_pruned() {
        let t = TempHome::with_team("prune");
        let db = t.home.open_db().unwrap();
        let active = db.create_delegation(run_input("still going")).unwrap();
        let mut finished = Vec::new();
        for i in 0..DELEGATIONS_MAX_TERMINAL_RUNS + 3 {
            let run = db.create_delegation(run_input(&format!("r{i}"))).unwrap();
            db.conn
                .execute(
                    "UPDATE delegations SET state = 'done', finished_at = ?2 WHERE id = ?1",
                    params![
                        run.id,
                        format!("2026-01-01T00:{:02}:{:02}.000Z", i / 60, i % 60)
                    ],
                )
                .unwrap();
            finished.push(run.id);
        }
        let last = db.create_delegation(run_input("last")).unwrap();
        // Runs of the same millisecond stay in the order they came in; ids are random.
        db.conn
            .execute("UPDATE delegations SET created_at = ?1", [&last.created_at])
            .unwrap();
        db.cancel_delegation(&last.id, None).unwrap();
        let terminal: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM delegations WHERE state IN ('done','failed','cancelled')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(terminal as usize, DELEGATIONS_MAX_TERMINAL_RUNS);
        let open = db.list_active_delegations().unwrap();
        assert_eq!(open.len(), 1, "an old open run is found behind newer ones");
        assert_eq!(open[0].id, active.id);
        assert!(db.get_delegation(&last.id).unwrap().is_some());
        assert!(db.get_delegation(&finished[0]).unwrap().is_none());
        assert_eq!(db.list_delegations(3).unwrap().len(), 3);
        assert_eq!(db.list_delegations(1).unwrap()[0].id, last.id);
    }

    #[test]
    fn watermark_follows_changes_made_through_another_connection() {
        let t = TempHome::with_team("mark");
        let reader = t.home.open_db().unwrap();
        let writer = t.home.open_db().unwrap();
        let mut seen = reader.latest_delegation_watermark().unwrap();
        let mut moved = |what: &str| {
            let now = reader.latest_delegation_watermark().unwrap();
            assert_ne!(now, seen, "{what}");
            seen = now;
        };
        let run = running(&writer, &[item("a", &[])]);
        moved("run created");
        let task = start_item(&writer, &run, 0);
        moved("task created");
        finish(&writer, &task, "ok");
        moved("task finished");
        t.home.save_team_config(&team(), None).unwrap();
        moved("settings saved");
        writer.cancel_delegation(&run.id, None).unwrap();
        moved("run cancelled");
        let quiet = reader.latest_delegation_watermark().unwrap();
        writer.create_task(task_for("bob")).unwrap();
        assert_eq!(reader.latest_delegation_watermark().unwrap(), quiet);
    }

    #[test]
    fn sessions_must_belong_to_the_bot_that_gets_the_task() {
        let t = TempHome::with_team("session");
        let db = t.home.open_db().unwrap();
        db.conn
            .execute_batch(
                "INSERT INTO bot_sessions(id, title, kind, status, bot_slug, created_at, updated_at)
                 VALUES ('s-host', 'chat', 'direct', 'active', 'host', '2026-01-01', '2026-01-01');",
            )
            .unwrap();
        let mut foreign = run_input("hi");
        foreign.session_id = Some("nope".into());
        assert!(db.create_delegation(foreign).is_err());
        let mut mine = run_input("hi");
        mine.session_id = Some("s-host".into());
        let run = db.create_delegation(mine).unwrap();
        let plan = db
            .create_delegated_task(
                &run.id,
                DelegatedTaskLink::Plan,
                task_for("host"),
                None,
                Some("s-host"),
            )
            .unwrap();
        assert_eq!(plan.session_id.as_deref(), Some("s-host"));
        let items = db
            .insert_delegation_items(&run.id, &[item("a", &[])])
            .unwrap();
        db.set_item_route(items[0].id, "ann", &route()).unwrap();
        db.update_delegation_state(
            &run.id,
            DelegationState::Planning,
            DelegationState::Running,
            None,
            None,
        )
        .unwrap();
        let link = DelegatedTaskLink::Item {
            item_id: items[0].id,
            lane: "auto",
        };
        assert!(db
            .create_delegated_task(&run.id, link, task_for("ann"), None, Some("s-host"))
            .is_err());
    }

    /// Names of the tasks and runs of a conversation, newest first, read in pages of `size`.
    fn pages_of(
        db: &StateDb,
        of: Conversation<'_>,
        size: usize,
        names: &BTreeMap<String, &str>,
    ) -> Vec<Vec<String>> {
        let mut pages = Vec::new();
        let mut before = None;
        loop {
            let page = db.conversation_page(of, before.as_ref(), size).unwrap();
            // What a page has to put back in order: at the same time, tasks stand before runs.
            let mut row: Vec<(String, u8, String)> = Vec::new();
            for t in &page.tasks {
                row.push((t.created_at.clone(), 1, names[&t.id.to_string()].into()));
            }
            for r in &page.runs {
                row.push((r.created_at.clone(), 0, names[&r.id].into()));
            }
            row.sort_by(|a, b| (&b.0, b.1).cmp(&(&a.0, a.1)));
            pages.push(row.into_iter().map(|(_, _, name)| name).collect());
            match page.next {
                // As the text that goes to the page and back.
                Some(next) => before = Some(next.to_string().parse().unwrap()),
                None => return pages,
            }
        }
    }

    #[test]
    fn a_conversation_is_read_page_by_page_with_tasks_and_runs_in_one_row_of_time() {
        let t = TempHome::with_team("conversation");
        let db = t.home.open_db().unwrap();
        db.conn
            .execute_batch(
                "INSERT INTO bot_sessions(id, title, kind, status, bot_slug, created_at, updated_at)
                 VALUES ('s-host', 'chat', 'direct', 'active', 'host', '2026-01-01', '2026-01-01');",
            )
            .unwrap();
        let mut names = BTreeMap::new();
        let mut set_time = |table: &str, id: String, name: &'static str, second: u32| {
            let at = format!("2026-01-02T03:04:{second:02}.000Z");
            let sql = format!("UPDATE {table} SET created_at = ?2 WHERE id = ?1");
            assert_eq!(db.conn.execute(&sql, params![id, at]).unwrap(), 1);
            names.insert(id, name);
        };
        let task = |bot: &str, session: Option<&str>| {
            let task = db.create_task_in_session(task_for(bot), session).unwrap();
            task.id.to_string()
        };
        let run = |session: Option<&str>| {
            let mut input = run_input("plan");
            input.session_id = session.map(str::to_string);
            let run = db.create_delegation(input).unwrap();
            db.cancel_delegation(&run.id, None).unwrap();
            run.id
        };
        // The clock may have been set back, so ids need not follow the time.
        set_time("tasks", task("host", None), "t5", 5);
        set_time("tasks", task("host", None), "t1", 1);
        set_time("tasks", task("host", None), "t2a", 2);
        set_time("tasks", task("host", None), "t2b", 2);
        set_time("delegations", run(None), "r2a", 2);
        set_time("delegations", run(None), "r2b", 2);
        set_time("delegations", run(None), "r4", 4);
        // Not in it: another bot and another conversation.
        set_time("tasks", task("ann", None), "ann", 3);
        set_time("tasks", task("host", Some("s-host")), "session t", 3);
        set_time("delegations", run(Some("s-host")), "session r", 3);

        let all = ["t5", "r4", "t2b", "t2a", "r2b", "r2a", "t1"];
        for size in 1..=8 {
            let pages = pages_of(&db, Conversation::First("host"), size, &names);
            assert_eq!(pages.concat(), all, "pages of {size}");
            assert!(pages.iter().rev().skip(1).all(|p| p.len() == size));
            assert_eq!(pages.len(), all.len().div_ceil(size), "no empty last page");
        }
        let in_session = pages_of(&db, Conversation::Session("s-host"), 1, &names);
        assert_eq!(in_session, [["session t"], ["session r"]]);
        let ann = pages_of(&db, Conversation::First("ann"), 50, &names);
        assert_eq!(ann, [["ann"]]);
        for empty in [
            Conversation::First("bob"),
            Conversation::First("s-host"),
            Conversation::Session("host"),
        ] {
            assert_eq!(
                pages_of(&db, empty, 50, &names),
                [Vec::<String>::new()],
                "{empty:?}"
            );
        }

        // A deleted conversation does not fall into the first one, and can still be read.
        assert!(db.delete_session("s-host").unwrap());
        let first = pages_of(&db, Conversation::First("host"), 50, &names);
        assert_eq!(first.concat(), all);
        let gone = pages_of(&db, Conversation::Session("s-host"), 50, &names);
        assert_eq!(gone, [["session t", "session r"]]);
    }

    #[test]
    fn very_long_answers_end_a_page_earlier_and_none_is_left_out() {
        let t = TempHome::with_team("conversation-long");
        let db = t.home.open_db().unwrap();
        let mut names = BTreeMap::new();
        let mut entry = |name: &'static str, second: u32, bytes: usize| {
            let table = match name.starts_with('r') {
                true => "delegations",
                false => "tasks",
            };
            let id = if table == "tasks" {
                db.create_task(task_for("host")).unwrap().id.to_string()
            } else {
                let run = db.create_delegation(run_input("plan")).unwrap();
                db.insert_delegation_items(&run.id, &[item("a", &[])])
                    .unwrap();
                // The page shows only the start of what a part said.
                db.conn
                    .execute(
                        "UPDATE delegation_items SET result_text = ?2 WHERE delegation_id = ?1",
                        params![run.id, "p".repeat(CONVERSATION_PAGE_BYTES)],
                    )
                    .unwrap();
                db.cancel_delegation(&run.id, None).unwrap();
                run.id
            };
            let sql = format!("UPDATE {table} SET created_at = ?2, result_text = ?3 WHERE id = ?1");
            let at = format!("2026-01-02T03:04:{second:02}.000Z");
            db.conn
                .execute(&sql, params![id, at, "a".repeat(bytes)])
                .unwrap();
            names.insert(id, name);
        };
        const PAGE: usize = CONVERSATION_PAGE_BYTES;
        entry("t1", 1, 10);
        entry("t2", 2, 3 * PAGE);
        entry("r3", 3, PAGE / 4);
        entry("t4", 4, PAGE / 4);
        entry("r5", 5, PAGE / 4);
        entry("t6", 6, PAGE / 2);
        entry("t7", 7, 2 * PAGE);
        let pages = pages_of(&db, Conversation::First("host"), 50, &names);
        assert_eq!(
            pages,
            [
                vec!["t7"],
                vec!["t6", "r5"],
                vec!["t4", "r3"],
                vec!["t2"],
                vec!["t1"]
            ]
        );
    }

    #[test]
    fn what_a_team_run_did_is_in_no_conversation_even_after_the_run_is_cleared_away() {
        let t = TempHome::with_team("conversation-parts");
        let db = t.home.open_db().unwrap();
        let run = running(&db, &[item("a", &[])]);
        let part = start_item(&db, &run, 0);
        assert_eq!(part.session_id, None);
        let of_ann = || db.conversation_page(Conversation::First("ann"), None, 50);
        assert_eq!(of_ann().unwrap().tasks, []);
        let of_host = db.conversation_page(Conversation::First("host"), None, 50);
        let of_host = of_host.unwrap();
        assert_eq!(of_host.tasks, []);
        assert_eq!(of_host.runs.len(), 1);
        assert_eq!(of_host.runs[0].items[0].title, "a", "with its parts");

        db.conn
            .execute("DELETE FROM delegations WHERE id = ?1", [&run.id])
            .unwrap();
        let left: Option<String> = db
            .conn
            .query_row(
                "SELECT delegation_id FROM tasks WHERE id = ?1",
                [part.id as i64],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, None);
        assert_eq!(of_ann().unwrap().tasks, []);

        // Options that cannot be read hide neither the message nor its conversation.
        for damaged in ["", "{", "null", "7"] {
            let mine = db.create_task(task_for("ann")).unwrap();
            db.conn
                .execute(
                    "UPDATE tasks SET options_json = ?2 WHERE id = ?1",
                    params![mine.id as i64, damaged],
                )
                .unwrap();
            assert_eq!(of_ann().unwrap().tasks[0].id, mine.id, "{damaged:?}");
        }
    }

    #[test]
    fn a_run_with_a_damaged_part_stays_in_its_place() {
        let t = TempHome::with_team("damaged-part");
        let db = t.home.open_db().unwrap();
        let run = running(&db, &[item("a", &[])]);
        let mine = db.create_task(task_for("host")).unwrap();
        for column in ["skills_json", "depends_on_json", "done_when_json"] {
            let set = |value: &str| {
                let sql = format!("UPDATE delegation_items SET {column} = ?2 WHERE id = ?1");
                db.conn
                    .execute(&sql, params![run.items[0].id, value])
                    .unwrap();
            };
            let page = || db.conversation_page(Conversation::First("host"), None, 50);
            let before = page().unwrap();
            assert_eq!(before.runs[0].items.len(), 1, "{column}");
            set("nope");
            let page = page().unwrap();
            assert_eq!((page.runs[0].id.as_str(), page.runs.len()), (&*run.id, 1));
            assert_eq!(page.runs[0].items, [], "{column}: without its parts");
            assert_eq!(page.tasks[0].id, mine.id);
            assert_eq!(db.list_delegations(50).unwrap().len(), 1);
            // Whoever works on the run must not take the unreadable list for an empty one.
            assert!(db.get_delegation(&run.id).is_err(), "{column}");
            set("[]");
        }
    }

    #[test]
    fn run_config_is_a_snapshot() {
        let t = TempHome::with_team("snapshot");
        let db = t.home.open_db().unwrap();
        let mut input = run_input("hi");
        input.config.approval = TeamApproval::EveryItem;
        input.config.host_instructions = "be brief".into();
        let run = db.create_delegation(input.clone()).unwrap();
        t.home
            .save_team_config(&TeamConfigFile::default(), None)
            .unwrap();
        let got = db.get_delegation(&run.id).unwrap().unwrap();
        assert_eq!(got.config, input.config);
        assert_eq!(got.origin, DelegationOrigin::Web);
    }

    #[test]
    fn paired_device_lifecycle() {
        let t = TempHome::new("devices");
        let db = t.home.open_db().unwrap();
        let hash = |c: char| c.to_string().repeat(64);
        let phone = db
            .add_paired_device("  My\u{1b}[31m phone\u{202e} ", &hash('a'), 30)
            .unwrap();
        assert_eq!(phone.label, "My phone");
        assert!(phone.expires_at > phone.created_at);
        let json = serde_json::to_string(&db.list_paired_devices().unwrap()).unwrap();
        assert!(!json.contains(&hash('a')), "the hash stays in the store");

        for bad in ["", "abc", &hash('A'), &hash('g')] {
            assert!(db.add_paired_device("x", bad, 30).is_err());
        }
        assert!(db.add_paired_device("x", &hash('b'), 0).is_err());
        assert!(db.add_paired_device("x", &hash('b'), 91).is_err());
        assert!(matches!(
            db.add_paired_device("copy", &hash('a'), 30),
            Err(StoreError::Conflict(_))
        ));
        let blank = db.add_paired_device(" ", &hash('b'), 1).unwrap();
        assert_eq!(blank.label, "device");

        let find = |h: &str| db.find_paired_device_by_hash(h).unwrap();
        assert_eq!(find(&hash('a')).map(|d| d.id), Some(phone.id.clone()));
        assert_eq!(find(&hash('c')), None);

        // Seen again right away: no write. Seen after a while: recorded.
        assert!(!db.touch_paired_device(&phone.id).unwrap());
        let set = |column: &str, id: &str| {
            let sql = format!(
                "UPDATE paired_devices SET {column} = '2026-01-01T00:00:00.000Z' WHERE id = ?1"
            );
            assert_eq!(db.conn.execute(&sql, params![id]).unwrap(), 1);
        };
        set("last_seen_at", &phone.id);
        assert!(db.touch_paired_device(&phone.id).unwrap());
        let seen = find(&hash('a')).unwrap();
        assert!(seen.last_seen_at.as_str() > "2026-01-02");
        assert_eq!(seen.expires_at, phone.expires_at, "use does not extend it");

        set("expires_at", &blank.id);
        assert_eq!(find(&hash('b')), None, "expired");

        assert!(db.revoke_paired_device(&phone.id).unwrap());
        assert!(!db.revoke_paired_device(&phone.id).unwrap());
        assert!(!db.revoke_paired_device("dev-none").unwrap());
        assert_eq!(find(&hash('a')), None, "revoked");
        assert!(!db.touch_paired_device(&phone.id).unwrap());

        // The next pairing forgets devices that ended long ago, not recent ones.
        db.add_paired_device("tablet", &hash('d'), 7).unwrap();
        let ids: Vec<String> = db
            .list_paired_devices()
            .unwrap()
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&phone.id) && !ids.contains(&blank.id));
        let audit = db.list_audit_events(20).unwrap();
        assert!(audit.iter().any(|e| e.action == "pair_device"));
        assert!(audit.iter().any(|e| e.action == "revoke_device"));
    }

    #[test]
    fn avatars_and_souls_are_checked_on_create_and_save() {
        let t = TempHome::new("bot");
        let mut bot = t.bot("sec");
        bot.avatar = Some("../../etc/passwd".into());
        assert!(matches!(
            t.home.create_bot(&bot, "hi"),
            Err(StoreError::TeamPolicy(_))
        ));
        bot.avatar = Some("memo".into());
        let secret = "sk-ant-api03-SUPERSECRETVALUE123456";
        assert!(t.home.create_bot(&bot, secret).is_err());
        assert!(!t.home.bot_dir("sec").exists(), "nothing half created");
        let mut saved = t.home.create_bot(&bot, "hi").unwrap();
        assert_eq!(saved.avatar.as_deref(), Some("memo"));
        saved.avatar = Some("unknown".into());
        assert!(t.home.save_bot(&saved).is_err());
        saved.avatar = None;
        assert_eq!(t.home.save_bot(&saved).unwrap().avatar, None);

        t.home.write_soul("sec", "# Sec\n다정하게 답해요.").unwrap();
        assert_eq!(t.home.read_soul("sec").unwrap(), "# Sec\n다정하게 답해요.");
        let big = "x".repeat(crate::MAX_SOUL_BYTES + 1);
        for bad in [secret, "a\0b", big.as_str()] {
            assert!(t.home.write_soul("sec", bad).is_err());
        }
        assert!(t.home.read_soul("sec").unwrap().starts_with("# Sec"));
        assert!(matches!(
            t.home.write_soul("ghost", "hi"),
            Err(StoreError::BotNotFound(_))
        ));
        // Text cleaned by the importer passes the same check.
        crate::validate_soul(&redact_secrets(secret).text).unwrap();
    }
}
