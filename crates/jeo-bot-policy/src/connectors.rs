//! Connector policy: workspace/member caps, 21 canonical GitHub events + own-event
//! loop prevention, enforced `Who can ask` gate, identity split & cross-user attribution,
//! deterministic `leave-thread` authority, Google triggers, and Linear event normalization.

use jeo_bot_types::{
    AskAuthDecision, ConnectorKind, LeaveThreadMessageOrigin, LeaveThreadTurnRecord,
    LeaveThreadVerdict, WhoCanAskPolicy,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const BOT_MAX_CONNECTOR_WORKSPACES: usize = 8;
pub const BOT_MAX_DISCORD_SERVERS: usize = 7;
pub const BOT_MAX_MEMBERS: usize = 200;
pub const BOT_MAX_WORKSPACE_MEMBERS: usize = 50;
pub const TELEGRAM_MAX_CONSECUTIVE_BOT_TURNS: u32 = 6;
pub const GOOGLE_MAX_FILTER_ADDRS: usize = 10;

pub const GITHUB_CANONICAL_EVENTS: [&str; 21] = [
    "issue_opened",
    "pr_opened",
    "pr_pushed",
    "pr_merged",
    "comment",
    "review_comment",
    "review",
    "mentioned",
    "review_requested",
    "assigned",
    "ci_failed",
    "ci_passed",
    "ci_finished",
    "pr_conflicted",
    "pr_closed",
    "pr_ready",
    "labeled",
    "issue_closed",
    "deploy_finished",
    "security_alert",
    "workflow_finished",
];

pub const LINEAR_CANONICAL_EVENTS: [&str; 4] =
    ["assigned", "mentioned", "issue_created", "issue_moved"];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConnectorPolicyError {
    #[error("connector workspace cap exceeded for {kind}: max {limit} per bot")]
    WorkspaceCapExceeded { kind: String, limit: usize },
    #[error("connector member cap exceeded: max {limit} ({scope})")]
    MemberCapExceeded { scope: &'static str, limit: usize },
    #[error("double-post refused: in waking thread ({channel_source}/{thread_id}), reply ONLY via `jeo-bot bot reply`")]
    IdentityDoublePostRefused {
        channel_source: String,
        thread_id: String,
    },
    #[error("unsupported github event '{0}'")]
    UnsupportedGithubEvent(String),
    #[error("unsupported linear event '{0}'")]
    UnsupportedLinearEvent(String),
    #[error("telegram consecutive bot-to-bot turn cap exceeded (max {TELEGRAM_MAX_CONSECUTIVE_BOT_TURNS})")]
    TelegramBotTurnCapExceeded,
    #[error("invalid google trigger filter: {0}")]
    InvalidGoogleFilter(String),
    #[error(
        "google connector is disabled for bot '{0}' (owner OAuth stays off per bot until enabled)"
    )]
    GoogleDisabledForBot(String),
}

pub fn max_workspaces_for_connector(kind: ConnectorKind) -> usize {
    match kind {
        ConnectorKind::Discord => BOT_MAX_DISCORD_SERVERS,
        _ => BOT_MAX_CONNECTOR_WORKSPACES,
    }
}

pub fn validate_connector_caps(
    kind: ConnectorKind,
    existing_workspaces: usize,
    total_bot_members: usize,
    workspace_members: usize,
) -> Result<(), ConnectorPolicyError> {
    let ws_limit = max_workspaces_for_connector(kind);
    if existing_workspaces >= ws_limit {
        return Err(ConnectorPolicyError::WorkspaceCapExceeded {
            kind: kind.as_str().to_string(),
            limit: ws_limit,
        });
    }
    if workspace_members > BOT_MAX_WORKSPACE_MEMBERS {
        return Err(ConnectorPolicyError::MemberCapExceeded {
            scope: "per workspace",
            limit: BOT_MAX_WORKSPACE_MEMBERS,
        });
    }
    if total_bot_members.saturating_add(workspace_members) > BOT_MAX_MEMBERS {
        return Err(ConnectorPolicyError::MemberCapExceeded {
            scope: "per bot",
            limit: BOT_MAX_MEMBERS,
        });
    }
    Ok(())
}

