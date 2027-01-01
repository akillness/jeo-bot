//! Additive SQLite v14 Plugins v2 & Cross-OS Sandbox Audit data plane:
//! - `plugins_v2`: manifest-pinned plugins with lifecycle FSM state, SHA-256, lint status, sandbox binding
//! - `plugin_events`: immutable lifecycle/verify/tamper audit stream (`ON DELETE CASCADE` on `plugins_v2.slug`)
//! - `sandbox_audit_log`: sandbox execution & self-check audit trail

use crate::{now_iso, random_hex, StateDb, StoreError};
use jeo_bot_policy::{redact_secrets, PluginLifecycleState, SandboxPolicyMode};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

pub const SANDBOX_MODE_META_KEY: &str = "sandbox_mode";

pub(crate) fn create_v14_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS plugins_v2 (
            id TEXT PRIMARY KEY,
            slug TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            version TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            source_kind TEXT NOT NULL,
            source_ref TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'registered',
            capabilities_json TEXT NOT NULL DEFAULT '[]',
            sandbox_mode TEXT NOT NULL DEFAULT 'observe',
            sandbox_binding_json TEXT NOT NULL DEFAULT '{}',
            manifest_json TEXT NOT NULL DEFAULT '{}',
            content_sha256 TEXT NOT NULL,
            lint_status TEXT NOT NULL DEFAULT 'clean',
            lint_findings_json TEXT NOT NULL DEFAULT '[]',
            enabled INTEGER NOT NULL DEFAULT 0,
            installed_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_plugins_v2_state_enabled
            ON plugins_v2(state, enabled);

        CREATE TABLE IF NOT EXISTS plugin_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            plugin_slug TEXT NOT NULL REFERENCES plugins_v2(slug) ON DELETE CASCADE,
            event_type TEXT NOT NULL,
            from_state TEXT,
            to_state TEXT,
            detail_redacted_json TEXT NOT NULL DEFAULT '{}',
            actor TEXT NOT NULL DEFAULT 'system',
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_plugin_events_slug_id
            ON plugin_events(plugin_slug, id DESC);

        CREATE TABLE IF NOT EXISTS sandbox_audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            backend TEXT NOT NULL,
            mode TEXT NOT NULL,
            workspace_redacted TEXT NOT NULL,
            command_name TEXT NOT NULL,
            enforced INTEGER NOT NULL DEFAULT 0,
            decision TEXT NOT NULL,
            exit_code INTEGER,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            detail_redacted TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_sandbox_audit_created
            ON sandbox_audit_log(id DESC);",
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginV2Record {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source_kind: String,
    pub source_ref: String,
    pub state: String,
    pub capabilities_json: String,
    pub sandbox_mode: String,
    pub sandbox_binding_json: String,
    pub manifest_json: String,
    pub content_sha256: String,
    pub lint_status: String,
    pub lint_findings_json: String,
    pub enabled: bool,
    pub installed_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct NewPluginV2 {
    pub slug: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source_kind: String,
    pub source_ref: String,
    pub state: PluginLifecycleState,
    pub capabilities_json: String,
    pub sandbox_mode: SandboxPolicyMode,
    pub sandbox_binding_json: String,
    pub manifest_json: String,
    pub content_sha256: String,
    pub lint_status: String,
    pub lint_findings_json: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginEventRecord {
    pub id: i64,
    pub plugin_slug: String,
    pub event_type: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub detail_redacted_json: String,
    pub actor: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxAuditRecord {
    pub id: i64,
    pub backend: String,
    pub mode: String,
    pub workspace_redacted: String,
    pub command_name: String,
    pub enforced: bool,
    pub decision: String,
    pub exit_code: Option<i32>,
    pub duration_ms: i64,
    pub detail_redacted: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct NewSandboxAudit {
    pub backend: String,
    pub mode: String,
    pub workspace_redacted: String,
    pub command_name: String,
    pub enforced: bool,
    pub decision: String,
    pub exit_code: Option<i32>,
    pub duration_ms: i64,
    pub detail_redacted: String,
}

fn map_plugin_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PluginV2Record> {
    Ok(PluginV2Record {
        id: r.get(0)?,
        slug: r.get(1)?,
        name: r.get(2)?,
        version: r.get(3)?,
        description: r.get(4)?,
        source_kind: r.get(5)?,
        source_ref: r.get(6)?,
        state: r.get(7)?,
        capabilities_json: r.get(8)?,
        sandbox_mode: r.get(9)?,
        sandbox_binding_json: r.get(10)?,
        manifest_json: r.get(11)?,
        content_sha256: r.get(12)?,
        lint_status: r.get(13)?,
        lint_findings_json: r.get(14)?,
        enabled: r.get::<_, i64>(15)? != 0,
        installed_at: r.get(16)?,
        updated_at: r.get(17)?,
    })
}

impl StateDb {
    pub fn upsert_plugin_v2(&self, item: &NewPluginV2) -> Result<PluginV2Record, StoreError> {
        let now = now_iso();
        let id = format!("plg_{}", random_hex(8)?);
        let desc = redact_secrets(&item.description).text;
        let source_ref = redact_secrets(&item.source_ref).text;
        let manifest = redact_secrets(&item.manifest_json).text;
        let findings = redact_secrets(&item.lint_findings_json).text;
        let enabled_i: i64 = if item.enabled { 1 } else { 0 };
        self.conn.execute(
            "INSERT INTO plugins_v2(
                id, slug, name, version, description, source_kind, source_ref, state,
                capabilities_json, sandbox_mode, sandbox_binding_json, manifest_json,
                content_sha256, lint_status, lint_findings_json, enabled, installed_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?17)
             ON CONFLICT(slug) DO UPDATE SET
                name = excluded.name,
                version = excluded.version,
                description = excluded.description,
                source_kind = excluded.source_kind,
                source_ref = excluded.source_ref,
                state = excluded.state,
                capabilities_json = excluded.capabilities_json,
                sandbox_mode = excluded.sandbox_mode,
                sandbox_binding_json = excluded.sandbox_binding_json,
                manifest_json = excluded.manifest_json,
                content_sha256 = excluded.content_sha256,
                lint_status = excluded.lint_status,
                lint_findings_json = excluded.lint_findings_json,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at",
            params![
                id,
                item.slug,
                item.name,
                item.version,
                desc,
                item.source_kind,
                source_ref,
                item.state.as_str(),
                item.capabilities_json,
                item.sandbox_mode.as_str(),
                item.sandbox_binding_json,
                manifest,
                item.content_sha256,
                item.lint_status,
                findings,
                enabled_i,
                now
            ],
        )?;
        self.get_plugin_v2(&item.slug)?
            .ok_or_else(|| StoreError::InvalidArg(format!("plugin '{}' not found", item.slug)))
    }

    pub fn get_plugin_v2(&self, slug: &str) -> Result<Option<PluginV2Record>, StoreError> {
        let rec = self
            .conn
            .query_row(
                "SELECT id, slug, name, version, description, source_kind, source_ref, state,
                        capabilities_json, sandbox_mode, sandbox_binding_json, manifest_json,
                        content_sha256, lint_status, lint_findings_json, enabled, installed_at, updated_at
                 FROM plugins_v2 WHERE slug = ?1",
                params![slug],
                map_plugin_row,
            )
            .optional()?;
        Ok(rec)
    }

    pub fn list_plugins_v2(&self) -> Result<Vec<PluginV2Record>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, name, version, description, source_kind, source_ref, state,
                    capabilities_json, sandbox_mode, sandbox_binding_json, manifest_json,
                    content_sha256, lint_status, lint_findings_json, enabled, installed_at, updated_at
             FROM plugins_v2 ORDER BY slug ASC",
        )?;
        let rows = stmt.query_map([], map_plugin_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn update_plugin_v2_state(
        &self,
        slug: &str,
        state: PluginLifecycleState,
        enabled: bool,
        lint_status: Option<&str>,
        lint_findings_json: Option<&str>,
    ) -> Result<PluginV2Record, StoreError> {
        let now = now_iso();
        let enabled_i: i64 = if enabled { 1 } else { 0 };
        let changed = if let (Some(ls), Some(lf)) = (lint_status, lint_findings_json) {
            self.conn.execute(
                "UPDATE plugins_v2
                 SET state = ?1, enabled = ?2, lint_status = ?3, lint_findings_json = ?4, updated_at = ?5
                 WHERE slug = ?6",
                params![state.as_str(), enabled_i, ls, redact_secrets(lf).text, now, slug],
            )?
        } else {
            self.conn.execute(
                "UPDATE plugins_v2 SET state = ?1, enabled = ?2, updated_at = ?3 WHERE slug = ?4",
                params![state.as_str(), enabled_i, now, slug],
            )?
        };
        if changed == 0 {
            return Err(StoreError::InvalidArg(format!("plugin '{slug}' not found")));
        }
        self.get_plugin_v2(slug)?
            .ok_or_else(|| StoreError::InvalidArg(format!("plugin '{slug}' not found")))
    }

    pub fn delete_plugin_v2(&self, slug: &str) -> Result<bool, StoreError> {
        let changed = self
            .conn
            .execute("DELETE FROM plugins_v2 WHERE slug = ?1", params![slug])?;
        Ok(changed > 0)
    }

    pub fn append_plugin_event(
        &self,
        plugin_slug: &str,
        event_type: &str,
        from_state: Option<&str>,
        to_state: Option<&str>,
        detail_json: &str,
        actor: &str,
    ) -> Result<PluginEventRecord, StoreError> {
        let now = now_iso();
        let detail_redacted = redact_secrets(detail_json).text;
        self.conn.execute(
            "INSERT INTO plugin_events(plugin_slug, event_type, from_state, to_state, detail_redacted_json, actor, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![plugin_slug, event_type, from_state, to_state, detail_redacted, actor, now],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(PluginEventRecord {
            id,
            plugin_slug: plugin_slug.to_string(),
            event_type: event_type.to_string(),
            from_state: from_state.map(str::to_string),
            to_state: to_state.map(str::to_string),
            detail_redacted_json: detail_redacted,
            actor: actor.to_string(),
            created_at: now,
        })
    }

    pub fn list_plugin_events(
        &self,
        plugin_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<PluginEventRecord>, StoreError> {
        let lim = limit.clamp(1, 200) as i64;
        let mut out = Vec::new();
        if let Some(slug) = plugin_slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, plugin_slug, event_type, from_state, to_state, detail_redacted_json, actor, created_at
                 FROM plugin_events WHERE plugin_slug = ?1 ORDER BY id DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![slug, lim], |r| {
                Ok(PluginEventRecord {
                    id: r.get(0)?,
                    plugin_slug: r.get(1)?,
                    event_type: r.get(2)?,
                    from_state: r.get(3)?,
                    to_state: r.get(4)?,
                    detail_redacted_json: r.get(5)?,
                    actor: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, plugin_slug, event_type, from_state, to_state, detail_redacted_json, actor, created_at
                 FROM plugin_events ORDER BY id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![lim], |r| {
                Ok(PluginEventRecord {
                    id: r.get(0)?,
                    plugin_slug: r.get(1)?,
                    event_type: r.get(2)?,
                    from_state: r.get(3)?,
                    to_state: r.get(4)?,
                    detail_redacted_json: r.get(5)?,
                    actor: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn append_sandbox_audit(
        &self,
        entry: &NewSandboxAudit,
    ) -> Result<SandboxAuditRecord, StoreError> {
        let now = now_iso();
        let ws_redacted = redact_secrets(&entry.workspace_redacted).text;
        let detail_redacted = redact_secrets(&entry.detail_redacted).text;
        let enforced_i: i64 = if entry.enforced { 1 } else { 0 };
        self.conn.execute(
            "INSERT INTO sandbox_audit_log(
                backend, mode, workspace_redacted, command_name, enforced, decision,
                exit_code, duration_ms, detail_redacted, created_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                entry.backend,
                entry.mode,
                ws_redacted,
                entry.command_name,
                enforced_i,
                entry.decision,
                entry.exit_code,
                entry.duration_ms,
                detail_redacted,
                now
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(SandboxAuditRecord {
            id,
            backend: entry.backend.clone(),
            mode: entry.mode.clone(),
            workspace_redacted: ws_redacted,
            command_name: entry.command_name.clone(),
            enforced: entry.enforced,
            decision: entry.decision.clone(),
            exit_code: entry.exit_code,
            duration_ms: entry.duration_ms,
            detail_redacted,
            created_at: now,
        })
    }

    pub fn list_sandbox_audit(&self, limit: usize) -> Result<Vec<SandboxAuditRecord>, StoreError> {
        let lim = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, backend, mode, workspace_redacted, command_name, enforced, decision,
                    exit_code, duration_ms, detail_redacted, created_at
             FROM sandbox_audit_log ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], |r| {
            Ok(SandboxAuditRecord {
                id: r.get(0)?,
                backend: r.get(1)?,
                mode: r.get(2)?,
                workspace_redacted: r.get(3)?,
                command_name: r.get(4)?,
                enforced: r.get::<_, i64>(5)? != 0,
                decision: r.get(6)?,
                exit_code: r.get(7)?,
                duration_ms: r.get(8)?,
                detail_redacted: r.get(9)?,
                created_at: r.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_sandbox_mode_setting(&self) -> Result<SandboxPolicyMode, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM state_meta WHERE key = ?1",
                params![SANDBOX_MODE_META_KEY],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => SandboxPolicyMode::from_str(&s).map_err(StoreError::InvalidArg),
            None => Ok(SandboxPolicyMode::Observe),
        }
    }

    pub fn set_sandbox_mode_setting(&self, mode: SandboxPolicyMode) -> Result<(), StoreError> {
        let now = now_iso();
        self.conn.execute(
            "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![SANDBOX_MODE_META_KEY, mode.as_str(), now],
        )?;
        Ok(())
    }

    pub fn health_check_pragmas(&self) -> Result<(String, usize), StoreError> {
        let ic: String = self
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
        let mut stmt = self.conn.prepare("PRAGMA foreign_key_check;")?;
        let fk = stmt.query_map([], |_| Ok(()))?.count();
        Ok((ic, fk))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SCHEMA_VERSION;

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("jeo-v14-{label}-{}", random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn verify_integrity_and_fk(db: &StateDb) {
        let ic: String = db
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ic, "ok");
        let mut stmt = db.conn.prepare("PRAGMA foreign_key_check;").unwrap();
        let fk_count = stmt.query_map([], |_| Ok(())).unwrap().count();
        assert_eq!(fk_count, 0);
    }

    #[test]
    fn v14_migration_from_v11_and_v13_is_lossless_and_idempotent() {
        for from_ver in [11_i64, 13_i64] {
            let dir = make_temp_dir(&format!("from-v{from_ver}"));
            let db_path = dir.join("state.db");
            {
                let db = StateDb::open(&db_path).unwrap();
                db.conn
                    .execute(
                        "INSERT INTO state_meta(key, value, updated_at) VALUES (?1, ?2, '2026-12-01T00:00:00Z')
                         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                        params![format!("marker_v{from_ver}"), format!("kept-{from_ver}")],
                    )
                    .unwrap();
                if from_ver == 13 {
                    db.conn
                        .execute(
                            "INSERT INTO milestones(id, slug, title, description, status, created_at, updated_at)
                             VALUES ('ms-v13-keep', 'ms-v13-keep', 'Kept v13 Milestone', '', 'active', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
                            [],
                        )
                        .unwrap();
                }
                db.conn
                    .execute_batch(
                        "DROP TABLE IF EXISTS sandbox_audit_log;
                         DROP TABLE IF EXISTS plugin_events;
                         DROP TABLE IF EXISTS plugins_v2;",
                    )
                    .unwrap();
                if from_ver == 11 {
                    db.conn
                        .execute_batch(
                            "DROP TABLE IF EXISTS workspace_assignments;
                             DROP TABLE IF EXISTS managed_repos;
                             DROP TABLE IF EXISTS milestone_links;
                             DROP TABLE IF EXISTS milestones;
                             DROP TABLE IF EXISTS bot_skills_v2;
                             DROP TABLE IF EXISTS bot_connectors;
                             DROP TABLE IF EXISTS connectors_v2;
                             DROP TABLE IF EXISTS automations_v2;
                             DROP TABLE IF EXISTS todo_items;
                             DROP TABLE IF EXISTS agent_recovery_actions;
                             DROP TABLE IF EXISTS agent_steps;
                             DROP TABLE IF EXISTS agent_runs;",
                        )
                        .unwrap();
                }
                db.conn
                    .execute_batch(&format!("PRAGMA user_version = {from_ver};"))
                    .unwrap();
            }

            let reopened = StateDb::open(&db_path).unwrap();
            let ver: i64 = reopened
                .conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(ver, SCHEMA_VERSION);
            assert_eq!(SCHEMA_VERSION, 15);
            let marker: String = reopened
                .conn
                .query_row(
                    "SELECT value FROM state_meta WHERE key = ?1",
                    params![format!("marker_v{from_ver}")],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(marker, format!("kept-{from_ver}"));
            if from_ver == 13 {
                let title: String = reopened
                    .conn
                    .query_row(
                        "SELECT title FROM milestones WHERE id = 'ms-v13-keep'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(title, "Kept v13 Milestone");
            }
            verify_integrity_and_fk(&reopened);

            // Idempotent reopen.
            drop(reopened);
            let again = StateDb::open(&db_path).unwrap();
            verify_integrity_and_fk(&again);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn plugins_v2_events_cascade_and_sandbox_audit_roundtrip() {
        let dir = make_temp_dir("crud");
        let db = StateDb::open(&dir.join("state.db")).unwrap();

        assert_eq!(
            db.get_sandbox_mode_setting().unwrap(),
            SandboxPolicyMode::Observe
        );
        db.set_sandbox_mode_setting(SandboxPolicyMode::Enforce)
            .unwrap();
        assert_eq!(
            db.get_sandbox_mode_setting().unwrap(),
            SandboxPolicyMode::Enforce
        );

        let rec = db
            .upsert_plugin_v2(&NewPluginV2 {
                slug: "demo-check".into(),
                name: "Demo Check".into(),
                version: "1.0.0".into(),
                description: "safe plugin".into(),
                source_kind: "folder".into(),
                source_ref: "/tmp/demo-check".into(),
                state: PluginLifecycleState::Verified,
                capabilities_json: r#"["read_only"]"#.into(),
                sandbox_mode: SandboxPolicyMode::Enforce,
                sandbox_binding_json: r#"{"mode":"enforce","egress":"deny"}"#.into(),
                manifest_json: "{}".into(),
                content_sha256: "a".repeat(64),
                lint_status: "clean".into(),
                lint_findings_json: "[]".into(),
                enabled: false,
            })
            .unwrap();
        assert_eq!(rec.state, "verified");
        assert!(!rec.enabled);

        let ev = db
            .append_plugin_event(
                "demo-check",
                "installed",
                None,
                Some("verified"),
                r#"{"note":"ok"}"#,
                "owner",
            )
            .unwrap();
        assert_eq!(ev.plugin_slug, "demo-check");
        assert_eq!(
            db.list_plugin_events(Some("demo-check"), 10).unwrap().len(),
            1
        );

        let updated = db
            .update_plugin_v2_state("demo-check", PluginLifecycleState::Active, true, None, None)
            .unwrap();
        assert_eq!(updated.state, "active");
        assert!(updated.enabled);

        let audit = db
            .append_sandbox_audit(&NewSandboxAudit {
                backend: "seatbelt".into(),
                mode: "enforce".into(),
                workspace_redacted: "<workspace>".into(),
                command_name: "sh".into(),
                enforced: true,
                decision: "run_sandboxed".into(),
                exit_code: Some(0),
                duration_ms: 12,
                detail_redacted: "api_key: sk-ant-api03-TESTSECRET1234567890".into(),
            })
            .unwrap();
        assert!(!audit.detail_redacted.contains("TESTSECRET1234567890"));
        assert_eq!(db.list_sandbox_audit(10).unwrap().len(), 1);

        assert!(db.delete_plugin_v2("demo-check").unwrap());
        assert!(db
            .list_plugin_events(Some("demo-check"), 10)
            .unwrap()
            .is_empty());
        verify_integrity_and_fk(&db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
