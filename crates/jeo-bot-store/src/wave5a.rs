//! Wave 5A SQLite schema v10 (`artifacts`, `artifact_versions`, `space_files`, `peer_acl_tokens`)
//! and lossless CRUD operations.

use crate::{now_iso, StateDb, StoreError};
use jeo_bot_types::{
    ArtifactFormat, ArtifactRecord, ArtifactVersionRecord, PeerCaptureRequestRecord, PeerRole,
    PeerTokenRecord, SpaceFileRecord,
};
use rusqlite::{params, OptionalExtension, Row};
use std::str::FromStr;

pub const PEER_CAPTURE_REQUESTS_SQL: &str = "
CREATE TABLE IF NOT EXISTS peer_capture_requests (
    id TEXT PRIMARY KEY,
    peer_id TEXT NOT NULL,
    role TEXT NOT NULL,
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    space_slug TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL,
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_peer_capture_requests_status_created
    ON peer_capture_requests(status, created_at DESC);
";

pub const SCHEMA_V10_SQL: &str = "
CREATE TABLE IF NOT EXISTS peer_acl_tokens (
    id TEXT PRIMARY KEY,
    token_sha256 TEXT NOT NULL UNIQUE,
    role TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'default',
    space_slug TEXT NOT NULL DEFAULT 'main',
    bot_slug TEXT,
    label TEXT NOT NULL DEFAULT '',
    revoked INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    expires_at TEXT,
    revoked_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_peer_acl_tokens_role_revoked
    ON peer_acl_tokens(role, revoked);

CREATE TABLE IF NOT EXISTS peer_capture_requests (
    id TEXT PRIMARY KEY,
    peer_id TEXT NOT NULL,
    role TEXT NOT NULL,
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    space_slug TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL,
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_peer_capture_requests_status_created
    ON peer_capture_requests(status, created_at DESC);

CREATE TABLE IF NOT EXISTS artifacts (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL DEFAULT 'main',
    bot_slug TEXT,
    title TEXT NOT NULL,
    format TEXT NOT NULL,
    language TEXT,
    current_version INTEGER NOT NULL DEFAULT 1,
    content_sha256 TEXT NOT NULL,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_artifacts_space_updated
    ON artifacts(space_slug, updated_at DESC);

CREATE TABLE IF NOT EXISTS artifact_versions (
    artifact_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    content TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    note TEXT,
    actor TEXT NOT NULL DEFAULT 'owner',
    created_at TEXT NOT NULL,
    PRIMARY KEY (artifact_id, version),
    FOREIGN KEY (artifact_id) REFERENCES artifacts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS space_files (
    id TEXT PRIMARY KEY,
    space_slug TEXT NOT NULL,
    rel_path TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (space_slug, rel_path)
);
CREATE INDEX IF NOT EXISTS idx_space_files_space_updated
    ON space_files(space_slug, updated_at DESC);
";

/// R2-M6: Unicode case-folding for cross-filesystem collision checks (APFS folds Unicode,
/// including `é`/`É` and sharp-s `ß`/`ẞ` -> `"ss"`).
pub fn unicode_case_fold_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'İ' | 'ı' => out.push('i'),
            _ => {
                for lc in c.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

/// P3-M1 / P3-L6: Fail-closed check whether a `peer_acl_tokens` row is currently active.
pub(crate) fn is_peer_token_active(
    revoked: bool,
    revoked_at: Option<&str>,
    expires_at: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    if revoked || revoked_at.is_some() {
        return false;
    }
    match expires_at {
        Some(s) => match chrono::DateTime::parse_from_rfc3339(s) {
            Ok(dt) => dt.with_timezone(&chrono::Utc) > now,
            Err(_) => false,
        },
        None => true,
    }
}

fn row_to_peer_token(row: &Row<'_>) -> rusqlite::Result<PeerTokenRecord> {
    let role_s: String = row.get(2)?;
    let role = PeerRole::from_str(&role_s).map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unknown stored peer role '{role_s}'"),
            )),
        )
    })?;
    Ok(PeerTokenRecord {
        id: row.get(0)?,
        token_sha256: row.get(1)?,
        role,
        scope: row.get(3)?,
        space_slug: row.get(4)?,
        label: row.get(5)?,
        revoked: row.get::<_, i64>(6)? != 0,
        created_at: row.get(7)?,
        expires_at: row.get(8)?,
        revoked_at: row.get(9)?,
        bot_slug: row.get(10)?,
    })
}

fn row_to_peer_capture_request(row: &Row<'_>) -> rusqlite::Result<PeerCaptureRequestRecord> {
    Ok(PeerCaptureRequestRecord {
        id: row.get(0)?,
        peer_id: row.get(1)?,
        role: row.get(2)?,
        kind: row.get(3)?,
        scope: row.get(4)?,
        space_slug: row.get(5)?,
        reason: row.get(6)?,
        status: row.get(7)?,
        created_at: row.get(8)?,
        resolved_at: row.get(9)?,
    })
}

fn row_to_artifact(row: &Row<'_>) -> rusqlite::Result<ArtifactRecord> {
    let fmt_s: String = row.get(4)?;
    Ok(ArtifactRecord {
        id: row.get(0)?,
        space_slug: row.get(1)?,
        bot_slug: row.get(2)?,
        title: row.get(3)?,
        format: ArtifactFormat::from_str(&fmt_s).unwrap_or(ArtifactFormat::Markdown),
        language: row.get(5)?,
        current_version: row.get::<_, i64>(6)?.max(0) as u32,
        content_sha256: row.get(7)?,
        size_bytes: row.get::<_, i64>(8)?.max(0) as u64,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn row_to_artifact_version(row: &Row<'_>) -> rusqlite::Result<ArtifactVersionRecord> {
    Ok(ArtifactVersionRecord {
        artifact_id: row.get(0)?,
        version: row.get::<_, i64>(1)?.max(0) as u32,
        content: row.get(2)?,
        content_sha256: row.get(3)?,
        size_bytes: row.get::<_, i64>(4)?.max(0) as u64,
        note: row.get(5)?,
        actor: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn row_to_space_file(row: &Row<'_>) -> rusqlite::Result<SpaceFileRecord> {
    Ok(SpaceFileRecord {
        id: row.get(0)?,
        space_slug: row.get(1)?,
        rel_path: row.get(2)?,
        mime_type: row.get(3)?,
        size_bytes: row.get::<_, i64>(4)?.max(0) as u64,
        sha256: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

impl StateDb {
    // ---------- PeerACL tokens ----------

    pub fn insert_peer_token(&self, rec: &PeerTokenRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO peer_acl_tokens(
                id, token_sha256, role, scope, space_slug, label,
                revoked, created_at, expires_at, revoked_at, bot_slug
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                rec.id,
                rec.token_sha256,
                rec.role.as_str(),
                rec.scope,
                rec.space_slug,
                rec.label,
                if rec.revoked { 1i64 } else { 0i64 },
                rec.created_at,
                rec.expires_at,
                rec.revoked_at,
                rec.bot_slug,
            ],
        )?;
        Ok(())
    }

    pub fn get_peer_token_by_sha256(
        &self,
        digest: &str,
    ) -> Result<Option<PeerTokenRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, token_sha256, role, scope, space_slug, label,
                        revoked, created_at, expires_at, revoked_at, bot_slug
                 FROM peer_acl_tokens
                 WHERE token_sha256 = ?1",
                params![digest],
                row_to_peer_token,
            )
            .optional()?)
    }

    pub fn list_peer_tokens(
        &self,
        include_revoked: bool,
    ) -> Result<Vec<PeerTokenRecord>, StoreError> {
        let sql = if include_revoked {
            "SELECT id, token_sha256, role, scope, space_slug, label,
                    revoked, created_at, expires_at, revoked_at, bot_slug
             FROM peer_acl_tokens
             ORDER BY created_at DESC"
        } else {
            "SELECT id, token_sha256, role, scope, space_slug, label,
                    revoked, created_at, expires_at, revoked_at, bot_slug
             FROM peer_acl_tokens
             WHERE revoked = 0
             ORDER BY created_at DESC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], row_to_peer_token)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn revoke_peer_token(&self, id: &str) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_revoke_peer_token", |conn| {
            let n = conn.execute(
                "UPDATE peer_acl_tokens
                 SET revoked = 1, revoked_at = COALESCE(revoked_at, ?2)
                 WHERE id = ?1",
                params![id, ts],
            )?;
            if n > 0 {
                // P4-L3: Expire pending capture requests and pending Sentinel approvals owned by this token.
                let _ = conn.execute(
                    "UPDATE peer_capture_requests
                     SET status = 'expired', resolved_at = COALESCE(resolved_at, ?2)
                     WHERE peer_id = ?1 AND status = 'pending'",
                    params![id, ts],
                )?;
                let _ = conn.execute(
                    "UPDATE sentinel_approvals
                     SET status = 'expired', updated_at = ?2
                     WHERE session_id = ?1 AND status = 'pending'",
                    params![id, ts],
                )?;
            }
            Ok(n > 0)
        })
    }

    // ---------- Peer credential capture requests (M-9) ----------

    pub fn insert_peer_capture_request(
        &self,
        rec: &PeerCaptureRequestRecord,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO peer_capture_requests(
                id, peer_id, role, kind, scope, space_slug, reason, status, created_at, resolved_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                rec.id,
                rec.peer_id,
                rec.role,
                rec.kind,
                rec.scope,
                rec.space_slug,
                rec.reason,
                rec.status,
                rec.created_at,
                rec.resolved_at,
            ],
        )?;
        Ok(())
    }

    /// L6: Find an existing pending capture request for `(peer_id, scope)` to avoid duplicates on reinstall.
    pub fn find_pending_peer_capture_request(
        &self,
        peer_id: &str,
        scope: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM peer_capture_requests
                 WHERE peer_id = ?1 AND scope = ?2 AND status = 'pending'
                 ORDER BY created_at DESC LIMIT 1",
                params![peer_id, scope],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// L6: Dismiss all pending capture requests belonging to a removed skill or peer.
    pub fn dismiss_pending_peer_capture_requests_for_peer(
        &self,
        peer_id: &str,
    ) -> Result<usize, StoreError> {
        let ts = now_iso();
        Ok(self.conn.execute(
            "UPDATE peer_capture_requests
             SET status = 'dismissed', resolved_at = COALESCE(resolved_at, ?2)
             WHERE peer_id = ?1 AND status = 'pending'",
            params![peer_id, ts],
        )?)
    }

    pub fn expire_stale_peer_capture_requests(&self) -> Result<usize, StoreError> {
        let now = chrono::Utc::now();
        let cutoff = now - chrono::Duration::hours(24);
        let now_s = now_iso();
        let mut stale_ids = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT r.id, r.peer_id, r.created_at, t.id, t.revoked, t.revoked_at, t.expires_at
                 FROM peer_capture_requests r
                 LEFT JOIN peer_acl_tokens t ON t.id = r.peer_id
                 WHERE r.status = 'pending'",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })?;
            for r in rows {
                let (id, peer_id, created_at, tok_id, revoked, revoked_at, expires_at) = r?;
                let token_active = peer_id.starts_with("host:")
                    || (tok_id.is_some()
                        && is_peer_token_active(
                            revoked.unwrap_or(1) != 0,
                            revoked_at.as_deref(),
                            expires_at.as_deref(),
                            now,
                        ));
                let fresh_24h = chrono::DateTime::parse_from_rfc3339(&created_at)
                    .is_ok_and(|dt| dt.with_timezone(&chrono::Utc) > cutoff);
                if !token_active || !fresh_24h {
                    stale_ids.push(id);
                }
            }
        }
        let mut expired = 0usize;
        for id in stale_ids {
            expired += self.conn.execute(
                "UPDATE peer_capture_requests
                 SET status = 'expired', resolved_at = COALESCE(resolved_at, ?2)
                 WHERE id = ?1 AND status = 'pending'",
                params![id, now_s],
            )?;
        }
        Ok(expired)
    }

    pub fn list_pending_peer_capture_requests(
        &self,
    ) -> Result<Vec<PeerCaptureRequestRecord>, StoreError> {
        let _ = self.expire_stale_peer_capture_requests()?;
        let now = chrono::Utc::now();
        let cutoff = now - chrono::Duration::hours(24);
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.peer_id, r.role, r.kind, r.scope, r.space_slug, r.reason, r.status, r.created_at, r.resolved_at,
                    t.id, t.revoked, t.revoked_at, t.expires_at
             FROM peer_capture_requests r
             LEFT JOIN peer_acl_tokens t ON t.id = r.peer_id
             WHERE r.status = 'pending'
             ORDER BY r.created_at DESC
             LIMIT 200",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row_to_peer_capture_request(row)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<i64>>(11)?,
                row.get::<_, Option<String>>(12)?,
                row.get::<_, Option<String>>(13)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (rec, tok_id, revoked, revoked_at, expires_at) = r?;
            let active = rec.peer_id.starts_with("host:")
                || (tok_id.is_some()
                    && is_peer_token_active(
                        revoked.unwrap_or(1) != 0,
                        revoked_at.as_deref(),
                        expires_at.as_deref(),
                        now,
                    ));
            let fresh_24h = chrono::DateTime::parse_from_rfc3339(&rec.created_at)
                .is_ok_and(|dt| dt.with_timezone(&chrono::Utc) > cutoff);
            if active && fresh_24h {
                out.push(rec);
            }
        }
        Ok(out)
    }

    pub fn list_peer_capture_requests(
        &self,
        status_filter: Option<&str>,
    ) -> Result<Vec<PeerCaptureRequestRecord>, StoreError> {
        let trimmed = status_filter.map(str::trim).filter(|s| !s.is_empty());
        if trimmed == Some("pending") {
            return self.list_pending_peer_capture_requests();
        }
        let mut out = Vec::new();
        if let Some(st) = trimmed {
            let mut stmt = self.conn.prepare(
                "SELECT id, peer_id, role, kind, scope, space_slug, reason, status, created_at, resolved_at
                 FROM peer_capture_requests
                 WHERE status = ?1
                 ORDER BY created_at DESC
                 LIMIT 200",
            )?;
            let rows = stmt.query_map(params![st], row_to_peer_capture_request)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, peer_id, role, kind, scope, space_slug, reason, status, created_at, resolved_at
                 FROM peer_capture_requests
                 ORDER BY created_at DESC
                 LIMIT 200",
            )?;
            let rows = stmt.query_map([], row_to_peer_capture_request)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn resolve_peer_capture_request(&self, id: &str, status: &str) -> Result<bool, StoreError> {
        let clean_status = status.trim();
        if !matches!(clean_status, "resolved" | "dismissed") {
            return Err(StoreError::InvalidArg(format!(
                "invalid capture request status '{clean_status}' (expected: resolved, dismissed)"
            )));
        }
        let ts = now_iso();
        let n = self.conn.execute(
            "UPDATE peer_capture_requests
             SET status = ?2, resolved_at = ?3
             WHERE id = ?1 AND status = 'pending'",
            params![id, clean_status, ts],
        )?;
        Ok(n > 0)
    }

    pub fn count_pending_peer_capture_requests(
        &self,
        peer_id: Option<&str>,
    ) -> Result<usize, StoreError> {
        let _ = self.expire_stale_peer_capture_requests()?;
        let now = chrono::Utc::now();
        let cutoff = now - chrono::Duration::hours(24);
        let filter_pid = peer_id.map(str::trim).filter(|s| !s.is_empty());
        let mut stmt = self.conn.prepare(
            "SELECT r.peer_id, r.created_at, t.id, t.revoked, t.revoked_at, t.expires_at
             FROM peer_capture_requests r
             LEFT JOIN peer_acl_tokens t ON t.id = r.peer_id
             WHERE r.status = 'pending' AND (?1 IS NULL OR r.peer_id = ?1)",
        )?;
        let rows = stmt.query_map(params![filter_pid], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut count = 0usize;
        for r in rows {
            let (peer_id, created_at, tok_id, revoked, revoked_at, expires_at) = r?;
            let active = peer_id.starts_with("host:")
                || (tok_id.is_some()
                    && is_peer_token_active(
                        revoked.unwrap_or(1) != 0,
                        revoked_at.as_deref(),
                        expires_at.as_deref(),
                        now,
                    ));
            let fresh_24h = chrono::DateTime::parse_from_rfc3339(&created_at)
                .is_ok_and(|dt| dt.with_timezone(&chrono::Utc) > cutoff);
            if active && fresh_24h {
                count += 1;
            }
        }
        Ok(count)
    }

    // ---------- Artifact Builder ----------

    pub fn create_artifact(
        &self,
        artifact: &ArtifactRecord,
        content: &str,
        note: Option<&str>,
        actor: &str,
    ) -> Result<ArtifactVersionRecord, StoreError> {
        let ts = artifact.created_at.clone();
        let ver = ArtifactVersionRecord {
            artifact_id: artifact.id.clone(),
            version: 1,
            content: content.to_string(),
            content_sha256: artifact.content_sha256.clone(),
            size_bytes: artifact.size_bytes,
            note: note.map(|s| s.to_string()),
            actor: actor.to_string(),
            created_at: ts.clone(),
        };
        self.with_savepoint("sp_artifact_create", |conn| {
            conn.execute(
                "INSERT INTO artifacts(
                    id, space_slug, bot_slug, title, format, language,
                    current_version, content_sha256, size_bytes, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8, ?9, ?10)",
                params![
                    artifact.id,
                    artifact.space_slug,
                    artifact.bot_slug,
                    artifact.title,
                    artifact.format.as_str(),
                    artifact.language,
                    artifact.content_sha256,
                    artifact.size_bytes as i64,
                    artifact.created_at,
                    artifact.updated_at,
                ],
            )?;
            conn.execute(
                "INSERT INTO artifact_versions(
                    artifact_id, version, content, content_sha256, size_bytes, note, actor, created_at
                 ) VALUES (?1, 1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    ver.artifact_id,
                    ver.content,
                    ver.content_sha256,
                    ver.size_bytes as i64,
                    ver.note,
                    ver.actor,
                    ver.created_at,
                ],
            )?;
            Ok(())
        })?;
        Ok(ver)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_artifact_new_version(
        &self,
        id: &str,
        title: Option<&str>,
        language: Option<&str>,
        content: &str,
        content_sha256: &str,
        size_bytes: u64,
        note: Option<&str>,
        actor: &str,
    ) -> Result<Option<(ArtifactRecord, ArtifactVersionRecord)>, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_artifact_update", |conn| {
            let existing: Option<ArtifactRecord> = conn
                .query_row(
                    "SELECT id, space_slug, bot_slug, title, format, language,
                            current_version, content_sha256, size_bytes, created_at, updated_at
                     FROM artifacts WHERE id = ?1",
                    params![id],
                    row_to_artifact,
                )
                .optional()?;
            let Some(mut art) = existing else {
                return Ok(None);
            };
            let next_ver = art.current_version.saturating_add(1);
            if let Some(t) = title {
                art.title = t.to_string();
            }
            if let Some(l) = language {
                art.language = if l.trim().is_empty() {
                    None
                } else {
                    Some(l.trim().to_string())
                };
            }
            art.current_version = next_ver;
            art.content_sha256 = content_sha256.to_string();
            art.size_bytes = size_bytes;
            art.updated_at = ts.clone();

            conn.execute(
                "UPDATE artifacts
                 SET title = ?2, language = ?3, current_version = ?4,
                     content_sha256 = ?5, size_bytes = ?6, updated_at = ?7
                 WHERE id = ?1",
                params![
                    art.id,
                    art.title,
                    art.language,
                    art.current_version as i64,
                    art.content_sha256,
                    art.size_bytes as i64,
                    art.updated_at,
                ],
            )?;
            let ver = ArtifactVersionRecord {
                artifact_id: art.id.clone(),
                version: next_ver,
                content: content.to_string(),
                content_sha256: content_sha256.to_string(),
                size_bytes,
                note: note.map(|s| s.to_string()),
                actor: actor.to_string(),
                created_at: ts,
            };
            conn.execute(
                "INSERT INTO artifact_versions(
                    artifact_id, version, content, content_sha256, size_bytes, note, actor, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    ver.artifact_id,
                    ver.version as i64,
                    ver.content,
                    ver.content_sha256,
                    ver.size_bytes as i64,
                    ver.note,
                    ver.actor,
                    ver.created_at,
                ],
            )?;
            Ok(Some((art, ver)))
        })
    }

    pub fn list_artifacts(
        &self,
        space_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ArtifactRecord>, StoreError> {
        let cap = limit.clamp(1, 500) as i64;
        let mut out = Vec::new();
        if let Some(sp) = space_slug.filter(|s| !s.trim().is_empty()) {
            let mut stmt = self.conn.prepare(
                "SELECT id, space_slug, bot_slug, title, format, language,
                        current_version, content_sha256, size_bytes, created_at, updated_at
                 FROM artifacts
                 WHERE space_slug = ?1
                 ORDER BY updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![sp.trim(), cap], row_to_artifact)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, space_slug, bot_slug, title, format, language,
                        current_version, content_sha256, size_bytes, created_at, updated_at
                 FROM artifacts
                 ORDER BY updated_at DESC
                 LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![cap], row_to_artifact)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn get_artifact(&self, id: &str) -> Result<Option<ArtifactRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space_slug, bot_slug, title, format, language,
                        current_version, content_sha256, size_bytes, created_at, updated_at
                 FROM artifacts WHERE id = ?1",
                params![id],
                row_to_artifact,
            )
            .optional()?)
    }

    pub fn get_artifact_version(
        &self,
        id: &str,
        version: u32,
    ) -> Result<Option<ArtifactVersionRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT artifact_id, version, content, content_sha256, size_bytes, note, actor, created_at
                 FROM artifact_versions
                 WHERE artifact_id = ?1 AND version = ?2",
                params![id, version as i64],
                row_to_artifact_version,
            )
            .optional()?)
    }

    pub fn list_artifact_versions(
        &self,
        id: &str,
    ) -> Result<Vec<ArtifactVersionRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT artifact_id, version, content, content_sha256, size_bytes, note, actor, created_at
             FROM artifact_versions
             WHERE artifact_id = ?1
             ORDER BY version DESC",
        )?;
        let rows = stmt.query_map(params![id], row_to_artifact_version)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn rollback_artifact_to_version(
        &self,
        id: &str,
        target_version: u32,
        actor: &str,
    ) -> Result<Option<(ArtifactRecord, ArtifactVersionRecord)>, StoreError> {
        let Some(old_ver) = self.get_artifact_version(id, target_version)? else {
            return Ok(None);
        };
        let note = format!("rollback to v{target_version}");
        self.update_artifact_new_version(
            id,
            None,
            None,
            &old_ver.content,
            &old_ver.content_sha256,
            old_ver.size_bytes,
            Some(&note),
            actor,
        )
    }

    pub fn delete_artifact(&self, id: &str) -> Result<bool, StoreError> {
        let n = self
            .conn
            .execute("DELETE FROM artifacts WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    // ---------- Managed Your files vault ----------

    pub fn upsert_space_file(&self, rec: &SpaceFileRecord) -> Result<SpaceFileRecord, StoreError> {
        self.with_savepoint("sp_space_file_upsert", |conn| {
            let existing_id: Option<String> = conn
                .query_row(
                    "SELECT id FROM space_files WHERE space_slug = ?1 AND rel_path = ?2",
                    params![rec.space_slug, rec.rel_path],
                    |r| r.get(0),
                )
                .optional()?;
            let eff_id = existing_id.unwrap_or_else(|| rec.id.clone());
            conn.execute(
                "INSERT INTO space_files(
                    id, space_slug, rel_path, mime_type, size_bytes, sha256, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(space_slug, rel_path) DO UPDATE SET
                    mime_type = excluded.mime_type,
                    size_bytes = excluded.size_bytes,
                    sha256 = excluded.sha256,
                    updated_at = excluded.updated_at",
                params![
                    eff_id,
                    rec.space_slug,
                    rec.rel_path,
                    rec.mime_type,
                    rec.size_bytes as i64,
                    rec.sha256,
                    rec.created_at,
                    rec.updated_at,
                ],
            )?;
            let stored = conn.query_row(
                "SELECT id, space_slug, rel_path, mime_type, size_bytes, sha256, created_at, updated_at
                 FROM space_files WHERE space_slug = ?1 AND rel_path = ?2",
                params![rec.space_slug, rec.rel_path],
                row_to_space_file,
            )?;
            Ok(stored)
        })
    }

    pub fn list_space_files(&self, space_slug: &str) -> Result<Vec<SpaceFileRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, space_slug, rel_path, mime_type, size_bytes, sha256, created_at, updated_at
             FROM space_files
             WHERE space_slug = ?1
             ORDER BY rel_path ASC",
        )?;
        let rows = stmt.query_map(params![space_slug], row_to_space_file)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_space_file(
        &self,
        space_slug: &str,
        rel_path: &str,
    ) -> Result<Option<SpaceFileRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space_slug, rel_path, mime_type, size_bytes, sha256, created_at, updated_at
                 FROM space_files WHERE space_slug = ?1 AND rel_path = ?2",
                params![space_slug, rel_path],
                row_to_space_file,
            )
            .optional()?)
    }

    pub fn has_case_insensitive_space_file_collision(
        &self,
        space_slug: &str,
        rel_path: &str,
    ) -> Result<Option<String>, StoreError> {
        // R2-M6: Unicode case-fold in Rust (SQLite LOWER() is ASCII-only while APFS folds Unicode).
        let target_folded = unicode_case_fold_path(rel_path);
        let mut stmt = self
            .conn
            .prepare("SELECT rel_path FROM space_files WHERE space_slug = ?1")?;
        let rows = stmt.query_map(params![space_slug], |r| r.get::<_, String>(0))?;
        for r in rows {
            let existing = r?;
            if existing != rel_path && unicode_case_fold_path(&existing) == target_folded {
                return Ok(Some(existing));
            }
        }
        Ok(None)
    }

    pub fn delete_space_file(&self, space_slug: &str, rel_path: &str) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "DELETE FROM space_files WHERE space_slug = ?1 AND rel_path = ?2",
            params![space_slug, rel_path],
        )?;
        Ok(n > 0)
    }

    /// Atomic online SQLite backup snapshot via `VACUUM INTO` to a nonexistent destination path.
    pub fn vacuum_into(&self, dst: &std::path::Path) -> Result<(), StoreError> {
        let escaped = dst
            .to_str()
            .ok_or_else(|| StoreError::InvalidArg("non-UTF-8 backup destination".into()))?
            .replace('\'', "''");
        self.conn
            .execute_batch(&format!("VACUUM INTO '{escaped}';"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BotHome, SCHEMA_VERSION};
    use rusqlite::Connection;

    fn seed_v5_db(path: &std::path::Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 5;
             CREATE TABLE state_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT NOT NULL);
             INSERT INTO state_meta VALUES ('pending_wal_scrub', '0', '2026-01-01T00:00:00Z');
             CREATE TABLE bot_rooms (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 created_at TEXT NOT NULL
             );
             CREATE TABLE bot_room_members (
                 room_id TEXT NOT NULL,
                 slug TEXT NOT NULL,
                 stopped_through_seq INTEGER NOT NULL DEFAULT 0,
                 joined_at TEXT NOT NULL,
                 PRIMARY KEY (room_id, slug),
                 FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
             );
             CREATE TABLE tasks (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 bot_slug TEXT NOT NULL, title TEXT NOT NULL, prompt TEXT NOT NULL,
                 state TEXT NOT NULL, mode TEXT NOT NULL, provider TEXT, model TEXT,
                 requested_thinking TEXT NOT NULL DEFAULT 'auto',
                 effective_thinking TEXT, thinking_note TEXT,
                 stage TEXT NOT NULL DEFAULT 'queued', route_summary TEXT,
                 fallback_count INTEGER NOT NULL DEFAULT 0, latency_ms INTEGER,
                 result_text TEXT, error_text TEXT, confirm_question TEXT,
                 confirm_options_json TEXT NOT NULL DEFAULT '[]',
                 confirm_choice_index INTEGER, confirm_choice_label TEXT,
                 parent_task_id INTEGER, owner_pid INTEGER, options_json TEXT,
                 kg_episode_id TEXT, created_at TEXT NOT NULL, started_at TEXT,
                 updated_at TEXT NOT NULL, finished_at TEXT
             );
             CREATE TABLE bot_memories (
                 id TEXT PRIMARY KEY,
                 bot_slug TEXT NOT NULL,
                 source TEXT NOT NULL,
                 content TEXT NOT NULL,
                 tags_json TEXT NOT NULL,
                 normalized_key TEXT NOT NULL,
                 created_at TEXT NOT NULL
             );
             INSERT INTO bot_memories VALUES ('m1', 'sec', 'user', 'keep v5 row', '[]', 'keep v5 row', '2026-01-01T00:00:00Z');",
        )
        .unwrap();
    }

    #[test]
    fn migrate_v5_and_v9_to_v10_lossless_and_idempotent() {
        let base =
            std::env::temp_dir().join(format!("jeo-w5a-mig-{}", crate::random_hex(6).unwrap()));
        std::fs::create_dir_all(&base).unwrap();

        // v5 -> v10
        let v5_home = BotHome::new(base.join("v5"));
        std::fs::create_dir_all(&v5_home.root).unwrap();
        seed_v5_db(&v5_home.db_path());
        let db1 = v5_home.open_db().unwrap();
        let ver1: i64 = db1
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver1, SCHEMA_VERSION);
        assert!(ver1 >= 10);
        let kept: i64 = db1
            .conn
            .query_row(
                "SELECT COUNT(*) FROM bot_memories WHERE id = 'm1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
        let integ: String = db1
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integ, "ok");
        drop(db1);

        // Idempotent 2nd open
        let db2 = v5_home.open_db().unwrap();
        let ver2: i64 = db2
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver2, SCHEMA_VERSION);
        let kept2: i64 = db2
            .conn
            .query_row(
                "SELECT COUNT(*) FROM bot_memories WHERE id = 'm1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept2, 1);
        drop(db2);

        // v9 -> v10
        let v9_home = BotHome::new(base.join("v9"));
        std::fs::create_dir_all(&v9_home.root).unwrap();
        let seeded_v10 = v9_home.open_db().unwrap();
        seeded_v10
            .conn
            .execute_batch(
                "DROP TABLE IF EXISTS peer_acl_tokens;
                 DROP TABLE IF EXISTS artifact_versions;
                 DROP TABLE IF EXISTS artifacts;
                 DROP TABLE IF EXISTS space_files;
                 PRAGMA user_version = 9;",
            )
            .unwrap();
        drop(seeded_v10);

        let v9_db = v9_home.open_db().unwrap();
        let v9_ver: i64 = v9_db
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v9_ver, SCHEMA_VERSION);
        // Verify new tables exist and work
        let tok = PeerTokenRecord {
            id: "tok1".into(),
            token_sha256: "a".repeat(64),
            role: PeerRole::Readonly,
            scope: "default".into(),
            space_slug: "main".into(),
            bot_slug: None,
            label: "test".into(),
            revoked: false,
            created_at: now_iso(),
            expires_at: None,
            revoked_at: None,
        };
        v9_db.insert_peer_token(&tok).unwrap();
        assert!(v9_db
            .get_peer_token_by_sha256(&"a".repeat(64))
            .unwrap()
            .is_some());
        drop(v9_db);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn wave5a_pass3_r2_l4_and_m6_store_regressions() {
        // R2-M6: Unicode case-folding matches accented and sharp-s variants.
        assert_eq!(
            unicode_case_fold_path("é노트.txt"),
            unicode_case_fold_path("É노트.txt")
        );
        assert_eq!(
            unicode_case_fold_path("ß.txt"),
            unicode_case_fold_path("ẞ.txt")
        );
        assert_ne!(
            unicode_case_fold_path("a.txt"),
            unicode_case_fold_path("b.txt")
        );

        // R2-L4: write_private_file succeeds through symlinked parent dir without chmodding parent,
        // and refuses a symlinked leaf file.
        let base = std::env::temp_dir().join(format!("jeo-r2l4-{}", crate::random_hex(6).unwrap()));
        let real_parent = base.join("real");
        std::fs::create_dir_all(&real_parent).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&real_parent, std::fs::Permissions::from_mode(0o755)).unwrap();
            let link_parent = base.join("linkdir");
            std::os::unix::fs::symlink(&real_parent, &link_parent).unwrap();
            let out = link_parent.join("out.json");
            crate::write_private_file(&out, b"{\"ok\":true}").unwrap();
            assert_eq!(std::fs::read_to_string(&out).unwrap(), "{\"ok\":true}");
            assert_eq!(
                std::fs::symlink_metadata(&real_parent)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o755,
                "pre-existing parent mode must remain 0755"
            );
            let leaf_link = base.join("leaf-link.json");
            std::os::unix::fs::symlink(&out, &leaf_link).unwrap();
            assert!(
                crate::write_private_file(&leaf_link, b"nope").is_err(),
                "symlinked leaf file must be refused"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
