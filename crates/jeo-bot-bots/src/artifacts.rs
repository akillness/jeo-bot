//! D5: Multi-format `Artifact Builder` with immutable version history & atomic rollback.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    sha256_hex, validate_artifact_content, validate_artifact_title, validate_bot_slug,
};
use jeo_bot_store::{now_iso, random_hex, NewActivityEvent};
use jeo_bot_types::{ArtifactDetail, ArtifactFormat, ArtifactRecord, ArtifactVersionRecord};
use std::fs;
use std::path::Path;

const MAX_ARTIFACT_LANGUAGE_CHARS: usize = 64;
const MAX_ARTIFACT_NOTE_CHARS: usize = 512;
const MAX_ARTIFACT_VERSIONS: u32 = 200;

fn validate_optional_meta(
    val: Option<&str>,
    max_chars: usize,
    label: &str,
) -> Result<Option<String>, BotsError> {
    let Some(raw) = val.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.chars().count() > max_chars || raw.chars().any(|c| c.is_control() || c == '\0') {
        return Err(BotsError::InvalidArg(format!(
            "{label} must be <= {max_chars} non-control characters"
        )));
    }
    Ok(Some(raw.to_string()))
}

pub struct ArtifactCreateRequest<'a> {
    pub space_slug: &'a str,
    pub bot_slug: Option<&'a str>,
    pub title: &'a str,
    pub format: ArtifactFormat,
    pub language: Option<&'a str>,
    pub content: &'a str,
    pub note: Option<&'a str>,
    pub actor: &'a str,
}

impl BotOrchestrator {
    pub fn artifact_create(
        &self,
        req: ArtifactCreateRequest<'_>,
    ) -> Result<ArtifactDetail, BotsError> {
        let space = if req.space_slug.trim().is_empty() {
            "main".to_string()
        } else {
            let s = req.space_slug.trim().to_ascii_lowercase();
            validate_bot_slug(&s)
                .map_err(|e| BotsError::InvalidArg(format!("invalid space: {e}")))?;
            s
        };
        if let Some(b) = req.bot_slug.map(str::trim).filter(|s| !s.is_empty()) {
            validate_bot_slug(b).map_err(|e| BotsError::InvalidArg(format!("invalid bot: {e}")))?;
        }
        let title =
            validate_artifact_title(req.title).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let language =
            validate_optional_meta(req.language, MAX_ARTIFACT_LANGUAGE_CHARS, "language")?;
        let note = validate_optional_meta(req.note, MAX_ARTIFACT_NOTE_CHARS, "note")?;
        let sandboxed_srcdoc = validate_artifact_content(req.format, req.content)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let sha = sha256_hex(req.content.as_bytes());
        let ts = now_iso();
        let art = ArtifactRecord {
            id: format!("art_{}", random_hex(8)?),
            space_slug: space.clone(),
            bot_slug: req
                .bot_slug
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            title,
            format: req.format,
            language,
            current_version: 1,
            content_sha256: sha,
            size_bytes: req.content.len() as u64,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        let ver = db.create_artifact(&art, req.content, note.as_deref(), req.actor)?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(space),
            bot_slug: art.bot_slug.clone(),
            actor: req.actor.to_string(),
            category: "artifact".to_string(),
            action: "create".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("created artifact {} ({}) v1", art.id, art.format),
            receipt_hash: Some(art.content_sha256.clone()),
        });
        Ok(ArtifactDetail {
            artifact: art,
            version: ver,
            sandboxed_srcdoc,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn artifact_update(
        &self,
        id: &str,
        title: Option<&str>,
        language: Option<&str>,
        content: &str,
        note: Option<&str>,
        actor: &str,
    ) -> Result<Option<ArtifactDetail>, BotsError> {
        let db = self.home.open_db()?;
        let Some(existing) = db.get_artifact(id.trim())? else {
            return Ok(None);
        };
        if existing.current_version >= MAX_ARTIFACT_VERSIONS {
            return Err(BotsError::InvalidArg(format!(
                "artifact '{}' reached max version cap ({MAX_ARTIFACT_VERSIONS})",
                existing.id
            )));
        }
        let clean_title = match title {
            Some(t) => {
                Some(validate_artifact_title(t).map_err(|e| BotsError::InvalidArg(e.to_string()))?)
            }
            None => None,
        };
        let clean_lang = validate_optional_meta(language, MAX_ARTIFACT_LANGUAGE_CHARS, "language")?;
        let clean_note = validate_optional_meta(note, MAX_ARTIFACT_NOTE_CHARS, "note")?;
        let sandboxed_srcdoc = validate_artifact_content(existing.format, content)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let sha = sha256_hex(content.as_bytes());
        let Some((art, ver)) = db.update_artifact_new_version(
            existing.id.as_str(),
            clean_title.as_deref(),
            clean_lang.as_deref(),
            content,
            &sha,
            content.len() as u64,
            clean_note.as_deref(),
            actor,
        )?
        else {
            return Ok(None);
        };
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(art.space_slug.clone()),
            bot_slug: art.bot_slug.clone(),
            actor: actor.to_string(),
            category: "artifact".to_string(),
            action: "update".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("updated artifact {} to v{}", art.id, ver.version),
            receipt_hash: Some(ver.content_sha256.clone()),
        });
        Ok(Some(ArtifactDetail {
            artifact: art,
            version: ver,
            sandboxed_srcdoc,
        }))
    }

