//! 1:1 Rust mirror of `rattle/crates/scheduler_fsm`.

use crate::room_fsm::is_quiet_reply;
use crate::sha256::sha256_hex;
use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};
use jeo_bot_types::{DeliveryMode, ScheduleKind};
use std::collections::BTreeSet;
use thiserror::Error;

pub const DEFAULT_MAX_CONSECUTIVE_FAILURES: u32 = 5;
pub const DEFAULT_SCHEDULER_MAX_CONCURRENT: u32 = 2;
pub const CATCHUP_WINDOW_SECS: u64 = 300;
pub const MIN_INTERVAL_MS: u64 = 1_000;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CronError {
    #[error("cron expression must have exactly 5 whitespace-separated fields")]
    WrongFieldCount,
    #[error("invalid cron field '{field}': {reason}")]
    InvalidField { field: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    minutes: BTreeSet<u32>,
    hours: BTreeSet<u32>,
    doms: BTreeSet<u32>,
    months: BTreeSet<u32>,
    dows: BTreeSet<u32>,
    dom_wild: bool,
    dow_wild: bool,
}

impl CronExpr {
    pub fn parse(expr: &str) -> Result<Self, CronError> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(CronError::WrongFieldCount);
        }
        let minutes = parse_field(fields[0], 0, 59, false)?;
        let hours = parse_field(fields[1], 0, 23, false)?;
        let doms = parse_field(fields[2], 1, 31, false)?;
        let months = parse_field(fields[3], 1, 12, false)?;
        let dows = parse_field(fields[4], 0, 7, true)?;

        Ok(Self {
            minutes,
            hours,
            doms,
            months,
            dows,
            dom_wild: fields[2].starts_with('*'),
            dow_wild: fields[4].starts_with('*'),
        })
    }

    pub fn matches(&self, dt: DateTime<Utc>) -> bool {
        let min_ok = self.minutes.contains(&dt.minute());
        let hour_ok = self.hours.contains(&dt.hour());
        let month_ok = self.months.contains(&dt.month());
        let dom_ok = self.doms.contains(&dt.day());
        let dow = dt.weekday().num_days_from_sunday(); // 0 = Sun .. 6 = Sat
        let dow_ok = self.dows.contains(&dow);

        // Vixie cron DOM/DOW OR semantics when neither is wildcard.
        let day_ok = if !self.dom_wild && !self.dow_wild {
            dom_ok || dow_ok
        } else {
            dom_ok && dow_ok
        };
        min_ok && hour_ok && month_ok && day_ok
    }

    /// Computes the earliest UTC instant >= `start` (rounded up to a whole minute boundary)
    /// matching this cron expression within the next 4 years.
    pub fn next_after(&self, start: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let mut dt = Utc
            .with_ymd_and_hms(
                start.year(),
                start.month(),
                start.day(),
                start.hour(),
                start.minute(),
                0,
            )
            .single()?;
        if start.second() > 0 || start.nanosecond() > 0 {
            dt += Duration::minutes(1);
        }
        let max_year = dt.year() + 4;
        while dt.year() <= max_year {
            if !self.months.contains(&dt.month()) {
                let (ny, nm) = if dt.month() == 12 {
                    (dt.year() + 1, 1)
                } else {
                    (dt.year(), dt.month() + 1)
                };
                dt = Utc.with_ymd_and_hms(ny, nm, 1, 0, 0, 0).single()?;
                continue;
            }
            let dom_ok = self.doms.contains(&dt.day());
            let dow_ok = self.dows.contains(&dt.weekday().num_days_from_sunday());
            let day_ok = if !self.dom_wild && !self.dow_wild {
                dom_ok || dow_ok
            } else {
                dom_ok && dow_ok
            };
            if !day_ok {
                let next_day = dt.date_naive().succ_opt()?;
                dt = Utc
                    .with_ymd_and_hms(next_day.year(), next_day.month(), next_day.day(), 0, 0, 0)
                    .single()?;
                continue;
            }
            if !self.hours.contains(&dt.hour()) {
                dt = Utc
                    .with_ymd_and_hms(dt.year(), dt.month(), dt.day(), dt.hour(), 0, 0)
                    .single()?
                    + Duration::hours(1);
                continue;
            }
            if !self.minutes.contains(&dt.minute()) {
                dt += Duration::minutes(1);
                continue;
            }
            return Some(dt);
        }
        None
    }
}

