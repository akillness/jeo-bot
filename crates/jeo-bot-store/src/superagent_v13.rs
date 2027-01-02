//! Additive SQLite v13 Superagent data plane:
//! - `connectors_v2` & `bot_connectors` (8 seeded Orca-style connectors, metadata/redacted refs ONLY)
//! - `bot_skills_v2` (per-bot folder/url/doc skills with SHA-256 pinning, lint findings, enable toggle)
//! - `milestones` & `milestone_links` (progress rollup across linked items/todos/tasks/runs/PRs)
//! - `managed_repos` & `workspace_assignments` (multi-repo registry & bot takeover tracking)

use crate::{now_iso, random_hex, StateDb, StoreError};
use jeo_bot_policy::{assert_no_raw_bot_secrets, redact_secrets, scrub_skill_doc_secrets};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SEED_CONNECTORS: &[(&str, &str, &str, &str)] = &[
    ("slack", "slack", "Slack", "messaging"),
    ("discord", "discord", "Discord", "messaging"),
    ("telegram", "telegram", "Telegram", "messaging"),
    ("github", "github", "GitHub", "engineering"),
    ("linear", "linear", "Linear", "engineering"),
    ("google-suite", "google", "Google Suite", "productivity"),
    ("canva", "canva", "Canva", "design"),
    ("composio", "composio", "Composio", "integrations"),
];

pub const MILESTONE_STATUSES: &[&str] = &[
    "planned", "active", "at_risk", "blocked", "done", "archived",
];

