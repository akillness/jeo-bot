//! Wave 5B SQLite schema v11 (`milestones`, `milestone_links`, `bot_connectors`, `bot_skills`,
//! `bot_chats`, `memory_file_hashes`, `composio_connections`, `registered_repos`) plus guarded
//! `parent_bot_slug`, `chat_target`, and `results_to` column additions and lossless CRUD.

use crate::{now_iso, table_exists, table_has_column, StateDb, StoreError};
use jeo_bot_types::{
    ApprovalDecisionStatus, BotChatKind, BotChatRecord, BotConnectorGrant, BotSkillRecord,
    BotSkillSourceType, BotSkillVettedStatus, ComposioConnectionRecord, ComposioConnectionState,
    ItemState, MemoryFileHashRecord, MilestoneLinkRecord, MilestoneLinkType, MilestoneRecord,
    MilestoneStatus, ProviderSessionRecord, ProviderSessionState, RegisteredRepoRecord,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::BTreeSet;
use std::str::FromStr;

pub const SCHEMA_V11_SQL: &str = "
CREATE TABLE IF NOT EXISTS milestones (
    id TEXT PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'planned',
    due_at TEXT,
    owner_bot_slug TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    closed_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_milestones_status_due
    ON milestones(status, due_at, updated_at DESC);

CREATE TABLE IF NOT EXISTS milestone_links (
    milestone_id TEXT NOT NULL,
    link_type TEXT NOT NULL,
    link_ref TEXT NOT NULL,
    weight INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    PRIMARY KEY (milestone_id, link_type, link_ref),
    FOREIGN KEY (milestone_id) REFERENCES milestones(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_milestone_links_milestone
    ON milestone_links(milestone_id);

CREATE TABLE IF NOT EXISTS bot_connectors (
    bot_slug TEXT NOT NULL,
    connector_id TEXT NOT NULL,
    scope_json TEXT NOT NULL DEFAULT '{}',
    acting_identity TEXT NOT NULL DEFAULT 'owner',
    enabled INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (bot_slug, connector_id)
);
CREATE INDEX IF NOT EXISTS idx_bot_connectors_bot
    ON bot_connectors(bot_slug, enabled);

CREATE TABLE IF NOT EXISTS bot_skills (
    bot_slug TEXT NOT NULL,
    skill_name TEXT NOT NULL,
    source_type TEXT NOT NULL,
    source_ref TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    vetted_status TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    pinned INTEGER NOT NULL DEFAULT 0,
    pending_steps_json TEXT NOT NULL DEFAULT '[]',
    pending_mcp_specs_json TEXT NOT NULL DEFAULT '[]',
    install_path TEXT NOT NULL,
    installed_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (bot_slug, skill_name)
);
CREATE INDEX IF NOT EXISTS idx_bot_skills_bot
    ON bot_skills(bot_slug, enabled, pinned DESC);

CREATE TABLE IF NOT EXISTS bot_chats (
    id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'thread',
    title TEXT NOT NULL,
    session_id TEXT,
    is_active INTEGER NOT NULL DEFAULT 1,
    reload_soul_memory INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    last_activity_at TEXT NOT NULL,
    closed_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_bot_chats_bot_kind_active
    ON bot_chats(bot_slug, kind, is_active DESC, last_activity_at DESC);

CREATE TABLE IF NOT EXISTS memory_file_hashes (
    memory_key TEXT NOT NULL,
    bot_slug TEXT NOT NULL,
    file_path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    checked_at TEXT NOT NULL,
    is_stale INTEGER NOT NULL DEFAULT 0,
    stale_reason TEXT,
    PRIMARY KEY (bot_slug, memory_key)
);
CREATE INDEX IF NOT EXISTS idx_memory_file_hashes_bot_stale
    ON memory_file_hashes(bot_slug, is_stale);

CREATE TABLE IF NOT EXISTS composio_connections (
    id TEXT PRIMARY KEY,
    app_slug TEXT NOT NULL,
    bot_slug TEXT NOT NULL,
    user_id TEXT NOT NULL,
    trigger_slugs_json TEXT NOT NULL DEFAULT '[]',
    auth_config_id TEXT,
    connected_account_id TEXT,
    state TEXT NOT NULL DEFAULT 'key_needed',
    webhook_hook_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (app_slug, bot_slug, user_id)
);
CREATE INDEX IF NOT EXISTS idx_composio_connections_bot
    ON composio_connections(bot_slug, app_slug, state);
CREATE INDEX IF NOT EXISTS idx_composio_connections_user
    ON composio_connections(user_id, state);

CREATE TABLE IF NOT EXISTS registered_repos (
    id TEXT PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    default_branch TEXT NOT NULL DEFAULT 'main',
    added_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_registered_repos_added
    ON registered_repos(added_at DESC);
";

/// Guarded idempotent `ALTER TABLE ... ADD COLUMN` additions for v11.
/// Safely skips tables that do not exist yet during incremental migrations.
pub(crate) fn ensure_v11_columns(conn: &Connection) -> Result<(), StoreError> {
    for tbl in [
        "orch_runs",
        "runs",
        "orch_tasks",
        "tasks",
        "managed_worktrees",
        "worktrees",
        "provider_sessions",
    ] {
        if table_exists(conn, tbl)? && !table_has_column(conn, tbl, "parent_bot_slug")? {
            conn.execute_batch(&format!(
                "ALTER TABLE {tbl} ADD COLUMN parent_bot_slug TEXT;"
            ))?;
        }
    }
    if table_exists(conn, "automations")? {
        if !table_has_column(conn, "automations", "chat_target")? {
            conn.execute_batch(
                "ALTER TABLE automations ADD COLUMN chat_target TEXT NOT NULL DEFAULT 'home_chat';",
            )?;
        }
        if !table_has_column(conn, "automations", "results_to")? {
            conn.execute_batch(
                "ALTER TABLE automations ADD COLUMN results_to TEXT NOT NULL DEFAULT 'chat';",
            )?;
        }
    }
    if table_exists(conn, "peer_acl_tokens")?
        && !table_has_column(conn, "peer_acl_tokens", "bot_slug")?
    {
        conn.execute_batch("ALTER TABLE peer_acl_tokens ADD COLUMN bot_slug TEXT;")?;
    }
    if table_exists(conn, "bot_skills")?
        && !table_has_column(conn, "bot_skills", "pending_mcp_specs_json")?
    {
        conn.execute_batch(
            "ALTER TABLE bot_skills ADD COLUMN pending_mcp_specs_json TEXT NOT NULL DEFAULT '[]';",
        )?;
    }
    Ok(())
}

fn row_to_milestone(row: &Row<'_>) -> rusqlite::Result<MilestoneRecord> {
    let st_s: String = row.get(4)?;
    Ok(MilestoneRecord {
        id: row.get(0)?,
        slug: row.get(1)?,
        title: row.get(2)?,
        description: row.get(3)?,
        status: MilestoneStatus::from_str(&st_s).unwrap_or(MilestoneStatus::Planned),
        due_at: row.get(5)?,
        owner_bot_slug: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        closed_at: row.get(9)?,
    })
}

fn row_to_milestone_link(row: &Row<'_>) -> rusqlite::Result<MilestoneLinkRecord> {
    let lt_s: String = row.get(1)?;
    Ok(MilestoneLinkRecord {
        milestone_id: row.get(0)?,
        link_type: MilestoneLinkType::from_str(&lt_s).unwrap_or(MilestoneLinkType::Item),
        link_ref: row.get(2)?,
        weight: row.get::<_, i64>(3)?.max(1) as u32,
        created_at: row.get(4)?,
    })
}

fn row_to_bot_connector(row: &Row<'_>) -> rusqlite::Result<BotConnectorGrant> {
    Ok(BotConnectorGrant {
        bot_slug: row.get(0)?,
        connector_id: row.get(1)?,
        scope_json: row.get(2)?,
        acting_identity: row.get(3)?,
        enabled: row.get::<_, i64>(4)? != 0,
        updated_at: row.get(5)?,
    })
}

fn row_to_bot_skill(row: &Row<'_>) -> rusqlite::Result<BotSkillRecord> {
    let st_s: String = row.get(2)?;
    let vs_s: String = row.get(5)?;
    Ok(BotSkillRecord {
        bot_slug: row.get(0)?,
        skill_name: row.get(1)?,
        source_type: BotSkillSourceType::from_str(&st_s).unwrap_or(BotSkillSourceType::Folder),
        source_ref: row.get(3)?,
        sha256: row.get(4)?,
        vetted_status: BotSkillVettedStatus::from_str(&vs_s)
            .unwrap_or(BotSkillVettedStatus::Vetted),
        enabled: row.get::<_, i64>(6)? != 0,
        pinned: row.get::<_, i64>(7)? != 0,
        pending_steps_json: row.get(8)?,
        pending_mcp_specs_json: row.get(9)?,
        install_path: row.get(10)?,
        installed_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn row_to_bot_chat(row: &Row<'_>) -> rusqlite::Result<BotChatRecord> {
    let kind_s: String = row.get(2)?;
    Ok(BotChatRecord {
        id: row.get(0)?,
        bot_slug: row.get(1)?,
        kind: BotChatKind::from_str(&kind_s).unwrap_or(BotChatKind::Thread),
        title: row.get(3)?,
        session_id: row.get(4)?,
        is_active: row.get::<_, i64>(5)? != 0,
        reload_soul_memory: row.get::<_, i64>(6)? != 0,
        created_at: row.get(7)?,
        last_activity_at: row.get(8)?,
        closed_at: row.get(9)?,
    })
}

fn row_to_memory_file_hash(row: &Row<'_>) -> rusqlite::Result<MemoryFileHashRecord> {
    Ok(MemoryFileHashRecord {
        memory_key: row.get(0)?,
        bot_slug: row.get(1)?,
        file_path: row.get(2)?,
        sha256: row.get(3)?,
        checked_at: row.get(4)?,
        is_stale: row.get::<_, i64>(5)? != 0,
        stale_reason: row.get(6)?,
    })
}

fn row_to_composio_conn(row: &Row<'_>) -> rusqlite::Result<ComposioConnectionRecord> {
    let triggers_j: String = row.get(4)?;
    let st_s: String = row.get(7)?;
    Ok(ComposioConnectionRecord {
        id: row.get(0)?,
        app_slug: row.get(1)?,
        bot_slug: row.get(2)?,
        user_id: row.get(3)?,
        trigger_slugs: serde_json::from_str(&triggers_j).unwrap_or_default(),
        auth_config_id: row.get(5)?,
        connected_account_id: row.get(6)?,
        state: ComposioConnectionState::from_str(&st_s)
            .unwrap_or(ComposioConnectionState::KeyNeeded),
        webhook_hook_id: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn row_to_registered_repo(row: &Row<'_>) -> rusqlite::Result<RegisteredRepoRecord> {
    Ok(RegisteredRepoRecord {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        default_branch: row.get(3)?,
        added_at: row.get(4)?,
    })
}

impl StateDb {
    // ---------- parent_bot_slug updates ----------

    pub fn set_managed_worktree_owner_bot(
        &self,
        id: &str,
        bot_slug: &str,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        let n = self.conn.execute(
            "UPDATE managed_worktrees
             SET bot_slug = ?2, parent_bot_slug = ?2, updated_at = ?3
             WHERE id = ?1",
            params![id, bot_slug, ts],
        )?;
        Ok(n > 0)
    }

    pub fn set_task_parent_bot_slug(
        &self,
        task_id: u64,
        parent_bot_slug: &str,
    ) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "UPDATE tasks SET parent_bot_slug = ?2 WHERE id = ?1",
            params![task_id as i64, parent_bot_slug],
        )?;
        Ok(n > 0)
    }

    pub fn get_latest_session_turn_summary(
        &self,
        bot_slug: &str,
        worktree_path: &str,
    ) -> Result<Option<(String, String)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT t.content, t.created_at
                 FROM provider_session_turns t
                 JOIN provider_sessions s ON s.id = t.session_id
                 WHERE s.worktree_path = ?2 OR (?1 != '' AND s.bot_slug = ?1)
                 ORDER BY t.id DESC
                 LIMIT 1",
                params![bot_slug, worktree_path],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?)
    }

    // ---------- memory_file_hashes ----------

    pub fn upsert_memory_file_hash(&self, rec: &MemoryFileHashRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO memory_file_hashes(
                memory_key, bot_slug, file_path, sha256, checked_at, is_stale, stale_reason
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(bot_slug, memory_key) DO UPDATE SET
                file_path = excluded.file_path,
                sha256 = excluded.sha256,
                checked_at = excluded.checked_at,
                is_stale = excluded.is_stale,
                stale_reason = excluded.stale_reason",
            params![
                rec.memory_key,
                rec.bot_slug,
                rec.file_path,
                rec.sha256,
                rec.checked_at,
                if rec.is_stale { 1i64 } else { 0i64 },
                rec.stale_reason,
            ],
        )?;
        Ok(())
    }

    pub fn list_memory_file_hashes(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<MemoryFileHashRecord>, StoreError> {
        let mut out = Vec::new();
        if let Some(b) = bot_slug.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn.prepare(
                "SELECT memory_key, bot_slug, file_path, sha256, checked_at, is_stale, stale_reason
                 FROM memory_file_hashes WHERE bot_slug = ?1 ORDER BY memory_key ASC",
            )?;
            let rows = stmt.query_map(params![b], row_to_memory_file_hash)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT memory_key, bot_slug, file_path, sha256, checked_at, is_stale, stale_reason
                 FROM memory_file_hashes ORDER BY bot_slug ASC, memory_key ASC",
            )?;
            let rows = stmt.query_map([], row_to_memory_file_hash)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn update_memory_file_hash_check(
        &self,
        bot_slug: &str,
        memory_key: &str,
        is_stale: bool,
        stale_reason: Option<&str>,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        self.conn.execute(
            "UPDATE memory_file_hashes
             SET is_stale = ?3, stale_reason = ?4, checked_at = ?5
             WHERE bot_slug = ?1 AND memory_key = ?2",
            params![
                bot_slug,
                memory_key,
                if is_stale { 1i64 } else { 0i64 },
                stale_reason,
                ts,
            ],
        )?;
        Ok(())
    }

    // ---------- bot_connectors ----------

    pub fn upsert_bot_connector(&self, grant: &BotConnectorGrant) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO bot_connectors(
                bot_slug, connector_id, scope_json, acting_identity, enabled, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(bot_slug, connector_id) DO UPDATE SET
                scope_json = excluded.scope_json,
                acting_identity = excluded.acting_identity,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at",
            params![
                grant.bot_slug,
                grant.connector_id,
                grant.scope_json,
                grant.acting_identity,
                if grant.enabled { 1i64 } else { 0i64 },
                grant.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn revoke_bot_connector(
        &self,
        bot_slug: &str,
        connector_id: &str,
    ) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "DELETE FROM bot_connectors WHERE bot_slug = ?1 AND connector_id = ?2",
            params![bot_slug, connector_id],
        )?;
        Ok(n > 0)
    }

    pub fn get_bot_connector(
        &self,
        bot_slug: &str,
        connector_id: &str,
    ) -> Result<Option<BotConnectorGrant>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT bot_slug, connector_id, scope_json, acting_identity, enabled, updated_at
                 FROM bot_connectors WHERE bot_slug = ?1 AND connector_id = ?2",
                params![bot_slug, connector_id],
                row_to_bot_connector,
            )
            .optional()?)
    }

    pub fn list_bot_connectors(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<BotConnectorGrant>, StoreError> {
        let mut out = Vec::new();
        if let Some(b) = bot_slug.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, connector_id, scope_json, acting_identity, enabled, updated_at
                 FROM bot_connectors WHERE bot_slug = ?1 ORDER BY connector_id ASC",
            )?;
            let rows = stmt.query_map(params![b], row_to_bot_connector)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, connector_id, scope_json, acting_identity, enabled, updated_at
                 FROM bot_connectors ORDER BY bot_slug ASC, connector_id ASC",
            )?;
            let rows = stmt.query_map([], row_to_bot_connector)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    // ---------- composio_connections ----------

    pub fn upsert_composio_connection(
        &self,
        rec: &ComposioConnectionRecord,
    ) -> Result<(), StoreError> {
        let triggers_j = serde_json::to_string(&rec.trigger_slugs)?;
        self.with_savepoint("sp_upsert_composio_conn", |conn| {
            // M7: Enforce unique (user_id, trigger_slug) across ALL bots so one bot cannot hijack
            // or duplicate delivery for another bot's trigger.
            if !rec.trigger_slugs.is_empty() {
                let mut stmt = conn.prepare(
                    "SELECT bot_slug, trigger_slugs_json FROM composio_connections
                     WHERE user_id = ?1 AND bot_slug != ?2",
                )?;
                let rows = stmt.query_map(params![rec.user_id, rec.bot_slug], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (other_bot, other_json) = row?;
                    let other_trigs: Vec<String> =
                        serde_json::from_str(&other_json).unwrap_or_default();
                    for t in &rec.trigger_slugs {
                        let tl = t.trim().to_ascii_lowercase();
                        if !tl.is_empty()
                            && other_trigs
                                .iter()
                                .any(|ot| ot.trim().eq_ignore_ascii_case(&tl))
                        {
                            return Err(StoreError::InvalidArg(format!(
                                "composio trigger '{}' for user '{}' is already registered to bot '@{}'",
                                t.trim(),
                                rec.user_id,
                                other_bot
                            )));
                        }
                    }
                }
            }
            conn.execute(
                "INSERT INTO composio_connections(
                    id, app_slug, bot_slug, user_id, trigger_slugs_json,
                    auth_config_id, connected_account_id, state, webhook_hook_id,
                    created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(app_slug, bot_slug, user_id) DO UPDATE SET
                    trigger_slugs_json = excluded.trigger_slugs_json,
                    auth_config_id = COALESCE(excluded.auth_config_id, composio_connections.auth_config_id),
                    connected_account_id = COALESCE(excluded.connected_account_id, composio_connections.connected_account_id),
                    state = excluded.state,
                    webhook_hook_id = COALESCE(excluded.webhook_hook_id, composio_connections.webhook_hook_id),
                    updated_at = excluded.updated_at",
                params![
                    rec.id,
                    rec.app_slug,
                    rec.bot_slug,
                    rec.user_id,
                    triggers_j,
                    rec.auth_config_id,
                    rec.connected_account_id,
                    rec.state.as_str(),
                    rec.webhook_hook_id,
                    rec.created_at,
                    rec.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_composio_connection(
        &self,
        app_slug: &str,
        bot_slug: &str,
        user_id: &str,
    ) -> Result<Option<ComposioConnectionRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, app_slug, bot_slug, user_id, trigger_slugs_json,
                        auth_config_id, connected_account_id, state, webhook_hook_id,
                        created_at, updated_at
                 FROM composio_connections
                 WHERE app_slug = ?1 AND bot_slug = ?2 AND user_id = ?3",
                params![app_slug, bot_slug, user_id],
                row_to_composio_conn,
            )
            .optional()?)
    }

    pub fn list_composio_connections(
        &self,
        bot_slug: Option<&str>,
        app_slug: Option<&str>,
    ) -> Result<Vec<ComposioConnectionRecord>, StoreError> {
        let b = bot_slug.map(str::trim).filter(|s| !s.is_empty());
        let a = app_slug.map(str::trim).filter(|s| !s.is_empty());
        let mut stmt = self.conn.prepare(
            "SELECT id, app_slug, bot_slug, user_id, trigger_slugs_json,
                    auth_config_id, connected_account_id, state, webhook_hook_id,
                    created_at, updated_at
             FROM composio_connections
             WHERE (?1 IS NULL OR bot_slug = ?1)
               AND (?2 IS NULL OR app_slug = ?2)
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map(params![b, a], row_to_composio_conn)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn find_composio_connections_for_event(
        &self,
        trigger_slug: &str,
        user_id: &str,
    ) -> Result<Vec<ComposioConnectionRecord>, StoreError> {
        let want_trig = trigger_slug.trim().to_ascii_lowercase();
        let want_user = user_id.trim();
        let mut stmt = self.conn.prepare(
            "SELECT id, app_slug, bot_slug, user_id, trigger_slugs_json,
                    auth_config_id, connected_account_id, state, webhook_hook_id,
                    created_at, updated_at
             FROM composio_connections
             WHERE user_id = ?1 AND state = 'connected'
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map(params![want_user], row_to_composio_conn)?;
        let mut out = Vec::new();
        for r in rows {
            let rec = r?;
            if rec
                .trigger_slugs
                .iter()
                .any(|t| t.trim().eq_ignore_ascii_case(&want_trig))
            {
                out.push(rec);
            }
        }
        Ok(out)
    }

    // ---------- bot_skills ----------

    pub fn upsert_bot_skill(&self, rec: &BotSkillRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO bot_skills(
                bot_slug, skill_name, source_type, source_ref, sha256, vetted_status,
                enabled, pinned, pending_steps_json, pending_mcp_specs_json,
                install_path, installed_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(bot_slug, skill_name) DO UPDATE SET
                source_type = excluded.source_type,
                source_ref = excluded.source_ref,
                sha256 = excluded.sha256,
                vetted_status = excluded.vetted_status,
                enabled = excluded.enabled,
                pinned = excluded.pinned,
                pending_steps_json = excluded.pending_steps_json,
                pending_mcp_specs_json = excluded.pending_mcp_specs_json,
                install_path = excluded.install_path,
                updated_at = excluded.updated_at",
            params![
                rec.bot_slug,
                rec.skill_name,
                rec.source_type.as_str(),
                rec.source_ref,
                rec.sha256,
                rec.vetted_status.as_str(),
                if rec.enabled { 1i64 } else { 0i64 },
                if rec.pinned { 1i64 } else { 0i64 },
                rec.pending_steps_json,
                rec.pending_mcp_specs_json,
                rec.install_path,
                rec.installed_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_bot_skill(
        &self,
        bot_slug: &str,
        skill_name: &str,
    ) -> Result<Option<BotSkillRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT bot_slug, skill_name, source_type, source_ref, sha256, vetted_status,
                        enabled, pinned, pending_steps_json, pending_mcp_specs_json,
                        install_path, installed_at, updated_at
                 FROM bot_skills WHERE bot_slug = ?1 AND skill_name = ?2",
                params![bot_slug, skill_name],
                row_to_bot_skill,
            )
            .optional()?)
    }

    pub fn list_bot_skills(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<BotSkillRecord>, StoreError> {
        let mut out = Vec::new();
        if let Some(b) = bot_slug.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, skill_name, source_type, source_ref, sha256, vetted_status,
                        enabled, pinned, pending_steps_json, pending_mcp_specs_json,
                        install_path, installed_at, updated_at
                 FROM bot_skills WHERE bot_slug = ?1 ORDER BY pinned DESC, skill_name ASC",
            )?;
            let rows = stmt.query_map(params![b], row_to_bot_skill)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, skill_name, source_type, source_ref, sha256, vetted_status,
                        enabled, pinned, pending_steps_json, pending_mcp_specs_json,
                        install_path, installed_at, updated_at
                 FROM bot_skills ORDER BY bot_slug ASC, pinned DESC, skill_name ASC",
            )?;
            let rows = stmt.query_map([], row_to_bot_skill)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// H4: Return lowercased skill names explicitly disabled for `bot_slug`.
    pub fn list_disabled_bot_skill_names(
        &self,
        bot_slug: &str,
    ) -> Result<BTreeSet<String>, StoreError> {
        if !table_exists(&self.conn, "bot_skills")? {
            return Ok(BTreeSet::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT skill_name FROM bot_skills WHERE bot_slug = ?1 AND enabled = 0")?;
        let rows = stmt.query_map(params![bot_slug], |r| r.get::<_, String>(0))?;
        let mut out = BTreeSet::new();
        for r in rows {
            out.insert(r?.to_ascii_lowercase());
        }
        Ok(out)
    }

    /// L6 + R2-L4: Deduplicate valid (non-expired) pending/approved `skill_setup` approval rows on reinstall.
    pub fn find_skill_approval(
        &self,
        bot_slug: &str,
        session_id: &str,
        resource_digest: &str,
    ) -> Result<Option<(String, ApprovalDecisionStatus)>, StoreError> {
        let now = now_iso();
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT id, status FROM sentinel_approvals
                 WHERE category = 'skill_setup'
                   AND bot_slug = ?1
                   AND session_id = ?2
                   AND resource_digest = ?3
                   AND status IN ('pending', 'approved')
                   AND consumed = 0
                   AND (expires_at IS NULL OR expires_at > ?4)
                 ORDER BY created_at DESC LIMIT 1",
                params![bot_slug, session_id, resource_digest, now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(id, st)| {
            let status =
                ApprovalDecisionStatus::from_str(&st).unwrap_or(ApprovalDecisionStatus::Pending);
            (id, status)
        }))
    }

    /// L6 + R2-L4: Dismiss pending capture requests and expire pending/approved setup approvals when a skill is removed.
    pub fn cancel_pending_skill_queues(
        &self,
        bot_slug: &str,
        skill_name: &str,
    ) -> Result<(usize, usize), StoreError> {
        let peer_id = format!("host:skill:{bot_slug}:{skill_name}");
        let sess_id = format!("skill:{skill_name}");
        let ts = now_iso();
        let cap_n = self.dismiss_pending_peer_capture_requests_for_peer(&peer_id)?;
        let apr_n = self.conn.execute(
            "UPDATE sentinel_approvals
             SET status = 'expired', updated_at = ?3
             WHERE category = 'skill_setup'
               AND bot_slug = ?1
               AND session_id = ?2
               AND status IN ('pending', 'approved')",
            params![bot_slug, sess_id, ts],
        )?;
        Ok((cap_n, apr_n))
    }

    pub fn set_bot_skill_flags(
        &self,
        bot_slug: &str,
        skill_name: &str,
        enabled: Option<bool>,
        pinned: Option<bool>,
    ) -> Result<Option<BotSkillRecord>, StoreError> {
        let Some(mut rec) = self.get_bot_skill(bot_slug, skill_name)? else {
            return Ok(None);
        };
        if let Some(e) = enabled {
            rec.enabled = e;
        }
        if let Some(p) = pinned {
            rec.pinned = p;
        }
        rec.updated_at = now_iso();
        self.conn.execute(
            "UPDATE bot_skills SET enabled = ?3, pinned = ?4, updated_at = ?5
             WHERE bot_slug = ?1 AND skill_name = ?2",
            params![
                bot_slug,
                skill_name,
                if rec.enabled { 1i64 } else { 0i64 },
                if rec.pinned { 1i64 } else { 0i64 },
                rec.updated_at,
            ],
        )?;
        Ok(Some(rec))
    }

    pub fn delete_bot_skill(&self, bot_slug: &str, skill_name: &str) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "DELETE FROM bot_skills WHERE bot_slug = ?1 AND skill_name = ?2",
            params![bot_slug, skill_name],
        )?;
        Ok(n > 0)
    }

    // ---------- milestones & milestone_links ----------

    pub fn insert_milestone(&self, m: &MilestoneRecord) -> Result<(), StoreError> {
        let res = self.conn.execute(
            "INSERT INTO milestones(
                id, slug, title, description, status, due_at, owner_bot_slug,
                created_at, updated_at, closed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                m.id,
                m.slug,
                m.title,
                m.description,
                m.status.as_str(),
                m.due_at,
                m.owner_bot_slug,
                m.created_at,
                m.updated_at,
                m.closed_at,
            ],
        );
        match res {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(StoreError::InvalidArg(format!(
                    "milestone slug '{}' already exists",
                    m.slug
                )))
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn get_milestone(&self, id_or_slug: &str) -> Result<Option<MilestoneRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, slug, title, description, status, due_at, owner_bot_slug,
                        created_at, updated_at, closed_at
                 FROM milestones WHERE id = ?1 OR slug = ?1 LIMIT 1",
                params![id_or_slug],
                row_to_milestone,
            )
            .optional()?)
    }

    pub fn list_milestones(
        &self,
        status: Option<MilestoneStatus>,
        owner_bot: Option<&str>,
    ) -> Result<Vec<MilestoneRecord>, StoreError> {
        let st_s = status.map(|s| s.as_str());
        let ob = owner_bot.map(str::trim).filter(|s| !s.is_empty());
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, title, description, status, due_at, owner_bot_slug,
                    created_at, updated_at, closed_at
             FROM milestones
             WHERE (?1 IS NULL OR status = ?1)
               AND (?2 IS NULL OR owner_bot_slug = ?2)
             ORDER BY COALESCE(due_at, '9999-12-31') ASC, updated_at DESC",
        )?;
        let rows = stmt.query_map(params![st_s, ob], row_to_milestone)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_milestone(
        &self,
        id_or_slug: &str,
        title: Option<&str>,
        description: Option<&str>,
        status: Option<MilestoneStatus>,
        due_at: Option<Option<&str>>,
        owner_bot_slug: Option<Option<&str>>,
        closed_at: Option<Option<&str>>,
    ) -> Result<Option<MilestoneRecord>, StoreError> {
        let Some(mut m) = self.get_milestone(id_or_slug)? else {
            return Ok(None);
        };
        if let Some(t) = title {
            m.title = t.to_string();
        }
        if let Some(d) = description {
            m.description = d.to_string();
        }
        if let Some(st) = status {
            m.status = st;
        }
        if let Some(due) = due_at {
            m.due_at = due.map(str::to_string);
        }
        if let Some(ob) = owner_bot_slug {
            m.owner_bot_slug = ob.map(str::to_string);
        }
        if let Some(ca) = closed_at {
            m.closed_at = ca.map(str::to_string);
        }
        m.updated_at = now_iso();
        self.conn.execute(
            "UPDATE milestones
             SET title = ?2, description = ?3, status = ?4, due_at = ?5,
                 owner_bot_slug = ?6, updated_at = ?7, closed_at = ?8
             WHERE id = ?1",
            params![
                m.id,
                m.title,
                m.description,
                m.status.as_str(),
                m.due_at,
                m.owner_bot_slug,
                m.updated_at,
                m.closed_at,
            ],
        )?;
        Ok(Some(m))
    }

    pub fn add_milestone_link(&self, link: &MilestoneLinkRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO milestone_links(milestone_id, link_type, link_ref, weight, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(milestone_id, link_type, link_ref) DO UPDATE SET
                weight = excluded.weight",
            params![
                link.milestone_id,
                link.link_type.as_str(),
                link.link_ref,
                i64::from(link.weight.max(1)),
                link.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn remove_milestone_link(
        &self,
        milestone_id: &str,
        link_type: MilestoneLinkType,
        link_ref: &str,
    ) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "DELETE FROM milestone_links WHERE milestone_id = ?1 AND link_type = ?2 AND link_ref = ?3",
            params![milestone_id, link_type.as_str(), link_ref],
        )?;
        Ok(n > 0)
    }

    pub fn list_milestone_links(
        &self,
        milestone_id: &str,
    ) -> Result<Vec<MilestoneLinkRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT milestone_id, link_type, link_ref, weight, created_at
             FROM milestone_links WHERE milestone_id = ?1 ORDER BY created_at ASC, link_ref ASC",
        )?;
        let rows = stmt.query_map(params![milestone_id], row_to_milestone_link)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // ---------- bot_chats ----------

    pub fn insert_bot_chat(&self, c: &BotChatRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO bot_chats(
                id, bot_slug, kind, title, session_id, is_active,
                reload_soul_memory, created_at, last_activity_at, closed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                c.id,
                c.bot_slug,
                c.kind.as_str(),
                c.title,
                c.session_id,
                if c.is_active { 1i64 } else { 0i64 },
                if c.reload_soul_memory { 1i64 } else { 0i64 },
                c.created_at,
                c.last_activity_at,
                c.closed_at,
            ],
        )?;
        Ok(())
    }

    pub fn new_home_bot_chat(&self, new_chat: &BotChatRecord) -> Result<Vec<String>, StoreError> {
        let ts = new_chat.created_at.clone();
        self.with_savepoint("sp_new_home_bot_chat", |conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM bot_chats WHERE bot_slug = ?1 AND kind = 'home' AND is_active = 1",
            )?;
            let archived: Vec<String> = stmt
                .query_map(params![new_chat.bot_slug], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            conn.execute(
                "UPDATE bot_chats
                 SET is_active = 0, closed_at = COALESCE(closed_at, ?2), last_activity_at = ?2
                 WHERE bot_slug = ?1 AND kind = 'home' AND is_active = 1",
                params![new_chat.bot_slug, ts],
            )?;
            conn.execute(
                "INSERT INTO bot_chats(
                    id, bot_slug, kind, title, session_id, is_active,
                    reload_soul_memory, created_at, last_activity_at, closed_at
                 ) VALUES (?1, ?2, 'home', ?3, ?4, 1, 1, ?5, ?6, NULL)",
                params![
                    new_chat.id,
                    new_chat.bot_slug,
                    new_chat.title,
                    new_chat.session_id,
                    new_chat.created_at,
                    new_chat.last_activity_at,
                ],
            )?;
            Ok(archived)
        })
    }

    pub fn get_bot_chat(&self, id: &str) -> Result<Option<BotChatRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, kind, title, session_id, is_active,
                        reload_soul_memory, created_at, last_activity_at, closed_at
                 FROM bot_chats WHERE id = ?1",
                params![id],
                row_to_bot_chat,
            )
            .optional()?)
    }

    pub fn list_bot_chats(
        &self,
        bot_slug: Option<&str>,
        include_closed: bool,
    ) -> Result<Vec<BotChatRecord>, StoreError> {
        let b = bot_slug.map(str::trim).filter(|s| !s.is_empty());
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, kind, title, session_id, is_active,
                    reload_soul_memory, created_at, last_activity_at, closed_at
             FROM bot_chats
             WHERE (?1 IS NULL OR bot_slug = ?1)
               AND (?2 = 1 OR is_active = 1)
             ORDER BY is_active DESC, last_activity_at DESC, id DESC",
        )?;
        let rows = stmt.query_map(
            params![b, if include_closed { 1i64 } else { 0i64 }],
            row_to_bot_chat,
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn set_bot_chat_active(
        &self,
        id: &str,
        active: bool,
    ) -> Result<Option<BotChatRecord>, StoreError> {
        let ts = now_iso();
        let closed_at = if active { None } else { Some(ts.clone()) };
        self.with_savepoint("sp_set_bot_chat_active", |conn| {
            let meta: Option<(String, String)> = conn
                .query_row(
                    "SELECT bot_slug, kind FROM bot_chats WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((bot_slug, kind)) = meta else {
                return Ok(None);
            };
            // M9: Atomically archive any other active Home Chat for this bot before reopening one.
            if active && kind == "home" {
                conn.execute(
                    "UPDATE bot_chats
                     SET is_active = 0, closed_at = COALESCE(closed_at, ?2), last_activity_at = ?2
                     WHERE bot_slug = ?1 AND kind = 'home' AND is_active = 1 AND id != ?3",
                    params![bot_slug, ts, id],
                )?;
            }
            conn.execute(
                "UPDATE bot_chats
                 SET is_active = ?2, closed_at = ?3, last_activity_at = ?4
                 WHERE id = ?1",
                params![id, if active { 1i64 } else { 0i64 }, closed_at, ts],
            )?;
            Ok(Some(()))
        })?
        .map(|_| self.get_bot_chat(id))
        .transpose()
        .map(Option::flatten)
    }

    // ---------- M11: Uncapped SQL COUNT(*) & full session list for topology ----------

    pub fn count_items_by_bot_and_state(
        &self,
        bot_slug: &str,
        state: ItemState,
    ) -> Result<usize, StoreError> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM items WHERE bot_slug = ?1 AND status = ?2",
            params![bot_slug, state.as_str()],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    pub fn count_active_peer_tokens(&self) -> Result<usize, StoreError> {
        let now = now_iso();
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM peer_acl_tokens
             WHERE revoked = 0 AND (expires_at IS NULL OR expires_at > ?1)",
            params![now],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    pub fn count_registered_repos(&self) -> Result<usize, StoreError> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM registered_repos", [], |r| r.get(0))?;
        Ok(n.max(0) as usize)
    }

    pub fn count_milestones(&self) -> Result<usize, StoreError> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM milestones", [], |r| r.get(0))?;
        Ok(n.max(0) as usize)
    }

    pub fn list_all_provider_sessions(&self) -> Result<Vec<ProviderSessionRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, provider, model, account_id, worktree_path, native_session_id,
                    state, turn_count, parent_session_id, compacted_summary, capabilities_json,
                    created_at, updated_at, stopped_at, live_preamble_delivered, parent_bot_slug
             FROM provider_sessions
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let st_s: String = row.get(7)?;
                Ok(ProviderSessionRecord {
                    id: row.get(0)?,
                    bot_slug: row.get(1)?,
                    provider: row.get(2)?,
                    model: row.get(3)?,
                    account_id: row.get(4)?,
                    worktree_path: row.get(5)?,
                    native_session_id: row.get(6)?,
                    state: ProviderSessionState::from_str(&st_s)
                        .unwrap_or(ProviderSessionState::Active),
                    turn_count: row.get::<_, i64>(8)?.max(0) as u32,
                    parent_session_id: row.get(9)?,
                    compacted_summary: row.get(10)?,
                    capabilities_json: row.get(11)?,
                    created_at: row.get(12)?,
                    updated_at: row.get(13)?,
                    stopped_at: row.get(14)?,
                    live_preamble_delivered: row.get::<_, i64>(15)? != 0,
                    parent_bot_slug: row.get(16)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ---------- registered_repos ----------

    pub fn insert_registered_repo(&self, rec: &RegisteredRepoRecord) -> Result<(), StoreError> {
        let res = self.conn.execute(
            "INSERT INTO registered_repos(id, path, name, default_branch, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![rec.id, rec.path, rec.name, rec.default_branch, rec.added_at],
        );
        match res {
            Ok(_) => Ok(()),
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(StoreError::InvalidArg(format!(
                    "repository '{}' is already registered",
                    rec.path
                )))
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn get_registered_repo(
        &self,
        id_or_path_or_name: &str,
    ) -> Result<Option<RegisteredRepoRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, path, name, default_branch, added_at
                 FROM registered_repos
                 WHERE id = ?1 OR path = ?1 OR name = ?1
                 LIMIT 1",
                params![id_or_path_or_name],
                row_to_registered_repo,
            )
            .optional()?)
    }

    pub fn list_registered_repos(&self) -> Result<Vec<RegisteredRepoRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path, name, default_branch, added_at
             FROM registered_repos ORDER BY added_at DESC, name ASC",
        )?;
        let rows = stmt.query_map([], row_to_registered_repo)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_registered_repo(&self, id_or_path_or_name: &str) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "DELETE FROM registered_repos WHERE id = ?1 OR path = ?1 OR name = ?1",
            params![id_or_path_or_name],
        )?;
        Ok(n > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BotHome, SCHEMA_VERSION};

    #[test]
    fn migrate_v5_v6_v9_v10_to_v11_lossless_and_idempotent() {
        let base =
            std::env::temp_dir().join(format!("jeo-w5b-mig-{}", crate::random_hex(6).unwrap()));
        std::fs::create_dir_all(&base).unwrap();

        for start_ver in [5i64, 6, 9, 10] {
            let sub = base.join(format!("v{start_ver}"));
            let home = BotHome::new(sub.clone());
            let db = home.open_db().unwrap();
            db.conn
                .execute(
                    "INSERT INTO bot_memories(id, bot_slug, source, content, tags_json, normalized_key, created_at)
                     VALUES (?1, 'sec', 'user', 'keep row', '[]', 'keep row', '2026-01-01T00:00:00Z')",
                    params![format!("mem_v{start_ver}")],
                )
                .unwrap();
            // Simulate older DB before v11
            db.conn
                .execute_batch(
                    "DROP TABLE IF EXISTS milestones;
                     DROP TABLE IF EXISTS milestone_links;
                     DROP TABLE IF EXISTS bot_connectors;
                     DROP TABLE IF EXISTS bot_skills;
                     DROP TABLE IF EXISTS bot_chats;
                     DROP TABLE IF EXISTS memory_file_hashes;
                     DROP TABLE IF EXISTS composio_connections;
                     DROP TABLE IF EXISTS registered_repos;",
                )
                .unwrap();
            db.conn
                .execute_batch(&format!("PRAGMA user_version = {start_ver};"))
                .unwrap();
            drop(db);

            let db2 = home.open_db().unwrap();
            let v: i64 = db2
                .conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(v, SCHEMA_VERSION);
            let integ: String = db2
                .conn
                .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(integ, "ok");
            let kept: i64 = db2
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM bot_memories WHERE id = ?1",
                    params![format!("mem_v{start_ver}")],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(kept, 1);
            assert!(table_has_column(&db2.conn, "orch_runs", "parent_bot_slug").unwrap());
            assert!(table_has_column(&db2.conn, "orch_tasks", "parent_bot_slug").unwrap());
            assert!(table_has_column(&db2.conn, "tasks", "parent_bot_slug").unwrap());
            assert!(table_has_column(&db2.conn, "managed_worktrees", "parent_bot_slug").unwrap());
            assert!(table_has_column(&db2.conn, "provider_sessions", "parent_bot_slug").unwrap());
            assert!(table_has_column(&db2.conn, "automations", "chat_target").unwrap());
            assert!(table_has_column(&db2.conn, "automations", "results_to").unwrap());
            drop(db2);

            // Idempotent 2nd open
            let db3 = home.open_db().unwrap();
            let v3: i64 = db3
                .conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(v3, SCHEMA_VERSION);
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
