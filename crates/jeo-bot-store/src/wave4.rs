//! Wave 4 additive SQLite v8 schema and CRUD operations for:
//! - `connector_bindings`
//! - `external_conversation_links`
//! - `connector_reply_outbox`
//! - `webhook_hooks`
//! - `webhook_calls`
//! - `bot_suggestions`
//! - `bot_home_chats`
//! - `bot_memory_ops_log`
//! - `bot_memory_history`
//!
//! Additive migration only: never alters or drops existing v5–v7 rows.

use crate::{now_iso, now_ms, table_exists, table_has_column, StateDb, StoreError};
use chrono::Utc;
use jeo_bot_policy::{
    can_grant_start, is_epoch_fresh, WebhookStartGrantDecision, MEMORY_OPS_LOG_MAX_ROWS,
};
use jeo_bot_types::{
    BotHomeChat, BotSuggestion, BotSuggestionStatus, ConnectorBinding, ConnectorKind,
    ConnectorReplyOutboxItem, ExternalConversationLink, LeaveThreadMessageRecord,
    LeaveThreadTurnRecord, LookAroundConfig, MemoryHistoryAuthor, MemoryHistoryRecord,
    MemoryOpsLogRow, OutboxStatus, WebhookAdapter, WebhookCallRecord, WebhookCallState,
    WebhookHookRecord, WebhookHookState,
};
use rusqlite::{params, OptionalExtension, Row};
use std::str::FromStr;

pub(crate) const SCHEMA_V8_SQL: &str = "
CREATE TABLE IF NOT EXISTS connector_bindings (
    id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    kind TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    display_name TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL DEFAULT 1,
    token_env TEXT,
    auth_mode TEXT NOT NULL DEFAULT 'env',
    members_json TEXT NOT NULL DEFAULT '[]',
    allowed_role_ids_json TEXT NOT NULL DEFAULT '[]',
    google_enabled INTEGER NOT NULL DEFAULT 0,
    mentions_known INTEGER NOT NULL DEFAULT 1,
    skill_bound INTEGER NOT NULL DEFAULT 0,
    config_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(bot_slug, kind, workspace_id)
);
CREATE INDEX IF NOT EXISTS idx_connector_bindings_bot_kind
    ON connector_bindings(bot_slug, kind);

CREATE TABLE IF NOT EXISTS external_conversation_links (
    source TEXT NOT NULL,
    external_id TEXT NOT NULL,
    session_id TEXT,
    bot_slug TEXT NOT NULL,
    account TEXT,
    muted INTEGER NOT NULL DEFAULT 0,
    leave_line TEXT,
    mirror INTEGER NOT NULL DEFAULT 0,
    mentions_known INTEGER NOT NULL DEFAULT 1,
    consecutive_bot_turns INTEGER NOT NULL DEFAULT 0,
    seen_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (source, external_id)
);
CREATE INDEX IF NOT EXISTS idx_ext_conv_links_bot
    ON external_conversation_links(bot_slug, source);

