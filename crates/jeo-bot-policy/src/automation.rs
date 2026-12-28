//! Policy helpers for Wave 1 automations (`--precheck`, `--on`, `--once --by`, `watch-pr`, `watch-workflow`).

use chrono::{DateTime, Duration, Utc};
use jeo_bot_types::{EventTriggerSpec, IngestedEvent, TriggerOptionInfo};
use thiserror::Error;

pub const WAIT_DEFAULT_DEADLINE_SECS: i64 = 7 * 24 * 60 * 60; // 604_800 (+7d)
pub const WAIT_MAX_DEADLINE_SECS: i64 = 365 * 24 * 60 * 60;
pub const WATCH_PR_DEFAULT_SECS: i64 = 2 * 60 * 60; // 7_200 (2h)
pub const PRECHECK_DEFAULT_TIMEOUT_SECS: u64 = 60;
pub const PRECHECK_MAX_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AutomationPolicyError {
    #[error("invalid event trigger spec '{0}': {1}")]
    InvalidTrigger(String, String),
    #[error("invalid duration '{0}' (expected forms like 30s, 45m, 2h, 1h30m, 7d)")]
    InvalidDuration(String),
    #[error("invalid deadline timestamp '{0}': {1}")]
    InvalidDeadline(String, String),
    #[error("invalid PR reference '{0}' (expected owner/repo#number)")]
    InvalidPrRef(String),
    #[error("invalid workflow run URL '{0}'")]
    InvalidWorkflowUrl(String),
}

fn tokenize_trigger_spec(raw: &str) -> Result<Vec<String>, AutomationPolicyError> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
            }
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if quote.is_some() {
        return Err(AutomationPolicyError::InvalidTrigger(
            raw.to_string(),
            "unterminated quote".to_string(),
        ));
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    Ok(tokens)
}

/// Parses `--on '<source>.<event[,event2]> [subject=...] [from=...] [repo=...] [run=...] [contains=...]'`.
pub fn parse_event_trigger_spec(raw: &str) -> Result<EventTriggerSpec, AutomationPolicyError> {
    let tokens = tokenize_trigger_spec(raw)?;
    let Some(head) = tokens.first() else {
        return Err(AutomationPolicyError::InvalidTrigger(
            raw.to_string(),
            "empty trigger".to_string(),
        ));
    };
    let Some((source, event)) = head.split_once('.') else {
        return Err(AutomationPolicyError::InvalidTrigger(
            raw.to_string(),
            "expected '<source>.<event>'".to_string(),
        ));
    };
    let source = source.trim().to_ascii_lowercase();
    let event = event.trim().to_ascii_lowercase();
    if source.is_empty() || event.is_empty() {
        return Err(AutomationPolicyError::InvalidTrigger(
            raw.to_string(),
            "source and event must be non-empty".to_string(),
        ));
    }

    let mut subject = None;
    let mut from = None;
    let mut repo = None;
    let mut run = None;
    let mut contains = None;

    for tok in &tokens[1..] {
        let Some((k, v)) = tok.split_once('=') else {
            return Err(AutomationPolicyError::InvalidTrigger(
                raw.to_string(),
                format!("filter '{tok}' must use key=value syntax"),
            ));
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().to_string();
        if val.is_empty() {
            return Err(AutomationPolicyError::InvalidTrigger(
                raw.to_string(),
                format!("filter '{key}' must not be empty"),
            ));
        }
        match key.as_str() {
            "subject" => subject = Some(val),
            "from" => from = Some(val),
            "repo" => repo = Some(val),
            "run" => run = Some(val),
            "contains" => contains = Some(val),
            other => {
                return Err(AutomationPolicyError::InvalidTrigger(
                    raw.to_string(),
                    format!(
                        "unknown filter '{other}' (allowed: subject, from, repo, run, contains)"
                    ),
                ));
            }
        }
    }

    let allow_owner = source == "github"
        && event
            .split(',')
            .any(|ev| ev.trim().eq_ignore_ascii_case("pr_opened"));

    Ok(EventTriggerSpec {
        source,
        event,
        subject,
        from,
        repo,
        run,
        contains,
        allow_owner,
    })
}

/// Extracts a numeric GitHub Actions workflow run ID from either a bare digit string
/// or a URL containing `/actions/runs/<digits>`.
pub fn extract_workflow_run_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Some(trimmed);
    }
    if let Some((_, after)) = trimmed.split_once("/actions/runs/") {
        let seg = after.split(['/', '?', '#']).next().unwrap_or("");
        if !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()) {
            return Some(seg);
        }
    }
    None
}

