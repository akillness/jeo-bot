//! Self-contained Web UI inline HTML visuals loader + sanitizer wrapper.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    extract_visual_directives, sanitize_inline_visual_html, validate_visual_filename,
    MAX_INLINE_VISUAL_BYTES,
};
use jeo_bot_store::ensure_private_dir;
use jeo_bot_types::RenderedInlineVisual;
use std::fs;
use std::path::PathBuf;

impl BotOrchestrator {
    pub fn bot_visuals_dir(&self, bot_slug: &str) -> PathBuf {
        self.home.bot_dir(bot_slug).join("visuals")
    }

    pub fn list_inline_visuals(&self, bot_slug: &str) -> Result<Vec<String>, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let dir = self.bot_visuals_dir(bot_slug);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if validate_visual_filename(&name).is_ok() {
                if let Ok(meta) = fs::symlink_metadata(entry.path()) {
                    if meta.is_file() && !meta.file_type().is_symlink() {
                        names.push(name);
                    }
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn save_inline_visual(
        &self,
        bot_slug: &str,
        filename: &str,
        raw_html: &str,
    ) -> Result<RenderedInlineVisual, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        validate_visual_filename(filename).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let srcdoc = sanitize_inline_visual_html(raw_html)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let dir = self.bot_visuals_dir(bot_slug);
        ensure_private_dir(&dir)?;
        let path = dir.join(filename);
        jeo_bot_store::write_private_file(&path, raw_html.as_bytes())?;
        Ok(RenderedInlineVisual {
            file: filename.to_string(),
            title: filename.to_string(),
            bytes: raw_html.len(),
            srcdoc,
        })
    }

    pub fn render_inline_visual_file(
        &self,
        bot_slug: &str,
        filename: &str,
        title: Option<&str>,
    ) -> Result<RenderedInlineVisual, BotsError> {
        validate_visual_filename(filename).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let dir = self.bot_visuals_dir(bot_slug);
        let path = dir.join(filename);
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| BotsError::InvalidArg(format!("visual '{filename}' not found: {e}")))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(BotsError::InvalidArg(
                "visual file must be a regular file (symlinks rejected)".into(),
            ));
        }
        if meta.len() >= MAX_INLINE_VISUAL_BYTES as u64 {
            return Err(BotsError::InvalidArg(
                "visual file exceeds 512 KiB limit".into(),
            ));
        }
        let raw = fs::read_to_string(&path)?;
        let srcdoc =
            sanitize_inline_visual_html(&raw).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        Ok(RenderedInlineVisual {
            file: filename.to_string(),
            title: title.unwrap_or(filename).to_string(),
            bytes: raw.len(),
            srcdoc,
        })
    }

    pub fn render_inline_visuals_for_reply(
        &self,
        bot_slug: &str,
        reply_text: &str,
    ) -> Result<Vec<RenderedInlineVisual>, BotsError> {
        let mut out = Vec::new();
        for dir in extract_visual_directives(reply_text) {
            if let Ok(rendered) =
                self.render_inline_visual_file(bot_slug, &dir.file, Some(&dir.title))
            {
                out.push(rendered);
            }
        }
        Ok(out)
    }
}
