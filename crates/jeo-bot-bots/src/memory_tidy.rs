//! Tool-free nightly Memory Tidy-Up, 256-removal log + turn-end restore,
//! 14-day re-add guard, 90-day undo history stored OUTSIDE bot home,
//! `memory forget --fact`, and append-only monthly journal `memory/journal/YYYY-MM.md`.

use crate::{BotOrchestrator, BotsError};
use chrono::{Duration as ChronoDuration, Utc};
use jeo_bot_policy::{
    apply_tidy_up_ops, format_memory_line_ref, format_monthly_journal_entry, is_in_tidy_up_window,
    is_protected_memory_line, redact_secrets, sha256_hex, should_redirect_readd_to_archive,
    TidyUpOp, MEMORY_HISTORY_DAYS, MEMORY_READD_GUARD_MS, TIDY_UP_TARGET_FACTS,
};
use jeo_bot_store::{ensure_private_dir, normalize_memory_fact, now_iso, now_ms, random_hex};
use jeo_bot_types::{MemoryHistoryAuthor, MemoryHistoryRecord};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TidyUpRunReport {
    pub bot_slug: String,
    pub dry_run: bool,
    pub tool_access: &'static str,
    pub in_schedule_window: bool,
    pub initial_lines: usize,
    pub final_lines: usize,
    pub retired: usize,
    pub archived: usize,
    pub ops_applied: usize,
    pub refs_preview: Vec<String>,
}

fn external_undo_jsonl_path(home: &jeo_bot_store::BotHome, bot_slug: &str) -> PathBuf {
    // Strictly stored OUTSIDE `$JEO_BOT_HOME/bots/<bot_slug>/`!
    home.memory_undo_dir().join(format!("{bot_slug}.jsonl"))
}

fn append_external_undo_jsonl(
    home: &jeo_bot_store::BotHome,
    rec: &MemoryHistoryRecord,
) -> Result<(), BotsError> {
    let dir = home.memory_undo_dir();
    ensure_private_dir(&dir)?;
    let path = external_undo_jsonl_path(home, &rec.bot_slug);
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    writeln!(file, "{}", serde_json::to_string(rec)?)?;
    Ok(())
}

impl BotOrchestrator {
    /// Runs tool-free (`reply-only`) nightly Memory Tidy-Up.
    /// Zero tool access is granted; only `{merge, retire, demote}` ops are accepted.
    pub fn memory_tidy_up(
        &self,
        bot_slug: &str,
        dry_run: bool,
        ops_override: Option<&[TidyUpOp]>,
    ) -> Result<TidyUpRunReport, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let lines = self.home.read_memory_md_lines(bot_slug)?;
        let refs_preview: Vec<String> = lines
            .iter()
            .enumerate()
            .map(|(i, l)| format_memory_line_ref(i + 1, l))
            .collect();
        let local_hour = chrono::Local::now().hour_24();
        let in_window = is_in_tidy_up_window(local_hour);