/// Checks whether `event` matches `spec`, enforcing the own-event loop guard:
/// owner-originated events are ignored except `github.pr_opened`.
pub fn matches_ingested_event(spec: &EventTriggerSpec, event: &IngestedEvent) -> bool {
    let ev_source = event.source.trim().to_ascii_lowercase();
    let ev_kind = event.event.trim().to_ascii_lowercase();
    if ev_source != spec.source.trim().to_ascii_lowercase() {
        return false;
    }
    let event_list_matches = spec.event.split(',').any(|pat| {
        let p = pat.trim().to_ascii_lowercase();
        p == "*" || p == ev_kind
    });
    if !event_list_matches {
        return false;
    }

    // Own-event loop guard: ignore owner's own events except `github.pr_opened`.
    if event.from_owner && !(ev_source == "github" && ev_kind == "pr_opened") {
        return false;
    }

    if let Some(ref want_subject) = spec.subject {
        let got = event.subject.as_deref().unwrap_or("");
        if !got.eq_ignore_ascii_case(want_subject) {
            return false;
        }
    }
    if let Some(ref want_from) = spec.from {
        let got = event.from.as_deref().unwrap_or("");
        if !got.eq_ignore_ascii_case(want_from) {
            return false;
        }
    }
    if let Some(ref want_repo) = spec.repo {
        let got = event.repo.as_deref().unwrap_or("");
        if !got.eq_ignore_ascii_case(want_repo) {
            return false;
        }
    }
    if let Some(ref want_run) = spec.run {
        let got = event.run.as_deref().unwrap_or("").trim();
        let exact = got.eq_ignore_ascii_case(want_run.trim());
        let id_match = match (
            extract_workflow_run_id(want_run),
            extract_workflow_run_id(got),
        ) {
            (Some(w_id), Some(g_id)) => w_id == g_id,
            _ => false,
        };
        if !exact && !id_match {
            return false;
        }
    }
    if let Some(ref needle) = spec.contains {
        let needle_lower = needle.to_ascii_lowercase();
        let hay_text = event.text.as_deref().unwrap_or("").to_ascii_lowercase();
        let hay_payload = event.payload.to_string().to_ascii_lowercase();
        if !hay_text.contains(&needle_lower) && !hay_payload.contains(&needle_lower) {
            return false;
        }
    }
    true
}

pub fn parse_duration_expr(raw: &str) -> Result<i64, AutomationPolicyError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Err(AutomationPolicyError::InvalidDuration(raw.to_string()));
    }
    let mut total_secs: i64 = 0;
    let mut num_buf = String::new();
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            num_buf.push(ch);
        } else {
            let n: i64 = num_buf
                .parse()
                .map_err(|_| AutomationPolicyError::InvalidDuration(raw.to_string()))?;
            num_buf.clear();
            let mult = match ch {
                's' => 1i64,
                'm' => 60i64,
                'h' => 3_600i64,
                'd' => 86_400i64,
                _ => return Err(AutomationPolicyError::InvalidDuration(raw.to_string())),
            };
            total_secs = total_secs
                .checked_add(
                    n.checked_mul(mult)
                        .ok_or_else(|| AutomationPolicyError::InvalidDuration(raw.to_string()))?,
                )
                .ok_or_else(|| AutomationPolicyError::InvalidDuration(raw.to_string()))?;
        }
    }
    if !num_buf.is_empty() || total_secs <= 0 || total_secs > WAIT_MAX_DEADLINE_SECS {
        return Err(AutomationPolicyError::InvalidDuration(raw.to_string()));
    }
    Ok(total_secs)
}