fn parse_field(
    field: &str,
    min: u32,
    max: u32,
    fold_sunday: bool,
) -> Result<BTreeSet<u32>, CronError> {
    let mut values = BTreeSet::new();
    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(CronError::InvalidField {
                field: field.to_string(),
                reason: "empty list entry".to_string(),
            });
        }
        let (range_part, step) = if let Some((r, s)) = part.split_once('/') {
            let step_val: u32 = s.parse().map_err(|_| CronError::InvalidField {
                field: field.to_string(),
                reason: format!("bad step '{s}'"),
            })?;
            if step_val == 0 {
                return Err(CronError::InvalidField {
                    field: field.to_string(),
                    reason: "step must be >= 1".to_string(),
                });
            }
            (r, step_val)
        } else {
            (part, 1)
        };

        let (lo, hi) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let lo = parse_num(a, field, min, max)?;
            let hi = parse_num(b, field, min, max)?;
            if lo > hi {
                return Err(CronError::InvalidField {
                    field: field.to_string(),
                    reason: format!("range start {lo} > end {hi}"),
                });
            }
            (lo, hi)
        } else {
            let v = parse_num(range_part, field, min, max)?;
            (v, v)
        };

        let mut v = lo;
        while v <= hi {
            values.insert(if fold_sunday && v == 7 { 0 } else { v });
            v = v.saturating_add(step);
        }
    }
    Ok(values)
}

fn parse_num(raw: &str, field: &str, min: u32, max: u32) -> Result<u32, CronError> {
    let val: u32 = raw.parse().map_err(|_| CronError::InvalidField {
        field: field.to_string(),
        reason: format!("not a number '{raw}'"),
    })?;
    if val < min || val > max {
        return Err(CronError::InvalidField {
            field: field.to_string(),
            reason: format!("{val} out of range {min}..={max}"),
        });
    }
    Ok(val)
}

pub fn is_minute_bucket_fresh(now_ms: u64, last_run_ms: u64) -> bool {
    let now_bucket = now_ms / 60_000;
    if last_run_ms == 0 {
        return true;
    }
    now_bucket > (last_run_ms / 60_000)
}

pub fn available_slots(max_concurrent: u32, active_count: u32) -> u32 {
    max_concurrent.saturating_sub(active_count)
}

/// Preserves an existing `pending_due` timestamp over a newer `matched_due_at`.
pub fn effective_due_timestamp(pending_due: Option<u64>, matched_due_at: u64) -> u64 {
    pending_due.unwrap_or(matched_due_at)
}

