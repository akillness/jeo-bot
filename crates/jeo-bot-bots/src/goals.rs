//! D4: Declarative `Goals` (`<workspace>/goals/<slug>.md`) synced bi-directionally with SQLite.
//! Enforces strict path-traversal-safe slugs.

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{sha256_hex, validate_bot_slug};
use jeo_bot_store::{now_iso, NewActivityEvent};
use jeo_bot_types::{GoalCriterion, GoalMilestone, GoalRecord, GoalStatus};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

fn validate_goal_slug(slug: &str) -> Result<String, BotsError> {
    let norm = slug.trim().to_ascii_lowercase();
    if norm.contains('/') || norm.contains('\\') || norm.contains("..") {
        return Err(BotsError::InvalidArg(
            "goal slug must not contain path traversal".into(),
        ));
    }
    validate_bot_slug(&norm)
        .map_err(|e| BotsError::InvalidArg(format!("invalid goal slug: {e}")))?;
    Ok(norm)
}

fn goals_dir_for_workspace(workspace: &Path) -> PathBuf {
    workspace.join("goals")
}

fn render_goal_markdown(g: &GoalRecord) -> String {
    let mut md = String::new();
    md.push_str("---\n");
    md.push_str(&format!("slug: {}\n", g.slug));
    md.push_str(&format!("space: {}\n", g.space_slug));
    md.push_str(&format!("title: {}\n", g.title.replace('\n', " ")));
    md.push_str(&format!("status: {}\n", g.status.as_str()));
    md.push_str(&format!("progress: {}\n", g.progress_pct.min(100)));
    if !g.item_ids.is_empty() {
        md.push_str(&format!("items: {}\n", g.item_ids.join(", ")));
    }
    md.push_str("---\n\n");
    md.push_str(&format!("# {}\n\n", g.title));
    if !g.objective.trim().is_empty() {
        md.push_str("## Objective\n\n");
        md.push_str(g.objective.trim());
        md.push_str("\n\n");
    }
    md.push_str("## Criteria\n\n");
    for c in &g.criteria {
        md.push_str(&format!(
            "- [{}] {}\n",
            if c.done { "x" } else { " " },
            c.text
        ));
    }
    md.push_str("\n## Milestones\n\n");
    for m in &g.milestones {
        let due_suffix = m
            .due
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|d| format!(" (due: {d})"))
            .unwrap_or_default();
        md.push_str(&format!(
            "- [{}] {}{}\n",
            if m.done { "x" } else { " " },
            m.title,
            due_suffix
        ));
    }
    md
}

fn parse_goal_markdown(raw: &str, fallback: &GoalRecord) -> GoalRecord {
    let mut g = fallback.clone();
    let (fm, body) = if let Some(rest) = raw.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---\n") {
            (&rest[..end], &rest[end + 5..])
        } else {
            ("", raw)
        }
    } else {
        ("", raw)
    };
    for line in fm.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let val = v.trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "title" if !val.is_empty() => g.title = val.to_string(),
                "status" => {
                    if let Ok(st) = GoalStatus::from_str(val) {
                        g.status = st;
                    }
                }
                "progress" => {
                    if let Ok(pct) = val.trim_end_matches('%').trim().parse::<u8>() {
                        g.progress_pct = pct.min(100);
                    }
                }
                "space" if !val.is_empty() => g.space_slug = val.to_string(),
                "items" => {
                    g.item_ids = val
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                _ => {}
            }
        }
    }

    let mut section = "";
    let mut objective_lines = Vec::new();
    let mut criteria = Vec::new();
    let mut milestones = Vec::new();
    for line in body.lines() {
        let t = line.trim();
        if let Some(h) = t.strip_prefix("## ") {
            let hl = h.trim().to_ascii_lowercase();
            section = if hl.starts_with("objective") {
                "objective"
            } else if hl.starts_with("criteria") {
                "criteria"
            } else if hl.starts_with("milestone") {
                "milestones"
            } else {
                ""
            };
            continue;
        }
        match section {
            "objective" => {
                if !t.is_empty() {
                    objective_lines.push(t.to_string());
                }
            }
            "criteria" => {
                if let Some(rest) = t
                    .strip_prefix("- [x] ")
                    .or_else(|| t.strip_prefix("- [X] "))
                {
                    criteria.push(GoalCriterion {
                        text: rest.trim().to_string(),
                        done: true,
                    });
                } else if let Some(rest) = t.strip_prefix("- [ ] ") {
                    criteria.push(GoalCriterion {
                        text: rest.trim().to_string(),
                        done: false,
                    });
                }
            }
            "milestones" => {
                let (done, rest_opt) = if let Some(r) = t
                    .strip_prefix("- [x] ")
                    .or_else(|| t.strip_prefix("- [X] "))
                {
                    (true, Some(r))
                } else if let Some(r) = t.strip_prefix("- [ ] ") {
                    (false, Some(r))
                } else {
                    (false, None)
                };
                if let Some(rest) = rest_opt {
                    let (title, due) = if let Some(idx) = rest.rfind(" (due: ") {
                        let d = rest[idx + 7..].trim_end_matches(')').to_string();
                        (rest[..idx].trim().to_string(), Some(d))
                    } else {
                        (rest.trim().to_string(), None)
                    };
                    milestones.push(GoalMilestone { title, done, due });
                }
            }
            _ => {}
        }
    }
    if !objective_lines.is_empty() {
        g.objective = objective_lines.join("\n");
    }
    if !criteria.is_empty() {
        g.criteria = criteria;
    }
    if !milestones.is_empty() {
        g.milestones = milestones;
    }
    g
}