CREATE TABLE IF NOT EXISTS connector_reply_outbox (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    external_id TEXT NOT NULL,
    bot_slug TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    attempts INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 3,
    last_http_status INTEGER,
    last_error TEXT,
    next_retry_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_conn_outbox_status
    ON connector_reply_outbox(status, next_retry_at);

CREATE TABLE IF NOT EXISTS webhook_hooks (
    hook_id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    name TEXT NOT NULL,
    adapter TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'live',
    rev INTEGER NOT NULL DEFAULT 1,
    epoch INTEGER NOT NULL DEFAULT 1,
    key_generation INTEGER NOT NULL DEFAULT 1,
    previous_key_expires_at TEXT,
    rule_json TEXT NOT NULL DEFAULT '{}',
    hourly_cap INTEGER NOT NULL DEFAULT 200,
    refusal_burst_count INTEGER NOT NULL DEFAULT 0,
    last_notice TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_webhook_hooks_bot
    ON webhook_hooks(bot_slug, state);

CREATE TABLE IF NOT EXISTS webhook_calls (
    call_id TEXT PRIMARY KEY,
    hook_id TEXT NOT NULL REFERENCES webhook_hooks(hook_id) ON DELETE CASCADE,
    bot_slug TEXT NOT NULL,
    state TEXT NOT NULL,
    epoch INTEGER NOT NULL,
    run_id TEXT,
    subject TEXT,
    envelope_path TEXT,
    reason TEXT,
    delivery_key TEXT,
    received_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_webhook_calls_hook_time
    ON webhook_calls(hook_id, received_at DESC);
CREATE INDEX IF NOT EXISTS idx_webhook_calls_state_time
    ON webhook_calls(state, received_at DESC);

CREATE TABLE IF NOT EXISTS webhook_replay_dedup (
    hook_id TEXT NOT NULL,
    delivery_key TEXT NOT NULL,
    received_at_unix INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (hook_id, delivery_key)
);
CREATE INDEX IF NOT EXISTS idx_webhook_replay_dedup_ts
    ON webhook_replay_dedup(received_at_unix);

CREATE TABLE IF NOT EXISTS active_turn_journals (
    turn_id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    source TEXT NOT NULL,
    external_id TEXT NOT NULL,
    running INTEGER NOT NULL DEFAULT 1,
    messages_json TEXT NOT NULL DEFAULT '[]',
    started_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_active_turn_journals_thread
    ON active_turn_journals(bot_slug, source, external_id, running);

CREATE TABLE IF NOT EXISTS bot_suggestions (
    id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    source TEXT NOT NULL,
    title TEXT NOT NULL,
    why TEXT NOT NULL,
    ask TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_bot_suggestions_bot_status
    ON bot_suggestions(bot_slug, status, created_at DESC);

CREATE TABLE IF NOT EXISTS bot_home_chats (
    id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    person_id TEXT NOT NULL,
    title TEXT NOT NULL,
    is_active INTEGER NOT NULL DEFAULT 1,
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_bot_home_chats_bot_person
    ON bot_home_chats(bot_slug, person_id, is_active DESC, updated_at DESC);

CREATE TABLE IF NOT EXISTS bot_memory_ops_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    bot_slug TEXT NOT NULL,
    op TEXT NOT NULL,
    line_sha256 TEXT NOT NULL,
    normalized_fact TEXT NOT NULL,
    source TEXT NOT NULL,
    removed_at_ms INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_bot_memory_ops_log_bot
    ON bot_memory_ops_log(bot_slug, removed_at_ms DESC, id DESC);

CREATE TABLE IF NOT EXISTS bot_memory_history (
    id TEXT PRIMARY KEY,
    bot_slug TEXT NOT NULL,
    author TEXT NOT NULL,
    op TEXT NOT NULL,
    fact_text TEXT NOT NULL,
    undoable INTEGER NOT NULL DEFAULT 1,
    secret_redacted INTEGER NOT NULL DEFAULT 0,
    undone_at TEXT,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_bot_memory_history_bot
    ON bot_memory_history(bot_slug, created_at DESC);
";

fn map_connector_binding(row: &Row<'_>) -> rusqlite::Result<ConnectorBinding> {
    let kind_s: String = row.get(2)?;
    let members_j: String = row.get(8)?;
    let roles_j: String = row.get(9)?;
    Ok(ConnectorBinding {
        id: row.get(0)?,
        bot_slug: row.get(1)?,
        kind: ConnectorKind::from_str(&kind_s).unwrap_or(ConnectorKind::Webhook),
        workspace_id: row.get(3)?,
        display_name: row.get(4)?,
        enabled: row.get::<_, i64>(5)? != 0,
        token_env: row.get(6)?,
        auth_mode: row.get(7)?,
        members: serde_json::from_str(&members_j).unwrap_or_default(),
        allowed_role_ids: serde_json::from_str(&roles_j).unwrap_or_default(),
        google_enabled: row.get::<_, i64>(10)? != 0,
        mentions_known: row.get::<_, i64>(11)? != 0,
        skill_bound: row.get::<_, i64>(12)? != 0,
        config_json: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}

fn map_ext_link(row: &Row<'_>) -> rusqlite::Result<ExternalConversationLink> {
    Ok(ExternalConversationLink {
        source: row.get(0)?,
        external_id: row.get(1)?,
        session_id: row.get(2)?,
        bot_slug: row.get(3)?,
        account: row.get(4)?,
        muted: row.get::<_, i64>(5)? != 0,
        leave_line: row.get(6)?,
        mirror: row.get::<_, i64>(7)? != 0,
        mentions_known: row.get::<_, i64>(8)? != 0,
        consecutive_bot_turns: row.get::<_, i64>(9)?.max(0) as u32,
        seen_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn map_outbox(row: &Row<'_>) -> rusqlite::Result<ConnectorReplyOutboxItem> {
    let status_s: String = row.get(5)?;
    Ok(ConnectorReplyOutboxItem {
        id: row.get(0)?,
        source: row.get(1)?,
        external_id: row.get(2)?,
        bot_slug: row.get(3)?,
        payload_json: row.get(4)?,
        status: OutboxStatus::from_str(&status_s).unwrap_or(OutboxStatus::Pending),
        attempts: row.get::<_, i64>(6)?.max(0) as u32,
        max_attempts: row.get::<_, i64>(7)?.max(0) as u32,
        last_http_status: row.get::<_, Option<i64>>(8)?.map(|n| n as u16),
        last_error: row.get(9)?,
        next_retry_at: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn map_webhook_hook(row: &Row<'_>) -> rusqlite::Result<WebhookHookRecord> {
    let adapter_s: String = row.get(3)?;
    let state_s: String = row.get(4)?;
    Ok(WebhookHookRecord {
        hook_id: row.get(0)?,
        bot_slug: row.get(1)?,
        name: row.get(2)?,
        adapter: WebhookAdapter::from_str(&adapter_s).unwrap_or(WebhookAdapter::Standard),
        state: WebhookHookState::from_str(&state_s).unwrap_or(WebhookHookState::Live),
        rev: row.get::<_, i64>(5)?.max(0) as u64,
        epoch: row.get::<_, i64>(6)?.max(0) as u64,
        key_generation: row.get::<_, i64>(7)?.max(0) as u64,
        previous_key_expires_at: row.get(8)?,
        rule_json: row.get(9)?,
        hourly_cap: row.get::<_, i64>(10)?.max(0) as u32,
        refusal_burst_count: row.get::<_, i64>(11)?.max(0) as u32,
        last_notice: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn map_webhook_call(row: &Row<'_>) -> rusqlite::Result<WebhookCallRecord> {
    let state_s: String = row.get(3)?;
    Ok(WebhookCallRecord {
        call_id: row.get(0)?,
        hook_id: row.get(1)?,
        bot_slug: row.get(2)?,
        state: WebhookCallState::from_str(&state_s).unwrap_or(WebhookCallState::Received),
        epoch: row.get::<_, i64>(4)?.max(0) as u64,
        run_id: row.get(5)?,
        subject: row.get(6)?,
        envelope_path: row.get(7)?,
        reason: row.get(8)?,
        received_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn map_suggestion(row: &Row<'_>) -> rusqlite::Result<BotSuggestion> {
    let st_s: String = row.get(6)?;
    Ok(BotSuggestion {
        id: row.get(0)?,
        bot_slug: row.get(1)?,
        source: row.get(2)?,
        title: row.get(3)?,
        why: row.get(4)?,
        ask: row.get(5)?,
        status: BotSuggestionStatus::from_str(&st_s).unwrap_or(BotSuggestionStatus::Pending),
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn map_home_chat(row: &Row<'_>) -> rusqlite::Result<BotHomeChat> {
    Ok(BotHomeChat {
        id: row.get(0)?,
        bot_slug: row.get(1)?,
        person_id: row.get(2)?,
        title: row.get(3)?,
        is_active: row.get::<_, i64>(4)? != 0,
        created_by: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn map_mem_ops_log(row: &Row<'_>) -> rusqlite::Result<MemoryOpsLogRow> {
    Ok(MemoryOpsLogRow {
        id: row.get::<_, i64>(0)?.max(0) as u64,
        bot_slug: row.get(1)?,
        op: row.get(2)?,
        line_sha256: row.get(3)?,
        normalized_fact: row.get(4)?,
        source: row.get(5)?,
        removed_at_ms: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn map_mem_history(row: &Row<'_>) -> rusqlite::Result<MemoryHistoryRecord> {
    let author_s: String = row.get(2)?;
    Ok(MemoryHistoryRecord {
        id: row.get(0)?,
        bot_slug: row.get(1)?,
        author: MemoryHistoryAuthor::from_str(&author_s).unwrap_or(MemoryHistoryAuthor::Owner),
        op: row.get(3)?,
        fact_text: row.get(4)?,
        undoable: row.get::<_, i64>(5)? != 0,
        secret_redacted: row.get::<_, i64>(6)? != 0,
        undone_at: row.get(7)?,
        expires_at: row.get(8)?,
        created_at: row.get(9)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AtomicWebhookAdmitOutcome {
    Started { hook_epoch: u64, hourly_cap: u32 },
    WaitingCapacity { hook_epoch: u64, hourly_cap: u32 },
    Duplicate,
    HookNotFound,
    HookDeleted,
    HookPaused,
    StaleEpoch { current_epoch: u64 },
}

impl StateDb {
    /// Gated behind persistent `state_meta` marker `'wave4_v8_enhancements_v1' = '1'` so
    /// subsequent DB opens do a single read-only PK lookup with zero write transactions (N11).
    pub(crate) fn ensure_v8_enhancements(&self) -> Result<(), StoreError> {
        let already_done = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = 'wave4_v8_enhancements_v1'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .is_some_and(|v| v == "1");
        if already_done {
            return Ok(());
        }
        self.with_savepoint("sp_ensure_v8_enhancements", |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS state_meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );",
            )?;
            let inner_done = conn
                .query_row(
                    "SELECT value FROM state_meta WHERE key = 'wave4_v8_enhancements_v1'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .is_some_and(|v| v == "1");
            if inner_done {
                return Ok(());
            }
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS webhook_replay_dedup (
                    hook_id TEXT NOT NULL,
                    delivery_key TEXT NOT NULL,
                    received_at_unix INTEGER NOT NULL,
                    created_at TEXT NOT NULL,
                    PRIMARY KEY (hook_id, delivery_key)
                );
                CREATE INDEX IF NOT EXISTS idx_webhook_replay_dedup_ts
                    ON webhook_replay_dedup(received_at_unix);
                CREATE TABLE IF NOT EXISTS active_turn_journals (
                    turn_id TEXT PRIMARY KEY,
                    bot_slug TEXT NOT NULL,
                    source TEXT NOT NULL,
                    external_id TEXT NOT NULL,
                    running INTEGER NOT NULL DEFAULT 1,
                    messages_json TEXT NOT NULL DEFAULT '[]',
                    started_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_active_turn_journals_thread
                    ON active_turn_journals(bot_slug, source, external_id, running);",
            )?;
            if table_exists(conn, "webhook_calls")?
                && !table_has_column(conn, "webhook_calls", "delivery_key")?
            {
                conn.execute_batch("ALTER TABLE webhook_calls ADD COLUMN delivery_key TEXT;")?;
            }
            if table_exists(conn, "agent_mail")?
                && !table_has_column(conn, "agent_mail", "chat_id")?
            {
                conn.execute_batch("ALTER TABLE agent_mail ADD COLUMN chat_id TEXT;")?;
            }
            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at)
                 VALUES ('wave4_v8_enhancements_v1', '1', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = '1', updated_at = excluded.updated_at",
                params![now_iso()],
            )?;
            Ok(())
        })
    }

    /// Pass 3 additive v8 enhancements gated behind `'wave4_v8_enhancements_v2' = '1'`
    /// so subsequent DB opens perform a single PK lookup with zero write transactions.
    pub(crate) fn ensure_v8_enhancements_v2(&self) -> Result<(), StoreError> {
        let already_done = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = 'wave4_v8_enhancements_v2'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .is_some_and(|v| v == "1");
        if already_done {
            return Ok(());
        }
        self.with_savepoint("sp_ensure_v8_enhancements_v2", |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS state_meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );",
            )?;
            let inner_done = conn
                .query_row(
                    "SELECT value FROM state_meta WHERE key = 'wave4_v8_enhancements_v2'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .is_some_and(|v| v == "1");
            if inner_done {
                return Ok(());
            }
            if table_exists(conn, "webhook_calls")?
                && !table_has_column(conn, "webhook_calls", "started_at")?
            {
                conn.execute_batch("ALTER TABLE webhook_calls ADD COLUMN started_at TEXT;")?;
            }
            if table_exists(conn, "webhook_calls")? {
                conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_webhook_calls_started_at
                        ON webhook_calls(hook_id, state, started_at);",
                )?;
            }
            if table_exists(conn, "connector_reply_outbox")? {
                conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_outbox_due
                        ON connector_reply_outbox(status, next_retry_at, created_at);",
                )?;
            }
            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at)
                 VALUES ('wave4_v8_enhancements_v2', '1', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = '1', updated_at = excluded.updated_at",
                params![now_iso()],
            )?;
            Ok(())
        })
    }

    // ------------------------------------------------------------------
    // Connectors, ExternalConversationLink & Outbox
    // ------------------------------------------------------------------

    pub fn upsert_connector_binding(&self, rec: &ConnectorBinding) -> Result<(), StoreError> {
        let members_j = serde_json::to_string(&rec.members)?;
        let roles_j = serde_json::to_string(&rec.allowed_role_ids)?;
        self.with_savepoint("sp_upsert_conn_binding", |conn| {
            conn.execute(
                "INSERT INTO connector_bindings(
                    id, bot_slug, kind, workspace_id, display_name, enabled, token_env,
                    auth_mode, members_json, allowed_role_ids_json, google_enabled,
                    mentions_known, skill_bound, config_json, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                ON CONFLICT(bot_slug, kind, workspace_id) DO UPDATE SET
                    display_name = excluded.display_name,
                    enabled = excluded.enabled,
                    token_env = excluded.token_env,
                    auth_mode = excluded.auth_mode,
                    members_json = excluded.members_json,
                    allowed_role_ids_json = excluded.allowed_role_ids_json,
                    google_enabled = excluded.google_enabled,
                    mentions_known = excluded.mentions_known,
                    skill_bound = excluded.skill_bound,
                    config_json = excluded.config_json,
                    updated_at = excluded.updated_at",
                params![
                    rec.id,
                    rec.bot_slug,
                    rec.kind.as_str(),
                    rec.workspace_id,
                    rec.display_name,
                    i64::from(rec.enabled),
                    rec.token_env,
                    rec.auth_mode,
                    members_j,
                    roles_j,
                    i64::from(rec.google_enabled),
                    i64::from(rec.mentions_known),
                    i64::from(rec.skill_bound),
                    rec.config_json,
                    rec.created_at,
                    rec.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn list_connector_bindings(
        &self,
        bot_slug: Option<&str>,
        kind: Option<ConnectorKind>,
    ) -> Result<Vec<ConnectorBinding>, StoreError> {
        let kind_s = kind.map(|k| k.as_str());
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, kind, workspace_id, display_name, enabled, token_env,
                    auth_mode, members_json, allowed_role_ids_json, google_enabled,
                    mentions_known, skill_bound, config_json, created_at, updated_at
             FROM connector_bindings
             WHERE (?1 IS NULL OR bot_slug = ?1)
               AND (?2 IS NULL OR kind = ?2)
             ORDER BY bot_slug ASC, kind ASC, workspace_id ASC",
        )?;
        let rows = stmt
            .query_map(params![bot_slug, kind_s], map_connector_binding)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_connector_binding(
        &self,
        bot_slug: &str,
        kind: ConnectorKind,
        workspace_id: &str,
    ) -> Result<Option<ConnectorBinding>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, kind, workspace_id, display_name, enabled, token_env,
                        auth_mode, members_json, allowed_role_ids_json, google_enabled,
                        mentions_known, skill_bound, config_json, created_at, updated_at
                 FROM connector_bindings
                 WHERE bot_slug = ?1 AND kind = ?2 AND workspace_id = ?3",
                params![bot_slug, kind.as_str(), workspace_id],
                map_connector_binding,
            )
            .optional()?)
    }

    pub fn delete_connector_binding(
        &self,
        bot_slug: &str,
        kind: ConnectorKind,
        workspace_id: &str,
    ) -> Result<bool, StoreError> {
        self.with_savepoint("sp_del_conn_binding", |conn| {
            let changed = conn.execute(
                "DELETE FROM connector_bindings WHERE bot_slug = ?1 AND kind = ?2 AND workspace_id = ?3",
                params![bot_slug, kind.as_str(), workspace_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn upsert_external_conversation_link(
        &self,
        link: &ExternalConversationLink,
    ) -> Result<(), StoreError> {
        self.with_savepoint("sp_upsert_ext_link", |conn| {
            conn.execute(
                "INSERT INTO external_conversation_links(
                    source, external_id, session_id, bot_slug, account, muted, leave_line,
                    mirror, mentions_known, consecutive_bot_turns, seen_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(source, external_id) DO UPDATE SET
                    session_id = COALESCE(excluded.session_id, external_conversation_links.session_id),
                    bot_slug = excluded.bot_slug,
                    account = COALESCE(excluded.account, external_conversation_links.account),
                    muted = excluded.muted,
                    leave_line = excluded.leave_line,
                    mirror = excluded.mirror,
                    mentions_known = excluded.mentions_known,
                    consecutive_bot_turns = excluded.consecutive_bot_turns,
                    seen_at = excluded.seen_at,
                    updated_at = excluded.updated_at",
                params![
                    link.source,
                    link.external_id,
                    link.session_id,
                    link.bot_slug,
                    link.account,
                    i64::from(link.muted),
                    link.leave_line,
                    i64::from(link.mirror),
                    i64::from(link.mentions_known),
                    i64::from(link.consecutive_bot_turns),
                    link.seen_at,
                    link.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_external_conversation_link(
        &self,
        source: &str,
        external_id: &str,
    ) -> Result<Option<ExternalConversationLink>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT source, external_id, session_id, bot_slug, account, muted, leave_line,
                        mirror, mentions_known, consecutive_bot_turns, seen_at, updated_at
                 FROM external_conversation_links
                 WHERE source = ?1 AND external_id = ?2",
                params![source, external_id],
                map_ext_link,
            )
            .optional()?)
    }

    pub fn set_external_conversation_muted_atomic(
        &self,
        source: &str,
        external_id: &str,
        muted: bool,
        leave_line: Option<&str>,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_set_ext_mute", |conn| {
            let changed = conn.execute(
                "UPDATE external_conversation_links
                 SET muted = ?1, leave_line = ?2, updated_at = ?3
                 WHERE source = ?4 AND external_id = ?5",
                params![i64::from(muted), leave_line, ts, source, external_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn enqueue_connector_reply_outbox(
        &self,
        item: &ConnectorReplyOutboxItem,
    ) -> Result<(), StoreError> {
        self.with_savepoint("sp_enq_outbox", |conn| {
            conn.execute(
                "INSERT INTO connector_reply_outbox(
                    id, source, external_id, bot_slug, payload_json, status, attempts,
                    max_attempts, last_http_status, last_error, next_retry_at, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    item.id,
                    item.source,
                    item.external_id,
                    item.bot_slug,
                    item.payload_json,
                    item.status.as_str(),
                    i64::from(item.attempts),
                    i64::from(item.max_attempts),
                    item.last_http_status.map(i64::from),
                    item.last_error,
                    item.next_retry_at,
                    item.created_at,
                    item.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn list_connector_reply_outbox(
        &self,
        status: Option<OutboxStatus>,
        limit: usize,
    ) -> Result<Vec<ConnectorReplyOutboxItem>, StoreError> {
        let st_s = status.map(|s| s.as_str());
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, source, external_id, bot_slug, payload_json, status, attempts,
                    max_attempts, last_http_status, last_error, next_retry_at, created_at, updated_at
             FROM connector_reply_outbox
             WHERE (?1 IS NULL OR status = ?1)
             ORDER BY created_at ASC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![st_s, cap], map_outbox)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_connector_reply_outbox_by_id(
        &self,
        id: &str,
    ) -> Result<Option<ConnectorReplyOutboxItem>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, source, external_id, bot_slug, payload_json, status, attempts,
                        max_attempts, last_http_status, last_error, next_retry_at, created_at, updated_at
                 FROM connector_reply_outbox
                 WHERE id = ?1",
                params![id],
                map_outbox,
            )
            .optional()?)
    }

    /// Lists deliverable outbox rows (`pending`/`queued` and `next_retry_at <= now_iso_s`),
    /// reclaiming any stale `'sending'` rows older than `stale_sending_cutoff_iso` first (H-N3, M-N2, M-N3).
    pub fn list_due_connector_reply_outbox(
        &self,
        now_iso_s: &str,
        stale_sending_cutoff_iso: &str,
        limit: usize,
    ) -> Result<Vec<ConnectorReplyOutboxItem>, StoreError> {
        let has_stale_sending: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM connector_reply_outbox
                    WHERE status = 'sending' AND updated_at <= ?1
                )",
                params![stale_sending_cutoff_iso],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;
        if has_stale_sending {
            let ts = now_iso();
            self.with_savepoint("sp_reclaim_outbox", |conn| {
                conn.execute(
                    "UPDATE connector_reply_outbox
                     SET status = 'pending', updated_at = ?1
                     WHERE status = 'sending' AND updated_at <= ?2",
                    params![ts, stale_sending_cutoff_iso],
                )?;
                Ok(())
            })?;
        }
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, source, external_id, bot_slug, payload_json, status, attempts,
                    max_attempts, last_http_status, last_error, next_retry_at, created_at, updated_at
             FROM connector_reply_outbox
             WHERE status IN ('pending', 'queued')
               AND (next_retry_at IS NULL OR next_retry_at = '' OR next_retry_at <= ?1)
             ORDER BY created_at ASC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![now_iso_s, cap], map_outbox)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Atomically claims an outbox row (`sending`) before performing outbound HTTP delivery (M-N2).
    pub fn try_claim_outbox_item(
        &self,
        id: &str,
        stale_sending_cutoff_iso: &str,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_claim_outbox", |conn| {
            let changed = conn.execute(
                "UPDATE connector_reply_outbox
                 SET status = 'sending', updated_at = ?2
                 WHERE id = ?1
                   AND (status IN ('pending', 'queued')
                        OR (status = 'sending' AND updated_at <= ?3))",
                params![id, ts, stale_sending_cutoff_iso],
            )?;
            Ok(changed > 0)
        })
    }

    /// Defers a row without burning an HTTP attempt so missing credentials never starve the queue (M-N3).
    pub fn defer_outbox_item(
        &self,
        id: &str,
        next_retry_at: &str,
        reason: &str,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_defer_outbox", |conn| {
            let changed = conn.execute(
                "UPDATE connector_reply_outbox
                 SET status = 'pending', next_retry_at = ?2, last_error = ?3, updated_at = ?4
                 WHERE id = ?1",
                params![id, next_retry_at, reason, ts],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn update_outbox_delivery(
        &self,
        id: &str,
        status: OutboxStatus,
        attempts: u32,
        http_status: Option<u16>,
        last_error: Option<&str>,
        next_retry_at: &str,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_outbox", |conn| {
            let changed = conn.execute(
                "UPDATE connector_reply_outbox
                 SET status = ?1, attempts = ?2, last_http_status = ?3, last_error = ?4,
                     next_retry_at = ?5, updated_at = ?6
                 WHERE id = ?7",
                params![
                    status.as_str(),
                    i64::from(attempts),
                    http_status.map(i64::from),
                    last_error,
                    next_retry_at,
                    ts,
                    id,
                ],
            )?;
            Ok(changed > 0)
        })
    }

    // ------------------------------------------------------------------
    // Webhooks Ledger
    // ------------------------------------------------------------------

    pub fn insert_webhook_hook(&self, hook: &WebhookHookRecord) -> Result<(), StoreError> {
        self.with_savepoint("sp_ins_wh_hook", |conn| {
            conn.execute(
                "INSERT INTO webhook_hooks(
                    hook_id, bot_slug, name, adapter, state, rev, epoch, key_generation,
                    previous_key_expires_at, rule_json, hourly_cap, refusal_burst_count,
                    last_notice, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    hook.hook_id,
                    hook.bot_slug,
                    hook.name,
                    hook.adapter.as_str(),
                    hook.state.as_str(),
                    hook.rev as i64,
                    hook.epoch as i64,
                    hook.key_generation as i64,
                    hook.previous_key_expires_at,
                    hook.rule_json,
                    i64::from(hook.hourly_cap),
                    i64::from(hook.refusal_burst_count),
                    hook.last_notice,
                    hook.created_at,
                    hook.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_webhook_hook(&self, hook_id: &str) -> Result<Option<WebhookHookRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT hook_id, bot_slug, name, adapter, state, rev, epoch, key_generation,
                        previous_key_expires_at, rule_json, hourly_cap, refusal_burst_count,
                        last_notice, created_at, updated_at
                 FROM webhook_hooks WHERE hook_id = ?1",
                params![hook_id],
                map_webhook_hook,
            )
            .optional()?)
    }

    pub fn list_webhook_hooks(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<WebhookHookRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT hook_id, bot_slug, name, adapter, state, rev, epoch, key_generation,
                    previous_key_expires_at, rule_json, hourly_cap, refusal_burst_count,
                    last_notice, created_at, updated_at
             FROM webhook_hooks
             WHERE (?1 IS NULL OR bot_slug = ?1) AND state != 'deleted'
             ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map(params![bot_slug], map_webhook_hook)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn update_webhook_hook(&self, hook: &WebhookHookRecord) -> Result<(), StoreError> {
        self.with_savepoint("sp_upd_wh_hook", |conn| {
            conn.execute(
                "UPDATE webhook_hooks
                 SET name = ?1, state = ?2, rev = ?3, epoch = ?4, key_generation = ?5,
                     previous_key_expires_at = ?6, rule_json = ?7, hourly_cap = ?8,
                     refusal_burst_count = ?9, last_notice = ?10, updated_at = ?11
                 WHERE hook_id = ?12",
                params![
                    hook.name,
                    hook.state.as_str(),
                    hook.rev as i64,
                    hook.epoch as i64,
                    hook.key_generation as i64,
                    hook.previous_key_expires_at,
                    hook.rule_json,
                    i64::from(hook.hourly_cap),
                    i64::from(hook.refusal_burst_count),
                    hook.last_notice,
                    hook.updated_at,
                    hook.hook_id,
                ],
            )?;
            Ok(())
        })
    }

    /// Targeted column update for bad-signature refusal burst: NEVER touches `state`,
    /// `epoch`, `rule_json`, `rev`, or `key_generation` (H2).
    pub fn record_webhook_refusal_burst(
        &self,
        hook_id: &str,
        threshold: u32,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_wh_refusal_burst", |conn| {
            let changed = conn.execute(
                "UPDATE webhook_hooks
                 SET refusal_burst_count = refusal_burst_count + 1,
                     last_notice = CASE WHEN refusal_burst_count + 1 >= ?2 THEN 'refusal_burst' ELSE last_notice END,
                     updated_at = ?3
                 WHERE hook_id = ?1 AND state = 'live'",
                params![hook_id, i64::from(threshold), ts],
            )?;
            Ok(changed > 0)
        })
    }

    /// Targeted rule update incrementing `rev` without clobbering state/epoch/counters.
    pub fn update_webhook_hook_rule(
        &self,
        hook_id: &str,
        rule_json: &str,
    ) -> Result<Option<WebhookHookRecord>, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_wh_upd_rule", |conn| {
            let changed = conn.execute(
                "UPDATE webhook_hooks
                 SET rev = rev + 1, rule_json = ?2, updated_at = ?3
                 WHERE hook_id = ?1 AND state != 'deleted'",
                params![hook_id, rule_json, ts],
            )?;
            if changed == 0 {
                return Ok(None);
            }
            conn.query_row(
                "SELECT hook_id, bot_slug, name, adapter, state, rev, epoch, key_generation,
                        previous_key_expires_at, rule_json, hourly_cap, refusal_burst_count,
                        last_notice, created_at, updated_at
                 FROM webhook_hooks WHERE hook_id = ?1",
                params![hook_id],
                map_webhook_hook,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    /// Targeted key rotation update advancing `key_generation` (and `epoch` on `--stop-now`).
    pub fn update_webhook_hook_rotation(
        &self,
        hook_id: &str,
        bump_epoch: bool,
        previous_key_expires_at: Option<&str>,
    ) -> Result<Option<WebhookHookRecord>, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_wh_upd_rot", |conn| {
            let changed = conn.execute(
                "UPDATE webhook_hooks
                 SET key_generation = key_generation + 1,
                     epoch = epoch + CASE WHEN ?2 = 1 THEN 1 ELSE 0 END,
                     previous_key_expires_at = ?3,
                     updated_at = ?4
                 WHERE hook_id = ?1 AND state != 'deleted'",
                params![hook_id, i64::from(bump_epoch), previous_key_expires_at, ts],
            )?;
            if changed == 0 {
                return Ok(None);
            }
            if bump_epoch {
                conn.execute(
                    "UPDATE webhook_calls
                     SET state = 'cancelled', reason = 'stale_epoch', updated_at = ?2
                     WHERE hook_id = ?1
                       AND state = 'waiting_capacity'
                       AND epoch < (SELECT epoch FROM webhook_hooks WHERE hook_id = ?1)",
                    params![hook_id, ts],
                )?;
            }
            conn.query_row(
                "SELECT hook_id, bot_slug, name, adapter, state, rev, epoch, key_generation,
                        previous_key_expires_at, rule_json, hourly_cap, refusal_burst_count,
                        last_notice, created_at, updated_at
                 FROM webhook_hooks WHERE hook_id = ?1",
                params![hook_id],
                map_webhook_hook,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    /// Targeted state transition update (M-N5: keeps `epoch` unchanged on pause/resume,
    /// bumps `epoch` only on `Deleted`; M-N9: rejects transitions on already-deleted hooks).
    pub fn update_webhook_hook_state(
        &self,
        hook_id: &str,
        next: WebhookHookState,
    ) -> Result<Option<WebhookHookRecord>, StoreError> {
        let ts = now_iso();
        let bump_epoch = matches!(next, WebhookHookState::Deleted);
        self.with_savepoint("sp_wh_upd_state", |conn| {
            let changed = conn.execute(
                "UPDATE webhook_hooks
                 SET state = ?2,
                     epoch = epoch + CASE WHEN ?3 = 1 THEN 1 ELSE 0 END,
                     updated_at = ?4
                 WHERE hook_id = ?1 AND state != 'deleted'",
                params![hook_id, next.as_str(), i64::from(bump_epoch), ts],
            )?;
            if changed == 0 {
                return Ok(None);
            }
            if next == WebhookHookState::Deleted {
                conn.execute(
                    "UPDATE webhook_calls
                     SET state = 'cancelled', reason = 'hook_deleted', updated_at = ?2
                     WHERE hook_id = ?1 AND state = 'waiting_capacity'",
                    params![hook_id, ts],
                )?;
            }
            conn.query_row(
                "SELECT hook_id, bot_slug, name, adapter, state, rev, epoch, key_generation,
                        previous_key_expires_at, rule_json, hourly_cap, refusal_burst_count,
                        last_notice, created_at, updated_at
                 FROM webhook_hooks WHERE hook_id = ?1",
                params![hook_id],
                map_webhook_hook,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    /// Atomically deduplicates replay keys (M-N10), checks live state & epoch, checks
    /// rolling-hour/daily caps by start time (M-N4, excluding `waiting_capacity`),
    /// inserts `webhook_calls`, and updates counter columns only inside `BEGIN IMMEDIATE`.
    #[allow(clippy::too_many_arguments)]
    pub fn atomic_admit_webhook_call(
        &self,
        call_id: &str,
        hook_id: &str,
        bot_slug: &str,
        delivery_epoch: u64,
        replay_keys: &[String],
        subject: Option<&str>,
        now_unix_secs: i64,
        hour_ago_iso: &str,
        day_ago_iso: &str,
    ) -> Result<AtomicWebhookAdmitOutcome, StoreError> {
        let ts = now_iso();
        let prune_before = now_unix_secs.saturating_sub(7 * 24 * 3600);
        let primary_key = replay_keys.first().map(String::as_str).unwrap_or("");
        self.with_savepoint("sp_wh_atomic_admit", |conn| {
            let hook_row: Option<(String, i64, i64)> = conn
                .query_row(
                    "SELECT state, epoch, hourly_cap FROM webhook_hooks WHERE hook_id = ?1",
                    params![hook_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((state_s, epoch_i, cap_i)) = hook_row else {
                return Ok(AtomicWebhookAdmitOutcome::HookNotFound);
            };
            let hook_state = WebhookHookState::from_str(&state_s).unwrap_or(WebhookHookState::Live);
            let hook_epoch = epoch_i.max(0) as u64;
            let hourly_cap = cap_i.max(0) as u32;
            if hook_state == WebhookHookState::Deleted {
                return Ok(AtomicWebhookAdmitOutcome::HookDeleted);
            }
            if hook_state == WebhookHookState::Paused {
                return Ok(AtomicWebhookAdmitOutcome::HookPaused);
            }
            if !is_epoch_fresh(delivery_epoch, hook_epoch) {
                return Ok(AtomicWebhookAdmitOutcome::StaleEpoch {
                    current_epoch: hook_epoch,
                });
            }

            // Replay dedup check + insert across all replay keys (vendor ID + signed-material fingerprint)
            let _ = conn.execute(
                "DELETE FROM webhook_replay_dedup WHERE received_at_unix < ?1",
                params![prune_before],
            );
            for key in replay_keys {
                if key.is_empty() {
                    continue;
                }
                let exists: i64 = conn.query_row(
                    "SELECT EXISTS(
                        SELECT 1 FROM webhook_replay_dedup
                        WHERE hook_id = ?1 AND delivery_key = ?2
                    )",
                    params![hook_id, key],
                    |r| r.get(0),
                )?;
                if exists != 0 {
                    return Ok(AtomicWebhookAdmitOutcome::Duplicate);
                }
            }
            for key in replay_keys {
                if key.is_empty() {
                    continue;
                }
                conn.execute(
                    "INSERT OR IGNORE INTO webhook_replay_dedup(hook_id, delivery_key, received_at_unix, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![hook_id, key, now_unix_secs, ts],
                )?;
            }

            let hook_hour: i64 = conn.query_row(
                "SELECT COUNT(*) FROM webhook_calls
                 WHERE hook_id = ?1
                   AND COALESCE(started_at, updated_at, received_at) >= ?2
                   AND state IN ('started', 'completed', 'failed', 'unverifiable')",
                params![hook_id, hour_ago_iso],
                |r| r.get(0),
            )?;
            let acct_hour: i64 = conn.query_row(
                "SELECT COUNT(*) FROM webhook_calls
                 WHERE COALESCE(started_at, updated_at, received_at) >= ?1
                   AND state IN ('started', 'completed', 'failed', 'unverifiable')",
                params![hour_ago_iso],
                |r| r.get(0),
            )?;
            let daily: i64 = conn.query_row(
                "SELECT COUNT(*) FROM webhook_calls
                 WHERE COALESCE(started_at, updated_at, received_at) >= ?1
                   AND state IN ('started', 'completed', 'failed', 'unverifiable')",
                params![day_ago_iso],
                |r| r.get(0),
            )?;

            let grant = can_grant_start(
                WebhookCallState::Delivered,
                delivery_epoch,
                hook_epoch,
                hook_hour.max(0) as u32,
                hourly_cap,
                acct_hour.max(0) as u32,
                daily.max(0) as u32,
            );
            match grant {
                WebhookStartGrantDecision::Allow => {
                    conn.execute(
                        "UPDATE webhook_hooks SET refusal_burst_count = 0, updated_at = ?2
                         WHERE hook_id = ?1 AND state = 'live'",
                        params![hook_id, ts],
                    )?;
                    conn.execute(
                        "INSERT INTO webhook_calls(
                            call_id, hook_id, bot_slug, state, epoch, run_id, subject,
                            envelope_path, reason, delivery_key, received_at, started_at, updated_at
                        ) VALUES (?1, ?2, ?3, 'started', ?4, NULL, ?5, NULL, 'started', ?6, ?7, ?7, ?7)",
                        params![
                            call_id,
                            hook_id,
                            bot_slug,
                            delivery_epoch as i64,
                            subject,
                            primary_key,
                            ts
                        ],
                    )?;
                    Ok(AtomicWebhookAdmitOutcome::Started {
                        hook_epoch,
                        hourly_cap,
                    })
                }
                WebhookStartGrantDecision::RejectCapReached => {
                    conn.execute(
                        "UPDATE webhook_hooks SET last_notice = 'cap_reached', updated_at = ?2
                         WHERE hook_id = ?1 AND state = 'live'",
                        params![hook_id, ts],
                    )?;
                    conn.execute(
                        "INSERT INTO webhook_calls(
                            call_id, hook_id, bot_slug, state, epoch, run_id, subject,
                            envelope_path, reason, delivery_key, received_at, started_at, updated_at
                        ) VALUES (?1, ?2, ?3, 'waiting_capacity', ?4, NULL, ?5, NULL, 'cap_reached', ?6, ?7, NULL, ?7)",
                        params![
                            call_id,
                            hook_id,
                            bot_slug,
                            delivery_epoch as i64,
                            subject,
                            primary_key,
                            ts
                        ],
                    )?;
                    Ok(AtomicWebhookAdmitOutcome::WaitingCapacity {
                        hook_epoch,
                        hourly_cap,
                    })
                }
                WebhookStartGrantDecision::RejectStaleEpoch => {
                    Ok(AtomicWebhookAdmitOutcome::StaleEpoch {
                        current_epoch: hook_epoch,
                    })
                }
                WebhookStartGrantDecision::RejectInvalidState => {
                    Ok(AtomicWebhookAdmitOutcome::HookPaused)
                }
            }
        })
    }

    /// Removes replay dedup keys when dispatch fails with 500 so legitimate vendor retries succeed (L-N1).
    pub fn delete_webhook_replay_keys(
        &self,
        hook_id: &str,
        replay_keys: &[String],
    ) -> Result<usize, StoreError> {
        self.with_savepoint("sp_del_wh_replay", |conn| {
            let mut deleted = 0usize;
            for key in replay_keys {
                if key.is_empty() {
                    continue;
                }
                deleted += conn.execute(
                    "DELETE FROM webhook_replay_dedup WHERE hook_id = ?1 AND delivery_key = ?2",
                    params![hook_id, key],
                )?;
            }
            Ok(deleted)
        })
    }

    /// Expires `waiting_capacity` calls whose epoch fell behind `hook.epoch`, whose hook is
    /// deleted, or that have waited longer than 24h (`day_ago_iso`) (M-N5).
    pub fn expire_stale_waiting_webhook_calls(
        &self,
        day_ago_iso: &str,
    ) -> Result<usize, StoreError> {
        let has_stale: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM webhook_calls wc
                    LEFT JOIN webhook_hooks wh ON wh.hook_id = wc.hook_id
                    WHERE wc.state = 'waiting_capacity'
                      AND (wh.hook_id IS NULL OR wh.state = 'deleted'
                           OR wc.epoch < wh.epoch
                           OR wc.received_at < ?1)
                )",
                params![day_ago_iso],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;
        if !has_stale {
            return Ok(0);
        }
        let ts = now_iso();
        self.with_savepoint("sp_exp_wh_waiting", |conn| {
            let stale_epoch = conn.execute(
                "UPDATE webhook_calls
                 SET state = 'cancelled', reason = 'stale_epoch', updated_at = ?1
                 WHERE state = 'waiting_capacity'
                   AND EXISTS(
                       SELECT 1 FROM webhook_hooks wh
                       WHERE wh.hook_id = webhook_calls.hook_id
                         AND (wh.state = 'deleted' OR webhook_calls.epoch < wh.epoch)
                   )",
                params![ts],
            )?;
            let missing_hook = conn.execute(
                "UPDATE webhook_calls
                 SET state = 'cancelled', reason = 'stale_epoch', updated_at = ?1
                 WHERE state = 'waiting_capacity'
                   AND NOT EXISTS(
                       SELECT 1 FROM webhook_hooks wh WHERE wh.hook_id = webhook_calls.hook_id
                   )",
                params![ts],
            )?;
            let expired_age = conn.execute(
                "UPDATE webhook_calls
                 SET state = 'cancelled', reason = 'expired_waiting_24h', updated_at = ?1
                 WHERE state = 'waiting_capacity' AND received_at < ?2",
                params![ts, day_ago_iso],
            )?;
            Ok(stale_epoch + missing_hook + expired_age)
        })
    }

    /// Lists orphaned `started` webhook calls that have no linked `run_id` past `cutoff_iso` (L-N2).
    pub fn list_orphaned_started_webhook_calls(
        &self,
        cutoff_iso: &str,
        limit: usize,
    ) -> Result<Vec<WebhookCallRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT call_id, hook_id, bot_slug, state, epoch, run_id, subject,
                    envelope_path, reason, received_at, updated_at
             FROM webhook_calls
             WHERE state = 'started'
               AND (run_id IS NULL OR run_id = '')
               AND COALESCE(started_at, updated_at, received_at) <= ?1
             ORDER BY received_at ASC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![cutoff_iso, cap], map_webhook_call)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn update_webhook_call_envelope_and_run(
        &self,
        call_id: &str,
        envelope_path: Option<&str>,
        run_id: Option<&str>,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_wh_call_meta", |conn| {
            let changed = conn.execute(
                "UPDATE webhook_calls
                 SET envelope_path = COALESCE(?2, envelope_path),
                     run_id = COALESCE(?3, run_id),
                     updated_at = ?4
                 WHERE call_id = ?1",
                params![call_id, envelope_path, run_id, ts],
            )?;
            Ok(changed > 0)
        })
    }

    /// H2: Records the actual routed target bot/state/reason for a shared Composio webhook call.
    pub fn update_webhook_call_routing(
        &self,
        call_id: &str,
        bot_slug: &str,
        state: WebhookCallState,
        reason: Option<&str>,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_wh_call_routing", |conn| {
            let changed = conn.execute(
                "UPDATE webhook_calls
                 SET bot_slug = ?2,
                     state = ?3,
                     reason = ?4,
                     updated_at = ?5
                 WHERE call_id = ?1",
                params![call_id, bot_slug, state.as_str(), reason, ts],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn list_webhook_calls_by_state(
        &self,
        state: WebhookCallState,
        limit: usize,
    ) -> Result<Vec<WebhookCallRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT call_id, hook_id, bot_slug, state, epoch, run_id, subject,
                    envelope_path, reason, received_at, updated_at
             FROM webhook_calls
             WHERE state = ?1
             ORDER BY received_at ASC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![state.as_str(), cap], map_webhook_call)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Atomically promotes a `waiting_capacity` call to `started` when capacity & epoch permit.
    pub fn try_claim_waiting_webhook_call(
        &self,
        call_id: &str,
        hour_ago_iso: &str,
        day_ago_iso: &str,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_wh_claim_waiting", |conn| {
            let row: Option<(String, String, i64)> = conn
                .query_row(
                    "SELECT hook_id, state, epoch FROM webhook_calls WHERE call_id = ?1",
                    params![call_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((hook_id, cstate_s, cepoch_i)) = row else {
                return Ok(false);
            };
            let cstate =
                WebhookCallState::from_str(&cstate_s).unwrap_or(WebhookCallState::WaitingCapacity);
            if cstate != WebhookCallState::WaitingCapacity {
                return Ok(false);
            }
            let hook_row: Option<(String, i64, i64)> = conn
                .query_row(
                    "SELECT state, epoch, hourly_cap FROM webhook_hooks WHERE hook_id = ?1",
                    params![hook_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((hstate_s, hepoch_i, hcap_i)) = hook_row else {
                return Ok(false);
            };
            if hstate_s == "deleted" || (cepoch_i.max(0) as u64) < (hepoch_i.max(0) as u64) {
                conn.execute(
                    "UPDATE webhook_calls SET state = 'cancelled', reason = 'stale_epoch', updated_at = ?2
                     WHERE call_id = ?1 AND state = 'waiting_capacity'",
                    params![call_id, ts],
                )?;
                return Ok(false);
            }
            if hstate_s != "live" {
                return Ok(false);
            }
            let hook_hour: i64 = conn.query_row(
                "SELECT COUNT(*) FROM webhook_calls
                 WHERE hook_id = ?1
                   AND COALESCE(started_at, updated_at, received_at) >= ?2
                   AND state IN ('started', 'completed', 'failed', 'unverifiable')",
                params![hook_id, hour_ago_iso],
                |r| r.get(0),
            )?;
            let acct_hour: i64 = conn.query_row(
                "SELECT COUNT(*) FROM webhook_calls
                 WHERE COALESCE(started_at, updated_at, received_at) >= ?1
                   AND state IN ('started', 'completed', 'failed', 'unverifiable')",
                params![hour_ago_iso],
                |r| r.get(0),
            )?;
            let daily: i64 = conn.query_row(
                "SELECT COUNT(*) FROM webhook_calls
                 WHERE COALESCE(started_at, updated_at, received_at) >= ?1
                   AND state IN ('started', 'completed', 'failed', 'unverifiable')",
                params![day_ago_iso],
                |r| r.get(0),
            )?;
            let grant = can_grant_start(
                cstate,
                cepoch_i.max(0) as u64,
                hepoch_i.max(0) as u64,
                hook_hour.max(0) as u32,
                hcap_i.max(0) as u32,
                acct_hour.max(0) as u32,
                daily.max(0) as u32,
            );
            if grant != WebhookStartGrantDecision::Allow {
                return Ok(false);
            }
            let changed = conn.execute(
                "UPDATE webhook_calls
                 SET state = 'started', started_at = ?2, reason = 'started_after_wait', updated_at = ?2
                 WHERE call_id = ?1 AND state = 'waiting_capacity'",
                params![call_id, ts],
            )?;
            Ok(changed > 0)
        })
    }

    // ------------------------------------------------------------------
    // Active Turn Journals (server-authoritative leave-thread)
    // ------------------------------------------------------------------

    pub fn upsert_active_turn_journal(
        &self,
        bot_slug: &str,
        rec: &LeaveThreadTurnRecord,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        let messages_j = serde_json::to_string(&rec.messages)?;
        self.with_savepoint("sp_upsert_turn_journal", |conn| {
            conn.execute(
                "INSERT INTO active_turn_journals(
                    turn_id, bot_slug, source, external_id, running, messages_json, started_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
                ON CONFLICT(turn_id) DO UPDATE SET
                    bot_slug = excluded.bot_slug,
                    source = excluded.source,
                    external_id = excluded.external_id,
                    running = excluded.running,
                    messages_json = excluded.messages_json,
                    updated_at = excluded.updated_at",
                params![
                    rec.turn_id,
                    bot_slug,
                    rec.source,
                    rec.external_id,
                    i64::from(rec.running),
                    messages_j,
                    ts,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_active_turn_journal(
        &self,
        bot_slug: &str,
        source: &str,
        external_id: &str,
        min_updated_at_iso: &str,
    ) -> Result<Option<LeaveThreadTurnRecord>, StoreError> {
        let has_expired: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM active_turn_journals
                    WHERE bot_slug = ?1 AND source = ?2 AND external_id = ?3
                      AND running = 1 AND updated_at < ?4
                )",
                params![bot_slug, source, external_id, min_updated_at_iso],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;
        if has_expired {
            let ts = now_iso();
            self.with_savepoint("sp_exp_turn_journal", |conn| {
                conn.execute(
                    "UPDATE active_turn_journals
                     SET running = 0, updated_at = ?5
                     WHERE bot_slug = ?1 AND source = ?2 AND external_id = ?3
                       AND running = 1 AND updated_at < ?4",
                    params![bot_slug, source, external_id, min_updated_at_iso, ts],
                )?;
                Ok(())
            })?;
        }
        let row: Option<(String, String, String, i64, String)> = self
            .conn
            .query_row(
                "SELECT turn_id, source, external_id, running, messages_json
                 FROM active_turn_journals
                 WHERE bot_slug = ?1 AND source = ?2 AND external_id = ?3
                   AND running = 1 AND updated_at >= ?4
                 ORDER BY updated_at DESC
                 LIMIT 1",
                params![bot_slug, source, external_id, min_updated_at_iso],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        Ok(row.map(|(turn_id, src, ext, running_i, msg_j)| {
            let messages: Vec<LeaveThreadMessageRecord> =
                serde_json::from_str(&msg_j).unwrap_or_default();
            LeaveThreadTurnRecord {
                turn_id,
                running: running_i != 0,
                source: src,
                external_id: ext,
                messages,
            }
        }))
    }

    pub fn finish_active_turn_journal(&self, turn_id: &str) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_finish_turn_journal", |conn| {
            let changed = conn.execute(
                "UPDATE active_turn_journals SET running = 0, updated_at = ?2 WHERE turn_id = ?1",
                params![turn_id, ts],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn insert_webhook_call(&self, call: &WebhookCallRecord) -> Result<(), StoreError> {
        self.with_savepoint("sp_ins_wh_call", |conn| {
            conn.execute(
                "INSERT INTO webhook_calls(
                    call_id, hook_id, bot_slug, state, epoch, run_id, subject,
                    envelope_path, reason, received_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    call.call_id,
                    call.hook_id,
                    call.bot_slug,
                    call.state.as_str(),
                    call.epoch as i64,
                    call.run_id,
                    call.subject,
                    call.envelope_path,
                    call.reason,
                    call.received_at,
                    call.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_webhook_call(&self, call_id: &str) -> Result<Option<WebhookCallRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT call_id, hook_id, bot_slug, state, epoch, run_id, subject,
                        envelope_path, reason, received_at, updated_at
                 FROM webhook_calls WHERE call_id = ?1",
                params![call_id],
                map_webhook_call,
            )
            .optional()?)
    }

    pub fn list_webhook_calls(
        &self,
        hook_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WebhookCallRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT call_id, hook_id, bot_slug, state, epoch, run_id, subject,
                    envelope_path, reason, received_at, updated_at
             FROM webhook_calls
             WHERE (?1 IS NULL OR hook_id = ?1)
             ORDER BY received_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![hook_id, cap], map_webhook_call)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn update_webhook_call_state(
        &self,
        call_id: &str,
        next_state: WebhookCallState,
        run_id: Option<&str>,
        reason: Option<&str>,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_wh_call", |conn| {
            let changed = conn.execute(
                "UPDATE webhook_calls
                 SET state = ?1, run_id = COALESCE(?2, run_id),
                     reason = COALESCE(?3, reason), updated_at = ?4
                 WHERE call_id = ?5",
                params![next_state.as_str(), run_id, reason, ts, call_id],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn count_webhook_runs_since(
        &self,
        hook_id: Option<&str>,
        since_iso: &str,
    ) -> Result<u32, StoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM webhook_calls
             WHERE (?1 IS NULL OR hook_id = ?1)
               AND COALESCE(started_at, updated_at, received_at) >= ?2
               AND state IN ('started', 'completed', 'failed', 'unverifiable')",
            params![hook_id, since_iso],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    // ------------------------------------------------------------------
    // Generic state_meta KV helpers
    // ------------------------------------------------------------------

    pub fn get_state_meta(&self, key: &str) -> Result<Option<String>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw)
    }

    pub fn set_state_meta(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_set_state_meta", |conn| {
            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![key, value, ts],
            )?;
            Ok(())
        })
    }

    // ------------------------------------------------------------------
    // Look-Around Config & Bot Suggestions
    // ------------------------------------------------------------------

    pub fn get_look_around_config(&self, bot_slug: &str) -> Result<LookAroundConfig, StoreError> {
        let key = format!("look_around:{bot_slug}");
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default())
    }

    pub fn set_look_around_config(
        &self,
        bot_slug: &str,
        cfg: &LookAroundConfig,
    ) -> Result<(), StoreError> {
        let key = format!("look_around:{bot_slug}");
        let val = serde_json::to_string(cfg)?;
        let ts = now_iso();
        self.with_savepoint("sp_set_look_around", |conn| {
            conn.execute(
                "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![key, val, ts],
            )?;
            Ok(())
        })
    }

    pub fn insert_bot_suggestion(&self, s: &BotSuggestion) -> Result<(), StoreError> {
        self.with_savepoint("sp_ins_bot_sugg", |conn| {
            conn.execute(
                "INSERT INTO bot_suggestions(
                    id, bot_slug, source, title, why, ask, status, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    s.id,
                    s.bot_slug,
                    s.source,
                    s.title,
                    s.why,
                    s.ask,
                    s.status.as_str(),
                    s.created_at,
                    s.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn list_bot_suggestions(
        &self,
        bot_slug: Option<&str>,
        status: Option<BotSuggestionStatus>,
        limit: usize,
    ) -> Result<Vec<BotSuggestion>, StoreError> {
        let st_s = status.map(|s| s.as_str());
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, source, title, why, ask, status, created_at, updated_at
             FROM bot_suggestions
             WHERE (?1 IS NULL OR bot_slug = ?1)
               AND (?2 IS NULL OR status = ?2)
             ORDER BY created_at DESC
             LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![bot_slug, st_s, cap], map_suggestion)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn update_bot_suggestion_status(
        &self,
        id: &str,
        status: BotSuggestionStatus,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_upd_bot_sugg", |conn| {
            let changed = conn.execute(
                "UPDATE bot_suggestions SET status = ?1, updated_at = ?2 WHERE id = ?3",
                params![status.as_str(), ts, id],
            )?;
            Ok(changed > 0)
        })
    }

    // ------------------------------------------------------------------
    // Per-Person Home Chats
    // ------------------------------------------------------------------

    pub fn insert_bot_home_chat(&self, chat: &BotHomeChat) -> Result<(), StoreError> {
        self.with_savepoint("sp_ins_home_chat", |conn| {
            if chat.is_active {
                conn.execute(
                    "UPDATE bot_home_chats SET is_active = 0, updated_at = ?1
                     WHERE bot_slug = ?2 AND person_id = ?3 AND is_active = 1",
                    params![chat.updated_at, chat.bot_slug, chat.person_id],
                )?;
            }
            conn.execute(
                "INSERT INTO bot_home_chats(
                    id, bot_slug, person_id, title, is_active, created_by, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    chat.id,
                    chat.bot_slug,
                    chat.person_id,
                    chat.title,
                    i64::from(chat.is_active),
                    chat.created_by,
                    chat.created_at,
                    chat.updated_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_bot_home_chat(&self, id: &str) -> Result<Option<BotHomeChat>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, person_id, title, is_active, created_by, created_at, updated_at
                 FROM bot_home_chats WHERE id = ?1",
                params![id],
                map_home_chat,
            )
            .optional()?)
    }

    pub fn list_bot_home_chats(
        &self,
        bot_slug: Option<&str>,
        person_id: Option<&str>,
        include_all: bool,
    ) -> Result<Vec<BotHomeChat>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, person_id, title, is_active, created_by, created_at, updated_at
             FROM bot_home_chats
             WHERE (?1 IS NULL OR bot_slug = ?1)
               AND (?2 IS NULL OR person_id = ?2)
               AND (?3 = 1 OR is_active = 1)
             ORDER BY is_active DESC, updated_at DESC",
        )?;
        let rows = stmt
            .query_map(
                params![bot_slug, person_id, i64::from(include_all)],
                map_home_chat,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ------------------------------------------------------------------
    // Memory Ops Log (256-capped) & 90-day Undo History
    // ------------------------------------------------------------------

    pub fn append_memory_ops_log(
        &self,
        bot_slug: &str,
        op: &str,
        line_sha256: &str,
        normalized_fact: &str,
        source: &str,
    ) -> Result<(), StoreError> {
        let ts = now_iso();
        let ms = now_ms();
        self.with_savepoint("sp_ins_mem_ops", |conn| {
            conn.execute(
                "INSERT INTO bot_memory_ops_log(
                    bot_slug, op, line_sha256, normalized_fact, source, removed_at_ms, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![bot_slug, op, line_sha256, normalized_fact, source, ms, ts],
            )?;
            conn.execute(
                "DELETE FROM bot_memory_ops_log
                 WHERE bot_slug = ?1 AND id NOT IN (
                    SELECT id FROM bot_memory_ops_log
                    WHERE bot_slug = ?1
                    ORDER BY removed_at_ms DESC, id DESC
                    LIMIT ?2
                 )",
                params![bot_slug, MEMORY_OPS_LOG_MAX_ROWS as i64],
            )?;
            Ok(())
        })
    }

    pub fn list_memory_ops_log(
        &self,
        bot_slug: &str,
        limit: usize,
    ) -> Result<Vec<MemoryOpsLogRow>, StoreError> {
        let cap = limit.clamp(1, MEMORY_OPS_LOG_MAX_ROWS) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, op, line_sha256, normalized_fact, source, removed_at_ms, created_at
             FROM bot_memory_ops_log
             WHERE bot_slug = ?1
             ORDER BY removed_at_ms DESC, id DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![bot_slug, cap], map_mem_ops_log)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn insert_memory_history(&self, rec: &MemoryHistoryRecord) -> Result<(), StoreError> {
        self.with_savepoint("sp_ins_mem_hist", |conn| {
            conn.execute(
                "INSERT INTO bot_memory_history(
                    id, bot_slug, author, op, fact_text, undoable, secret_redacted,
                    undone_at, expires_at, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    rec.id,
                    rec.bot_slug,
                    rec.author.as_str(),
                    rec.op,
                    rec.fact_text,
                    i64::from(rec.undoable),
                    i64::from(rec.secret_redacted),
                    rec.undone_at,
                    rec.expires_at,
                    rec.created_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn list_memory_history(
        &self,
        bot_slug: &str,
        limit: usize,
    ) -> Result<Vec<MemoryHistoryRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut stmt = self.conn.prepare(
            "SELECT id, bot_slug, author, op, fact_text, undoable, secret_redacted,
                    undone_at, expires_at, created_at
             FROM bot_memory_history
             WHERE bot_slug = ?1 AND expires_at > ?2
             ORDER BY created_at DESC
             LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![bot_slug, now, cap], map_mem_history)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_memory_history(&self, id: &str) -> Result<Option<MemoryHistoryRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, author, op, fact_text, undoable, secret_redacted,
                        undone_at, expires_at, created_at
                 FROM bot_memory_history WHERE id = ?1",
                params![id],
                map_mem_history,
            )
            .optional()?)
    }

    pub fn mark_memory_history_undone(&self, id: &str) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_undo_mem_hist", |conn| {
            let changed = conn.execute(
                "UPDATE bot_memory_history SET undone_at = ?1 WHERE id = ?2 AND undoable = 1 AND undone_at IS NULL",
                params![ts, id],
            )?;
            Ok(changed > 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{random_hex, BotHome, SCHEMA_VERSION};

    #[test]
    fn migrate_v5_to_v8_is_lossless_and_idempotent() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w4-mig-v5-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        // Simulate a v5 database: drop v6, v7, v8 tables and seed pre-existing v5 rows.
        db.conn
            .execute_batch(
                "INSERT INTO tasks(bot_slug, title, prompt, mode, requested_thinking, state, created_at, updated_at)
                 VALUES ('alpha', 'v5 task', 'hello', 'auto', 'low', 'done', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                 DROP TABLE IF EXISTS active_turn_journals;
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
                 DROP TABLE IF EXISTS secret_relay_grants;
                 DROP TABLE IF EXISTS bot_mcp_tools;
                 DROP TABLE IF EXISTS plugin_registry_state;
                 DROP TABLE IF EXISTS provider_session_turns;
                 DROP TABLE IF EXISTS provider_sessions;
                 DROP TABLE IF EXISTS automation_runs;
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
                 DELETE FROM state_meta WHERE key IN ('wave1_v6_enhancements_v1', 'wave4_v8_enhancements_v1', 'wave4_v8_enhancements_v2');
                 PRAGMA user_version = 5;",
            )
            .unwrap();
        drop(db);

        let reopened = home.open_db().unwrap();
        let ver: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
        let integrity: String = reopened
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        let task_cnt: i64 = reopened
            .conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE title = 'v5 task';",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(task_cnt, 1);
        assert!(crate::table_exists(&reopened.conn, "webhook_replay_dedup").unwrap());
        assert!(crate::table_exists(&reopened.conn, "active_turn_journals").unwrap());
        assert!(crate::table_has_column(&reopened.conn, "agent_mail", "chat_id").unwrap());
        assert!(crate::table_has_column(&reopened.conn, "webhook_calls", "started_at").unwrap());
        drop(reopened);

        // Idempotent second open
        let reopened2 = home.open_db().unwrap();
        let ver2: i64 = reopened2
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver2, SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_v6_to_v8_is_lossless_and_idempotent() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w4-mig-v6-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        db.conn
            .execute_batch(
                "INSERT INTO items(bot_slug, title, description, done_means, status, assignee, version, created_at, updated_at)
                 VALUES ('alpha', 'v6 item', 'd', 'm', 'planned', 'owner', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                 DROP TABLE IF EXISTS active_turn_journals;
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
                 DROP TABLE IF EXISTS secret_relay_grants;
                 DROP TABLE IF EXISTS bot_mcp_tools;
                 DROP TABLE IF EXISTS plugin_registry_state;
                 DROP TABLE IF EXISTS provider_session_turns;
                 DROP TABLE IF EXISTS provider_sessions;
                 DELETE FROM state_meta WHERE key IN ('wave4_v8_enhancements_v1', 'wave4_v8_enhancements_v2');
                 PRAGMA user_version = 6;",
            )
            .unwrap();
        drop(db);

        let reopened = home.open_db().unwrap();
        let ver: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
        let item_cnt: i64 = reopened
            .conn
            .query_row(
                "SELECT COUNT(*) FROM items WHERE title = 'v6 item';",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(item_cnt, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_v7_to_v8_is_lossless_and_idempotent() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w4-mig-v7-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        let ver: i64 = db
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);

        // Simulate v7 DB missing v8 tables
        db.conn
            .execute_batch(
                "INSERT INTO provider_sessions(id, bot_slug, provider, worktree_path, state, turn_count, created_at, updated_at)
                 VALUES ('sess_v7', 'alpha', 'mock', '/tmp', 'active', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                 DROP TABLE IF EXISTS active_turn_journals;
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
                 DELETE FROM state_meta WHERE key IN ('wave4_v8_enhancements_v1', 'wave4_v8_enhancements_v2');
                 PRAGMA user_version = 7;",
            )
            .unwrap();
        drop(db);

        let reopened = home.open_db().unwrap();
        let ver2: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver2, SCHEMA_VERSION);
        let sess_cnt: i64 = reopened
            .conn
            .query_row(
                "SELECT COUNT(*) FROM provider_sessions WHERE id = 'sess_v7';",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sess_cnt, 1);

        // Test 256-row cap on memory ops log
        for i in 0..270 {
            reopened
                .append_memory_ops_log("alpha", "retire", "abcd", &format!("fact {i}"), "tidy-up")
                .unwrap();
        }
        assert_eq!(
            reopened.list_memory_ops_log("alpha", 256).unwrap().len(),
            256
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outbox_by_id_claim_defer_and_due_scan() {
        use jeo_bot_types::wave4::{ConnectorReplyOutboxItem, OutboxStatus};
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-w4-outbox-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        let old_ts = "2026-01-01T00:00:00.000Z";
        for i in 0..250 {
            db.enqueue_connector_reply_outbox(&ConnectorReplyOutboxItem {
                id: format!("ob_del_{i}"),
                source: "slack".into(),
                external_id: "C0123ABC".into(),
                bot_slug: "alpha".into(),
                payload_json: "{}".into(),
                status: OutboxStatus::Delivered,
                attempts: 1,
                max_attempts: 5,
                last_http_status: Some(200),
                last_error: None,
                next_retry_at: old_ts.into(),
                created_at: old_ts.into(),
                updated_at: old_ts.into(),
            })
            .unwrap();
        }
        db.enqueue_connector_reply_outbox(&ConnectorReplyOutboxItem {
            id: "ob_target".into(),
            source: "slack".into(),
            external_id: "C0123ABC".into(),
            bot_slug: "alpha".into(),
            payload_json: "{}".into(),
            status: OutboxStatus::Pending,
            attempts: 0,
            max_attempts: 5,
            last_http_status: None,
            last_error: None,
            next_retry_at: old_ts.into(),
            created_at: "2026-01-02T00:00:00.000Z".into(),
            updated_at: "2026-01-02T00:00:00.000Z".into(),
        })
        .unwrap();
        assert!(db
            .get_connector_reply_outbox_by_id("ob_target")
            .unwrap()
            .is_some());
        let due = db
            .list_due_connector_reply_outbox(
                "2026-01-03T00:00:00.000Z",
                "2026-01-02T23:59:00.000Z",
                10,
            )
            .unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, "ob_target");
        assert!(db
            .try_claim_outbox_item("ob_target", "2026-01-02T23:59:00.000Z")
            .unwrap());
        assert!(!db
            .try_claim_outbox_item("ob_target", "2026-01-02T23:59:00.000Z")
            .unwrap());
        assert!(db
            .defer_outbox_item("ob_target", "2099-01-01T00:00:00.000Z", "missing_creds")
            .unwrap());
        let due_after_defer = db
            .list_due_connector_reply_outbox(
                "2026-01-03T00:00:00.000Z",
                "2026-01-02T23:59:00.000Z",
                10,
            )
            .unwrap();
        assert!(due_after_defer.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn webhook_waiting_cap_by_start_time_epoch_and_deleted_guard() {
        use super::AtomicWebhookAdmitOutcome;
        use jeo_bot_types::wave4::{
            WebhookAdapter, WebhookCallRecord, WebhookCallState, WebhookHookRecord,
            WebhookHookState,
        };
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-wh-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        db.insert_webhook_hook(&WebhookHookRecord {
            hook_id: "wh_cap".into(),
            bot_slug: "alpha".into(),
            name: "cap".into(),
            adapter: WebhookAdapter::Standard,
            state: WebhookHookState::Live,
            rev: 1,
            epoch: 1,
            key_generation: 1,
            previous_key_expires_at: None,
            rule_json: "{}".into(),
            hourly_cap: 2,
            refusal_burst_count: 0,
            last_notice: None,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
        })
        .unwrap();

        // Pause and resume must NOT bump epoch (M-N5)
        let paused = db
            .update_webhook_hook_state("wh_cap", WebhookHookState::Paused)
            .unwrap()
            .unwrap();
        assert_eq!(paused.epoch, 1);
        let live = db
            .update_webhook_hook_state("wh_cap", WebhookHookState::Live)
            .unwrap()
            .unwrap();
        assert_eq!(live.epoch, 1);

        // Insert 3 old waiting_capacity calls (received 2h ago)
        for i in 0..3 {
            db.insert_webhook_call(&WebhookCallRecord {
                call_id: format!("wc_old_{i}"),
                hook_id: "wh_cap".into(),
                bot_slug: "alpha".into(),
                state: WebhookCallState::WaitingCapacity,
                epoch: 1,
                run_id: None,
                subject: None,
                envelope_path: None,
                reason: Some("cap_reached".into()),
                received_at: "2026-01-01T00:00:00.000Z".into(),
                updated_at: "2026-01-01T00:00:00.000Z".into(),
            })
            .unwrap();
        }
        let hour_ago = (chrono::Utc::now() - chrono::Duration::hours(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let day_ago = (chrono::Utc::now() - chrono::Duration::hours(24))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        assert!(db
            .try_claim_waiting_webhook_call("wc_old_0", &hour_ago, &day_ago)
            .unwrap());
        assert!(db
            .try_claim_waiting_webhook_call("wc_old_1", &hour_ago, &day_ago)
            .unwrap());
        // 3rd MUST be blocked by hourly_cap == 2 using started_at (M-N4)
        assert!(!db
            .try_claim_waiting_webhook_call("wc_old_2", &hour_ago, &day_ago)
            .unwrap());

        // rotate --stop-now bumps epoch and cancels remaining waiting_capacity call (M-N5)
        let rotated = db
            .update_webhook_hook_rotation("wh_cap", true, None)
            .unwrap()
            .unwrap();
        assert_eq!(rotated.epoch, 2);
        let wc2 = db.get_webhook_call("wc_old_2").unwrap().unwrap();
        assert_eq!(wc2.state, WebhookCallState::Cancelled);
        assert_eq!(wc2.reason.as_deref(), Some("stale_epoch"));

        // Replay key rollback on 500 (L-N1)
        let keys = vec!["id:d1".into(), "fp:abc".into()];
        let first = db
            .atomic_admit_webhook_call(
                "wc_r1",
                "wh_cap",
                "alpha",
                2,
                &keys,
                None,
                chrono::Utc::now().timestamp(),
                &hour_ago,
                &day_ago,
            )
            .unwrap();
        assert!(matches!(
            first,
            AtomicWebhookAdmitOutcome::WaitingCapacity { .. }
        ));
        db.delete_webhook_replay_keys("wh_cap", &keys).unwrap();
        let second = db
            .atomic_admit_webhook_call(
                "wc_r2",
                "wh_cap",
                "alpha",
                2,
                &keys,
                None,
                chrono::Utc::now().timestamp(),
                &hour_ago,
                &day_ago,
            )
            .unwrap();
        assert!(!matches!(second, AtomicWebhookAdmitOutcome::Duplicate));

        // Deleted hooks cannot resume (M-N9)
        let deleted = db
            .update_webhook_hook_state("wh_cap", WebhookHookState::Deleted)
            .unwrap()
            .unwrap();
        assert_eq!(deleted.state, WebhookHookState::Deleted);
        assert!(db
            .update_webhook_hook_state("wh_cap", WebhookHookState::Live)
            .unwrap()
            .is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_turn_journal_ttl_expires_stale_rows() {
        use jeo_bot_types::wave4::LeaveThreadTurnRecord;
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-jrn-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        db.upsert_active_turn_journal(
            "alpha",
            &LeaveThreadTurnRecord {
                turn_id: "t_old".into(),
                running: true,
                source: "slack".into(),
                external_id: "c1".into(),
                messages: vec![],
            },
        )
        .unwrap();
        db.conn
            .execute(
                "UPDATE active_turn_journals SET updated_at = '2020-01-01T00:00:00.000Z' WHERE turn_id = 't_old'",
                [],
            )
            .unwrap();
        let min_ts = "2026-01-01T00:00:00.000Z";
        assert!(db
            .get_active_turn_journal("alpha", "slack", "c1", min_ts)
            .unwrap()
            .is_none());
        let running_after: i64 = db
            .conn
            .query_row(
                "SELECT running FROM active_turn_journals WHERE turn_id = 't_old'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(running_after, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
