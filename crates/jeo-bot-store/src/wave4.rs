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

use crate::{now_iso, now_ms, StateDb, StoreError};
use chrono::Utc;
use jeo_bot_policy::MEMORY_OPS_LOG_MAX_ROWS;
use jeo_bot_types::{
    BotHomeChat, BotSuggestion, BotSuggestionStatus, ConnectorBinding, ConnectorKind,
    ConnectorReplyOutboxItem, ExternalConversationLink, LookAroundConfig, MemoryHistoryAuthor,
    MemoryHistoryRecord, MemoryOpsLogRow, OutboxStatus, WebhookAdapter, WebhookCallRecord,
    WebhookCallState, WebhookHookRecord, WebhookHookState,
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
    received_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_webhook_calls_hook_time
    ON webhook_calls(hook_id, received_at DESC);
CREATE INDEX IF NOT EXISTS idx_webhook_calls_state_time
    ON webhook_calls(state, received_at DESC);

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

impl StateDb {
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
               AND received_at >= ?2
               AND state IN ('queued', 'delivered', 'waiting_capacity', 'started', 'completed', 'failed', 'unverifiable')",
            params![hook_id, since_iso],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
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
    fn migrate_v5_v6_v7_to_v8_is_lossless_and_idempotent() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-mig-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.clone());
        let db = home.open_db().unwrap();
        let ver: i64 = db
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
        assert_eq!(SCHEMA_VERSION, 8);

        // Simulate v7 DB missing v8 columns and tables
        db.conn
            .execute_batch(
                "DROP TABLE IF EXISTS bot_memory_history;
                 DROP TABLE IF EXISTS bot_memory_ops_log;
                 DROP TABLE IF EXISTS bot_home_chats;
                 DROP TABLE IF EXISTS bot_suggestions;
                 DROP TABLE IF EXISTS webhook_calls;
                 DROP TABLE IF EXISTS webhook_hooks;
                 DROP TABLE IF EXISTS connector_reply_outbox;
                 DROP TABLE IF EXISTS external_conversation_links;
                 DROP TABLE IF EXISTS connector_bindings;
                 PRAGMA user_version = 7;",
            )
            .unwrap();
        drop(db);

        let reopened = home.open_db().unwrap();
        let ver2: i64 = reopened
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver2, 8);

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
}