        let auto_ops: Vec<TidyUpOp>;
        let ops: &[TidyUpOp] = if let Some(explicit) = ops_override {
            explicit
        } else {
            // Deterministic tool-free default pass: when above target_facts (60), demote oldest
            // non-protected dated fact lines (strictly <= 25% loss and <= 20 filed).
            auto_ops = if lines.len() > TIDY_UP_TARGET_FACTS {
                let removable: Vec<usize> = lines
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| !is_protected_memory_line(l))
                    .map(|(i, _)| i)
                    .collect();
                let max_loss = ((lines.len() as f64) * 0.25).floor() as usize;
                let excess = lines.len().saturating_sub(TIDY_UP_TARGET_FACTS);
                let take = excess.min(max_loss).min(20).min(removable.len());
                removable
                    .into_iter()
                    .take(take)
                    .map(|idx| TidyUpOp::Demote {
                        line_ref: format_memory_line_ref(idx + 1, &lines[idx]),
                        topic: Some("archive".into()),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            &auto_ops
        };

        let outcome =
            apply_tidy_up_ops(&lines, ops).map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        if !dry_run && outcome.ops_applied > 0 {
            let db = self.home.open_db()?;
            let archive_path = self
                .home
                .bot_dir(bot_slug)
                .join("memory")
                .join("archive.md");
            if !outcome.archived_lines.is_empty() {
                if let Some(parent) = archive_path.parent() {
                    ensure_private_dir(parent)?;
                }
                let mut af = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&archive_path)?;
                for al in &outcome.archived_lines {
                    writeln!(af, "{al}")?;
                }
            }
            for removed in outcome
                .retired_lines
                .iter()
                .chain(outcome.archived_lines.iter())
            {
                let sha = sha256_hex(removed.as_bytes());
                let norm = normalize_memory_fact(removed);
                let op_label = if outcome.archived_lines.contains(removed) {
                    "demote"
                } else {
                    "retire"
                };
                db.append_memory_ops_log(bot_slug, op_label, &sha[..16], &norm, "tidy-up")?;
                let red = redact_secrets(removed);
                let secret_redacted = red.redacted_lines > 0 || red.dropped_key_blocks > 0;
                let expires_at = (Utc::now() + ChronoDuration::days(MEMORY_HISTORY_DAYS))
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let hrec = MemoryHistoryRecord {
                    id: format!("mh_{}", random_hex(6).unwrap_or_else(|_| "000000".into())),
                    bot_slug: bot_slug.to_string(),
                    author: MemoryHistoryAuthor::TidyUp,
                    op: op_label.to_string(),
                    fact_text: red.text,
                    // Undo MUST be disabled when a line matched secret-like redaction!
                    undoable: !secret_redacted,
                    secret_redacted,
                    undone_at: None,
                    expires_at,
                    created_at: now_iso(),
                };
                db.insert_memory_history(&hrec)?;
                append_external_undo_jsonl(&self.home, &hrec)?;
            }
            self.home
                .write_memory_md_lines(bot_slug, &outcome.kept_lines)?;
        }

        Ok(TidyUpRunReport {
            bot_slug: bot_slug.to_string(),
            dry_run,
            tool_access: "reply-only",
            in_schedule_window: in_window,
            initial_lines: lines.len(),
            final_lines: outcome.kept_lines.len(),
            retired: outcome.retired_lines.len(),
            archived: outcome.archived_lines.len(),
            ops_applied: outcome.ops_applied,
            refs_preview,
        })
    }