pub fn hash_normalized_output(output: &str) -> String {
    let normalized = output.split_whitespace().collect::<Vec<_>>().join(" ");
    let full = sha256_hex(normalized.as_bytes());
    full[..16].to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureTransition {
    pub consecutive_failures: u32,
    pub enabled: bool,
    pub pause_reason: Option<String>,
}

pub fn transition_after_failure(
    kind: ScheduleKind,
    current_failures: u32,
    max_failures: u32,
    existing_pause_reason: Option<&str>,
) -> FailureTransition {
    let next_failures = current_failures.saturating_add(1);
    if kind == ScheduleKind::Once {
        return FailureTransition {
            consecutive_failures: next_failures,
            enabled: false,
            pause_reason: Some("failed_once".to_string()),
        };
    }
    if existing_pause_reason == Some("manual") {
        return FailureTransition {
            consecutive_failures: next_failures,
            enabled: false,
            pause_reason: Some("manual".to_string()),
        };
    }
    if next_failures >= max_failures {
        return FailureTransition {
            consecutive_failures: next_failures,
            enabled: false,
            pause_reason: Some("failure_streak".to_string()),
        };
    }
    FailureTransition {
        consecutive_failures: next_failures,
        enabled: true,
        pause_reason: None,
    }
}

pub fn should_deliver(
    mode: DeliveryMode,
    output: &str,
    output_hash: &str,
    last_output_hash: Option<&str>,
    is_error: bool,
) -> (bool, &'static str) {
    if !is_error && is_quiet_reply(output) {
        return (false, "suppressed_quiet");
    }
    match mode {
        DeliveryMode::Silent => (false, "suppressed_silent"),
        DeliveryMode::Always => (true, "delivered"),
        DeliveryMode::Discord => (true, "delivered_discord"),
        DeliveryMode::Slack => (true, "delivered_slack"),
        DeliveryMode::OnError => {
            if is_error {
                (true, "delivered_error")
            } else {
                (false, "suppressed_ok")
            }
        }
        DeliveryMode::OnChange => {
            if is_error || last_output_hash != Some(output_hash) {
                (true, "delivered")
            } else {
                (false, "suppressed_unchanged")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateJob {
    pub id: String,
    pub last_run_ms: u64,
    pub due_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickBatchPlan {
    pub run: Vec<CandidateJob>,
    pub defer: Vec<CandidateJob>,
}

pub fn plan_tick_batch(
    mut eligible: Vec<CandidateJob>,
    max_concurrent: u32,
    active_count: u32,
) -> TickBatchPlan {
    eligible.sort_by_key(|job| (job.last_run_ms, job.due_ms, job.id.clone()));
    let slots = available_slots(max_concurrent, active_count) as usize;
    let split_at = slots.min(eligible.len());
    let defer = eligible.split_off(split_at);
    TickBatchPlan {
        run: eligible,
        defer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn cron_vixie_semantics_and_sunday_fold() {
        let expr = CronExpr::parse("30 9 15 * 7").expect("valid cron");
        // 2026-12-13 is a Sunday (DOM != 15, DOW == 0) -> OR match!
        let sunday = Utc.with_ymd_and_hms(2026, 12, 13, 9, 30, 0).unwrap();
        assert!(expr.matches(sunday));
        // 2026-12-15 is Tuesday (DOM == 15, DOW != 0) -> OR match!
        let fifteenth = Utc.with_ymd_and_hms(2026, 12, 15, 9, 30, 0).unwrap();
        assert!(expr.matches(fifteenth));
        // 2026-12-14 is Monday (neither) -> no match.
        let monday = Utc.with_ymd_and_hms(2026, 12, 14, 9, 30, 0).unwrap();
        assert!(!expr.matches(monday));
    }

    #[test]
    fn scheduler_dedupe_pending_due_and_failure_streak() {
        assert!(is_minute_bucket_fresh(120_000, 60_000));
        assert!(!is_minute_bucket_fresh(119_000, 60_000));
        assert_eq!(effective_due_timestamp(Some(100), 200), 100);
        assert_eq!(effective_due_timestamp(None, 200), 200);
        assert_eq!(available_slots(2, 5), 0);

        let paused = transition_after_failure(ScheduleKind::Cron, 4, 5, None);
        assert!(!paused.enabled);
        assert_eq!(paused.pause_reason.as_deref(), Some("failure_streak"));

        let h1 = hash_normalized_output("hello   world\n");
        let h2 = hash_normalized_output("hello world");
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 16);
        assert_eq!(
            should_deliver(DeliveryMode::OnChange, "hello world", &h1, Some(&h2), false),
            (false, "suppressed_unchanged")
        );
        assert_eq!(
            should_deliver(DeliveryMode::Always, "NO_REPLY", &h1, None, false),
            (false, "suppressed_quiet")
        );
    }
}