pub(crate) fn create_v13_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS connectors_v2 (
            id TEXT PRIMARY KEY,
            slug TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL,
            display_name TEXT NOT NULL,
            category TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'available',
            offer_status TEXT NOT NULL DEFAULT 'idle',
            config_redacted_json TEXT NOT NULL DEFAULT '{}',
            secret_ref TEXT,
            enabled INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS bot_connectors (
            bot_slug TEXT NOT NULL,
            connector_slug TEXT NOT NULL REFERENCES connectors_v2(slug) ON DELETE CASCADE,
            enabled INTEGER NOT NULL DEFAULT 1,
            scopes_json TEXT NOT NULL DEFAULT '[]',
            updated_at TEXT NOT NULL,
            PRIMARY KEY (bot_slug, connector_slug)
        );

        CREATE TABLE IF NOT EXISTS bot_skills_v2 (
            id TEXT PRIMARY KEY,
            bot_slug TEXT NOT NULL,
            slug TEXT NOT NULL,
            title TEXT NOT NULL,
            source_kind TEXT NOT NULL,
            source_ref TEXT NOT NULL,
            content_sha256 TEXT NOT NULL,
            skill_md_redacted TEXT NOT NULL,
            lint_status TEXT NOT NULL,
            lint_findings_json TEXT NOT NULL DEFAULT '[]',
            enabled INTEGER NOT NULL DEFAULT 1,
            installed_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            UNIQUE (bot_slug, slug)
        );
        CREATE INDEX IF NOT EXISTS idx_bot_skills_v2_bot_enabled
            ON bot_skills_v2(bot_slug, enabled);

        CREATE TABLE IF NOT EXISTS milestones (
            id TEXT PRIMARY KEY,
            slug TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'planned',
            due_at TEXT,
            owner_bot TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_milestones_status_updated
            ON milestones(status, updated_at DESC);

        CREATE TABLE IF NOT EXISTS milestone_links (
            id TEXT PRIMARY KEY,
            milestone_id TEXT NOT NULL REFERENCES milestones(id) ON DELETE CASCADE,
            link_kind TEXT NOT NULL,
            target_id TEXT NOT NULL,
            label TEXT NOT NULL DEFAULT '',
            done INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            UNIQUE (milestone_id, link_kind, target_id)
        );
        CREATE INDEX IF NOT EXISTS idx_milestone_links_ms
            ON milestone_links(milestone_id);

        CREATE TABLE IF NOT EXISTS managed_repos (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            repo_path TEXT NOT NULL UNIQUE,
            default_branch TEXT NOT NULL DEFAULT 'main',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS workspace_assignments (
            id TEXT PRIMARY KEY,
            repo_id TEXT NOT NULL REFERENCES managed_repos(id) ON DELETE CASCADE,
            worktree_path TEXT NOT NULL UNIQUE,
            branch TEXT NOT NULL DEFAULT '',
            bot_slug TEXT NOT NULL,
            mode TEXT NOT NULL DEFAULT 'readonly',
            assigned_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_ws_assignments_repo
            ON workspace_assignments(repo_id);",
    )?;
    seed_connectors_v2(conn)?;
    Ok(())
}

pub(crate) fn seed_connectors_v2(conn: &Connection) -> Result<(), StoreError> {
    let ts = now_iso();
    for &(slug, kind, display_name, category) in SEED_CONNECTORS {
        let id = format!("conn_{slug}");
        conn.execute(
            "INSERT OR IGNORE INTO connectors_v2 (
                id, slug, kind, display_name, category, state, offer_status,
                config_redacted_json, secret_ref, enabled, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 'available', 'idle', '{}', NULL, 0, ?6)",
            params![id, slug, kind, display_name, category, ts],
        )?;
    }
    Ok(())
}

fn new_v13_id(prefix: &str) -> String {
    let hex = random_hex(6).unwrap_or_else(|_| format!("{}", std::process::id()));
    format!("{prefix}_{hex}")
}

fn check_no_plaintext_secret_ref(secret_ref: Option<&str>) -> Result<(), StoreError> {
    let Some(r) = secret_ref.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    if redact_secrets(r).redacted_lines > 0 || scrub_skill_doc_secrets(r) != r {
        return Err(StoreError::InvalidArg(
            "plaintext secrets are forbidden in SQLite secret_ref; store an env var or vault ref name"
                .into(),
        ));
    }
    if r.len() > 128
        || !r
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
    {
        return Err(StoreError::InvalidArg(
            "secret_ref must be a short reference identifier (env var or vault:// key name)".into(),
        ));
    }
    Ok(())
}

fn check_no_plaintext_config(cfg_json: &str) -> Result<String, StoreError> {
    let val: Value = serde_json::from_str(cfg_json)
        .map_err(|e| StoreError::InvalidArg(format!("invalid connector config JSON: {e}")))?;
    assert_no_raw_bot_secrets(&val).map_err(|e| StoreError::InvalidArg(e.to_string()))?;
    Ok(serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorV2Record {
    pub id: String,
    pub slug: String,
    pub kind: String,
    pub display_name: String,
    pub category: String,
    pub state: String,
    pub offer_status: String,
    pub config_redacted_json: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
    pub enabled: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotConnectorRecord {
    pub bot_slug: String,
    pub connector_slug: String,
    pub enabled: bool,
    pub scopes_json: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSkillV2Record {
    pub id: String,
    pub bot_slug: String,
    pub slug: String,
    pub title: String,
    pub source_kind: String,
    pub source_ref: String,
    pub content_sha256: String,
    pub skill_md_redacted: String,
    pub lint_status: String,
    pub lint_findings_json: String,
    pub enabled: bool,
    pub installed_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneRecord {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_bot: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneLinkRecord {
    pub id: String,
    pub milestone_id: String,
    pub link_kind: String,
    pub target_id: String,
    pub label: String,
    pub done: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneWithRollup {
    pub milestone: MilestoneRecord,
    pub links: Vec<MilestoneLinkRecord>,
    pub total_links: usize,
    pub done_links: usize,
    pub progress_pct: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedRepoRecord {
    pub id: String,
    pub name: String,
    pub repo_path: String,
    pub default_branch: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceAssignmentRecord {
    pub id: String,
    pub repo_id: String,
    pub worktree_path: String,
    pub branch: String,
    pub bot_slug: String,
    pub mode: String,
    pub assigned_at: String,
    pub updated_at: String,
}

fn map_connector(r: &rusqlite::Row<'_>) -> rusqlite::Result<ConnectorV2Record> {
    let en: i64 = r.get(9)?;
    Ok(ConnectorV2Record {
        id: r.get(0)?,
        slug: r.get(1)?,
        kind: r.get(2)?,
        display_name: r.get(3)?,
        category: r.get(4)?,
        state: r.get(5)?,
        offer_status: r.get(6)?,
        config_redacted_json: r.get(7)?,
        secret_ref: r.get(8)?,
        enabled: en != 0,
        updated_at: r.get(10)?,
    })
}

fn map_bot_connector(r: &rusqlite::Row<'_>) -> rusqlite::Result<BotConnectorRecord> {
    let en: i64 = r.get(2)?;
    Ok(BotConnectorRecord {
        bot_slug: r.get(0)?,
        connector_slug: r.get(1)?,
        enabled: en != 0,
        scopes_json: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

fn map_bot_skill_v2(r: &rusqlite::Row<'_>) -> rusqlite::Result<BotSkillV2Record> {
    let en: i64 = r.get(10)?;
    Ok(BotSkillV2Record {
        id: r.get(0)?,
        bot_slug: r.get(1)?,
        slug: r.get(2)?,
        title: r.get(3)?,
        source_kind: r.get(4)?,
        source_ref: r.get(5)?,
        content_sha256: r.get(6)?,
        skill_md_redacted: r.get(7)?,
        lint_status: r.get(8)?,
        lint_findings_json: r.get(9)?,
        enabled: en != 0,
        installed_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

fn map_milestone(r: &rusqlite::Row<'_>) -> rusqlite::Result<MilestoneRecord> {
    Ok(MilestoneRecord {
        id: r.get(0)?,
        slug: r.get(1)?,
        title: r.get(2)?,
        description: r.get(3)?,
        status: r.get(4)?,
        due_at: r.get(5)?,
        owner_bot: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn map_milestone_link(r: &rusqlite::Row<'_>) -> rusqlite::Result<MilestoneLinkRecord> {
    let done: i64 = r.get(5)?;
    Ok(MilestoneLinkRecord {
        id: r.get(0)?,
        milestone_id: r.get(1)?,
        link_kind: r.get(2)?,
        target_id: r.get(3)?,
        label: r.get(4)?,
        done: done != 0,
        created_at: r.get(6)?,
    })
}

fn map_managed_repo(r: &rusqlite::Row<'_>) -> rusqlite::Result<ManagedRepoRecord> {
    Ok(ManagedRepoRecord {
        id: r.get(0)?,
        name: r.get(1)?,
        repo_path: r.get(2)?,
        default_branch: r.get(3)?,
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
    })
}

fn map_ws_assignment(r: &rusqlite::Row<'_>) -> rusqlite::Result<WorkspaceAssignmentRecord> {
    Ok(WorkspaceAssignmentRecord {
        id: r.get(0)?,
        repo_id: r.get(1)?,
        worktree_path: r.get(2)?,
        branch: r.get(3)?,
        bot_slug: r.get(4)?,
        mode: r.get(5)?,
        assigned_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

impl StateDb {
    // --- Connectors v2 ---
    pub fn list_connectors_v2(&self) -> Result<Vec<ConnectorV2Record>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, kind, display_name, category, state, offer_status,
                    config_redacted_json, secret_ref, enabled, updated_at
             FROM connectors_v2 ORDER BY category ASC, display_name ASC",
        )?;
        let rows = stmt.query_map([], map_connector)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_connector_v2(&self, slug: &str) -> Result<Option<ConnectorV2Record>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, slug, kind, display_name, category, state, offer_status,
                        config_redacted_json, secret_ref, enabled, updated_at
                 FROM connectors_v2 WHERE slug = ?1",
                params![slug],
                map_connector,
            )
            .optional()?)
    }

    pub fn set_connector_offer(
        &self,
        slug: &str,
        offer_status: &str,
    ) -> Result<ConnectorV2Record, StoreError> {
        let ts = now_iso();
        let changed = self.conn.execute(
            "UPDATE connectors_v2 SET offer_status = ?1, updated_at = ?2 WHERE slug = ?3",
            params![offer_status, ts, slug],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidArg(format!(
                "connector '{slug}' not found"
            )));
        }
        self.get_connector_v2(slug)?
            .ok_or_else(|| StoreError::InvalidArg(format!("connector '{slug}' missing")))
    }

    pub fn configure_connector_v2(
        &self,
        slug: &str,
        config_json: &str,
        secret_ref: Option<&str>,
        enabled: bool,
    ) -> Result<ConnectorV2Record, StoreError> {
        let safe_cfg = check_no_plaintext_config(config_json)?;
        check_no_plaintext_secret_ref(secret_ref)?;
        let ts = now_iso();
        let state = if enabled { "configured" } else { "available" };
        let changed = self.conn.execute(
            "UPDATE connectors_v2
             SET config_redacted_json = ?1, secret_ref = ?2, enabled = ?3, state = ?4, updated_at = ?5
             WHERE slug = ?6",
            params![safe_cfg, secret_ref, i64::from(enabled), state, ts, slug],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidArg(format!(
                "connector '{slug}' not found"
            )));
        }
        self.get_connector_v2(slug)?
            .ok_or_else(|| StoreError::InvalidArg(format!("connector '{slug}' missing")))
    }

    pub fn assign_bot_connector(
        &self,
        bot_slug: &str,
        connector_slug: &str,
        enabled: bool,
        scopes_json: &str,
    ) -> Result<BotConnectorRecord, StoreError> {
        let ts = now_iso();
        let safe_scopes = serde_json::from_str::<Value>(scopes_json)
            .map(|v| serde_json::to_string(&v).unwrap_or_else(|_| "[]".into()))
            .unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO bot_connectors (bot_slug, connector_slug, enabled, scopes_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(bot_slug, connector_slug) DO UPDATE SET
               enabled = excluded.enabled,
               scopes_json = excluded.scopes_json,
               updated_at = excluded.updated_at",
            params![bot_slug, connector_slug, i64::from(enabled), safe_scopes, ts],
        )?;
        Ok(self.conn.query_row(
            "SELECT bot_slug, connector_slug, enabled, scopes_json, updated_at
             FROM bot_connectors WHERE bot_slug = ?1 AND connector_slug = ?2",
            params![bot_slug, connector_slug],
            map_bot_connector,
        )?)
    }

    pub fn list_bot_connectors(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<BotConnectorRecord>, StoreError> {
        if let Some(b) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, connector_slug, enabled, scopes_json, updated_at
                 FROM bot_connectors WHERE bot_slug = ?1 ORDER BY connector_slug ASC",
            )?;
            let rows = stmt.query_map(params![b], map_bot_connector)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT bot_slug, connector_slug, enabled, scopes_json, updated_at
                 FROM bot_connectors ORDER BY bot_slug ASC, connector_slug ASC",
            )?;
            let rows = stmt.query_map([], map_bot_connector)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    // --- Bot Skills v2 ---
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_bot_skill_v2(
        &self,
        bot_slug: &str,
        slug: &str,
        title: &str,
        source_kind: &str,
        source_ref: &str,
        content_sha256: &str,
        skill_md_raw: &str,
        lint_status: &str,
        lint_findings_json: &str,
        enabled: bool,
    ) -> Result<BotSkillV2Record, StoreError> {
        let id = new_v13_id("bskill");
        let ts = now_iso();
        let safe_md = scrub_skill_doc_secrets(skill_md_raw);
        let safe_ref = scrub_skill_doc_secrets(source_ref);
        let safe_findings = scrub_skill_doc_secrets(lint_findings_json);
        self.conn.execute(
            "INSERT INTO bot_skills_v2 (
                id, bot_slug, slug, title, source_kind, source_ref, content_sha256,
                skill_md_redacted, lint_status, lint_findings_json, enabled, installed_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)
             ON CONFLICT(bot_slug, slug) DO UPDATE SET
               title = excluded.title,
               source_kind = excluded.source_kind,
               source_ref = excluded.source_ref,
               content_sha256 = excluded.content_sha256,
               skill_md_redacted = excluded.skill_md_redacted,
               lint_status = excluded.lint_status,
               lint_findings_json = excluded.lint_findings_json,
               enabled = excluded.enabled,
               updated_at = excluded.updated_at",
            params![
                id,
                bot_slug,
                slug,
                title,
                source_kind,
                safe_ref,
                content_sha256,
                safe_md,
                lint_status,
                safe_findings,
                i64::from(enabled),
                ts
            ],
        )?;
        self.get_bot_skill_v2(bot_slug, slug)?
            .ok_or_else(|| StoreError::InvalidArg("failed to load upserted bot_skill_v2".into()))
    }

    pub fn get_bot_skill_v2(
        &self,
        bot_slug: &str,
        slug: &str,
    ) -> Result<Option<BotSkillV2Record>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, bot_slug, slug, title, source_kind, source_ref, content_sha256,
                        skill_md_redacted, lint_status, lint_findings_json, enabled, installed_at, updated_at
                 FROM bot_skills_v2 WHERE bot_slug = ?1 AND slug = ?2",
                params![bot_slug, slug],
                map_bot_skill_v2,
            )
            .optional()?)
    }

    pub fn list_bot_skills_v2(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<BotSkillV2Record>, StoreError> {
        if let Some(b) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, slug, title, source_kind, source_ref, content_sha256,
                        skill_md_redacted, lint_status, lint_findings_json, enabled, installed_at, updated_at
                 FROM bot_skills_v2 WHERE bot_slug = ?1 ORDER BY updated_at DESC",
            )?;
            let rows = stmt.query_map(params![b], map_bot_skill_v2)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, slug, title, source_kind, source_ref, content_sha256,
                        skill_md_redacted, lint_status, lint_findings_json, enabled, installed_at, updated_at
                 FROM bot_skills_v2 ORDER BY bot_slug ASC, updated_at DESC",
            )?;
            let rows = stmt.query_map([], map_bot_skill_v2)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn set_bot_skill_v2_enabled(
        &self,
        bot_slug: &str,
        slug: &str,
        enabled: bool,
    ) -> Result<BotSkillV2Record, StoreError> {
        let ts = now_iso();
        let changed = self.conn.execute(
            "UPDATE bot_skills_v2 SET enabled = ?1, updated_at = ?2 WHERE bot_slug = ?3 AND slug = ?4",
            params![i64::from(enabled), ts, bot_slug, slug],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidArg(format!(
                "bot skill '{slug}' not found for '{bot_slug}'"
            )));
        }
        self.get_bot_skill_v2(bot_slug, slug)?
            .ok_or_else(|| StoreError::InvalidArg("bot skill missing after update".into()))
    }

    pub fn delete_bot_skill_v2(&self, bot_slug: &str, slug: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM bot_skills_v2 WHERE bot_slug = ?1 AND slug = ?2",
            params![bot_slug, slug],
        )?;
        Ok(changed > 0)
    }

    // --- Milestones & Rollup ---
    pub fn create_milestone(
        &self,
        slug: &str,
        title: &str,
        description: &str,
        status: &str,
        due_at: Option<&str>,
        owner_bot: Option<&str>,
    ) -> Result<MilestoneWithRollup, StoreError> {
        let norm_status = if MILESTONE_STATUSES.contains(&status) {
            status
        } else {
            return Err(StoreError::InvalidArg(format!(
                "invalid milestone status '{status}'"
            )));
        };
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return Err(StoreError::InvalidArg(
                "milestone title cannot be empty".into(),
            ));
        }
        let id = new_v13_id("ms");
        let ts = now_iso();
        let safe_desc = redact_secrets(description.trim()).text;
        self.conn.execute(
            "INSERT INTO milestones (
                id, slug, title, description, status, due_at, owner_bot, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                id,
                slug,
                redact_secrets(clean_title).text,
                safe_desc,
                norm_status,
                due_at,
                owner_bot,
                ts
            ],
        )?;
        self.get_milestone_with_rollup(&id)?
            .ok_or_else(|| StoreError::InvalidArg("failed to load created milestone".into()))
    }

    pub fn get_milestone_with_rollup(
        &self,
        id_or_slug: &str,
    ) -> Result<Option<MilestoneWithRollup>, StoreError> {
        let Some(ms) = self
            .conn
            .query_row(
                "SELECT id, slug, title, description, status, due_at, owner_bot, created_at, updated_at
                 FROM milestones WHERE id = ?1 OR slug = ?1",
                params![id_or_slug],
                map_milestone,
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(
            "SELECT id, milestone_id, link_kind, target_id, label, done, created_at
             FROM milestone_links WHERE milestone_id = ?1 ORDER BY created_at ASC",
        )?;
        let mut links = stmt
            .query_map(params![ms.id], map_milestone_link)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut done_links = 0usize;
        for link in &mut links {
            let inferred_done = match link.link_kind.as_str() {
                "todo" => self
                    .conn
                    .query_row(
                        "SELECT state FROM todo_items WHERE id = ?1",
                        params![link.target_id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                    .is_some_and(|s| s == "done"),
                "task" => link
                    .target_id
                    .parse::<i64>()
                    .ok()
                    .and_then(|tid| {
                        self.conn
                            .query_row("SELECT state FROM tasks WHERE id = ?1", params![tid], |r| {
                                r.get::<_, String>(0)
                            })
                            .optional()
                            .ok()
                            .flatten()
                    })
                    .is_some_and(|s| s == "done"),
                "run" => self
                    .conn
                    .query_row(
                        "SELECT state FROM agent_runs WHERE id = ?1",
                        params![link.target_id],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                    .is_some_and(|s| s == "completed"),
                _ => false,
            };
            if inferred_done {
                link.done = true;
            }
            if link.done {
                done_links += 1;
            }
        }
        let total_links = links.len();
        let progress_pct = if total_links == 0 {
            if ms.status == "done" {
                100
            } else {
                0
            }
        } else {
            ((done_links * 100) / total_links).min(100) as u8
        };
        Ok(Some(MilestoneWithRollup {
            milestone: ms,
            links,
            total_links,
            done_links,
            progress_pct,
        }))
    }

    pub fn list_milestones_with_rollup(&self) -> Result<Vec<MilestoneWithRollup>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM milestones ORDER BY updated_at DESC")?;
        let ids: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(m) = self.get_milestone_with_rollup(&id)? {
                out.push(m);
            }
        }
        Ok(out)
    }

    pub fn update_milestone(
        &self,
        id_or_slug: &str,
        title: Option<&str>,
        description: Option<&str>,
        status: Option<&str>,
        due_at: Option<Option<&str>>,
        owner_bot: Option<Option<&str>>,
    ) -> Result<MilestoneWithRollup, StoreError> {
        let Some(existing) = self.get_milestone_with_rollup(id_or_slug)? else {
            return Err(StoreError::InvalidArg(format!(
                "milestone '{id_or_slug}' not found"
            )));
        };
        let next_status = status.unwrap_or(&existing.milestone.status);
        if !MILESTONE_STATUSES.contains(&next_status) {
            return Err(StoreError::InvalidArg(format!(
                "invalid milestone status '{next_status}'"
            )));
        }
        let next_title = title
            .map(|s| redact_secrets(s.trim()).text)
            .filter(|s| !s.is_empty())
            .unwrap_or(existing.milestone.title);
        let next_desc = description
            .map(|s| redact_secrets(s.trim()).text)
            .unwrap_or(existing.milestone.description);
        let next_due = match due_at {
            Some(v) => v.map(str::to_string),
            None => existing.milestone.due_at,
        };
        let next_owner = match owner_bot {
            Some(v) => v.map(str::to_string),
            None => existing.milestone.owner_bot,
        };
        let ts = now_iso();
        self.conn.execute(
            "UPDATE milestones
             SET title = ?1, description = ?2, status = ?3, due_at = ?4, owner_bot = ?5, updated_at = ?6
             WHERE id = ?7",
            params![
                next_title,
                next_desc,
                next_status,
                next_due,
                next_owner,
                ts,
                existing.milestone.id
            ],
        )?;
        self.get_milestone_with_rollup(&existing.milestone.id)?
            .ok_or_else(|| StoreError::InvalidArg("milestone missing after update".into()))
    }

    pub fn link_milestone_item(
        &self,
        id_or_slug: &str,
        link_kind: &str,
        target_id: &str,
        label: &str,
        done: bool,
    ) -> Result<MilestoneWithRollup, StoreError> {
        let Some(existing) = self.get_milestone_with_rollup(id_or_slug)? else {
            return Err(StoreError::InvalidArg(format!(
                "milestone '{id_or_slug}' not found"
            )));
        };
        let id = new_v13_id("mlink");
        let ts = now_iso();
        self.conn.execute(
            "INSERT INTO milestone_links (id, milestone_id, link_kind, target_id, label, done, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(milestone_id, link_kind, target_id) DO UPDATE SET
               label = excluded.label,
               done = excluded.done",
            params![
                id,
                existing.milestone.id,
                link_kind,
                target_id,
                redact_secrets(label).text,
                i64::from(done),
                ts
            ],
        )?;
        self.conn.execute(
            "UPDATE milestones SET updated_at = ?1 WHERE id = ?2",
            params![ts, existing.milestone.id],
        )?;
        self.get_milestone_with_rollup(&existing.milestone.id)?
            .ok_or_else(|| StoreError::InvalidArg("milestone missing after link".into()))
    }

    pub fn delete_milestone(&self, id_or_slug: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM milestones WHERE id = ?1 OR slug = ?1",
            params![id_or_slug],
        )?;
        Ok(changed > 0)
    }

    // --- Managed Repos & Workspace Assignments ---
    pub fn add_managed_repo(
        &self,
        name: &str,
        repo_path: &str,
        default_branch: &str,
    ) -> Result<ManagedRepoRecord, StoreError> {
        let id = new_v13_id("repo");
        let ts = now_iso();
        self.conn.execute(
            "INSERT INTO managed_repos (id, name, repo_path, default_branch, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(repo_path) DO UPDATE SET
               name = excluded.name,
               default_branch = excluded.default_branch,
               updated_at = excluded.updated_at",
            params![id, name, repo_path, default_branch, ts],
        )?;
        Ok(self.conn.query_row(
            "SELECT id, name, repo_path, default_branch, created_at, updated_at
             FROM managed_repos WHERE repo_path = ?1",
            params![repo_path],
            map_managed_repo,
        )?)
    }

    pub fn list_managed_repos(&self) -> Result<Vec<ManagedRepoRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, repo_path, default_branch, created_at, updated_at
             FROM managed_repos ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], map_managed_repo)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn remove_managed_repo(&self, id_or_name: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "DELETE FROM managed_repos WHERE id = ?1 OR name = ?1 OR repo_path = ?1",
            params![id_or_name],
        )?;
        Ok(changed > 0)
    }

    pub fn assign_workspace_bot(
        &self,
        repo_id: &str,
        worktree_path: &str,
        branch: &str,
        bot_slug: &str,
        mode: &str,
    ) -> Result<WorkspaceAssignmentRecord, StoreError> {
        let id = new_v13_id("wsa");
        let ts = now_iso();
        self.conn.execute(
            "INSERT INTO workspace_assignments (
                id, repo_id, worktree_path, branch, bot_slug, mode, assigned_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(worktree_path) DO UPDATE SET
               branch = excluded.branch,
               bot_slug = excluded.bot_slug,
               mode = excluded.mode,
               updated_at = excluded.updated_at",
            params![id, repo_id, worktree_path, branch, bot_slug, mode, ts],
        )?;
        Ok(self.conn.query_row(
            "SELECT id, repo_id, worktree_path, branch, bot_slug, mode, assigned_at, updated_at
             FROM workspace_assignments WHERE worktree_path = ?1",
            params![worktree_path],
            map_ws_assignment,
        )?)
    }

    pub fn list_workspace_assignments(&self) -> Result<Vec<WorkspaceAssignmentRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, repo_id, worktree_path, branch, bot_slug, mode, assigned_at, updated_at
             FROM workspace_assignments ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], map_ws_assignment)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;

    #[test]
    fn v13_migration_is_additive_idempotent_and_rejects_plaintext_secrets() {
        let dir = std::env::temp_dir().join(format!("jeo-v13-mig-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("state.db");

        // Fresh open -> v13 with 8 seeded connectors.
        let db = StateDb::open(&db_path).unwrap();
        let ver: i64 = db
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
        assert_eq!(SCHEMA_VERSION, 18);
        let conns = db.list_connectors_v2().unwrap();
        assert_eq!(conns.len(), 8);

        // Plaintext secret rejected in config JSON and secret_ref.
        assert!(db
            .configure_connector_v2("slack", r#"{"api_key":"nope"}"#, None, true)
            .is_err());
        assert!(db
            .configure_connector_v2("slack", "{}", Some("sk-ant-api03-SUPERSECRET123456"), true)
            .is_err());
        let ok_conn = db
            .configure_connector_v2(
                "slack",
                r#"{"workspace":"team"}"#,
                Some("env:SLACK_BOT_TOKEN"),
                true,
            )
            .unwrap();
        assert_eq!(ok_conn.state, "configured");

        // Milestone rollup dynamically counts linked todo completion.
        let todo = db
            .create_todo_item("sec", "Ship v13", "", None, None)
            .unwrap();
        let ms = db
            .create_milestone("stage-2", "Stage 2", "", "active", None, Some("sec"))
            .unwrap();
        let ms_linked = db
            .link_milestone_item(&ms.milestone.id, "todo", &todo.id, "Ship v13", false)
            .unwrap();
        assert_eq!(ms_linked.progress_pct, 0);
        db.toggle_todo_item(&todo.id).unwrap();
        let ms_done = db
            .get_milestone_with_rollup(&ms.milestone.id)
            .unwrap()
            .unwrap();
        assert_eq!(ms_done.progress_pct, 100);

        // Integrity & FK checks clean, reopen idempotent.
        let integ: String = db
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integ, "ok");
        let fk_errs: i64 = db
            .conn
            .query_row("SELECT count(*) FROM pragma_foreign_key_check;", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(fk_errs, 0);
        drop(db);

        let db2 = StateDb::open(&db_path).unwrap();
        assert_eq!(db2.list_connectors_v2().unwrap().len(), 8);
        assert_eq!(
            db2.get_connector_v2("slack")
                .unwrap()
                .unwrap()
                .secret_ref
                .as_deref(),
            Some("env:SLACK_BOT_TOKEN")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v11_and_v12_upgrade_losslessly_to_v13() {
        let dir = std::env::temp_dir().join(format!("jeo-v11-v13-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        for start_ver in [11i64, 12i64] {
            let db_path = dir.join(format!("state-v{start_ver}.db"));
            {
                let db = StateDb::open(&db_path).unwrap();
                db.conn
                    .execute_batch(&format!(
                        "DROP TABLE IF EXISTS workspace_assignments;
                         DROP TABLE IF EXISTS managed_repos;
                         DROP TABLE IF EXISTS milestone_links;
                         DROP TABLE IF EXISTS milestones;
                         DROP TABLE IF EXISTS bot_skills_v2;
                         DROP TABLE IF EXISTS bot_connectors;
                         DROP TABLE IF EXISTS connectors_v2;
                         PRAGMA user_version = {start_ver};"
                    ))
                    .unwrap();
                if start_ver == 11 {
                    db.conn
                        .execute_batch(
                            "DROP TABLE IF EXISTS automations_v2;
                             DROP TABLE IF EXISTS todo_items;
                             DROP TABLE IF EXISTS agent_recovery_actions;
                             DROP TABLE IF EXISTS agent_steps;
                             DROP TABLE IF EXISTS agent_runs;",
                        )
                        .unwrap();
                } else {
                    db.create_todo_item("sec", "Pre-v13 todo", "", None, None)
                        .unwrap();
                }
            }
            let upgraded = StateDb::open(&db_path).unwrap();
            let ver: i64 = upgraded
                .conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(ver, SCHEMA_VERSION);
            assert_eq!(upgraded.list_connectors_v2().unwrap().len(), 8);
            if start_ver == 12 {
                assert_eq!(upgraded.list_todo_items(Some("sec"), 10).unwrap().len(), 1);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