    pub fn artifact_list(
        &self,
        space_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ArtifactRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_artifacts(space_slug, limit)?)
    }

    pub fn artifact_versions(&self, id: &str) -> Result<Vec<ArtifactVersionRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_artifact_versions(id.trim())?)
    }

    pub fn artifact_show(
        &self,
        id: &str,
        version: Option<u32>,
    ) -> Result<Option<ArtifactDetail>, BotsError> {
        let db = self.home.open_db()?;
        let Some(art) = db.get_artifact(id.trim())? else {
            return Ok(None);
        };
        let vnum = version.unwrap_or(art.current_version);
        let Some(ver) = db.get_artifact_version(&art.id, vnum)? else {
            return Ok(None);
        };
        let sandboxed_srcdoc = if matches!(art.format, ArtifactFormat::Html | ArtifactFormat::Svg) {
            validate_artifact_content(art.format, &ver.content)
                .ok()
                .flatten()
        } else {
            None
        };
        Ok(Some(ArtifactDetail {
            artifact: art,
            version: ver,
            sandboxed_srcdoc,
        }))
    }

    pub fn artifact_rollback(
        &self,
        id: &str,
        target_version: u32,
        actor: &str,
    ) -> Result<Option<ArtifactDetail>, BotsError> {
        let db = self.home.open_db()?;
        if let Some(existing) = db.get_artifact(id.trim())? {
            if existing.current_version >= MAX_ARTIFACT_VERSIONS {
                return Err(BotsError::InvalidArg(format!(
                    "artifact '{}' reached max version cap ({MAX_ARTIFACT_VERSIONS})",
                    existing.id
                )));
            }
        }
        let Some((art, ver)) = db.rollback_artifact_to_version(id.trim(), target_version, actor)?
        else {
            return Ok(None);
        };
        let sandboxed_srcdoc = if matches!(art.format, ArtifactFormat::Html | ArtifactFormat::Svg) {
            validate_artifact_content(art.format, &ver.content)
                .ok()
                .flatten()
        } else {
            None
        };
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(art.space_slug.clone()),
            bot_slug: art.bot_slug.clone(),
            actor: actor.to_string(),
            category: "artifact".to_string(),
            action: "rollback".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!(
                "rolled back artifact {} to v{} (new v{})",
                art.id, target_version, ver.version
            ),
            receipt_hash: Some(ver.content_sha256.clone()),
        });
        Ok(Some(ArtifactDetail {
            artifact: art,
            version: ver,
            sandboxed_srcdoc,
        }))
    }

    pub fn artifact_export(
        &self,
        id: &str,
        version: Option<u32>,
        out_path: &Path,
    ) -> Result<ArtifactRecord, BotsError> {
        let detail = self
            .artifact_show(id, version)?
            .ok_or_else(|| BotsError::InvalidArg(format!("artifact '{id}' not found")))?;
        if out_path.exists() || fs::symlink_metadata(out_path).is_ok() {
            let meta = fs::symlink_metadata(out_path)?;
            if meta.file_type().is_symlink() || meta.is_dir() {
                return Err(BotsError::InvalidArg(
                    "refusing to export to symlink or directory".into(),
                ));
            }
        }
        jeo_bot_store::write_private_file(out_path, detail.version.content.as_bytes())?;
        Ok(detail.artifact)
    }

    pub fn artifact_rm(&self, id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        let ok = db.delete_artifact(id.trim())?;
        if ok {
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: None,
                bot_slug: None,
                actor: "owner".to_string(),
                category: "artifact".to_string(),
                action: "delete".to_string(),
                provenance_tier: "user_direct".to_string(),
                safety_verdict: "allow".to_string(),
                summary: format!("deleted artifact {}", id.trim()),
                receipt_hash: None,
            });
        }
        Ok(ok)
    }
}