impl BotOrchestrator {
    fn resolve_goal_workspace(
        &self,
        space_slug: &str,
        explicit_ws: Option<&Path>,
    ) -> Result<PathBuf, BotsError> {
        if let Some(ws) = explicit_ws {
            return Ok(ws.to_path_buf());
        }
        if let Ok(Some(sp)) = self.space_show(space_slug) {
            return Ok(PathBuf::from(sp.workspace_path));
        }
        Ok(self
            .home
            .root
            .join("spaces")
            .join(space_slug)
            .join("workspace"))
    }

    pub fn goal_create(
        &self,
        slug: &str,
        space_slug: &str,
        title: &str,
        objective: &str,
        criteria: Vec<String>,
        workspace_override: Option<&Path>,
    ) -> Result<GoalRecord, BotsError> {
        let norm_slug = validate_goal_slug(slug)?;
        let ws = self.resolve_goal_workspace(space_slug, workspace_override)?;
        let gdir = goals_dir_for_workspace(&ws);
        fs::create_dir_all(&gdir)?;
        let file_path = gdir.join(format!("{norm_slug}.md"));
        let ts = now_iso();
        let mut rec = GoalRecord {
            slug: norm_slug.clone(),
            space_slug: if space_slug.trim().is_empty() {
                "default".to_string()
            } else {
                space_slug.trim().to_string()
            },
            title: title.trim().to_string(),
            status: GoalStatus::Active,
            progress_pct: 0,
            objective: objective.trim().to_string(),
            criteria: criteria
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .map(|t| GoalCriterion {
                    text: t.trim().to_string(),
                    done: false,
                })
                .collect(),
            milestones: Vec::new(),
            item_ids: Vec::new(),
            file_path: file_path.to_string_lossy().to_string(),
            file_sha256: String::new(),
            created_at: ts.clone(),
            updated_at: ts,
        };
        let md = render_goal_markdown(&rec);
        rec.file_sha256 = sha256_hex(md.as_bytes());
        fs::write(&file_path, md)?;
        let db = self.home.open_db()?;
        db.upsert_goal(&rec)?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(rec.space_slug.clone()),
            bot_slug: None,
            actor: "owner".to_string(),
            category: "goal".to_string(),
            action: "create".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("created goal '{}' ({})", rec.slug, rec.title),
            receipt_hash: None,
        });
        Ok(rec)
    }

    pub fn goal_list(&self, space_slug: Option<&str>) -> Result<Vec<GoalRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_goals(space_slug)?)
    }

    pub fn goal_show(&self, slug: &str) -> Result<Option<GoalRecord>, BotsError> {
        let norm = validate_goal_slug(slug)?;
        let db = self.home.open_db()?;
        Ok(db.get_goal(&norm)?)
    }

    pub fn goal_progress(&self, slug: &str, pct: u8) -> Result<GoalRecord, BotsError> {
        let norm = validate_goal_slug(slug)?;
        let db = self.home.open_db()?;
        let mut rec = db
            .get_goal(&norm)?
            .ok_or_else(|| BotsError::InvalidArg(format!("goal '{norm}' not found")))?;
        rec.progress_pct = pct.min(100);
        if rec.progress_pct == 100 {
            rec.status = GoalStatus::Completed;
        }
        rec.updated_at = now_iso();
        let md = render_goal_markdown(&rec);
        rec.file_sha256 = sha256_hex(md.as_bytes());
        let p = PathBuf::from(&rec.file_path);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&p, md)?;
        db.upsert_goal(&rec)?;
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(rec.space_slug.clone()),
            bot_slug: None,
            actor: "owner".to_string(),
            category: "goal".to_string(),
            action: "progress".to_string(),
            provenance_tier: "user_direct".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("goal '{}' progress {}%", rec.slug, rec.progress_pct),
            receipt_hash: None,
        });
        Ok(rec)
    }

    pub fn goal_complete(&self, slug: &str) -> Result<GoalRecord, BotsError> {
        self.goal_progress(slug, 100)
    }

    /// Bi-directional sync between `<workspace>/goals/<slug>.md` and SQLite `goals`.
    /// If the disk file exists and its SHA-256 differs from SQLite, disk wins and updates SQLite.
    /// Otherwise writes the current SQLite record to disk.
    pub fn goal_sync(&self, slug: &str) -> Result<(GoalRecord, &'static str), BotsError> {
        let norm = validate_goal_slug(slug)?;
        let db = self.home.open_db()?;
        let existing = db
            .get_goal(&norm)?
            .ok_or_else(|| BotsError::InvalidArg(format!("goal '{norm}' not found")))?;
        let p = PathBuf::from(&existing.file_path);
        let (updated, direction) = if p.is_file() {
            let raw = fs::read_to_string(&p)?;
            let disk_sha = sha256_hex(raw.as_bytes());
            if disk_sha != existing.file_sha256 {
                let mut parsed = parse_goal_markdown(&raw, &existing);
                parsed.file_sha256 = disk_sha;
                parsed.updated_at = now_iso();
                (parsed, "disk_to_db")
            } else {
                (existing, "in_sync")
            }
        } else {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            let md = render_goal_markdown(&existing);
            let mut copy = existing;
            copy.file_sha256 = sha256_hex(md.as_bytes());
            copy.updated_at = now_iso();
            fs::write(&p, md)?;
            (copy, "db_to_disk")
        };
        if direction != "in_sync" {
            db.upsert_goal(&updated)?;
        }
        let _ = db.append_activity_log(&NewActivityEvent {
            space_slug: Some(updated.space_slug.clone()),
            bot_slug: None,
            actor: "system".to_string(),
            category: "goal".to_string(),
            action: format!("sync:{direction}"),
            provenance_tier: "local_workspace".to_string(),
            safety_verdict: "allow".to_string(),
            summary: format!("synced goal '{}' ({direction})", updated.slug),
            receipt_hash: None,
        });
        Ok((updated, direction))
    }
}