    pub fn memory_forget_by_fact(&self, bot_slug: &str, fact: &str) -> Result<usize, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let target_norm = normalize_memory_fact(fact);
        if target_norm.is_empty() {
            return Err(BotsError::InvalidArg("fact must not be empty".into()));
        }
        let lines = self.home.read_memory_md_lines(bot_slug)?;
        let mut kept = Vec::with_capacity(lines.len());
        let mut removed = Vec::new();
        for l in lines {
            if normalize_memory_fact(&l).contains(&target_norm) {
                removed.push(l);
            } else {
                kept.push(l);
            }
        }
        let db = self.home.open_db()?;
        for r in &removed {
            let sha = sha256_hex(r.as_bytes());
            let norm = normalize_memory_fact(r);
            db.append_memory_ops_log(bot_slug, "forget", &sha[..16], &norm, "owner")?;
            let red = redact_secrets(r);
            let secret_redacted = red.redacted_lines > 0 || red.dropped_key_blocks > 0;
            let expires_at = (Utc::now() + ChronoDuration::days(MEMORY_HISTORY_DAYS))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let hrec = MemoryHistoryRecord {
                id: format!("mh_{}", random_hex(6).unwrap_or_else(|_| "000000".into())),
                bot_slug: bot_slug.to_string(),
                author: MemoryHistoryAuthor::Owner,
                op: "forget".to_string(),
                fact_text: red.text,
                undoable: !secret_redacted,
                secret_redacted,
                undone_at: None,
                expires_at,
                created_at: now_iso(),
            };
            db.insert_memory_history(&hrec)?;
            append_external_undo_jsonl(&self.home, &hrec)?;
        }
        if !removed.is_empty() {
            self.home.write_memory_md_lines(bot_slug, &kept)?;
        }
        Ok(removed.len())
    }

    /// Turn-end reconciliation:
    /// 1. Restores lines dropped outside `forget` / `tidy-up` / `undo`
    /// 2. Enforces 14-day re-add guard (`>= 0.8` similarity redirects to `memory/archive.md`
    ///    unless owner's typed text asked for it with `>= 0.5` coverage)
    pub fn reconcile_memory_md_on_turn_end(
        &self,
        bot_slug: &str,
        snapshot_before: &[String],
        owner_typed_text: &str,
    ) -> Result<(usize, usize), BotsError> {
        let current = self.home.read_memory_md_lines(bot_slug)?;
        let db = self.home.open_db()?;
        let ops_log = db.list_memory_ops_log(bot_slug, 256)?;
        let cutoff_ms = now_ms() - MEMORY_READD_GUARD_MS;

        let mut next = Vec::with_capacity(current.len());
        let mut redirected = 0usize;
        let archive_path = self
            .home
            .bot_dir(bot_slug)
            .join("memory")
            .join("archive.md");
        for line in &current {
            let norm = normalize_memory_fact(line);
            let is_new = !snapshot_before
                .iter()
                .any(|old| normalize_memory_fact(old) == norm);
            if is_new
                && ops_log.iter().any(|op| {
                    op.removed_at_ms >= cutoff_ms
                        && op.source == "tidy-up"
                        && should_redirect_readd_to_archive(
                            &norm,
                            &op.normalized_fact,
                            owner_typed_text,
                        )
                })
            {
                if let Some(parent) = archive_path.parent() {
                    ensure_private_dir(parent)?;
                }
                let mut af = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&archive_path)?;
                writeln!(af, "{line}")?;
                redirected += 1;
            } else {
                next.push(line.clone());
            }
        }

        let mut restored = 0usize;
        for old in snapshot_before {
            let norm_old = normalize_memory_fact(old);
            let still_present = next.iter().any(|c| normalize_memory_fact(c) == norm_old);
            let explicitly_removed = ops_log
                .iter()
                .any(|op| op.normalized_fact == norm_old && op.removed_at_ms >= cutoff_ms);
            if !still_present && !explicitly_removed {
                next.push(old.clone());
                restored += 1;
            }
        }
        if restored > 0 || redirected > 0 {
            self.home.write_memory_md_lines(bot_slug, &next)?;
        }
        Ok((restored, redirected))
    }

    pub fn memory_history(
        &self,
        bot_slug: &str,
        limit: usize,
    ) -> Result<Vec<MemoryHistoryRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_memory_history(bot_slug, limit)?)
    }

    pub fn memory_undo(&self, bot_slug: &str, history_id: &str) -> Result<String, BotsError> {
        let db = self.home.open_db()?;
        let rec = db.get_memory_history(history_id)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("history entry '{history_id}' not found"))
        })?;
        if rec.bot_slug != bot_slug {
            return Err(BotsError::InvalidArg(
                "history entry belongs to another bot".into(),
            ));
        }
        if !rec.undoable || rec.secret_redacted {
            return Err(BotsError::InvalidArg(
                "undo refused: secret-redacted lines are marked undoable=false".into(),
            ));
        }
        if rec.undone_at.is_some() {
            return Err(BotsError::Conflict("history entry already undone".into()));
        }
        let mut lines = self.home.read_memory_md_lines(bot_slug)?;
        lines.push(rec.fact_text.clone());
        self.home.write_memory_md_lines(bot_slug, &lines)?;
        db.mark_memory_history_undone(history_id)?;
        Ok(rec.fact_text)
    }

    /// Appends a deduplicated `(date, item)` line to `memory/journal/YYYY-MM.md`.
    pub fn append_monthly_journal_entry(
        &self,
        bot_slug: &str,
        item_id: u64,
        status: &str,
        pr_number: Option<u64>,
        title: &str,
        closed_for: Option<&str>,
    ) -> Result<bool, BotsError> {
        let now = Utc::now();
        let ym = now.format("%Y-%m").to_string();
        let date_ymd = now.format("%Y-%m-%d").to_string();
        let jdir = self.home.bot_dir(bot_slug).join("memory").join("journal");
        ensure_private_dir(&jdir)?;
        let path = jdir.join(format!("{ym}.md"));
        let existing = fs::read_to_string(&path).unwrap_or_default();
        let dedup_prefix = format!("- {date_ymd} | item #{item_id} |");
        if existing.lines().any(|l| l.starts_with(&dedup_prefix)) {
            return Ok(false);
        }
        let line =
            format_monthly_journal_entry(&date_ymd, item_id, status, pr_number, title, closed_for);
        let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
        writeln!(f, "{line}")?;
        Ok(true)
    }

    pub fn read_monthly_journal(
        &self,
        bot_slug: &str,
        ym: Option<&str>,
    ) -> Result<String, BotsError> {
        let target_ym = ym
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| Utc::now().format("%Y-%m").to_string());
        if !target_ym.bytes().all(|b| b.is_ascii_digit() || b == b'-') || target_ym.len() != 7 {
            return Err(BotsError::InvalidArg(
                "invalid journal month (expected YYYY-MM)".into(),
            ));
        }
        let path = self
            .home
            .bot_dir(bot_slug)
            .join("memory")
            .join("journal")
            .join(format!("{target_ym}.md"));
        Ok(fs::read_to_string(path).unwrap_or_default())
    }
}