/// Checks if a GitHub event kind is canonical and allowed under own-event loop prevention.
/// Owner-originated human actions are ignored EXCEPT `pr_opened` (sole `fromOwner` exception).
/// Machine-reported state changes (CI, conflicts, merges, deploys, security alerts, workflows)
/// fire even if the owner triggered them.
pub fn is_canonical_github_event(event: &str) -> bool {
    let ev = event.trim().to_ascii_lowercase();
    GITHUB_CANONICAL_EVENTS.iter().any(|k| *k == ev)
}

pub fn github_event_allowed(event: &str, from_owner: bool) -> Result<bool, ConnectorPolicyError> {
    let ev = event.trim().to_ascii_lowercase();
    if !is_canonical_github_event(&ev) {
        return Err(ConnectorPolicyError::UnsupportedGithubEvent(ev));
    }
    if !from_owner {
        return Ok(true);
    }
    // Sole human `fromOwner` exception is `pr_opened`; machine-reported state transitions
    // also fire regardless of author.
    Ok(matches!(
        ev.as_str(),
        "pr_opened"
            | "pr_merged"
            | "ci_failed"
            | "ci_passed"
            | "ci_finished"
            | "pr_conflicted"
            | "deploy_finished"
            | "security_alert"
            | "workflow_finished"
    ))
}

