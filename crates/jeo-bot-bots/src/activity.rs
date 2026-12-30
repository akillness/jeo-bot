//! D4: Unified HMAC-chained `Activity Log` verification & `Upcoming` schedule aggregator.

use crate::{BotOrchestrator, BotsError};
use chrono::{Duration as ChronoDuration, Local, Timelike};
use jeo_bot_policy::{is_waiting_checkback_due, WAITING_CHECKBACK_SECS};
use jeo_bot_types::{ActivityChainVerification, ActivityLogEntry, ItemState, UpcomingEntry};

impl BotOrchestrator {
    pub fn activity_list(
        &self,
        category: Option<&str>,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ActivityLogEntry>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_activity_log(category, space_slug, bot_slug, limit)?)
    }

    pub fn activity_verify_chain(&self) -> Result<ActivityChainVerification, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.verify_activity_chain()?)
    }

    pub fn activity_reset_latch(
        &self,
        actor: &str,
        reason: &str,
    ) -> Result<ActivityLogEntry, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.reset_activity_tamper_latch(actor, reason)?)
    }

    /// Aggregates upcoming schedules, automations/armed waits, 3d waiting item check-back due dates,
    /// Look-Around slots, and next nightly Memory Tidy-Up window (`03:00–08:00` local).
    pub fn upcoming_queue(&self) -> Result<Vec<UpcomingEntry>, BotsError> {
        let db = self.home.open_db()?;
        let mut out = Vec::new();

        // 1. Legacy enabled schedules
        if let Ok(rules) = db.list_schedule_rules(None) {
            for r in rules {
                if !r.enabled {
                    continue;
                }
                out.push(UpcomingEntry {
                    id: format!("sched:{}", r.id),
                    kind: "schedule".to_string(),
                    title: r.name,
                    bot_slug: None,
                    space_slug: None,
                    scheduled_for: r.pending_due_at.or(r.once_at).or(r.cron_expr),
                    status: "enabled".to_string(),
                    detail: format!("{:?}", r.schedule_kind),
                });
            }
        }

        // 2. Automations & armed one-shot waits
        if let Ok(autos) = db.list_automations(None, None) {
            for a in autos {
                if a.status != jeo_bot_types::AutomationStatus::Active {
                    continue;
                }
                let kind = if a.once { "wait" } else { "automation" };
                out.push(UpcomingEntry {
                    id: format!("auto:{}", a.id),
                    kind: kind.to_string(),
                    title: a.name,
                    bot_slug: Some(a.bot_slug),
                    space_slug: None,
                    scheduled_for: a.deadline_at.or(a.cron_expr),
                    status: if a.once { "armed" } else { "active" }.to_string(),
                    detail: a
                        .event_trigger
                        .map(|t| format!("on={}", t.source))
                        .unwrap_or_else(|| format!("{:?}", a.kind)),
                });
            }
        }

        // 3. 3-day waiting item check-backs (L6: report `waiting_since/updated_at + 3d` due timestamp!)
        if let Ok(items) = db.list_items(None, Some(ItemState::Waiting), 100) {
            let now_dt = chrono::Utc::now();
            let now_secs = now_dt.timestamp();
            for it in items {
                let start_str = it.waiting_since.as_deref().unwrap_or(&it.updated_at);
                let start_dt = chrono::DateTime::parse_from_rfc3339(start_str)
                    .map(|dt| dt.with_timezone(&chrono::Utc))
                    .unwrap_or(now_dt);
                let elapsed = now_secs.saturating_sub(start_dt.timestamp()).max(0) as u64;
                let due = is_waiting_checkback_due(elapsed, false);
                let due_at = (start_dt + ChronoDuration::seconds(WAITING_CHECKBACK_SECS as i64))
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                out.push(UpcomingEntry {
                    id: format!("wait_item:{}", it.id),
                    kind: "waiting_checkback".to_string(),
                    title: it.title,
                    bot_slug: Some(it.bot_slug),
                    space_slug: None,
                    scheduled_for: Some(due_at),
                    status: if due { "due" } else { "waiting" }.to_string(),
                    detail: format!("elapsed_hours={}", elapsed / 3600),
                });
            }
        }

        // 4. Look-Around slots per bot
        if let Ok(bots) = self.home.list_bots() {
            for b in bots {
                if b.paused {
                    continue;
                }
                if let Ok(cfg) = db.get_look_around_config(&b.slug) {
                    if cfg.on {
                        out.push(UpcomingEntry {
                            id: format!("look_around:{}", b.slug),
                            kind: "look_around".to_string(),
                            title: format!("Look-Around ({})", b.slug),
                            bot_slug: Some(b.slug.clone()),
                            space_slug: None,
                            scheduled_for: Some(format!("hours={:?}", cfg.every.local_hours())),
                            status: "scheduled".to_string(),
                            detail: format!("weekdays_only={}", cfg.weekdays_only),
                        });
                    }
                }
            }
        }

        // 5. L6: Next nightly Memory Tidy-Up window (`03:00–08:00` local; roll to tomorrow once 08:00 passed)
        let now_local = Local::now();
        let target_date = if now_local.hour() >= 8 {
            now_local + ChronoDuration::days(1)
        } else {
            now_local
        };
        let local_date = target_date.format("%Y-%m-%d").to_string();
        out.push(UpcomingEntry {
            id: "tidy_up:nightly".to_string(),
            kind: "tidy_up_window".to_string(),
            title: "Nightly Memory Tidy-Up (tool-free)".to_string(),
            bot_slug: None,
            space_slug: None,
            scheduled_for: Some(format!("{local_date}T03:00..08:00 local")),
            status: "window".to_string(),
            detail: "cadence-controlled per bot (daily/weekly/off)".to_string(),
        });

        Ok(out)
    }
}