/// Resolves `--once` wait deadline. If `--on` is supplied without `--by` or `--for`,
/// defaults to `now + 7 days`.
pub fn resolve_wait_deadline(
    now: DateTime<Utc>,
    has_on: bool,
    by_iso: Option<&str>,
    for_dur: Option<&str>,
) -> Result<Option<String>, AutomationPolicyError> {
    if let Some(raw_by) = by_iso {
        let dt = DateTime::parse_from_rfc3339(raw_by.trim()).map_err(|e| {
            AutomationPolicyError::InvalidDeadline(raw_by.to_string(), e.to_string())
        })?;
        let utc = dt.with_timezone(&Utc);
        let diff = utc.signed_duration_since(now).num_seconds();
        if diff > WAIT_MAX_DEADLINE_SECS {
            return Err(AutomationPolicyError::InvalidDeadline(
                raw_by.to_string(),
                "deadline exceeds 365 days".to_string(),
            ));
        }
        return Ok(Some(utc.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
    }
    if let Some(dur) = for_dur {
        let secs = parse_duration_expr(dur)?;
        let utc = now + Duration::seconds(secs);
        return Ok(Some(utc.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
    }
    if has_on {
        let utc = now + Duration::seconds(WAIT_DEFAULT_DEADLINE_SECS);
        return Ok(Some(utc.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
    }
    Ok(None)
}

pub fn clamp_precheck_timeout_secs(raw: Option<u64>) -> u64 {
    raw.unwrap_or(PRECHECK_DEFAULT_TIMEOUT_SECS)
        .clamp(1, PRECHECK_MAX_TIMEOUT_SECS)
}

pub fn parse_pr_ref(pr_ref: &str) -> Result<String, AutomationPolicyError> {
    let trimmed = pr_ref.trim();
    let Some((repo, num_str)) = trimmed.split_once('#') else {
        return Err(AutomationPolicyError::InvalidPrRef(pr_ref.to_string()));
    };
    let Some((owner, name)) = repo.split_once('/') else {
        return Err(AutomationPolicyError::InvalidPrRef(pr_ref.to_string()));
    };
    if owner.is_empty()
        || name.is_empty()
        || name.contains('/')
        || num_str.is_empty()
        || !num_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(AutomationPolicyError::InvalidPrRef(pr_ref.to_string()));
    }
    Ok(format!("{owner}/{name}#{num_str}"))
}

pub fn build_watch_pr_spec(
    pr_ref: &str,
    now: DateTime<Utc>,
    for_dur: Option<&str>,
    by_iso: Option<&str>,
) -> Result<(EventTriggerSpec, String, String), AutomationPolicyError> {
    let normalized = parse_pr_ref(pr_ref)?;
    let deadline = resolve_wait_deadline(now, false, by_iso, Some(for_dur.unwrap_or("2h")))?
        .ok_or_else(|| {
            AutomationPolicyError::InvalidDeadline(
                "watch-pr".to_string(),
                "missing deadline".into(),
            )
        })?;
    let spec = EventTriggerSpec {
        source: "github".to_string(),
        event: "ci_finished,ci_passed,ci_failed,pr_conflicted,pr_merged,pr_closed,review,review_comment,comment".to_string(),
        subject: Some(normalized.clone()),
        from: None,
        repo: None,
        run: None,
        contains: None,
        allow_owner: false,
    };
    Ok((spec, deadline, normalized))
}

pub fn build_watch_workflow_spec(
    run_url: &str,
    repo_id: Option<&str>,
    contains: Option<&str>,
    now: DateTime<Utc>,
    by_iso: Option<&str>,
) -> Result<(EventTriggerSpec, String), AutomationPolicyError> {
    let trimmed = run_url.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\0', '\r', '\n'])
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(AutomationPolicyError::InvalidWorkflowUrl(
            run_url.to_string(),
        ));
    }
    let deadline = resolve_wait_deadline(now, true, by_iso, None)?.ok_or_else(|| {
        AutomationPolicyError::InvalidDeadline(
            "watch-workflow".to_string(),
            "missing deadline".into(),
        )
    })?;
    let spec = EventTriggerSpec {
        source: "github".to_string(),
        event: "workflow_finished".to_string(),
        subject: None,
        from: None,
        repo: repo_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        run: Some(trimmed.to_string()),
        contains: contains
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        allow_owner: false,
    };
    Ok((spec, deadline))
}

pub fn supported_trigger_options() -> Vec<TriggerOptionInfo> {
    let filters = vec![
        "subject=".to_string(),
        "from=".to_string(),
        "repo=".to_string(),
        "run=".to_string(),
        "contains=".to_string(),
    ];
    vec![
        TriggerOptionInfo {
            source: "github".to_string(),
            event: "pr_opened".to_string(),
            supports_owner_events: true,
            allowed_filters: filters.clone(),
            description: "Fires when a PR is opened (sole owner-event loop exception)".to_string(),
        },
        TriggerOptionInfo {
            source: "github".to_string(),
            event: "workflow_finished".to_string(),
            supports_owner_events: false,
            allowed_filters: filters.clone(),
            description: "Fires when a GitHub Actions workflow run completes".to_string(),
        },
        TriggerOptionInfo {
            source: "github".to_string(),
            event: "ci_finished".to_string(),
            supports_owner_events: false,
            allowed_filters: filters.clone(),
            description: "Fires when PR CI finishes (used by watch-pr)".to_string(),
        },
        TriggerOptionInfo {
            source: "github".to_string(),
            event: "comment".to_string(),
            supports_owner_events: false,
            allowed_filters: filters.clone(),
            description: "Fires on issue or PR comment (ignores owner self-events)".to_string(),
        },
        TriggerOptionInfo {
            source: "github".to_string(),
            event: "review".to_string(),
            supports_owner_events: false,
            allowed_filters: filters.clone(),
            description: "Fires on PR review submission".to_string(),
        },
        TriggerOptionInfo {
            source: "slack".to_string(),
            event: "mentioned".to_string(),
            supports_owner_events: false,
            allowed_filters: filters.clone(),
            description: "Fires when bot is mentioned in Slack".to_string(),
        },
        TriggerOptionInfo {
            source: "webhook".to_string(),
            event: "call".to_string(),
            supports_owner_events: false,
            allowed_filters: filters,
            description: "Generic authenticated event ingress match".to_string(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    #[test]
    fn parses_filters_and_enforces_own_event_loop_guard() {
        let pr_open = parse_event_trigger_spec("github.pr_opened repo=org/repo").unwrap();
        assert!(pr_open.allow_owner);
        let ev_owner_pr = IngestedEvent {
            event_id: Some("e1".into()),
            source: "github".into(),
            event: "pr_opened".into(),
            subject: Some("org/repo#12".into()),
            from: Some("owner".into()),
            repo: Some("org/repo".into()),
            run: None,
            text: Some("opened PR".into()),
            from_owner: true,
            payload: json!({}),
        };
        assert!(matches_ingested_event(&pr_open, &ev_owner_pr));

        let comment =
            parse_event_trigger_spec("github.comment subject=org/repo#12 contains=\"ship it\"")
                .unwrap();
        assert!(!comment.allow_owner);
        let mut ev_comment = ev_owner_pr.clone();
        ev_comment.event = "comment".into();
        ev_comment.text = Some("ship it now".into());
        // Owner's own comment MUST be ignored
        assert!(!matches_ingested_event(&comment, &ev_comment));
        // Non-owner comment matches
        ev_comment.from_owner = false;
        assert!(matches_ingested_event(&comment, &ev_comment));
        // Mismatched contains rejected
        ev_comment.text = Some("looks good".into());
        assert!(!matches_ingested_event(&comment, &ev_comment));

        assert!(parse_event_trigger_spec("github.comment badkey=1").is_err());
    }

    #[test]
    fn resolves_default_wait_deadline_and_recipes() {
        let now = Utc.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap();
        let d7 = resolve_wait_deadline(now, true, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(d7, "2027-01-04T12:00:00Z");

        let (pr_spec, pr_deadline, norm) =
            build_watch_pr_spec("org/app#42", now, None, None).unwrap();
        assert_eq!(norm, "org/app#42");
        assert_eq!(pr_deadline, "2026-12-28T14:00:00Z");
        assert_eq!(pr_spec.subject.as_deref(), Some("org/app#42"));

        assert_eq!(parse_duration_expr("1h30m").unwrap(), 5400);
        assert!(parse_duration_expr("0s").is_err());
        assert!(build_watch_pr_spec("badref", now, None, None).is_err());

        let (wf_spec, wf_deadline) = build_watch_workflow_spec(
            "https://github.com/org/app/actions/runs/999",
            Some("123456"),
            Some("failure"),
            now,
            None,
        )
        .unwrap();
        assert_eq!(wf_spec.source, "github");
        assert_eq!(wf_spec.event, "workflow_finished");
        assert_eq!(wf_spec.repo.as_deref(), Some("123456"));
        assert_eq!(wf_spec.contains.as_deref(), Some("failure"));
        assert_eq!(wf_deadline, "2027-01-04T12:00:00Z");

        // M9: exact workflow run ID match (42 must NOT match 421 or 142)
        let (wf42, _) = build_watch_workflow_spec(
            "https://github.com/org/app/actions/runs/42",
            None,
            None,
            now,
            None,
        )
        .unwrap();
        let mk_ev = |run_val: &str| IngestedEvent {
            event_id: Some("ev".into()),
            source: "github".into(),
            event: "workflow_finished".into(),
            subject: None,
            from: None,
            repo: None,
            run: Some(run_val.into()),
            text: None,
            from_owner: false,
            payload: json!({}),
        };
        assert!(matches_ingested_event(&wf42, &mk_ev("42")));
        assert!(matches_ingested_event(
            &wf42,
            &mk_ev("https://github.com/org/app/actions/runs/42")
        ));
        assert!(matches_ingested_event(
            &wf42,
            &mk_ev("https://github.com/org/app/actions/runs/42?attempt=1")
        ));
        assert!(!matches_ingested_event(&wf42, &mk_ev("421")));
        assert!(!matches_ingested_event(&wf42, &mk_ev("142")));
        assert!(!matches_ingested_event(
            &wf42,
            &mk_ev("https://github.com/org/app/actions/runs/421")
        ));
    }
}
