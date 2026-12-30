//! Self-contained Web UI inline HTML visuals loader + sanitizer wrapper.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    extract_visual_directives, sanitize_inline_visual_html, validate_bot_slug,
    validate_visual_filename, MAX_INLINE_VISUAL_BYTES,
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
        validate_bot_slug(bot_slug).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        validate_visual_filename(filename).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let dir = self.bot_visuals_dir(bot_slug);
        let dir_meta = fs::symlink_metadata(&dir)
            .map_err(|e| BotsError::InvalidArg(format!("visuals directory not found: {e}")))?;
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
            return Err(BotsError::InvalidArg(
                "visuals directory must be a real directory (symlinks rejected)".into(),
            ));
        }
        let path = dir.join(filename);
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| BotsError::InvalidArg(format!("visual '{filename}' not found: {e}")))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(BotsError::InvalidArg(
                "visual file must be a regular file (symlinks rejected)".into(),
            ));
        }
        let canon_dir = fs::canonicalize(&dir)
            .map_err(|e| BotsError::InvalidArg(format!("invalid visuals directory: {e}")))?;
        let canon_file = fs::canonicalize(&path)
            .map_err(|e| BotsError::InvalidArg(format!("invalid visual path: {e}")))?;
        if !canon_file.starts_with(&canon_dir) {
            return Err(BotsError::InvalidArg(
                "visual path escapes bot visuals directory".into(),
            ));
        }
        if meta.len() >= MAX_INLINE_VISUAL_BYTES as u64 {
            return Err(BotsError::InvalidArg(
                "visual file exceeds 512 KiB limit".into(),
            ));
        }
        let raw = fs::read_to_string(&canon_file)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::AccessMode;

    #[test]
    fn render_inline_visual_rejects_traversal_and_symlinks() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-visuals-m2-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home_dir = base.join("home");
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let evil_vis = base.join("evil").join("visuals");
        fs::create_dir_all(&evil_vis).unwrap();
        fs::write(evil_vis.join("x.html"), "<h1>secret</h1>").unwrap();

        let home = BotHome::new(home_dir.clone());
        home.init().unwrap();
        let orch = BotOrchestrator::new(home);
        orch.create_bot(CreateBotParams {
            name: "VisBot".into(),
            slug: Some("visbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        assert!(orch
            .render_inline_visual_file("../../evil", "x.html", None)
            .is_err());
        assert!(orch
            .render_inline_visual_file(&base.join("evil").to_string_lossy(), "x.html", None)
            .is_err());

        #[cfg(unix)]
        {
            let vdir = orch.bot_visuals_dir("visbot");
            fs::create_dir_all(&vdir).unwrap();
            std::os::unix::fs::symlink(evil_vis.join("x.html"), vdir.join("link.html")).unwrap();
            assert!(orch
                .render_inline_visual_file("visbot", "link.html", None)
                .is_err());
        }

        let _ = fs::remove_dir_all(&base);
    }
}