trait LocalHourExt {
    fn hour_24(&self) -> u32;
}

impl LocalHourExt for chrono::DateTime<chrono::Local> {
    fn hour_24(&self) -> u32 {
        chrono::Timelike::hour(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::AccessMode;

    #[test]
    fn memory_tidy_forget_restore_readd_undo_and_journal() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-mem-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        orch.create_bot(CreateBotParams {
            name: "Archivist".into(),
            slug: Some("archivist".into()),
            description: Some("mem".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();

        let seed = vec![
            "- 2026-12-01 owner decision: preserve audit logs".into(),
            "- 2026-12-02 prefers concise morning brief".into(),
            "- 2026-12-03 api_key: sk-secret-value-123456".into(),
            "- 2026-12-04 uses pnpm for frontend".into(),
            "- 2026-12-05 prefers dark theme".into(),
        ];
        orch.home.write_memory_md_lines("archivist", &seed).unwrap();

        // Dry-run tidy-up
        let dry = orch.memory_tidy_up("archivist", true, None).unwrap();
        assert_eq!(dry.tool_access, "reply-only");
        assert!(dry.dry_run);

        // Live tidy-up demotes secret line -> undoable=false outside bot home!
        let r_sec = format_memory_line_ref(3, &seed[2]);
        let live = orch
            .memory_tidy_up(
                "archivist",
                false,
                Some(&[TidyUpOp::Retire {
                    line_ref: r_sec,
                    reason: "secret".into(),
                }]),
            )
            .unwrap();
        assert_eq!(live.retired, 1);
        let hist = orch.memory_history("archivist", 20).unwrap();
        assert_eq!(hist.len(), 1);
        assert!(!hist[0].undoable);
        assert!(hist[0].secret_redacted);
        assert!(orch.memory_undo("archivist", &hist[0].id).is_err());
        assert!(external_undo_jsonl_path(&orch.home, "archivist").exists());

        // Turn-end restore puts back unapproved drop
        let after_tidy = orch.home.read_memory_md_lines("archivist").unwrap();
        let dropped = vec![after_tidy[0].clone()];
        orch.home
            .write_memory_md_lines("archivist", &dropped)
            .unwrap();
        let (restored, _) = orch
            .reconcile_memory_md_on_turn_end("archivist", &after_tidy, "hello")
            .unwrap();
        assert!(restored >= 1);

        // Forget by fact & undo clean fact
        let forgot = orch
            .memory_forget_by_fact("archivist", "dark theme")
            .unwrap();
        assert_eq!(forgot, 1);
        let hist2 = orch.memory_history("archivist", 20).unwrap();
        let clean_entry = hist2.iter().find(|h| h.undoable).unwrap();
        let _ = orch.memory_undo("archivist", &clean_entry.id).unwrap();

        // Monthly journal dedup on (date, item)
        assert!(orch
            .append_monthly_journal_entry("archivist", 89, "done", Some(12), "Wave 4", None)
            .unwrap());
        assert!(!orch
            .append_monthly_journal_entry("archivist", 89, "done", Some(12), "Wave 4", None)
            .unwrap());
        let j = orch.read_monthly_journal("archivist", None).unwrap();
        assert!(j.contains("item #89 | done | PR #12 | Wave 4"));

        let _ = fs::remove_dir_all(&dir);
    }
}
