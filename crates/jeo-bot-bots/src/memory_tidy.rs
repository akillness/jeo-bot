//! Tool-free nightly Memory Tidy-Up, daemon tick, 256-removal log + turn-end restore,
//! 14-day re-add guard, 90-day undo history stored OUTSIDE bot home,
//! `memory forget --fact` (with ambiguity guard), and append-only monthly journal.

use crate::{BotOrchestrator, BotsError};
use chrono::{DateTime, Datelike, Duration as ChronoDuration, Timelike, Utc};
use jeo_bot_policy::{
    apply_tidy_up_ops, format_memory_line_ref, format_monthly_journal_entry, is_in_tidy_up_window,
    is_protected_memory_line, redact_secrets, sha256_hex, should_redirect_readd_to_archive,
    TidyUpOp, MEMORY_HISTORY_DAYS, MEMORY_READD_GUARD_MS, TIDY_UP_RUN_LIMIT_SECS,
    TIDY_UP_TARGET_FACTS,
};
use jeo_bot_store::{ensure_private_dir, normalize_memory_fact, now_iso, now_ms, random_hex};
use jeo_bot_types::{MemoryHistoryAuthor, MemoryHistoryRecord, TidyUpCadence};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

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
    pub merged_originals_logged: usize,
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

fn with_mem_lock<T, F>(home: &jeo_bot_store::BotHome, bot_slug: &str, op: F) -> Result<T, BotsError>
where
    F: FnOnce() -> Result<T, BotsError>,
{
    let mut inner_err: Option<BotsError> = None;
    let res = home.with_memory_md_lock(bot_slug, || match op() {
        Ok(val) => Ok(Some(val)),
        Err(e) => {
            inner_err = Some(e);
            Ok(None)
        }
    });
    if let Some(err) = inner_err {
        return Err(err);
    }
    match res {
        Ok(Some(val)) => Ok(val),
        Ok(None) => Err(BotsError::InvalidArg("memory lock error".into())),
        Err(e) => Err(BotsError::Store(e)),
    }
}

fn matches_forget_fact_bounded(line_norm: &str, target_norm: &str) -> bool {
    if line_norm == target_norm {
        return true;
    }
    if target_norm.chars().count() < 4 {
        return false;
    }
    let haystack_tokens: Vec<&str> = line_norm.split_whitespace().collect();
    let needle_tokens: Vec<&str> = target_norm.split_whitespace().collect();
    if needle_tokens.is_empty() || needle_tokens.len() > haystack_tokens.len() {
        return false;
    }
    haystack_tokens
        .windows(needle_tokens.len())
        .any(|w| w == needle_tokens.as_slice())
}

