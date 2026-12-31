//! Wave 3 additive SQLite v7 schema and CRUD operations for:
//! - `provider_sessions` & `provider_session_turns`
//! - `plugin_registry_state`
//! - `bot_mcp_tools`
//! - `secret_relay_grants`

use crate::{now_iso, StateDb, StoreError};
use jeo_bot_types::{
    BotMcpToolRecord, PluginCapability, PluginExecutionTier, PluginLifecycleState,
    PluginRegistryRecord, ProviderSessionRecord, ProviderSessionState, ProviderSessionTurn,
    SecretRelayGrantRecord,
};
use rusqlite::{params, OptionalExtension, Row};
use std::str::FromStr;

pub(crate) const SCHEMA_V7_SQL: &str = "
CREATE TABLE IF NOT EXISTS provider_sessions (
    id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT,
    account_id TEXT,
    worktree_path TEXT NOT NULL,
    native_session_id TEXT,
    state TEXT NOT NULL DEFAULT 'active',
    turn_count INTEGER NOT NULL DEFAULT 0,
    parent_session_id TEXT,
    compacted_summary TEXT,
    capabilities_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    stopped_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_provider_sessions_bot_state
    ON provider_sessions(bot_slug, state, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_provider_sessions_parent
    ON provider_sessions(parent_session_id);

CREATE TABLE IF NOT EXISTS provider_session_turns (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES provider_sessions(id) ON DELETE CASCADE,
    turn_index INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0,
    compacted INTEGER NOT NULL DEFAULT 0,
    dispatch_id TEXT,
    native_turn_ref TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_provider_session_turns_sess
    ON provider_session_turns(session_id, turn_index ASC, id ASC);

CREATE TABLE IF NOT EXISTS plugin_registry_state (
    plugin_key TEXT PRIMARY KEY,
    publisher TEXT NOT NULL,
    plugin_id TEXT NOT NULL,
    version TEXT NOT NULL,
    manifest_version INTEGER NOT NULL,
    plugin_api TEXT NOT NULL,
    execution_tier TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    state TEXT NOT NULL,
    capabilities_json TEXT NOT NULL DEFAULT '[]',
    hooks_json TEXT NOT NULL DEFAULT '[]',
    extensions_json TEXT NOT NULL DEFAULT '{}',
    install_path TEXT NOT NULL,
    quarantine_reason TEXT,
    revoked_reason TEXT,
    installed_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_plugin_registry_state_state
    ON plugin_registry_state(state, updated_at DESC);

CREATE TABLE IF NOT EXISTS bot_mcp_tools (
    bot_slug TEXT NOT NULL,
    server_name TEXT NOT NULL,
    transport TEXT NOT NULL,
    target TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    pinned_origin TEXT,
    tool_digests_json TEXT NOT NULL DEFAULT '{}',
    revocation_generation INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (bot_slug, server_name)
);

CREATE TABLE IF NOT EXISTS secret_relay_grants (
    grant_id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    server_name TEXT NOT NULL,
    pinned_origin TEXT NOT NULL,
    token_sha256 TEXT NOT NULL UNIQUE,
    keychain_account TEXT NOT NULL,
    revocation_generation INTEGER NOT NULL DEFAULT 0,
    revoked INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    revoked_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_secret_relay_grants_bot_server
    ON secret_relay_grants(bot_slug, server_name, revoked);

PRAGMA user_version = 7;
";

fn map_provider_session(row: &Row<'_>) -> rusqlite::Result<ProviderSessionRecord> {
    let st_s: String = row.get(7)?;
    Ok(ProviderSessionRecord {
        id: row.get(0)?,
        bot_slug: row.get(1)?,
        parent_bot_slug: row.get(16)?,
        provider: row.get(2)?,
        model: row.get(3)?,
        account_id: row.get(4)?,
        worktree_path: row.get(5)?,
        native_session_id: row.get(6)?,
        state: ProviderSessionState::from_str(&st_s).unwrap_or(ProviderSessionState::Active),
        turn_count: row.get::<_, i64>(8)?.max(0) as u32,
        parent_session_id: row.get(9)?,
        compacted_summary: row.get(10)?,
        capabilities_json: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        stopped_at: row.get(14)?,
        live_preamble_delivered: row.get::<_, i64>(15)? != 0,
    })
}

fn map_session_turn(row: &Row<'_>) -> rusqlite::Result<ProviderSessionTurn> {
    let pinned_i: i64 = row.get(5)?;
    let compacted_i: i64 = row.get(6)?;
    Ok(ProviderSessionTurn {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        session_id: row.get(1)?,
        turn_index: row.get::<_, i64>(2)?.max(0) as u32,
        role: row.get(3)?,
        content: row.get(4)?,
        pinned: pinned_i != 0,
        compacted: compacted_i != 0,
        dispatch_id: row.get(7)?,
        native_turn_ref: row.get(8)?,
        created_at: row.get(9)?,
        is_dry_run: row.get::<_, i64>(10)? != 0,
    })
}

fn map_plugin_record(row: &Row<'_>) -> rusqlite::Result<PluginRegistryRecord> {
    let tier_s: String = row.get(6)?;
    let state_s: String = row.get(8)?;
    let caps_json: String = row.get(9)?;
    let capabilities: Vec<PluginCapability> = serde_json::from_str(&caps_json).unwrap_or_default();
    Ok(PluginRegistryRecord {
        plugin_key: row.get(0)?,
        publisher: row.get(1)?,
        plugin_id: row.get(2)?,
        version: row.get(3)?,
        manifest_version: row.get::<_, i64>(4)?.max(0) as u32,
        plugin_api: row.get(5)?,
        execution_tier: PluginExecutionTier::from_str(&tier_s).unwrap_or(PluginExecutionTier::Data),
        content_sha256: row.get(7)?,
        state: PluginLifecycleState::from_str(&state_s).unwrap_or(PluginLifecycleState::Discovered),
        capabilities,
        hooks_json: row.get(10)?,
        extensions_json: row.get(11)?,
        install_path: row.get(12)?,
        quarantine_reason: row.get(13)?,
        revoked_reason: row.get(14)?,
        installed_at: row.get(15)?,
        updated_at: row.get(16)?,
    })
}

fn map_bot_mcp_tool(row: &Row<'_>) -> rusqlite::Result<BotMcpToolRecord> {
    let enabled_i: i64 = row.get(4)?;
    Ok(BotMcpToolRecord {
        bot_slug: row.get(0)?,
        server_name: row.get(1)?,
        transport: row.get(2)?,
        target: row.get(3)?,
        enabled: enabled_i != 0,
        pinned_origin: row.get(5)?,
        tool_digests_json: row.get(6)?,
        revocation_generation: row.get::<_, i64>(7)?.max(0) as u64,
        updated_at: row.get(8)?,
    })
}

fn map_secret_relay_grant(row: &Row<'_>) -> rusqlite::Result<SecretRelayGrantRecord> {
    let revoked_i: i64 = row.get(7)?;
    Ok(SecretRelayGrantRecord {
        grant_id: row.get(0)?,
        bot_slug: row.get(1)?,
        server_name: row.get(2)?,
        pinned_origin: row.get(3)?,
        token_sha256: row.get(4)?,
        keychain_account: row.get(5)?,
        revocation_generation: row.get::<_, i64>(6)?.max(0) as u64,
        revoked: revoked_i != 0,
        created_at: row.get(8)?,
        revoked_at: row.get(9)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCompactionWatermark {
    pub compacted_turn_count: usize,
    pub compacted_summary: Option<String>,
    pub was_compacted_state: bool,
    pub had_native_session_id: bool,
}

impl StateDb {
    // ------------------------------------------------------------------
    // Provider Sessions & Turns
    // ------------------------------------------------------------------

    pub fn insert_provider_session(&self, rec: &ProviderSessionRecord) -> Result<(), StoreError> {
        self.with_savepoint("sp_insert_prov_sess", |conn| {
            conn.execute(
                "INSERT INTO provider_sessions(
                    id, bot_slug, provider, model, account_id, worktree_path, native_session_id,
                    state, turn_count, parent_session_id, compacted_summary, capabilities_json,
                    created_at, updated_at, stopped_at, live_preamble_delivered, parent_bot_slug
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                params![
                    rec.id,
                    rec.bot_slug,
                    rec.provider,
                    rec.model,
                    rec.account_id,
                    rec.worktree_path,
                    rec.native_session_id,
                    rec.state.as_str(),
                    i64::from(rec.turn_count),
                    rec.parent_session_id,
                    rec.compacted_summary,
                    rec.capabilities_json,
                    rec.created_at,
                    rec.updated_at,
                    rec.stopped_at,
                    i64::from(rec.live_preamble_delivered),
                    rec.parent_bot_slug.as_deref().or(Some(rec.bot_slug.as_str())),
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_provider_session(
        &self,
        session_id: &str,
    ) -> Result<Option<ProviderSessionRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, provider, model, account_id, worktree_path, native_session_id,
                        state, turn_count, parent_session_id, compacted_summary, capabilities_json,
                        created_at, updated_at, stopped_at, live_preamble_delivered, parent_bot_slug
                 FROM provider_sessions WHERE id = ?1",
                params![session_id],
                map_provider_session,
            )
            .optional()?)
    }

    pub fn list_provider_sessions(
        &self,
        bot_slug: Option<&str>,
        state: Option<ProviderSessionState>,
        limit: usize,
    ) -> Result<Vec<ProviderSessionRecord>, StoreError> {
        let cap = limit.clamp(1, 500) as i64;
        let state_s = state.map(|s| s.as_str());
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, provider, model, account_id, worktree_path, native_session_id,
                    state, turn_count, parent_session_id, compacted_summary, capabilities_json,
                    created_at, updated_at, stopped_at, live_preamble_delivered, parent_bot_slug
             FROM provider_sessions
             WHERE (?1 IS NULL OR bot_slug = ?1)
               AND (?2 IS NULL OR state = ?2)
             ORDER BY updated_at DESC, id DESC
             LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![bot_slug, state_s, cap], map_provider_session)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn update_provider_session_state(
        &self,
        session_id: &str,
        state: ProviderSessionState,
        native_session_id: Option<&str>,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        let state_s = state.as_str();
        let stopped_at = (state == ProviderSessionState::Stopped).then_some(ts.as_str());
        self.with_savepoint("sp_upd_prov_sess_state", |conn| {
            let changed = conn.execute(
                "UPDATE provider_sessions
                 SET state = ?1,
                     native_session_id = COALESCE(?2, native_session_id),
                     updated_at = ?3,
                     stopped_at = CASE WHEN ?1 = 'stopped' THEN ?4 ELSE NULL END
                 WHERE id = ?5",
                params![state_s, native_session_id, ts, stopped_at, session_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn delete_provider_session(&self, session_id: &str) -> Result<bool, StoreError> {
        self.with_savepoint("sp_del_prov_sess", |conn| {
            let _ = conn.execute(
                "DELETE FROM provider_session_turns WHERE session_id = ?1",
                params![session_id],
            )?;
            let changed = conn.execute(
                "DELETE FROM provider_sessions WHERE id = ?1",
                params![session_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn count_compacted_provider_session_turns(
        &self,
        session_id: &str,
    ) -> Result<usize, StoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM provider_session_turns WHERE session_id = ?1 AND compacted = 1",
            params![session_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    /// Atomically appends a `(user, assistant)` turn pair inside a single transaction/savepoint,
    /// computing `turn_index` and unique `native_turn_ref` without races and updating
    /// `native_session_id` only from real provider IDs (never overwriting with `native_turn_ref`).
    /// Preserves concurrent `state = 'stopped'` and `stopped_at` (R2-M4).
    /// Tracks `is_dry_run` and sets `live_preamble_delivered = 1` only for live turns (R4-L2).
    #[allow(clippy::too_many_arguments)]
    pub fn append_provider_session_turn_pair(
        &self,
        session_id: &str,
        user_content: &str,
        user_pinned: bool,
        assistant_content: &str,
        dispatch_id: Option<&str>,
        new_native_session_id: Option<&str>,
        replace_native_session_id: bool,
        compaction_watermark: Option<&SessionCompactionWatermark>,
        is_dry_run: bool,
    ) -> Result<(ProviderSessionTurn, ProviderSessionTurn), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_append_sess_turn_pair", |conn| {
            let (cur_state, existing_native, cur_summary): (String, Option<String>, Option<String>) =
                conn.query_row(
                    "SELECT state, native_session_id, compacted_summary FROM provider_sessions WHERE id = ?1",
                    params![session_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .unwrap_or_else(|| ("active".to_string(), None, None));
            let cur_compacted_count: usize = conn
                .query_row(
                    "SELECT COUNT(*) FROM provider_session_turns WHERE session_id = ?1 AND compacted = 1",
                    params![session_id],
                    |r| r.get::<_, i64>(0),
                )
                .map(|c| c.max(0) as usize)?;
            // R3-L2: If compaction occurred while this turn was in flight, never write back
            // the stale pre-compaction native_session_id or overwrite 'compacted' state.
            let compacted_during_flight = compaction_watermark.is_some_and(|wm| {
                cur_compacted_count > wm.compacted_turn_count
                    || cur_summary.as_deref() != wm.compacted_summary.as_deref()
                    || (!wm.was_compacted_state && cur_state == "compacted")
                    || (wm.had_native_session_id && existing_native.is_none())
            });
            let effective_native = if compacted_during_flight {
                None
            } else {
                new_native_session_id
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .or(existing_native)
            };
            let next_idx: i64 = conn.query_row(
                "SELECT COALESCE(MAX(turn_index) + 1, 0) FROM provider_session_turns WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )?;
            let user_turn_ref = effective_native
                .as_deref()
                .map(|n| format!("{n}:t{next_idx}"));
            conn.execute(
                "INSERT INTO provider_session_turns(
                    session_id, turn_index, role, content, pinned, compacted,
                    dispatch_id, native_turn_ref, created_at, is_dry_run
                ) VALUES (?1, ?2, 'user', ?3, ?4, 0, ?5, ?6, ?7, ?8)",
                params![
                    session_id,
                    next_idx,
                    user_content,
                    i64::from(user_pinned),
                    dispatch_id,
                    user_turn_ref,
                    ts,
                    i64::from(is_dry_run),
                ],
            )?;
            let user_id = conn.last_insert_rowid();
            let asst_idx = next_idx + 1;
            let asst_turn_ref = effective_native
                .as_deref()
                .map(|n| format!("{n}:t{asst_idx}"));
            conn.execute(
                "INSERT INTO provider_session_turns(
                    session_id, turn_index, role, content, pinned, compacted,
                    dispatch_id, native_turn_ref, created_at, is_dry_run
                ) VALUES (?1, ?2, 'assistant', ?3, 0, 0, ?4, ?5, ?6, ?7)",
                params![
                    session_id,
                    asst_idx,
                    assistant_content,
                    dispatch_id,
                    asst_turn_ref,
                    ts,
                    i64::from(is_dry_run),
                ],
            )?;
            let asst_id = conn.last_insert_rowid();
            let mark_live = i64::from(!is_dry_run);
            if compacted_during_flight {
                conn.execute(
                    "UPDATE provider_sessions
                     SET turn_count = turn_count + 2,
                         native_session_id = NULL,
                         state = CASE WHEN state = 'stopped' THEN 'stopped' ELSE 'compacted' END,
                         stopped_at = CASE WHEN state = 'stopped' THEN stopped_at ELSE NULL END,
                         live_preamble_delivered = CASE WHEN ?3 = 1 THEN 1 ELSE live_preamble_delivered END,
                         updated_at = ?1
                     WHERE id = ?2",
                    params![ts, session_id, mark_live],
                )?;
            } else if replace_native_session_id {
                conn.execute(
                    "UPDATE provider_sessions
                     SET turn_count = turn_count + 2,
                         native_session_id = ?1,
                         state = CASE WHEN state = 'stopped' THEN 'stopped' ELSE 'active' END,
                         stopped_at = CASE WHEN state = 'stopped' THEN stopped_at ELSE NULL END,
                         live_preamble_delivered = CASE WHEN ?4 = 1 THEN 1 ELSE live_preamble_delivered END,
                         updated_at = ?2
                     WHERE id = ?3",
                    params![new_native_session_id, ts, session_id, mark_live],
                )?;
            } else {
                conn.execute(
                    "UPDATE provider_sessions
                     SET turn_count = turn_count + 2,
                         native_session_id = COALESCE(?1, native_session_id),
                         state = CASE WHEN state = 'stopped' THEN 'stopped' ELSE 'active' END,
                         stopped_at = CASE WHEN state = 'stopped' THEN stopped_at ELSE NULL END,
                         live_preamble_delivered = CASE WHEN ?4 = 1 THEN 1 ELSE live_preamble_delivered END,
                         updated_at = ?2
                     WHERE id = ?3",
                    params![new_native_session_id, ts, session_id, mark_live],
                )?;
            }
            let u = ProviderSessionTurn {
                id: user_id.max(0) as u64,
                session_id: session_id.to_string(),
                turn_index: next_idx.max(0) as u32,
                role: "user".to_string(),
                content: user_content.to_string(),
                pinned: user_pinned,
                compacted: false,
                dispatch_id: dispatch_id.map(str::to_string),
                native_turn_ref: user_turn_ref,
                created_at: ts.clone(),
                is_dry_run,
            };
            let a = ProviderSessionTurn {
                id: asst_id.max(0) as u64,
                session_id: session_id.to_string(),
                turn_index: asst_idx.max(0) as u32,
                role: "assistant".to_string(),
                content: assistant_content.to_string(),
                pinned: false,
                compacted: false,
                dispatch_id: dispatch_id.map(str::to_string),
                native_turn_ref: asst_turn_ref,
                created_at: ts,
                is_dry_run,
            };
            Ok((u, a))
        })
    }

    pub fn append_provider_session_turn(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        pinned: bool,
        dispatch_id: Option<&str>,
        native_turn_ref: Option<&str>,
    ) -> Result<ProviderSessionTurn, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_append_sess_turn", |conn| {
            let next_idx: i64 = conn.query_row(
                "SELECT COALESCE(MAX(turn_index) + 1, 0) FROM provider_session_turns WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )?;
            conn.execute(
                "INSERT INTO provider_session_turns(
                    session_id, turn_index, role, content, pinned, compacted,
                    dispatch_id, native_turn_ref, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8)",
                params![
                    session_id,
                    next_idx,
                    role,
                    content,
                    i64::from(pinned),
                    dispatch_id,
                    native_turn_ref,
                    ts,
                ],
            )?;
            let row_id = conn.last_insert_rowid();
            // R2-H2: Never derive `native_session_id` from `native_turn_ref` (`*:t0`).
            conn.execute(
                "UPDATE provider_sessions
                 SET turn_count = turn_count + 1,
                     updated_at = ?1
                 WHERE id = ?2",
                params![ts, session_id],
            )?;
            Ok(ProviderSessionTurn {
                id: row_id.max(0) as u64,
                session_id: session_id.to_string(),
                turn_index: next_idx.max(0) as u32,
                role: role.to_string(),
                content: content.to_string(),
                pinned,
                compacted: false,
                dispatch_id: dispatch_id.map(str::to_string),
                native_turn_ref: native_turn_ref.map(str::to_string),
                is_dry_run: false,
                created_at: ts,
            })
        })
    }

    pub fn list_provider_session_turns(
        &self,
        session_id: &str,
        include_compacted: bool,
    ) -> Result<Vec<ProviderSessionTurn>, StoreError> {
        let sql = if include_compacted {
            "SELECT id, session_id, turn_index, role, content, pinned, compacted,
                    dispatch_id, native_turn_ref, created_at, is_dry_run
             FROM provider_session_turns
             WHERE session_id = ?1
             ORDER BY turn_index ASC, id ASC"
        } else {
            "SELECT id, session_id, turn_index, role, content, pinned, compacted,
                    dispatch_id, native_turn_ref, created_at, is_dry_run
             FROM provider_session_turns
             WHERE session_id = ?1 AND compacted = 0
             ORDER BY turn_index ASC, id ASC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map(params![session_id], map_session_turn)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn mark_provider_session_turns_compacted(
        &self,
        session_id: &str,
        turn_ids: &[u64],
        summary: &str,
    ) -> Result<usize, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_compact_sess_turns", |conn| {
            let mut updated = 0usize;
            for tid in turn_ids {
                // Invariant guard: NEVER compact pinned turns.
                updated += conn.execute(
                    "UPDATE provider_session_turns
                     SET compacted = 1
                     WHERE id = ?1 AND session_id = ?2 AND pinned = 0 AND compacted = 0",
                    params![*tid as i64, session_id],
                )?;
            }
            // R2-M9: Clear native_session_id on compaction so the next turn starts a fresh
            // provider-side thread seeded strictly with pinned rules + summary + kept turns.
            conn.execute(
                "UPDATE provider_sessions
                 SET compacted_summary = ?1,
                     native_session_id = NULL,
                     state = CASE WHEN state = 'stopped' THEN 'stopped' ELSE 'compacted' END,
                     updated_at = ?2
                 WHERE id = ?3",
                params![summary, ts, session_id],
            )?;
            Ok(updated)
        })
    }

    // ------------------------------------------------------------------
    // Plugin Registry State
    // ------------------------------------------------------------------

    pub fn upsert_plugin_registry_record(
        &self,
        rec: &PluginRegistryRecord,
    ) -> Result<(), StoreError> {
        let caps_json = serde_json::to_string(&rec.capabilities)?;
        self.with_savepoint("sp_upsert_plugin_rec", |conn| {
            conn.execute(
                "INSERT INTO plugin_registry_state(
                    plugin_key, publisher, plugin_id, version, manifest_version, plugin_api,
                    execution_tier, content_sha256, state, capabilities_json, hooks_json,
                    extensions_json, install_path, quarantine_reason, revoked_reason,
                    installed_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                ON CONFLICT(plugin_key) DO UPDATE SET
                    publisher = excluded.publisher,
                    plugin_id = excluded.plugin_id,
                    version = excluded.version,
                    manifest_version = excluded.manifest_version,
                    plugin_api = excluded.plugin_api,
                    execution_tier = excluded.execution_tier,
                    content_sha256 = excluded.content_sha256,
                    state = excluded.state,
                    capabilities_json = excluded.capabilities_json,
                    hooks_json = excluded.hooks_json,
                    extensions_json = excluded.extensions_json,
                    install_path = excluded.install_path,
                    quarantine_reason = excluded.quarantine_reason,
                    revoked_reason = excluded.revoked_reason,
                    updated_at = excluded.updated_at",
                params![
                    rec.plugin_key,
                    rec.publisher,
                    rec.plugin_id,
                    rec.version,
                    i64::from(rec.manifest_version),
                    rec.plugin_api,
                    rec.execution_tier.as_str(),
                    rec.content_sha256,
                    rec.state.as_str(),
                    caps_json,
                    rec.hooks_json,
                    rec.extensions_json,
                    rec.install_path,
                    rec.quarantine_reason,
                    rec.revoked_reason,
                    rec.installed_at,
                    rec.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_plugin_registry_record(
        &self,
        plugin_key: &str,
    ) -> Result<Option<PluginRegistryRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT plugin_key, publisher, plugin_id, version, manifest_version, plugin_api,
                        execution_tier, content_sha256, state, capabilities_json, hooks_json,
                        extensions_json, install_path, quarantine_reason, revoked_reason,
                        installed_at, updated_at
                 FROM plugin_registry_state WHERE plugin_key = ?1",
                params![plugin_key],
                map_plugin_record,
            )
            .optional()?)
    }

    pub fn list_plugin_registry_records(&self) -> Result<Vec<PluginRegistryRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT plugin_key, publisher, plugin_id, version, manifest_version, plugin_api,
                    execution_tier, content_sha256, state, capabilities_json, hooks_json,
                    extensions_json, install_path, quarantine_reason, revoked_reason,
                    installed_at, updated_at
             FROM plugin_registry_state
             ORDER BY plugin_key ASC",
        )?;
        let rows = stmt
            .query_map([], map_plugin_record)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_plugin_registry_record(&self, plugin_key: &str) -> Result<bool, StoreError> {
        self.with_savepoint("sp_del_plugin_rec", |conn| {
            let n = conn.execute(
                "DELETE FROM plugin_registry_state WHERE plugin_key = ?1",
                params![plugin_key],
            )?;
            Ok(n > 0)
        })
    }

    /// Conditionally transitions a plugin row only if its current persisted state matches `expected`
    /// so returning hooks never clobber concurrent `disable` or `revoke` transitions (R2-M5).
    pub fn transition_plugin_state_if(
        &self,
        plugin_key: &str,
        expected: PluginLifecycleState,
        next: PluginLifecycleState,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_cond_plugin_state", |conn| {
            let n = conn.execute(
                "UPDATE plugin_registry_state
                 SET state = ?1,
                     updated_at = ?2
                 WHERE plugin_key = ?3 AND state = ?4",
                params![next.as_str(), ts, plugin_key, expected.as_str()],
            )?;
            Ok(n > 0)
        })
    }

    // ------------------------------------------------------------------
    // Dynamic Bot MCP Tools
    // ------------------------------------------------------------------

    pub fn upsert_bot_mcp_tool(&self, rec: &BotMcpToolRecord) -> Result<(), StoreError> {
        self.with_savepoint("sp_upsert_bot_mcp_tool", |conn| {
            conn.execute(
                "INSERT INTO bot_mcp_tools(
                    bot_slug, server_name, transport, target, enabled, pinned_origin,
                    tool_digests_json, revocation_generation, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                ON CONFLICT(bot_slug, server_name) DO UPDATE SET
                    transport = excluded.transport,
                    target = excluded.target,
                    enabled = excluded.enabled,
                    pinned_origin = excluded.pinned_origin,
                    tool_digests_json = excluded.tool_digests_json,
                    revocation_generation = excluded.revocation_generation,
                    updated_at = excluded.updated_at",
                params![
                    rec.bot_slug,
                    rec.server_name,
                    rec.transport,
                    rec.target,
                    i64::from(rec.enabled),
                    rec.pinned_origin,
                    rec.tool_digests_json,
                    rec.revocation_generation as i64,
                    rec.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_bot_mcp_tool(
        &self,
        bot_slug: &str,
        server_name: &str,
    ) -> Result<Option<BotMcpToolRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT bot_slug, server_name, transport, target, enabled, pinned_origin,
                        tool_digests_json, revocation_generation, updated_at
                 FROM bot_mcp_tools WHERE bot_slug = ?1 AND server_name = ?2",
                params![bot_slug, server_name],
                map_bot_mcp_tool,
            )
            .optional()?)
    }

    pub fn list_bot_mcp_tools(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<BotMcpToolRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT bot_slug, server_name, transport, target, enabled, pinned_origin,
                    tool_digests_json, revocation_generation, updated_at
             FROM bot_mcp_tools
             WHERE (?1 IS NULL OR bot_slug = ?1)
             ORDER BY bot_slug ASC, server_name ASC",
        )?;
        let rows = stmt
            .query_map(params![bot_slug], map_bot_mcp_tool)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_bot_mcp_tool(
        &self,
        bot_slug: &str,
        server_name: &str,
    ) -> Result<bool, StoreError> {
        self.with_savepoint("sp_del_bot_mcp_tool", |conn| {
            let n = conn.execute(
                "DELETE FROM bot_mcp_tools WHERE bot_slug = ?1 AND server_name = ?2",
                params![bot_slug, server_name],
            )?;
            Ok(n > 0)
        })
    }

    pub fn bump_bot_mcp_revocation_gen(
        &self,
        bot_slug: &str,
        server_name: &str,
    ) -> Result<u64, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_bump_mcp_revgen", |conn| {
            conn.execute(
                "UPDATE bot_mcp_tools
                 SET revocation_generation = revocation_generation + 1, updated_at = ?1
                 WHERE bot_slug = ?2 AND server_name = ?3",
                params![ts, bot_slug, server_name],
            )?;
            let gen: Option<i64> = conn
                .query_row(
                    "SELECT revocation_generation FROM bot_mcp_tools
                     WHERE bot_slug = ?1 AND server_name = ?2",
                    params![bot_slug, server_name],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(gen.unwrap_or(1).max(0) as u64)
        })
    }

    // ------------------------------------------------------------------
    // Secret Relay Grants
    // ------------------------------------------------------------------

    pub fn insert_secret_relay_grant(
        &self,
        rec: &SecretRelayGrantRecord,
    ) -> Result<(), StoreError> {
        self.with_savepoint("sp_insert_relay_grant", |conn| {
            conn.execute(
                "INSERT INTO secret_relay_grants(
                    grant_id, bot_slug, server_name, pinned_origin, token_sha256,
                    keychain_account, revocation_generation, revoked, created_at, revoked_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    rec.grant_id,
                    rec.bot_slug,
                    rec.server_name,
                    rec.pinned_origin,
                    rec.token_sha256,
                    rec.keychain_account,
                    rec.revocation_generation as i64,
                    i64::from(rec.revoked),
                    rec.created_at,
                    rec.revoked_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_secret_relay_grant_by_token_sha256(
        &self,
        token_sha256: &str,
    ) -> Result<Option<SecretRelayGrantRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT grant_id, bot_slug, server_name, pinned_origin, token_sha256,
                        keychain_account, revocation_generation, revoked, created_at, revoked_at
                 FROM secret_relay_grants WHERE token_sha256 = ?1",
                params![token_sha256],
                map_secret_relay_grant,
            )
            .optional()?)
    }

    pub fn list_secret_relay_grants(
        &self,
        bot_slug: Option<&str>,
        server_name: Option<&str>,
    ) -> Result<Vec<SecretRelayGrantRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT grant_id, bot_slug, server_name, pinned_origin, token_sha256,
                    keychain_account, revocation_generation, revoked, created_at, revoked_at
             FROM secret_relay_grants
             WHERE (?1 IS NULL OR bot_slug = ?1)
               AND (?2 IS NULL OR server_name = ?2)
             ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map(params![bot_slug, server_name], map_secret_relay_grant)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn revoke_secret_relay_grants(
        &self,
        bot_slug: &str,
        server_name: &str,
    ) -> Result<(u64, Vec<String>), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_revoke_relay_grants", |conn| {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT keychain_account FROM secret_relay_grants
                 WHERE bot_slug = ?1 AND server_name = ?2",
            )?;
            let accounts = stmt
                .query_map(params![bot_slug, server_name], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);

            let prev_gen: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(revocation_generation), 0)
                     FROM secret_relay_grants
                     WHERE bot_slug = ?1 AND server_name = ?2",
                    params![bot_slug, server_name],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let tool_gen: i64 = conn
                .query_row(
                    "SELECT COALESCE(revocation_generation, 0)
                     FROM bot_mcp_tools
                     WHERE bot_slug = ?1 AND server_name = ?2",
                    params![bot_slug, server_name],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0);
            let next_gen = prev_gen.max(tool_gen) + 1;

            conn.execute(
                "UPDATE secret_relay_grants
                 SET revoked = 1, revocation_generation = ?1, revoked_at = ?2
                 WHERE bot_slug = ?3 AND server_name = ?4 AND revoked = 0",
                params![next_gen, ts, bot_slug, server_name],
            )?;
            conn.execute(
                "UPDATE bot_mcp_tools
                 SET revocation_generation = ?1, updated_at = ?2
                 WHERE bot_slug = ?3 AND server_name = ?4",
                params![next_gen, ts, bot_slug, server_name],
            )?;
            Ok((next_gen.max(0) as u64, accounts))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{random_hex, BotHome, SCHEMA_VERSION};
    use std::fs;

    #[test]
    fn v6_to_v7_migration_is_additive_and_crud_works() {
        let base = std::env::temp_dir().join(format!("jeo-bot-v7-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&base).unwrap();
        {
            let home_seed = BotHome::new(base.clone());
            let seed_db = home_seed.open_db().unwrap();
            seed_db
                .conn
                .execute_batch(
                    "DROP TABLE IF EXISTS provider_session_turns;
                     DROP TABLE IF EXISTS provider_sessions;
                     DROP TABLE IF EXISTS plugin_registry_state;
                     DROP TABLE IF EXISTS secret_relay_grants;
                     DROP TABLE IF EXISTS bot_mcp_tools;
                     PRAGMA user_version = 6;",
                )
                .unwrap();
            seed_db
                .conn
                .execute(
                    "INSERT INTO items(bot_slug, title, status, created_at, updated_at)
                     VALUES ('alpha', 'Keep me', 'planned', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                    [],
                )
                .unwrap();
        }

        let home = BotHome::new(base.clone());
        let db = home.open_db().unwrap();
        let ver: i64 = db
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
        assert!(ver >= 7);

        let kept_title: String = db
            .conn
            .query_row(
                "SELECT title FROM items WHERE bot_slug = 'alpha'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept_title, "Keep me");

        // Sessions & turns (pinned invariant survives compaction)
        let ts = now_iso();
        db.insert_provider_session(&ProviderSessionRecord {
            id: "sess_1".into(),
            bot_slug: "alpha".into(),
            parent_bot_slug: Some("alpha".into()),
            provider: "claude".into(),
            model: Some("claude-sonnet-4-6".into()),
            account_id: None,
            worktree_path: ".".into(),
            native_session_id: Some("nat_1".into()),
            state: ProviderSessionState::Active,
            turn_count: 0,
            live_preamble_delivered: false,
            parent_session_id: None,
            compacted_summary: None,
            capabilities_json: "{}".into(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
            stopped_at: None,
        })
        .unwrap();
        let t0 = db
            .append_provider_session_turn("sess_1", "system", "PINNED RULE", true, None, None)
            .unwrap();
        let t1 = db
            .append_provider_session_turn("sess_1", "user", "old question", false, None, None)
            .unwrap();
        let compacted = db
            .mark_provider_session_turns_compacted("sess_1", &[t0.id, t1.id], "summary")
            .unwrap();
        assert_eq!(compacted, 1);
        let active_turns = db.list_provider_session_turns("sess_1", false).unwrap();
        assert_eq!(active_turns.len(), 1);
        assert!(active_turns[0].pinned);

        // Plugin registry
        db.upsert_plugin_registry_record(&PluginRegistryRecord {
            plugin_key: "acme.hello".into(),
            publisher: "acme".into(),
            plugin_id: "hello".into(),
            version: "1.0.0".into(),
            manifest_version: 2,
            plugin_api: "1.0".into(),
            execution_tier: PluginExecutionTier::Declarative,
            content_sha256: "abc".into(),
            state: PluginLifecycleState::Verified,
            capabilities: vec![PluginCapability::WorkspaceRead],
            hooks_json: "[]".into(),
            extensions_json: "{}".into(),
            install_path: "/tmp/x".into(),
            quarantine_reason: None,
            revoked_reason: None,
            installed_at: ts.clone(),
            updated_at: ts.clone(),
        })
        .unwrap();
        assert_eq!(db.list_plugin_registry_records().unwrap().len(), 1);

        // Bot MCP tool + Secret Relay grant + revocation generation
        db.upsert_bot_mcp_tool(&BotMcpToolRecord {
            bot_slug: "alpha".into(),
            server_name: "remote".into(),
            transport: "http".into(),
            target: "https://mcp.example.com".into(),
            enabled: true,
            pinned_origin: Some("https://mcp.example.com".into()),
            tool_digests_json: "{}".into(),
            revocation_generation: 0,
            updated_at: ts.clone(),
        })
        .unwrap();
        db.insert_secret_relay_grant(&SecretRelayGrantRecord {
            grant_id: "gr_1".into(),
            bot_slug: "alpha".into(),
            server_name: "remote".into(),
            pinned_origin: "https://mcp.example.com".into(),
            token_sha256: "hash_1".into(),
            keychain_account: "acct_1".into(),
            revocation_generation: 0,
            revoked: false,
            created_at: ts,
            revoked_at: None,
        })
        .unwrap();
        let (next_gen, accts) = db.revoke_secret_relay_grants("alpha", "remote").unwrap();
        assert_eq!(next_gen, 1);
        assert_eq!(accts, vec!["acct_1".to_string()]);
        let g = db
            .get_secret_relay_grant_by_token_sha256("hash_1")
            .unwrap()
            .unwrap();
        assert!(g.revoked);
        assert_eq!(g.revocation_generation, 1);

        let _ = fs::remove_dir_all(&base);
    }
}
