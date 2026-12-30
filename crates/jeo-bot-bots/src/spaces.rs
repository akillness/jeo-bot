//! D4: `Spaces` v1 — multi-domain container scoping workspace, default bot, access mode,
//! KG namespace, browser profile, and sandbox mode under `$JEO_BOT_HOME/spaces/<slug>/`.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{validate_bot_slug, validate_workspace_not_containing_home};
use jeo_bot_store::{ensure_private_dir, now_iso, NewActivityEvent};
use jeo_bot_types::{AccessMode, SandboxMode, SpaceRecord};
use std::path::PathBuf;

pub struct SpaceCreateRequest {
    pub slug: String,
    pub display_name: Option<String>,
    pub workspace_path: PathBuf,
    pub default_bot: Option<String>,
    pub access_mode: AccessMode,
    pub kg_namespace: Option<String>,
    pub sandbox_mode: SandboxMode,
}

#[derive(Default)]
pub struct SpaceUpdateRequest {
    pub display_name: Option<String>,
    pub workspace_path: Option<PathBuf>,
    pub default_bot: Option<String>,
    pub access_mode: Option<AccessMode>,
    pub kg_namespace: Option<String>,
    pub browser_profile_id: Option<String>,
    pub sandbox_mode: Option<SandboxMode>,
    pub archived: Option<bool>,
}

impl BotOrchestrator {
    pub fn space_dir(&self, slug: &str) -> PathBuf {
        self.home.root.join("spaces").join(slug)
    }

    pub fn space_create(&self, req: SpaceCreateRequest) -> Result<SpaceRecord, BotsError> {
        let slug = req.slug.trim().to_ascii_lowercase();
        validate_bot_slug(&slug)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        let default_bot = match req
            .default_bot
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            Some(b) => {
                // L12: Validate referenced bot actually exists.
                let _ = self.show_bot(&b)?;
                Some(b)
            }
            None => None,
        };
        let db = self.home.open_db()?;
        if db.get_space(&slug)?.is_some() {
            return Err(BotsError::Conflict(format!(
                "space '{slug}' already exists"
            )));
        }
        let ws = if req.workspace_path.as_os_str().is_empty() {
            self.space_dir(&slug).join("workspace")
        } else {
            req.workspace_path
        };
        // H-1 + M7: Reject symlinked workspace before create_dir_all, then persist canonical path.
        if ws.exists() || std::fs::symlink_metadata(&ws).is_ok() {
            let meta = std::fs::symlink_metadata(&ws)?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(BotsError::InvalidArg(format!(
                    "space workspace path '{}' must be a regular non-symlink directory",
                    ws.display()
                )));
            }
        }
        validate_workspace_not_containing_home(&ws, &self.home.root)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        ensure_private_dir(&self.space_dir(&slug))?;
        std::fs::create_dir_all(&ws)?;
        let canon_ws = std::fs::canonicalize(&ws)?;
        validate_workspace_not_containing_home(&canon_ws, &self.home.root)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let ts = now_iso();
        let rec = SpaceRecord {
            slug: slug.clone(),
            display_name: req
                .display_name
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| slug.clone()),
            workspace_path: canon_ws.to_string_lossy().to_string(),
            default_bot,
            access_mode: req.access_mode.as_str().to_string(),
            kg_namespace: req
                .kg_namespace
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("space:{slug}")),
            browser_profile_id: None,
            sandbox_mode: req.sandbox_mode,
            archived: false,
            created_at: ts.clone(),
            updated_at: ts,
        };
        db.insert_space(&rec)?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(slug.clone()),
            bot_slug: rec.default_bot.clone(),
            actor: "owner".to_string(),
            category: "space".to_string(),
            action: "create".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("created space '{slug}' ({})", rec.access_mode),
            receipt_hash: None,
        });
        Ok(rec)
    }

    pub fn space_list(&self, include_archived: bool) -> Result<Vec<SpaceRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_spaces(include_archived)?)
    }

    pub fn space_show(&self, slug: &str) -> Result<Option<SpaceRecord>, BotsError> {
        let norm = slug.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return Ok(None);
        }
        validate_bot_slug(&norm)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        let db = self.home.open_db()?;
        Ok(db.get_space(&norm)?)
    }

    pub fn space_update(
        &self,
        slug: &str,
        req: SpaceUpdateRequest,
    ) -> Result<SpaceRecord, BotsError> {
        let norm = slug.trim().to_ascii_lowercase();
        validate_bot_slug(&norm)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        if let Some(ref b) = req.default_bot {
            let trimmed = b.trim();
            if !trimmed.is_empty() {
                let _ = self.show_bot(trimmed)?;
            }
        }
        let db = self.home.open_db()?;
        let mut rec = db
            .get_space(&norm)?
            .ok_or_else(|| BotsError::InvalidArg(format!("space '{norm}' not found")))?;
        if let Some(dn) = req.display_name.filter(|s| !s.trim().is_empty()) {
            rec.display_name = dn.trim().to_string();
        }
        if let Some(ws) = req.workspace_path {
            if ws.exists() || std::fs::symlink_metadata(&ws).is_ok() {
                let meta = std::fs::symlink_metadata(&ws)?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(BotsError::InvalidArg(format!(
                        "space workspace path '{}' must be a regular non-symlink directory",
                        ws.display()
                    )));
                }
            }
            validate_workspace_not_containing_home(&ws, &self.home.root)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            std::fs::create_dir_all(&ws)?;
            let canon_ws = std::fs::canonicalize(&ws)?;
            validate_workspace_not_containing_home(&canon_ws, &self.home.root)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            rec.workspace_path = canon_ws.to_string_lossy().to_string();
        }
        if let Some(b) = req.default_bot {
            rec.default_bot = (!b.trim().is_empty()).then(|| b.trim().to_string());
        }
        if let Some(am) = req.access_mode {
            rec.access_mode = am.as_str().to_string();
        }
        if let Some(kg) = req.kg_namespace.filter(|s| !s.trim().is_empty()) {
            rec.kg_namespace = kg.trim().to_string();
        }
        if let Some(bp) = req.browser_profile_id {
            rec.browser_profile_id = (!bp.trim().is_empty()).then(|| bp.trim().to_string());
        }
        if let Some(sm) = req.sandbox_mode {
            rec.sandbox_mode = sm;
        }
        if let Some(arch) = req.archived {
            rec.archived = arch;
        }
        rec.updated_at = now_iso();
        db.update_space(&rec)?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(rec.slug.clone()),
            bot_slug: rec.default_bot.clone(),
            actor: "owner".to_string(),
            category: "space".to_string(),
            action: "update".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("updated space '{}'", rec.slug),
            receipt_hash: None,
        });
        Ok(rec)
    }

    pub fn space_archive(&self, slug: &str) -> Result<bool, BotsError> {
        let norm = slug.trim().to_ascii_lowercase();
        validate_bot_slug(&norm)
            .map_err(|e| BotsError::InvalidArg(format!("invalid space slug: {e}")))?;
        let db = self.home.open_db()?;
        let ok = db.archive_space(&norm)?;
        if ok {
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: Some(norm.clone()),
                bot_slug: None,
                actor: "owner".to_string(),
                category: "space".to_string(),
                action: "archive".to_string(),
                provenance_tier: "user_direct".to_string(),
                safety_verdict: "allow".to_string(),
                summary: format!("archived space '{norm}'"),
                receipt_hash: None,
            });
        }
        Ok(ok)
    }
}
