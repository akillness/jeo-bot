//! Self-contained Web UI inline HTML visuals loader + sanitizer wrapper.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{
    extract_visual_directives, sanitize_inline_visual_html, validate_bot_slug,
    validate_visual_filename, MAX_INLINE_VISUAL_BYTES,
};
use jeo_bot_store::ensure_private_dir;
use jeo_bot_types::RenderedInlineVisual;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

impl BotOrchestrator {
    pub fn bot_visuals_dir(&self, bot_slug: &str) -> PathBuf {
        self.home.bot_dir(bot_slug).join("visuals")
    }

    /// Validates `bot_slug`, ensures the bot directory and `visuals` directory are real
    /// non-symlink directories, and verifies canonical containment under `<home>/bots/<slug>/`.
    fn validate_visuals_dir(
        &self,
        bot_slug: &str,
        create_if_missing: bool,
    ) -> Result<Option<PathBuf>, BotsError> {
        validate_bot_slug(bot_slug).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let bot_dir = self.home.bot_dir(bot_slug);
        let bot_meta = fs::symlink_metadata(&bot_dir)
            .map_err(|e| BotsError::InvalidArg(format!("bot directory not found: {e}")))?;
        if bot_meta.file_type().is_symlink() || !bot_meta.is_dir() {
            return Err(BotsError::InvalidArg(
                "bot directory must be a real directory (symlinks rejected)".into(),
            ));
        }
        let canon_bot_dir = fs::canonicalize(&bot_dir)
            .map_err(|e| BotsError::InvalidArg(format!("invalid bot directory: {e}")))?;
        let dir = bot_dir.join("visuals");
        match fs::symlink_metadata(&dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(BotsError::InvalidArg(
                        "visuals directory must be a real directory (symlinks rejected)".into(),
                    ));
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if !create_if_missing {
                    return Ok(None);
                }
                ensure_private_dir(&dir)?;
                let meta = fs::symlink_metadata(&dir).map_err(|e| {
                    BotsError::InvalidArg(format!("visuals directory not found: {e}"))
                })?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(BotsError::InvalidArg(
                        "visuals directory must be a real directory (symlinks rejected)".into(),
                    ));
                }
            }
            Err(e) => {
                return Err(BotsError::InvalidArg(format!(
                    "visuals directory not accessible: {e}"
                )));
            }
        }
        let canon_dir = fs::canonicalize(&dir)
            .map_err(|e| BotsError::InvalidArg(format!("invalid visuals directory: {e}")))?;
        if !canon_dir.starts_with(&canon_bot_dir) {
            return Err(BotsError::InvalidArg(
                "visuals path escapes bot directory".into(),
            ));
        }
        Ok(Some(canon_dir))
    }

    pub fn list_inline_visuals(&self, bot_slug: &str) -> Result<Vec<String>, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let Some(canon_dir) = self.validate_visuals_dir(bot_slug, false)? else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for entry in fs::read_dir(&canon_dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if validate_visual_filename(&name).is_ok() {
                let p = entry.path();
                if let Ok(meta) = fs::symlink_metadata(&p) {
                    if meta.is_file() && !meta.file_type().is_symlink() {
                        if let Ok(canon_file) = fs::canonicalize(&p) {
                            if canon_file.starts_with(&canon_dir) {
                                names.push(name);
                            }
                        }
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
        let canon_dir = self
            .validate_visuals_dir(bot_slug, true)?
            .ok_or_else(|| BotsError::InvalidArg("visuals directory unavailable".into()))?;
        let path = canon_dir.join(filename);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(BotsError::InvalidArg(
                    "visual file must be a regular file (symlinks rejected)".into(),
                ));
            }
            let canon_file = fs::canonicalize(&path)
                .map_err(|e| BotsError::InvalidArg(format!("invalid visual path: {e}")))?;
            if !canon_file.starts_with(&canon_dir) {
                return Err(BotsError::InvalidArg(
                    "visual path escapes bot visuals directory".into(),
                ));
            }
        }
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
        let canon_dir = self
            .validate_visuals_dir(bot_slug, false)?
            .ok_or_else(|| BotsError::InvalidArg("visuals directory not found".into()))?;
        let path = canon_dir.join(filename);
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| BotsError::InvalidArg(format!("visual '{filename}' not found: {e}")))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(BotsError::InvalidArg(
                "visual file must be a regular file (symlinks rejected)".into(),
            ));
        }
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
            assert!(orch
                .save_inline_visual("visbot", "link.html", "<p>pwn</p>")
                .is_err());
            assert_eq!(
                fs::read_to_string(evil_vis.join("x.html")).unwrap(),
                "<h1>secret</h1>"
            );

            // L-3: pre-existing symlinked visuals directory MUST fail closed on save, list, and render
            fs::remove_dir_all(&vdir).unwrap();
            std::os::unix::fs::symlink(&evil_vis, &vdir).unwrap();
            assert!(orch.list_inline_visuals("visbot").is_err());
            assert!(orch
                .save_inline_visual("visbot", "escape.html", "<p>escaped</p>")
                .is_err());
            assert!(!evil_vis.join("escape.html").exists());
            assert!(orch
                .render_inline_visual_file("visbot", "x.html", None)
                .is_err());
        }

        let _ = fs::remove_dir_all(&base);
    }
}