/// Enforced `Who can ask` gate.
/// Note (honest blast-radius separation): event automations and webhooks bypass `Who can ask`
/// and carry their own trigger/HMAC/cap controls.
pub fn can_ask_bot(
    policy: &WhoCanAskPolicy,
    requester_id: &str,
    requester_roles: &[String],
) -> AskAuthDecision {
    let req = requester_id.trim();
    if req.is_empty() {
        return AskAuthDecision::DeclineReadOnlyContext;
    }
    if !policy.owner_id.trim().is_empty() && req.eq_ignore_ascii_case(policy.owner_id.trim()) {
        return AskAuthDecision::AllowOwner;
    }
    if policy
        .bot_members
        .iter()
        .any(|m| m.trim().eq_ignore_ascii_case(req))
    {
        return AskAuthDecision::AllowMember;
    }
    if policy
        .shared_account_ids
        .iter()
        .any(|s| s.trim().eq_ignore_ascii_case(req))
    {
        return AskAuthDecision::AllowSharedAccount;
    }
    for role in requester_roles {
        let r = role.trim();
        if r.is_empty() {
            continue;
        }
        let namespaced = if r.starts_with('&') {
            r.to_string()
        } else {
            format!("&{r}")
        };
        if policy.allowed_role_ids.iter().any(|ar| {
            ar.trim().eq_ignore_ascii_case(r) || ar.trim().eq_ignore_ascii_case(&namespaced)
        }) {
            return AskAuthDecision::AllowRole;
        }
    }
    AskAuthDecision::DeclineReadOnlyContext
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundIdentity {
    Bot,
    Owner,
}

/// Canonicalizes connector source names (`"Slack"` -> `"slack"`).
pub fn normalize_connector_source(source: &str) -> String {
    source.trim().to_ascii_lowercase()
}

/// Canonicalizes external thread IDs so mixed-case IDs (e.g. `Org/Repo#1` vs `org/repo#1`)
/// cannot bypass mutes, links, or identity-split checks.
pub fn normalize_external_thread_id(source: &str, external_id: &str) -> String {
    let src = normalize_connector_source(source);
    let trimmed = external_id.trim();
    match src.as_str() {
        "github" | "gh" | "linear" | "google" | "gmail" | "calendar" | "drive" | "docs"
        | "slack" | "discord" | "telegram" | "tg" => trimmed.to_ascii_lowercase(),
        _ => trimmed.to_ascii_lowercase(),
    }
}

/// Enforces identity split:
/// - Where woken (same source + thread_id): MUST reply as bot (`via_bot_reply == true`).
///   Calling external owner tools there is refused to prevent double-posting.
/// - Elsewhere: act as owner, EXCEPT Slack which is always the bot.
pub fn evaluate_identity_action(
    waking_source: Option<&str>,
    waking_thread_id: Option<&str>,
    target_source: &str,
    target_thread_id: Option<&str>,
    via_bot_reply: bool,
) -> Result<OutboundIdentity, ConnectorPolicyError> {
    let tgt_src = normalize_connector_source(target_source);
    let tgt_tid = normalize_external_thread_id(&tgt_src, target_thread_id.unwrap_or(""));
    let is_waking_thread = match (waking_source, waking_thread_id) {
        (Some(ws), Some(wt)) => {
            let wsn = normalize_connector_source(ws);
            let wtn = normalize_external_thread_id(&wsn, wt);
            wsn == tgt_src && !wtn.is_empty() && wtn == tgt_tid
        }
        _ => false,
    };
    if is_waking_thread {
        if !via_bot_reply {
            return Err(ConnectorPolicyError::IdentityDoublePostRefused {
                channel_source: tgt_src,
                thread_id: tgt_tid.to_string(),
            });
        }
        return Ok(OutboundIdentity::Bot);
    }
    if tgt_src == "slack" {
        return Ok(OutboundIdentity::Bot);
    }
    if via_bot_reply {
        Ok(OutboundIdentity::Bot)
    } else {
        Ok(OutboundIdentity::Owner)
    }
}

/// Auto-appends `"asked by <name> via <Bot>"` when a non-owner initiated the request on:
/// - Linear comments (`linear`, `linear_comment`)
/// - Google drafts / events / docs / drive descriptions (`google`, `gmail`, `calendar`, `docs`, `drive`)
/// - GitHub comments (`github`, `github_comment`)
///
/// NEVER appends on Slack.
pub fn apply_cross_user_attribution(
    target_surface: &str,
    requester_is_owner: bool,
    requester_name: &str,
    bot_name: &str,
    text: &str,
) -> String {
    if requester_is_owner {
        return text.to_string();
    }
    let surface = target_surface.trim().to_ascii_lowercase();
    if surface == "slack" || surface.starts_with("slack_") {
        return text.to_string();
    }
    let needs_note = matches!(
        surface.as_str(),
        "linear"
            | "linear_comment"
            | "google"
            | "gmail"
            | "gmail_draft"
            | "calendar"
            | "calendar_event"
            | "docs"
            | "drive"
            | "drive_description"
            | "github"
            | "github_comment"
    );
    if !needs_note {
        return text.to_string();
    }
    let clean_req = requester_name.trim().replace(['\r', '\n'], " ");
    let clean_bot = bot_name.trim().replace(['\r', '\n'], " ");
    if clean_req.is_empty() || clean_bot.is_empty() {
        return text.to_string();
    }
    let note = format!("asked by {clean_req} via {clean_bot}");
    if text.contains(&note) {
        return text.to_string();
    }
    if text.trim().is_empty() {
        note
    } else {
        format!("{}\n\n{note}", text.trim_end())
    }
}

/// Deterministic `leave-thread` authority check based purely on the server's journal record
/// of the currently running root turn (never trusts a model claim).
/// Also verifies that the journal's normalized `(source, external_id)` matches the thread being left.
pub fn evaluate_leave_thread_authority(
    turn: Option<&LeaveThreadTurnRecord>,
    target_source: &str,
    target_external_id: &str,
    mentions_known: bool,
) -> LeaveThreadVerdict {
    if !mentions_known {
        return LeaveThreadVerdict::RefusedMentionsUnknown;
    }
    let Some(t) = turn else {
        return LeaveThreadVerdict::RefusedStale;
    };
    if !t.running || t.messages.is_empty() {
        return LeaveThreadVerdict::RefusedStale;
    }
    let want_src = normalize_connector_source(target_source);
    let want_ext = normalize_external_thread_id(&want_src, target_external_id);
    let got_src = normalize_connector_source(&t.source);
    let got_ext = normalize_external_thread_id(&got_src, &t.external_id);
    if got_src != want_src || got_ext != want_ext {
        return LeaveThreadVerdict::RefusedStale;
    }
    for msg in &t.messages {
        let origin_ok = matches!(
            msg.origin,
            LeaveThreadMessageOrigin::AskedInThread
                | LeaveThreadMessageOrigin::OwnerLocal
                | LeaveThreadMessageOrigin::AutomationRun
        );
        if !origin_ok || !msg.leave_eligible {
            return LeaveThreadVerdict::RefusedMixed;
        }
    }
    LeaveThreadVerdict::Allowed
}

pub fn check_telegram_bot_turn_cap(consecutive_bot_turns: u32) -> Result<(), ConnectorPolicyError> {
    if consecutive_bot_turns >= TELEGRAM_MAX_CONSECUTIVE_BOT_TURNS {
        return Err(ConnectorPolicyError::TelegramBotTurnCapExceeded);
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleTriggerFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject_contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub from: Vec<String>,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes_before: Option<u32>,
}

pub fn validate_google_trigger_filter(f: &GoogleTriggerFilter) -> Result<(), ConnectorPolicyError> {
    if f.from.len() > GOOGLE_MAX_FILTER_ADDRS {
        return Err(ConnectorPolicyError::InvalidGoogleFilter(format!(
            "from list exceeds max {GOOGLE_MAX_FILTER_ADDRS} addresses"
        )));
    }
    if f.to.len() > GOOGLE_MAX_FILTER_ADDRS {
        return Err(ConnectorPolicyError::InvalidGoogleFilter(format!(
            "to list exceeds max {GOOGLE_MAX_FILTER_ADDRS} addresses"
        )));
    }
    if let Some(m) = f.minutes_before {
        if m > 24 * 60 {
            return Err(ConnectorPolicyError::InvalidGoogleFilter(
                "minutes_before must be 0..=1440".into(),
            ));
        }
    }
    Ok(())
}

pub fn matches_google_gmail_event(
    filter: &GoogleTriggerFilter,
    account: &str,
    subject: &str,
    labels: &[String],
    from: &str,
    to: &[String],
) -> bool {
    if let Some(ref want) = filter.account {
        if !account.eq_ignore_ascii_case(want.trim()) {
            return false;
        }
    }
    if let Some(ref needle) = filter.subject_contains {
        if !subject
            .to_ascii_lowercase()
            .contains(&needle.trim().to_ascii_lowercase())
        {
            return false;
        }
    }
    if let Some(ref want_lbl) = filter.label {
        if !labels
            .iter()
            .any(|l| l.eq_ignore_ascii_case(want_lbl.trim()))
        {
            return false;
        }
    }
    if !filter.from.is_empty()
        && !filter.from.iter().any(|a| {
            from.to_ascii_lowercase()
                .contains(&a.trim().to_ascii_lowercase())
        })
    {
        return false;
    }
    if !filter.to.is_empty()
        && !to.iter().any(|t| {
            filter.to.iter().any(|a| {
                t.to_ascii_lowercase()
                    .contains(&a.trim().to_ascii_lowercase())
            })
        })
    {
        return false;
    }
    true
}

pub fn matches_google_calendar_event(
    filter: &GoogleTriggerFilter,
    account: &str,
    calendar: &str,
    subject: &str,
    minutes_until_start: u32,
) -> bool {
    if let Some(ref want) = filter.account {
        if !account.eq_ignore_ascii_case(want.trim()) {
            return false;
        }
    }
    if let Some(ref cal) = filter.calendar {
        if !calendar.eq_ignore_ascii_case(cal.trim()) {
            return false;
        }
    }
    if let Some(ref needle) = filter.subject_contains {
        if !subject
            .to_ascii_lowercase()
            .contains(&needle.trim().to_ascii_lowercase())
        {
            return false;
        }
    }
    if let Some(mb) = filter.minutes_before {
        if minutes_until_start > mb {
            return false;
        }
    }
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedLinearEvent {
    pub event_kind: String,
    pub issue_identifier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub actor_id: String,
    pub text: String,
}

pub fn normalize_linear_event(
    event_kind: &str,
    issue_identifier: &str,
    project: Option<&str>,
    actor_id: &str,
    text: &str,
) -> Result<NormalizedLinearEvent, ConnectorPolicyError> {
    let ev = event_kind.trim().to_ascii_lowercase();
    if !LINEAR_CANONICAL_EVENTS.iter().any(|k| *k == ev) {
        return Err(ConnectorPolicyError::UnsupportedLinearEvent(ev));
    }
    Ok(NormalizedLinearEvent {
        event_kind: ev,
        issue_identifier: issue_identifier.trim().to_string(),
        project: project
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        actor_id: actor_id.trim().to_string(),
        text: text.chars().take(4096).collect(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum LinearWriteOutcome {
    Confirmed {
        issue_id: String,
    },
    LinearWriteUnconfirmed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        write_id: Option<String>,
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_types::LeaveThreadMessageRecord;

    #[test]
    fn github_has_21_canonical_events_and_pr_opened_owner_exception() {
        assert_eq!(GITHUB_CANONICAL_EVENTS.len(), 21);
        for ev in GITHUB_CANONICAL_EVENTS {
            assert!(github_event_allowed(ev, false).unwrap());
        }
        assert!(github_event_allowed("pr_opened", true).unwrap());
        assert!(!github_event_allowed("comment", true).unwrap());
        assert!(!github_event_allowed("review", true).unwrap());
        assert!(github_event_allowed("ci_failed", true).unwrap());
        assert!(github_event_allowed("workflow_finished", true).unwrap());
        assert!(github_event_allowed("unknown_event", false).is_err());
    }

    #[test]
    fn workspace_and_member_caps_enforced() {
        assert!(validate_connector_caps(ConnectorKind::Github, 7, 150, 50).is_ok());
        assert!(validate_connector_caps(ConnectorKind::Github, 8, 0, 1).is_err());
        assert!(validate_connector_caps(ConnectorKind::Discord, 6, 10, 10).is_ok());
        assert!(validate_connector_caps(ConnectorKind::Discord, 7, 0, 1).is_err());
        assert!(validate_connector_caps(ConnectorKind::Slack, 0, 180, 21).is_err());
        assert!(validate_connector_caps(ConnectorKind::Linear, 0, 0, 51).is_err());
    }

    #[test]
    fn who_can_ask_and_identity_split_and_attribution() {
        let pol = WhoCanAskPolicy {
            owner_id: "u_owner".into(),
            bot_members: vec!["u_alice".into()],
            allowed_role_ids: vec!["&12345".into()],
            shared_account_ids: vec!["acct_team".into()],
        };
        assert_eq!(
            can_ask_bot(&pol, "u_owner", &[]),
            AskAuthDecision::AllowOwner
        );
        assert_eq!(
            can_ask_bot(&pol, "u_alice", &[]),
            AskAuthDecision::AllowMember
        );
        assert_eq!(
            can_ask_bot(&pol, "u_role", &["12345".into()]),
            AskAuthDecision::AllowRole
        );
        assert_eq!(
            can_ask_bot(&pol, "acct_team", &[]),
            AskAuthDecision::AllowSharedAccount
        );
        assert_eq!(
            can_ask_bot(&pol, "u_stranger", &["999".into()]),
            AskAuthDecision::DeclineReadOnlyContext
        );

        assert_eq!(
            evaluate_identity_action(Some("github"), Some("pr-1"), "github", Some("pr-1"), true),
            Ok(OutboundIdentity::Bot)
        );
        assert!(matches!(
            evaluate_identity_action(Some("github"), Some("pr-1"), "github", Some("pr-1"), false),
            Err(ConnectorPolicyError::IdentityDoublePostRefused { .. })
        ));
        assert_eq!(
            evaluate_identity_action(Some("github"), Some("pr-1"), "slack", Some("C1"), false),
            Ok(OutboundIdentity::Bot)
        );
        assert_eq!(
            evaluate_identity_action(Some("github"), Some("pr-1"), "linear", Some("LIN-2"), false),
            Ok(OutboundIdentity::Owner)
        );

        assert_eq!(
            apply_cross_user_attribution("linear_comment", false, "Alice", "Helper", "Updated"),
            "Updated\n\nasked by Alice via Helper"
        );
        assert_eq!(
            apply_cross_user_attribution("slack", false, "Alice", "Helper", "Updated"),
            "Updated"
        );
        assert_eq!(
            apply_cross_user_attribution("github_comment", true, "Owner", "Helper", "Updated"),
            "Updated"
        );
        let once = apply_cross_user_attribution("gmail_draft", false, "Bob", "Helper", "Hi");
        assert_eq!(
            apply_cross_user_attribution("gmail_draft", false, "Bob", "Helper", &once),
            once
        );
    }

    #[test]
    fn leave_thread_authority_checks_journal_deterministically() {
        assert_eq!(
            evaluate_leave_thread_authority(None, "slack", "C1:123", true),
            LeaveThreadVerdict::RefusedStale
        );
        let clean = LeaveThreadTurnRecord {
            turn_id: "t1".into(),
            running: true,
            source: "slack".into(),
            external_id: "C1:123".into(),
            messages: vec![LeaveThreadMessageRecord {
                origin: LeaveThreadMessageOrigin::AskedInThread,
                leave_eligible: true,
                sender_id: "u1".into(),
            }],
        };
        assert_eq!(
            evaluate_leave_thread_authority(Some(&clean), "slack", "C1:123", true),
            LeaveThreadVerdict::Allowed
        );
        assert_eq!(
            evaluate_leave_thread_authority(Some(&clean), "discord", "OTHER", true),
            LeaveThreadVerdict::RefusedStale
        );
        assert_eq!(
            evaluate_leave_thread_authority(Some(&clean), "slack", "C1:123", false),
            LeaveThreadVerdict::RefusedMentionsUnknown
        );
        let mut mixed = clean.clone();
        mixed.messages.push(LeaveThreadMessageRecord {
            origin: LeaveThreadMessageOrigin::AgentMail,
            leave_eligible: false,
            sender_id: "agent".into(),
        });
        assert_eq!(
            evaluate_leave_thread_authority(Some(&mixed), "slack", "C1:123", true),
            LeaveThreadVerdict::RefusedMixed
        );
        assert!(matches!(
            evaluate_identity_action(
                Some("github"),
                Some("Org/Repo#1"),
                "GitHub",
                Some("org/repo#1"),
                false
            ),
            Err(ConnectorPolicyError::IdentityDoublePostRefused { .. })
        ));
    }

    #[test]
    fn google_and_linear_matchers_work() {
        let gf = GoogleTriggerFilter {
            account: Some("owner@example.test".into()),
            subject_contains: Some("invoice".into()),
            label: Some("inbox".into()),
            from: vec!["billing@".into()],
            to: vec![],
            calendar: Some("primary".into()),
            minutes_before: Some(15),
        };
        assert!(validate_google_trigger_filter(&gf).is_ok());
        assert!(matches_google_gmail_event(
            &gf,
            "owner@example.test",
            "Monthly Invoice #42",
            &["INBOX".into()],
            "billing@vendor.test",
            &[],
        ));
        assert!(!matches_google_gmail_event(
            &gf,
            "owner@example.test",
            "Newsletter",
            &["INBOX".into()],
            "billing@vendor.test",
            &[],
        ));
        assert!(matches_google_calendar_event(
            &gf,
            "owner@example.test",
            "primary",
            "Invoice review",
            10
        ));
        assert!(!matches_google_calendar_event(
            &gf,
            "owner@example.test",
            "primary",
            "Invoice review",
            30
        ));

        let ev = normalize_linear_event("issue_moved", "ENG-7", Some("Q1"), "u1", "moved").unwrap();
        assert_eq!(ev.project.as_deref(), Some("Q1"));
        assert!(normalize_linear_event("bad", "ENG-7", None, "u1", "").is_err());
    }
}