impl BotOrchestrator {
    fn log_removed_memory_line(
        &self,
        db: &jeo_bot_store::StateDb,
        bot_slug: &str,
        author: MemoryHistoryAuthor,
        op_label: &str,
        source_label: &str,
        raw_line: &str,
    ) -> Result<(), BotsError> {
        let sha = sha256_hex(raw_line.as_bytes());
        // M20: Redact secrets BEFORE storing normalized_fact in bot_memory_ops_log!
        let red = redact_secrets(raw_line);
        let norm_redacted = normalize_memory_fact(&red.text);
        db.append_memory_ops_log(bot_slug, op_label, &sha[..16], &norm_redacted, source_label)?;
        let secret_redacted = red.redacted_lines > 0 || red.dropped_key_blocks > 0;
        let expires_at = (Utc::now() + ChronoDuration::days(MEMORY_HISTORY_DAYS))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let hrec = MemoryHistoryRecord {
            id: format!("mh_{}", random_hex(6)?),
            bot_slug: bot_slug.to_string(),
            author,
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
        Ok(())
    }

    /// Runs tool-free (`reply-only`) nightly Memory Tidy-Up under `MEMORY.md` file lock (L2).
    pub fn memory_tidy_up(
        &self,
        bot_slug: &str,
        dry_run: bool,
        ops_override: Option<&[TidyUpOp]>,
    ) -> Result<TidyUpRunReport, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        with_mem_lock(&self.home, bot_slug, || {
            let started = Instant::now();
            let lines = self.home.read_memory_md_lines(bot_slug)?;
            let refs_preview: Vec<String> = lines
                .iter()
                .enumerate()
                .map(|(i, l)| format_memory_line_ref(i + 1, l))
                .collect();
            let local_hour = chrono::Local::now().hour();
            let in_window = is_in_tidy_up_window(local_hour);

            let auto_ops: Vec<TidyUpOp>;
            let ops: &[TidyUpOp] = if let Some(explicit) = ops_override {
                explicit
            } else {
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

            if started.elapsed().as_secs() > TIDY_UP_RUN_LIMIT_SECS {
                return Err(BotsError::InvalidArg(
                    "tidy-up exceeded 10-minute runtime limit".into(),
                ));
            }

            let mut merged_originals_logged = 0usize;
            if !dry_run && outcome.ops_applied > 0 {
                let db = self.home.open_db()?;
                let archive_path = self
                    .home
                    .bot_dir(bot_slug)
                    .join("memory")
                    .join("archive.md");
                if !outcome.archived_lines.is_empty() || !outcome.merged_originals.is_empty() {
                    if let Some(parent) = archive_path.parent() {
                        ensure_private_dir(parent)?;
                    }
                    let mut af = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&archive_path)?;
                    for al in outcome
                        .archived_lines
                        .iter()
                        .chain(outcome.merged_originals.iter())
                    {
                        writeln!(af, "{al}")?;
                    }
                }
                for removed in &outcome.retired_lines {
                    self.log_removed_memory_line(
                        &db,
                        bot_slug,
                        MemoryHistoryAuthor::TidyUp,
                        "retire",
                        "tidy-up",
                        removed,
                    )?;
                }
                for archived in &outcome.archived_lines {
                    self.log_removed_memory_line(
                        &db,
                        bot_slug,
                        MemoryHistoryAuthor::TidyUp,
                        "demote",
                        "tidy-up",
                        archived,
                    )?;
                }
                // M19: Archive and log history/undo/ops_log for every original line consumed by `merge`.
                for orig in &outcome.merged_originals {
                    self.log_removed_memory_line(
                        &db,
                        bot_slug,
                        MemoryHistoryAuthor::TidyUp,
                        "merge",
                        "tidy-up",
                        orig,
                    )?;
                    merged_originals_logged += 1;
                }
                self.home
                    .write_memory_md_lines(bot_slug, &outcome.kept_lines)?;
                let _ = db.append_activity_log(&jeo_bot_store::NewActivityEvent {
                    space_slug: None,
                    bot_slug: Some(bot_slug.to_string()),
                    actor: "tidy_up".to_string(),
                    category: "memory".to_string(),
                    action: "tidy_up".to_string(),
                    provenance_tier: "local_workspace".to_string(),
                    safety_verdict: "allow".to_string(),
                    summary: format!(
                        "tidy-up {} -> {} lines (retired={}, archived={}, merged={})",
                        lines.len(),
                        outcome.kept_lines.len(),
                        outcome.retired_lines.len(),
                        outcome.archived_lines.len(),
                        merged_originals_logged
                    ),
                    receipt_hash: None,
                });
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
                merged_originals_logged,
                ops_applied: outcome.ops_applied,
                refs_preview,
            })
        })
    }

    /// Convenience wrapper using the current local wall-clock time (keeps `jeo-bot-orch` chrono-free).
    pub fn memory_tidy_up_tick_now(&self, dry_run: bool) -> Result<usize, BotsError> {
        self.memory_tidy_up_tick(chrono::Local::now(), dry_run)
    }

    /// L-N11: Reads persisted tidy-up cadence (`night` | `week` | `off`) for a bot.
    pub fn memory_tidy_up_config_show(&self, bot_slug: &str) -> Result<String, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let db = self.home.open_db()?;
        let raw = db
            .get_state_meta(&format!("tidy_up_cadence:{bot_slug}"))?
            .unwrap_or_else(|| "night".into());
        Ok(raw)
    }

    /// L-N11: Sets tidy-up cadence (`daily`/`night`, `weekly`/`week`, or `off`) for a bot.
    pub fn memory_tidy_up_config_set(
        &self,
        bot_slug: &str,
        cadence: &str,
    ) -> Result<String, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let normalized = match cadence.trim().to_ascii_lowercase().as_str() {
            "daily" | "night" | "nightly" => "night",
            "weekly" | "week" => "week",
            "off" | "disabled" => "off",
            other => {
                return Err(BotsError::InvalidArg(format!(
                    "invalid tidy-up cadence '{other}' (expected: daily|night, weekly|week, off)"
                )));
            }
        };
        let db = self.home.open_db()?;
        db.set_state_meta(&format!("tidy_up_cadence:{bot_slug}"), normalized)?;
        Ok(normalized.to_string())
    }

    /// Daemon scheduler tick for tool-free Nightly Memory Tidy-Up (`03:00..08:00`, `night|week|off`) (H11, L-N11).
    pub fn memory_tidy_up_tick(
        &self,
        now_local: chrono::DateTime<chrono::Local>,
        dry_run: bool,
    ) -> Result<usize, BotsError> {
        if !is_in_tidy_up_window(now_local.hour()) {
            return Ok(0);
        }
        let bots = self.home.list_bots()?;
        let mut ran = 0usize;
        for bot in bots {
            if bot.paused {
                continue;
            }
            let db = self.home.open_db()?;
            let cadence_raw = db
                .get_state_meta(&format!("tidy_up_cadence:{}", bot.slug))?
                .unwrap_or_else(|| "night".into());
            if cadence_raw.eq_ignore_ascii_case("off") {
                continue;
            }
            let cadence = cadence_raw
                .parse::<TidyUpCadence>()
                .unwrap_or(TidyUpCadence::Night);
            let slot = match cadence {
                TidyUpCadence::Night => now_local.format("%Y-%m-%d").to_string(),
                TidyUpCadence::Week => {
                    let iso = now_local.iso_week();
                    format!("{}-W{:02}", iso.year(), iso.week())
                }
            };
            let meta_key = format!("tidy_up_last_slot:{}", bot.slug);
            let prev = db.get_state_meta(&meta_key)?;
            if prev.as_deref() == Some(slot.as_str()) {
                continue;
            }
            if !dry_run {
                db.set_state_meta(&meta_key, &slot)?;
            }
            drop(db);
            if dry_run {
                continue;
            }
            if self.memory_tidy_up(&bot.slug, false, None).is_ok() {
                ran += 1;
            }
        }
        Ok(ran)
    }

    /// Removes matching line(s) from `MEMORY.md` with word-bounded matching and ambiguity safety (M21).
    pub fn memory_forget_by_fact(
        &self,
        bot_slug: &str,
        fact: &str,
        allow_multiple: bool,
    ) -> Result<usize, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let target_norm = normalize_memory_fact(fact);
        if target_norm.is_empty() {
            return Err(BotsError::InvalidArg("fact must not be empty".into()));
        }
        with_mem_lock(&self.home, bot_slug, || {
            let lines = self.home.read_memory_md_lines(bot_slug)?;
            let mut kept = Vec::with_capacity(lines.len());
            let mut removed = Vec::new();
            for l in lines {
                let norm = normalize_memory_fact(&l);
                if matches_forget_fact_bounded(&norm, &target_norm) {
                    removed.push(l);
                } else {
                    kept.push(l);
                }
            }
            if removed.is_empty() && target_norm.chars().count() < 4 {
                return Err(BotsError::InvalidArg(
                    "fact query must be at least 4 characters (or match an exact memory line)"
                        .into(),
                ));
            }
            if removed.len() > 1 && !allow_multiple {
                let preview: Vec<String> = removed
                    .iter()
                    .take(3)
                    .map(|l| redact_secrets(l).text.chars().take(60).collect())
                    .collect();
                return Err(BotsError::InvalidArg(format!(
                    "ambiguous_forget: '{}' matched {} lines (preview: {}). Refine --fact or pass --all.",
                    fact.trim(),
                    removed.len(),
                    preview.join(" | ")
                )));
            }
            let db = self.home.open_db()?;
            for r in &removed {
                self.log_removed_memory_line(
                    &db,
                    bot_slug,
                    MemoryHistoryAuthor::Owner,
                    "forget",
                    "owner",
                    r,
                )?;
            }
            if !removed.is_empty() {
                self.home.write_memory_md_lines(bot_slug, &kept)?;
            }
            Ok(removed.len())
        })
    }

    /// Turn-end reconciliation under `MEMORY.md` file lock (H11, L2).
    pub fn reconcile_memory_md_on_turn_end(
        &self,
        bot_slug: &str,
        snapshot_before: &[String],
        owner_typed_text: &str,
    ) -> Result<(usize, usize), BotsError> {
        with_mem_lock(&self.home, bot_slug, || {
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
                let norm = normalize_memory_fact(&redact_secrets(line).text);
                let is_new = !snapshot_before
                    .iter()
                    .any(|old| normalize_memory_fact(&redact_secrets(old).text) == norm);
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
                let norm_old = normalize_memory_fact(&redact_secrets(old).text);
                let still_present = next
                    .iter()
                    .any(|c| normalize_memory_fact(&redact_secrets(c).text) == norm_old);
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
        })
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
        with_mem_lock(&self.home, bot_slug, || {
            let db = self.home.open_db()?;
            let rec = db.get_memory_history(history_id)?.ok_or_else(|| {
                BotsError::InvalidArg(format!("history entry '{history_id}' not found"))
            })?;
            if rec.bot_slug != bot_slug {
                return Err(BotsError::InvalidArg(
                    "history entry belongs to another bot".into(),
                ));
            }
            // L1: Strictly enforce 90-day expiry on undo!
            let expires_dt = DateTime::parse_from_rfc3339(&rec.expires_at).map_err(|_| {
                BotsError::InvalidArg("undo refused: invalid expiry timestamp".into())
            })?;
            if expires_dt.with_timezone(&Utc) <= Utc::now() {
                return Err(BotsError::InvalidArg(
                    "undo refused: 90-day history entry has expired".into(),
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
        })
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

        // Live tidy-up retires secret line -> undoable=false AND ops_log redacted (M20)!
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
        let db = orch.home.open_db().unwrap();
        let ops = db.list_memory_ops_log("archivist", 10).unwrap();
        assert!(!ops[0].normalized_fact.contains("sk-secret-value-123456"));
        drop(db);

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

        // M21: Reject single-letter substring wipe `--fact a`
        assert!(orch.memory_forget_by_fact("archivist", "a", false).is_err());
        // Forget by exact bounded phrase & undo clean fact
        let forgot = orch
            .memory_forget_by_fact("archivist", "dark theme", false)
            .unwrap();
        assert_eq!(forgot, 1);
        let hist2 = orch.memory_history("archivist", 20).unwrap();
        let clean_entry = hist2.iter().find(|h| h.undoable).unwrap();
        let _ = orch.memory_undo("archivist", &clean_entry.id).unwrap();

        // L1: Expired undo entry refused
        let db = orch.home.open_db().unwrap();
        let expired = MemoryHistoryRecord {
            id: "mh_expired_2020".into(),
            bot_slug: "archivist".into(),
            author: MemoryHistoryAuthor::TidyUp,
            op: "retire".into(),
            fact_text: "- 2020-01-01 old".into(),
            undoable: true,
            secret_redacted: false,
            undone_at: None,
            expires_at: "2020-04-01T00:00:00Z".into(),
            created_at: "2020-01-01T00:00:00Z".into(),
        };
        db.insert_memory_history(&expired).unwrap();
        drop(db);
        assert!(orch.memory_undo("archivist", "mh_expired_2020").is_err());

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
